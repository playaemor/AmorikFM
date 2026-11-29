use regex::Regex;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio::sync::{Mutex, Semaphore};
use url::Url;

use crate::error::AppError;
use crate::media::{
    clean_nbsp, ext_for_mime, is_nonempty, is_youtube_url, mime_for_ext, mime_for_video_ext,
    split_artist_title, vtt_to_lyrics_result, InspectResponse, LyricsResult, MediaEntry,
    MediaService, RemoteStreamInfo, StreamTarget, LIVE_BROADCAST_PHRASES, UA,
};

const YT_VISIONOS_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";
const YT_ANDROID_VR_UA: &str = "com.google.android.apps.youtube.vr.oculus/1.60.19 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip";
const YT_ANDROID_UA: &str = "com.google.android.youtube/19.44.38 (Linux; U; Android 14) gzip";

static SC_CLIENT_ID_CACHE: OnceLock<Mutex<Option<(String, Instant)>>> = OnceLock::new();
static YT_VISITOR_CACHE: OnceLock<Mutex<Option<(String, Instant)>>> = OnceLock::new();
static YT_PLAYER_CACHE: OnceLock<Mutex<HashMap<String, (Value, &'static str, Instant)>>> = OnceLock::new();

fn sc_cache_lock() -> &'static Mutex<Option<(String, Instant)>> {
    SC_CLIENT_ID_CACHE.get_or_init(|| Mutex::new(None))
}

fn yt_visitor_lock() -> &'static Mutex<Option<(String, Instant)>> {
    YT_VISITOR_CACHE.get_or_init(|| Mutex::new(None))
}

fn yt_player_cache_lock() -> &'static Mutex<HashMap<String, (Value, &'static str, Instant)>> {
    YT_PLAYER_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub async fn yt_invalidate_player_cache(video_id: &str) {
    let mut guard = yt_player_cache_lock().lock().await;
    guard.remove(video_id);
}

pub async fn warm_extractors(http: Client) {
    let _ = tokio::join!(
        yt_get_visitor_data(&http, "", false),
        get_soundcloud_client_id(&http, false)
    );
}

fn resolve_m3u8_urls(playlist_text: &str, base_url: &str) -> String {
    let Ok(base) = Url::parse(base_url) else {
        return playlist_text.to_string();
    };
    let mut out = Vec::new();
    for raw_line in playlist_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(uri_pos) = line.find("URI=\"") {
            let prefix = &line[..uri_pos + 5];
            let tail = &line[uri_pos + 5..];
            if let Some(end_q) = tail.find('"') {
                let raw_uri = &tail[..end_q];
                let suffix = &tail[end_q..];
                let abs = base.join(raw_uri).map(|u| u.to_string()).unwrap_or_else(|_| raw_uri.to_string());
                out.push(format!("{prefix}{abs}{suffix}"));
                continue;
            }
        }
        if line.starts_with('#') {
            out.push(line.to_string());
        } else {
            let abs = base.join(line).map(|u| u.to_string()).unwrap_or_else(|_| line.to_string());
            out.push(abs);
        }
    }
    out.join("\n") + "\n"
}

fn decode_percent_value(raw: &str) -> String {
    let query = format!("v={raw}");
    url::form_urlencoded::parse(query.as_bytes())
        .next()
        .map(|(_, v)| v.into_owned())
        .unwrap_or_else(|| raw.to_string())
}

async fn yt_get_visitor_data(http: &Client, video_id: &str, force_refresh: bool) -> String {
    let lock = yt_visitor_lock();
    {
        let mut guard = lock.lock().await;
        if force_refresh {
            *guard = None;
        } else if let Some((vd, ts)) = guard.as_ref() {
            if ts.elapsed() < Duration::from_secs(20 * 60) && !vd.is_empty() {
                return vd.clone();
            }
        }
    }

    let mut found = String::new();
    static SW_VD_RE: OnceLock<Regex> = OnceLock::new();
    let sw_re = SW_VD_RE.get_or_init(|| Regex::new(r#"(Cg[A-Za-z0-9_%-]{16,})"#).unwrap());
    if let Ok(resp) = http
        .get("https://www.youtube.com/sw.js_data")
        .header("User-Agent", UA)
        .header("Cookie", "PREF=hl=en&tz=UTC; SOCS=CAI")
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(raw) = resp.text().await {
                if let Some(caps) = sw_re.captures(&raw) {
                    found = decode_percent_value(&caps[1]);
                }
            }
        }
    }

    if found.is_empty() {
        let watch_url = if video_id.trim().is_empty() {
            "https://www.youtube.com/".to_string()
        } else {
            format!("https://www.youtube.com/watch?v={video_id}&bpctr=9999999999&has_verified=1")
        };

        if let Ok(resp) = http
            .get(&watch_url)
            .header("User-Agent", UA)
            .header("Accept-Language", "en-US,en;q=0.9")
            .header("Cookie", "PREF=hl=en&tz=UTC; SOCS=CAI")
            .send()
            .await
        {
            if let Ok(html) = resp.text().await {
                static VD_RE: OnceLock<Regex> = OnceLock::new();
                let vd_re = VD_RE.get_or_init(|| {
                    Regex::new(r#"(?:"VISITOR_DATA"|"visitorData")\s*:\s*"([^"]{16,})""#).unwrap()
                });
                if let Some(caps) = vd_re.captures(&html) {
                    found = decode_percent_value(&caps[1]);
                }
            }
        }
    }

    if !found.is_empty() {
        let mut guard = lock.lock().await;
        *guard = Some((found.clone(), Instant::now()));
    }
    found
}

pub fn extract_youtube_video_id(raw_url: &str) -> Option<String> {
    let parsed = Url::parse(raw_url.trim()).ok()?;
    let host = parsed.host_str()?.to_lowercase();
    if host.contains("youtu.be") {
        let seg = parsed.path_segments()?.next()?.trim();
        return if seg.is_empty() { None } else { Some(seg.to_string()) };
    }
    if host.contains("youtube.com") {
        for (k, v) in parsed.query_pairs() {
            if k == "v" && !v.trim().is_empty() {
                return Some(v.trim().to_string());
            }
        }
        let segs: Vec<&str> = parsed.path_segments()?.collect();
        if segs.len() >= 2 && matches!(segs[0], "shorts" | "embed" | "live") && !segs[1].is_empty() {
            return Some(segs[1].to_string());
        }
    }
    None
}

pub fn extract_youtube_playlist_id(raw_url: &str) -> Option<String> {
    let parsed = Url::parse(raw_url.trim()).ok()?;
    for (k, v) in parsed.query_pairs() {
        if k == "list" && !v.trim().is_empty() {
            return Some(v.trim().to_string());
        }
    }
    None
}

fn parse_duration_text_ms(raw: &str) -> i64 {
    let parts: Vec<i64> = raw
        .trim()
        .split(':')
        .filter_map(|p| p.trim().parse::<i64>().ok())
        .collect();
    match parts.len() {
        2 => (parts[0] * 60 + parts[1]) * 1000,
        3 => (parts[0] * 3600 + parts[1] * 60 + parts[2]) * 1000,
        _ => 0,
    }
}

fn parse_view_count_text(raw: &str) -> i64 {
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.parse::<i64>().unwrap_or(0)
}

fn text_from_runs(v: &Value) -> String {
    if let Some(s) = v["simpleText"].as_str() {
        return clean_nbsp(s);
    }
    if let Some(arr) = v["runs"].as_array() {
        return clean_nbsp(
            &arr.iter()
                .filter_map(|r| r["text"].as_str())
                .collect::<String>(),
        );
    }
    String::new()
}

fn is_renderer_live(renderer: &Value, title: &str) -> bool {
    if let Some(badges) = renderer["badges"].as_array() {
        for b in badges {
            let meta = &b["metadataBadgeRenderer"];
            let style = meta["style"].as_str().unwrap_or("");
            let lbl = meta["label"].as_str().unwrap_or("").to_lowercase();
            if style.contains("LIVE") || lbl == "live" || lbl.contains("эфир") {
                return true;
            }
        }
    }
    if let Some(overlays) = renderer["thumbnailOverlays"].as_array() {
        for ov in overlays {
            let style = ov["thumbnailOverlayTimeStatusRenderer"]["style"]
                .as_str()
                .unwrap_or("");
            if style == "LIVE" {
                return true;
            }
        }
    }
    let tl = title.to_lowercase();
    LIVE_BROADCAST_PHRASES.iter().any(|p| tl.contains(p))
}

fn parse_yt_video_renderer(renderer: &Value) -> Option<MediaEntry> {
    let video_id = renderer["videoId"].as_str()?.trim().to_string();
    if video_id.is_empty() {
        return None;
    }
    let raw_title = text_from_runs(&renderer["title"]);
    if raw_title.is_empty() {
        return None;
    }
    let mut uploader = text_from_runs(&renderer["ownerText"]);
    if uploader.is_empty() {
        uploader = text_from_runs(&renderer["longBylineText"]);
    }
    if uploader.is_empty() {
        uploader = text_from_runs(&renderer["shortBylineText"]);
    }
    let dur_text = text_from_runs(&renderer["lengthText"]);
    let duration_ms = if !dur_text.is_empty() {
        parse_duration_text_ms(&dur_text)
    } else if let Some(sec_s) = renderer["lengthSeconds"].as_str() {
        sec_s.parse::<i64>().unwrap_or(0) * 1000
    } else {
        0
    };
    let is_live = duration_ms <= 0 || is_renderer_live(renderer, &raw_title);
    let view_count = parse_view_count_text(&text_from_runs(&renderer["viewCountText"]));
    let thumb = renderer["thumbnail"]["thumbnails"]
        .as_array()
        .and_then(|arr| arr.last())
        .and_then(|t| t["url"].as_str())
        .map(String::from)
        .unwrap_or_else(|| format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg"));

    let (artist, clean_title) = split_artist_title(&raw_title, &uploader, "youtube");
    let desc = text_from_runs(&renderer["detailedMetadataSnippets"][0]["snippetText"]);

    Some(MediaEntry {
        platform: "youtube".to_string(),
        source_id: video_id.clone(),
        source_url: Some(format!("https://www.youtube.com/watch?v={video_id}")),
        source_title: raw_title,
        uploader,
        title: clean_title,
        artist,
        duration_ms,
        thumbnail: Some(thumb),
        spotify_id: None,
        view_count,
        description: desc,
        is_live,
    })
}

fn collect_yt_renderers<'a>(v: &'a Value, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(map) => {
            if let Some(vr) = map.get("videoRenderer").or_else(|| map.get("playlistVideoRenderer")) {
                out.push(vr);
            }
            for val in map.values() {
                collect_yt_renderers(val, out);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                collect_yt_renderers(item, out);
            }
        }
        _ => {}
    }
}

fn find_continuation_token(v: &Value) -> Option<String> {
    match v {
        Value::Object(map) => {
            if let Some(tok) = map
                .get("continuationCommand")
                .and_then(|c| c.get("token"))
                .and_then(|t| t.as_str())
            {
                return Some(tok.to_string());
            }
            for val in map.values() {
                if let Some(tok) = find_continuation_token(val) {
                    return Some(tok);
                }
            }
            None
        }
        Value::Array(arr) => {
            for item in arr {
                if let Some(tok) = find_continuation_token(item) {
                    return Some(tok);
                }
            }
            None
        }
        _ => None,
    }
}

pub async fn native_yt_search(
    http: &Client,
    query: &str,
    limit: usize,
) -> Result<Vec<MediaEntry>, AppError> {
    let body = json!({
        "query": query,
        "context": {
            "client": {
                "clientName": "WEB",
                "clientVersion": "2.20241126.01.00",
                "hl": "ru",
                "gl": "RU"
            }
        }
    });
    let resp = http
        .post("https://www.youtube.com/youtubei/v1/search?prettyPrint=false")
        .header("User-Agent", UA)
        .json(&body)
        .send()
        .await?;
    if !resp.status().is_success() {
        return Err(AppError::bad_gateway(format!(
            "YouTube search HTTP {}",
            resp.status()
        )));
    }
    let val: Value = resp.json().await?;
    let mut renderers = Vec::new();
    collect_yt_renderers(&val, &mut renderers);
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for r in renderers {
        if let Some(entry) = parse_yt_video_renderer(r) {
            if seen.insert(entry.source_id.clone()) {
                out.push(entry);
                if out.len() >= limit {
                    break;
                }
            }
        }
    }
    Ok(out)
}

async fn call_yt_visionos(
    http: &Client,
    video_id: &str,
    visitor_data: &str,
) -> Result<(Value, &'static str), AppError> {
    let body = json!({
        "context": {
            "client": {
                "clientName": "VISIONOS",
                "clientVersion": "1.02",
                "deviceMake": "Apple",
                "deviceModel": "RealityDevice17,1",
                "userAgent": YT_VISIONOS_UA,
                "osName": "visionOS",
                "osVersion": "26.5.23O471",
                "hl": "en",
                "timeZone": "UTC",
                "utcOffsetMinutes": 0
            }
        },
        "videoId": video_id,
        "contentCheckOk": true,
        "racyCheckOk": true
    });
    let mut req = http
        .post("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
        .header("User-Agent", YT_VISIONOS_UA)
        .header("X-Youtube-Client-Name", "101")
        .header("X-Youtube-Client-Version", "1.02")
        .header("Origin", "https://www.youtube.com");
    if !visitor_data.is_empty() {
        req = req.header("X-Goog-Visitor-Id", visitor_data);
    }
    let resp = req.json(&body).send().await?;
    if !resp.status().is_success() {
        return Err(AppError::bad_gateway(format!(
            "YouTube player (VISIONOS) HTTP {}",
            resp.status()
        )));
    }
    let val: Value = resp.json().await?;
    let status = val["playabilityStatus"]["status"].as_str().unwrap_or("");
    if status == "OK" && val["streamingData"].is_object() {
        return Ok((val, YT_VISIONOS_UA));
    }
    let reason = val["playabilityStatus"]["reason"]
        .as_str()
        .unwrap_or("Видео недоступно");
    Err(AppError::bad_gateway(reason.to_string()))
}

async fn yt_player_json(http: &Client, video_id: &str) -> Result<(Value, &'static str), AppError> {
    {
        let mut guard = yt_player_cache_lock().lock().await;
        if let Some((cached_val, cached_ua, ts)) = guard.get(video_id) {
            if ts.elapsed() < Duration::from_secs(15 * 60) {
                return Ok((cached_val.clone(), *cached_ua));
            }
        }
        guard.remove(video_id);
    }

    let put_cache = |val: Value, ua: &'static str| async move {
        let mut guard = yt_player_cache_lock().lock().await;
        if guard.len() > 150 {
            guard.retain(|_, (_, _, ts)| ts.elapsed() < Duration::from_secs(15 * 60));
        }
        guard.insert(video_id.to_string(), (val.clone(), ua, Instant::now()));
        (val, ua)
    };

    let mut vd = yt_get_visitor_data(http, video_id, false).await;
    match call_yt_visionos(http, video_id, &vd).await {
        Ok((val, ua)) => return Ok(put_cache(val, ua).await),
        Err(first_err) => {
            // If cached visitorData expired or was rejected, refresh once
            let fresh_vd = yt_get_visitor_data(http, video_id, true).await;
            if !fresh_vd.is_empty() && fresh_vd != vd {
                vd = fresh_vd;
                if let Ok((val, ua)) = call_yt_visionos(http, video_id, &vd).await {
                    return Ok(put_cache(val, ua).await);
                }
            }
            let _ = first_err;
        }
    }

    let clients: [(&str, &str, &str, &str, &str, &str, Option<i32>); 2] = [
        (
            "ANDROID_VR",
            "1.60.19",
            YT_ANDROID_VR_UA,
            "Quest 3",
            "Android",
            "12L",
            None,
        ),
        (
            "ANDROID",
            "19.44.38",
            YT_ANDROID_UA,
            "Pixel 8",
            "Android",
            "14",
            Some(34),
        ),
    ];

    let mut last_err: Option<AppError> = None;
    for (name, ver, ua, model, os_name, os_ver, sdk) in clients {
        let mut client_obj = json!({
            "clientName": name,
            "clientVersion": ver,
            "deviceModel": model,
            "osName": os_name,
            "osVersion": os_ver,
            "hl": "ru",
            "gl": "RU"
        });
        if let Some(sdk_ver) = sdk {
            client_obj["androidSdkVersion"] = json!(sdk_ver);
        }
        if !vd.is_empty() {
            client_obj["visitorData"] = json!(vd);
        }
        let body = json!({
            "videoId": video_id,
            "context": { "client": client_obj },
            "contentCheckOk": true,
            "racyCheckOk": true
        });
        let mut req = http
            .post("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
            .header("User-Agent", ua);
        if !vd.is_empty() {
            req = req.header("X-Goog-Visitor-Id", &vd);
        }
        match req.json(&body).send().await {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(val) = resp.json::<Value>().await {
                    let status = val["playabilityStatus"]["status"].as_str().unwrap_or("");
                    if status == "OK" || val["streamingData"].is_object() {
                        return Ok(put_cache(val, ua).await);
                    }
                    let reason = val["playabilityStatus"]["reason"]
                        .as_str()
                        .unwrap_or("Видео недоступно");
                    last_err = Some(AppError::bad_gateway(reason.to_string()));
                }
            }
            Ok(resp) => {
                last_err = Some(AppError::bad_gateway(format!(
                    "YouTube player ({name}) HTTP {}",
                    resp.status()
                )));
            }
            Err(e) => {
                last_err = Some(e.into());
            }
        }
    }
    Err(last_err.unwrap_or_else(|| AppError::bad_gateway("Не удалось получить YouTube поток")))
}

pub async fn native_yt_inspect(
    http: &Client,
    raw_url: &str,
    is_single_hint: bool,
) -> Result<InspectResponse, AppError> {
    if !is_single_hint {
        if let Some(list_id) = extract_youtube_playlist_id(raw_url) {
            let is_yt_album = list_id.starts_with("OLAK5uy_") || list_id.starts_with("VLOLAK5uy_");
            let browse_id = if list_id.starts_with("VL") {
                list_id
            } else {
                format!("VL{list_id}")
            };
            let mut body = json!({
                "browseId": browse_id,
                "context": {
                    "client": {
                        "clientName": "WEB",
                        "clientVersion": "2.20241126.01.00",
                        "hl": "ru",
                        "gl": "RU"
                    }
                }
            });
            let mut items: Vec<MediaEntry> = Vec::new();
            let mut seen = std::collections::HashSet::new();
            let mut pl_title = "Плейлист YouTube".to_string();
            let mut pl_author = "YouTube".to_string();

            for page in 0..4 {
                let resp = http
                    .post("https://www.youtube.com/youtubei/v1/browse?prettyPrint=false")
                    .header("User-Agent", UA)
                    .json(&body)
                    .send()
                    .await?;
                if !resp.status().is_success() {
                    break;
                }
                let val: Value = resp.json().await?;
                if page == 0 {
                    let meta = &val["metadata"]["playlistMetadataRenderer"];
                    if let Some(t) = meta["title"].as_str().filter(|s| !s.trim().is_empty()) {
                        pl_title = t.trim().to_string();
                    }
                    let owner = text_from_runs(
                        &val["header"]["playlistHeaderRenderer"]["ownerText"],
                    );
                    if !owner.is_empty() {
                        pl_author = owner;
                    }
                }
                let mut renderers = Vec::new();
                collect_yt_renderers(&val, &mut renderers);
                for r in renderers {
                    if let Some(entry) = parse_yt_video_renderer(r) {
                        if seen.insert(entry.source_id.clone()) {
                            items.push(entry);
                        }
                    }
                }
                if let Some(tok) = find_continuation_token(&val) {
                    body = json!({
                        "continuation": tok,
                        "context": {
                            "client": {
                                "clientName": "WEB",
                                "clientVersion": "2.20241126.01.00",
                                "hl": "ru",
                                "gl": "RU"
                            }
                        }
                    });
                } else {
                    break;
                }
            }
            if !items.is_empty() {
                let cover = items.first().and_then(|i| i.thumbnail.clone());
                return Ok(InspectResponse {
                    kind: if is_yt_album { "album".to_string() } else { "playlist".to_string() },
                    platform: "youtube".to_string(),
                    title: pl_title,
                    author: pl_author,
                    cover_url: cover,
                    release_year: None,
                    items,
                });
            }
        }
    }

    let vid = extract_youtube_video_id(raw_url)
        .ok_or_else(|| AppError::bad_request("Не удалось определить ID видео YouTube"))?;
    let (data, _) = yt_player_json(http, &vid).await?;
    let vd = &data["videoDetails"];
    let raw_title = vd["title"].as_str().unwrap_or("YouTube").to_string();
    let uploader = vd["author"].as_str().unwrap_or("YouTube").to_string();
    let dur_ms = vd["lengthSeconds"]
        .as_str()
        .and_then(|s| s.parse::<i64>().ok())
        .or_else(|| vd["lengthSeconds"].as_i64())
        .unwrap_or(0)
        * 1000;
    let is_live = vd["isLive"].as_bool() == Some(true)
        || (vd["isLiveContent"].as_bool() == Some(true) && dur_ms <= 0)
        || dur_ms <= 0
        || LIVE_BROADCAST_PHRASES
            .iter()
            .any(|p| raw_title.to_lowercase().contains(p));
    let thumb = vd["thumbnail"]["thumbnails"]
        .as_array()
        .and_then(|arr| arr.last())
        .and_then(|t| t["url"].as_str())
        .map(String::from)
        .unwrap_or_else(|| format!("https://i.ytimg.com/vi/{vid}/hqdefault.jpg"));
    let (artist, title) = split_artist_title(&raw_title, &uploader, "youtube");
    let entry = MediaEntry {
        platform: "youtube".to_string(),
        source_id: vid.clone(),
        source_url: Some(format!("https://www.youtube.com/watch?v={vid}")),
        source_title: raw_title,
        uploader,
        title: title.clone(),
        artist: artist.clone(),
        duration_ms: dur_ms,
        thumbnail: Some(thumb.clone()),
        spotify_id: None,
        view_count: vd["viewCount"]
            .as_str()
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0),
        description: String::new(),
        is_live,
    };
    Ok(InspectResponse {
        kind: "track".to_string(),
        platform: "youtube".to_string(),
        title,
        author: artist,
        cover_url: Some(thumb),
        release_year: None,
        items: vec![entry],
    })
}

pub fn yt_loudness_from_json(data: &Value) -> Option<f64> {
    data["playerConfig"]["audioConfig"]["loudnessDb"]
        .as_f64()
        .or_else(|| data["playerConfig"]["audioConfig"]["perceptualLoudnessDb"].as_f64())
        .filter(|v| v.is_finite())
}

pub async fn native_yt_loudness_db(http: &Client, raw_url: &str) -> Option<f64> {
    let vid = extract_youtube_video_id(raw_url)?;
    let (data, _) = yt_player_json(http, &vid).await.ok()?;
    yt_loudness_from_json(&data)
}

fn pick_best_audio_format<'a>(
    list: &mut [(i64, &'a Value)],
    data_saver: bool,
) -> Option<&'a Value> {
    if list.is_empty() {
        return None;
    }
    if data_saver {
        let mut saver: Vec<(i64, &'a Value)> =
            list.iter().copied().filter(|(b, _)| *b <= 135_000).collect();
        if !saver.is_empty() {
            saver.sort_by(|a, b| b.0.cmp(&a.0));
            return Some(saver[0].1);
        }
        list.sort_by(|a, b| a.0.cmp(&b.0));
        return Some(list[0].1);
    }
    list.sort_by(|a, b| b.0.cmp(&a.0));
    Some(list[0].1)
}

pub async fn native_yt_extract_audio(
    http: &Client,
    raw_url: &str,
    data_saver: bool,
) -> Result<RemoteStreamInfo, AppError> {
    let vid = extract_youtube_video_id(raw_url)
        .ok_or_else(|| AppError::bad_request("Некорректная ссылка YouTube"))?;
    let (data, ua) = yt_player_json(http, &vid).await?;
    let sd = &data["streamingData"];

    let mut mp4_audio: Vec<(i64, &Value)> = Vec::new();
    let mut other_audio: Vec<(i64, &Value)> = Vec::new();

    if let Some(af) = sd["adaptiveFormats"].as_array() {
        for f in af {
            let mime = f["mimeType"].as_str().unwrap_or("").to_lowercase();
            let Some(u) = f["url"].as_str().filter(|s| !s.is_empty()) else {
                continue;
            };
            let _ = u;
            if !mime.starts_with("audio/") {
                continue;
            }
            let br = f["bitrate"].as_i64().unwrap_or(0);
            if mime.contains("audio/mp4") {
                mp4_audio.push((br, f));
            } else if !cfg!(target_os = "ios") {
                other_audio.push((br, f));
            }
        }
    }

    if let Some(best) = pick_best_audio_format(&mut mp4_audio, data_saver)
        .or_else(|| pick_best_audio_format(&mut other_audio, data_saver))
    {
        let u = best["url"].as_str().unwrap_or("").to_string();
        let mime_raw = best["mimeType"].as_str().unwrap_or("audio/mp4");
        let base_mime = mime_raw.split(';').next().unwrap_or("audio/mp4").trim().to_string();
        let mut headers = HashMap::new();
        headers.insert("User-Agent".to_string(), ua.to_string());
        return Ok(RemoteStreamInfo {
            url: u,
            mime: base_mime,
            headers,
            expires_at: chrono::Utc::now() + chrono::Duration::hours(2),
        });
    }

    if let Some(fmts) = sd["formats"].as_array() {
        for f in fmts {
            if let Some(u) = f["url"].as_str().filter(|s| !s.is_empty()) {
                let mut headers = HashMap::new();
                headers.insert("User-Agent".to_string(), ua.to_string());
                return Ok(RemoteStreamInfo {
                    url: u.to_string(),
                    mime: "video/mp4".to_string(),
                    headers,
                    expires_at: chrono::Utc::now() + chrono::Duration::hours(2),
                });
            }
        }
    }

    Err(AppError::bad_gateway("Не найден совместимый аудиопоток YouTube"))
}

pub async fn native_yt_extract_hls_audio(
    http: &Client,
    raw_url: &str,
    data_saver: bool,
) -> Result<String, AppError> {
    let vid = extract_youtube_video_id(raw_url)
        .ok_or_else(|| AppError::bad_request("Некорректная ссылка YouTube"))?;
    let (data, ua) = yt_player_json(http, &vid).await?;
    let master_url = data["streamingData"]["hlsManifestUrl"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::bad_gateway("YouTube HLS manifest отсутствует"))?;

    let master_resp = http
        .get(master_url)
        .header("User-Agent", ua)
        .send()
        .await?;
    if !master_resp.status().is_success() {
        return Err(AppError::bad_gateway(format!(
            "YouTube HLS master HTTP {}",
            master_resp.status()
        )));
    }
    let master_text = master_resp.text().await?;

    static AUDIO_URI_RE: OnceLock<Regex> = OnceLock::new();
    static GROUP_RE: OnceLock<Regex> = OnceLock::new();
    let uri_re = AUDIO_URI_RE.get_or_init(|| Regex::new(r#"URI="([^"]+)""#).unwrap());
    let group_re = GROUP_RE.get_or_init(|| Regex::new(r#"GROUP-ID="([^"]+)""#).unwrap());

    let mut candidates: Vec<(i32, String)> = Vec::new();
    for line in master_text.lines() {
        let tr = line.trim();
        if !tr.starts_with("#EXT-X-MEDIA:") || !tr.contains("TYPE=AUDIO") {
            continue;
        }
        let Some(u) = uri_re.captures(tr).map(|c| c[1].to_string()) else {
            continue;
        };
        let gid = group_re
            .captures(tr)
            .map(|c| c[1].to_string())
            .unwrap_or_default();
        let prio = if data_saver {
            match gid.as_str() {
                "233" => 0,
                "234" => 1,
                _ => 2,
            }
        } else {
            match gid.as_str() {
                "234" => 0,
                "233" => 1,
                _ => 2,
            }
        };
        let resolved_u = Url::parse(master_url)
            .and_then(|b| b.join(&u))
            .map(|x| x.to_string())
            .unwrap_or(u);
        candidates.push((prio, resolved_u));
    }
    candidates.sort_by_key(|x| x.0);

    for (_, media_url) in candidates {
        if let Ok(resp) = http.get(&media_url).header("User-Agent", ua).send().await {
            if resp.status().is_success() {
                if let Ok(raw_pl) = resp.text().await {
                    let resolved_pl = resolve_m3u8_urls(&raw_pl, &media_url);
                    let has_seg = resolved_pl
                        .lines()
                        .any(|l| !l.trim().is_empty() && !l.trim().starts_with('#'));
                    if resolved_pl.contains("#EXTM3U") && has_seg {
                        return Ok(resolved_pl);
                    }
                }
            }
        }
    }

    Err(AppError::bad_gateway("Не найден аудиоплейлист YouTube HLS"))
}

pub async fn native_yt_probe_video(
    http: &Client,
    raw_url: &str,
) -> Result<(bool, bool, i64, i64, Option<RemoteStreamInfo>), AppError> {
    let vid = extract_youtube_video_id(raw_url)
        .ok_or_else(|| AppError::bad_request("Некорректная ссылка YouTube"))?;
    let (data, ua) = yt_player_json(http, &vid).await?;
    let vd = &data["videoDetails"];
    let author = vd["author"].as_str().unwrap_or("");
    let is_topic = author.ends_with("- Topic");

    let mut cands: Vec<(i64, i64, i64, String, String)> = Vec::new();
    let collect = |arr: Option<&Vec<Value>>, bonus: i64, out: &mut Vec<(i64, i64, i64, String, String)>| {
        if let Some(items) = arr {
            for f in items {
                let mime = f["mimeType"].as_str().unwrap_or("").to_lowercase();
                let Some(u) = f["url"].as_str().filter(|s| !s.is_empty()) else {
                    continue;
                };
                if !mime.starts_with("video/mp4") {
                    continue;
                }
                let h = f["height"].as_i64().unwrap_or(0);
                let w = f["width"].as_i64().unwrap_or(0);
                if h <= 0 || h > 720 {
                    continue;
                }
                let mut score = h + bonus;
                if mime.contains("avc1") {
                    score += 500;
                }
                out.push((score, w, h, u.to_string(), mime_for_video_ext("mp4").to_string()));
            }
        }
    };
    collect(data["streamingData"]["formats"].as_array(), 200, &mut cands);
    collect(data["streamingData"]["adaptiveFormats"].as_array(), 0, &mut cands);
    cands.sort_by(|a, b| b.0.cmp(&a.0));

    let best = cands.first().cloned();
    let (w, h, stream) = if let Some((_, bw, bh, url, mime)) = best {
        let mut headers = HashMap::new();
        headers.insert("User-Agent".to_string(), ua.to_string());
        (
            bw,
            bh,
            Some(RemoteStreamInfo {
                url,
                mime,
                headers,
                expires_at: chrono::Utc::now() + chrono::Duration::hours(2),
            }),
        )
    } else {
        (0, 0, None)
    };
    let has_v = w > 0 && h > 0 && stream.is_some();
    let is_full = w > h && w >= 320 && !is_topic;
    Ok((has_v, is_full, w, h, stream))
}

pub async fn native_yt_vtt_lyrics(http: &Client, yt_url: &str) -> Option<LyricsResult> {
    let vid = extract_youtube_video_id(yt_url)?;
    let (data, ua) = yt_player_json(http, &vid).await.ok()?;
    let tracks = data["captions"]["playerCaptionsTracklistRenderer"]["captionTracks"].as_array()?;
    let mut ranked: Vec<(i32, &str)> = Vec::new();
    for t in tracks {
        let lang = t["languageCode"].as_str().unwrap_or("").to_lowercase();
        let Some(base) = t["baseUrl"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        let rank = if lang.starts_with("ru") {
            0
        } else if lang.starts_with("en") {
            1
        } else {
            2
        };
        ranked.push((rank, base));
    }
    ranked.sort_by_key(|x| x.0);
    let (_, base) = ranked.first()?;
    let vtt_url = if base.contains("fmt=") {
        (*base).to_string()
    } else if base.contains('?') {
        format!("{base}&fmt=vtt")
    } else {
        format!("{base}?fmt=vtt")
    };
    let resp = http
        .get(&vtt_url)
        .header("User-Agent", ua)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let raw = resp.text().await.ok()?;
    vtt_to_lyrics_result(&raw)
}

pub async fn get_soundcloud_client_id(http: &Client, force_refresh: bool) -> Result<String, AppError> {
    let lock = sc_cache_lock();
    {
        let mut guard = lock.lock().await;
        if force_refresh {
            *guard = None;
        } else if let Some((cid, ts)) = guard.as_ref() {
            if ts.elapsed() < Duration::from_secs(6 * 3600) {
                return Ok(cid.clone());
            }
        }
    }

    let html = http
        .get("https://soundcloud.com/")
        .header("User-Agent", UA)
        .send()
        .await?
        .text()
        .await?;

    static JS_RE: OnceLock<Regex> = OnceLock::new();
    static CID_RE: OnceLock<Regex> = OnceLock::new();
    let js_re = JS_RE.get_or_init(|| {
        Regex::new(r#"https://a-v2\.sndcdn\.com/assets/[^"'\s]+\.js"#).unwrap()
    });
    let cid_re = CID_RE.get_or_init(|| {
        Regex::new(r#"client_id\s*[:=]\s*["']([a-zA-Z0-9]{20,40})["']"#).unwrap()
    });

    let urls: Vec<String> = js_re
        .find_iter(&html)
        .map(|m| m.as_str().to_string())
        .collect();
    let mut found: Option<String> = None;
    for js_url in urls.iter().rev().take(12) {
        if let Ok(resp) = http.get(js_url).header("User-Agent", UA).send().await {
            if resp.status().is_success() {
                if let Ok(txt) = resp.text().await {
                    if let Some(caps) = cid_re.captures(&txt) {
                        found = Some(caps[1].to_string());
                        break;
                    }
                }
            }
        }
    }
    let cid = found.ok_or_else(|| AppError::bad_gateway("Не удалось получить client_id SoundCloud"))?;
    let mut guard = lock.lock().await;
    *guard = Some((cid.clone(), Instant::now()));
    Ok(cid)
}

fn sc_track_to_entry(t: &Value) -> Option<MediaEntry> {
    let id = t["id"]
        .as_i64()
        .map(|n| n.to_string())
        .or_else(|| t["id"].as_str().map(String::from))?;
    let raw_title = clean_nbsp(t["title"].as_str().unwrap_or(""));
    if raw_title.is_empty() {
        return None;
    }
    let uploader = clean_nbsp(
        t["publisher_metadata"]["artist"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| t["user"]["username"].as_str())
            .unwrap_or("SoundCloud"),
    );
    let perm = t["permalink_url"].as_str().map(String::from);
    let dur_ms = t["duration"].as_i64().unwrap_or(0);
    let art = t["artwork_url"]
        .as_str()
        .or_else(|| t["user"]["avatar_url"].as_str())
        .map(|u| u.replace("-large.", "-t500x500."));
    let (artist, title) = split_artist_title(&raw_title, &uploader, "soundcloud");
    let tl = raw_title.to_lowercase();
    let is_live = LIVE_BROADCAST_PHRASES.iter().any(|p| tl.contains(p));
    Some(MediaEntry {
        platform: "soundcloud".to_string(),
        source_id: id,
        source_url: perm,
        source_title: raw_title,
        uploader,
        title,
        artist,
        duration_ms: dur_ms,
        thumbnail: art,
        spotify_id: None,
        view_count: t["playback_count"].as_i64().unwrap_or(0),
        description: t["description"].as_str().unwrap_or("").to_string(),
        is_live,
    })
}

async fn sc_get_json_with_cid(http: &Client, path_and_query: &str) -> Result<(Value, String), AppError> {
    for attempt in 0..2 {
        let cid = get_soundcloud_client_id(http, attempt > 0).await?;
        let sep = if path_and_query.contains('?') { '&' } else { '?' };
        let url = format!("{path_and_query}{sep}client_id={cid}");
        let resp = http.get(&url).header("User-Agent", UA).send().await?;
        if resp.status().as_u16() == 401 || resp.status().as_u16() == 403 {
            if attempt == 0 {
                continue;
            }
        }
        if !resp.status().is_success() {
            return Err(AppError::bad_gateway(format!(
                "SoundCloud API HTTP {}",
                resp.status()
            )));
        }
        let val: Value = resp.json().await?;
        return Ok((val, cid));
    }
    Err(AppError::bad_gateway("SoundCloud API auth failed"))
}

pub async fn native_sc_search(
    http: &Client,
    query: &str,
    offset: usize,
    limit: usize,
) -> Result<Vec<MediaEntry>, AppError> {
    let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    let api_url = format!(
        "https://api-v2.soundcloud.com/search/tracks?q={encoded}&offset={offset}&limit={limit}"
    );
    let (val, _) = sc_get_json_with_cid(http, &api_url).await?;
    let mut out = Vec::new();
    if let Some(arr) = val["collection"].as_array() {
        for item in arr {
            if let Some(entry) = sc_track_to_entry(item) {
                out.push(entry);
            }
        }
    }
    Ok(out)
}

pub async fn native_sc_inspect(http: &Client, raw_url: &str) -> Result<InspectResponse, AppError> {
    let encoded: String = url::form_urlencoded::byte_serialize(raw_url.as_bytes()).collect();
    let api_url = format!("https://api-v2.soundcloud.com/resolve?url={encoded}");
    let (val, cid) = sc_get_json_with_cid(http, &api_url).await?;
    let kind = val["kind"].as_str().unwrap_or("");
    if kind == "playlist" {
        let mut items = Vec::new();
        let mut missing_ids: Vec<i64> = Vec::new();
        if let Some(arr) = val["tracks"].as_array() {
            for t in arr {
                if let Some(e) = sc_track_to_entry(t) {
                    items.push(e);
                } else if let Some(tid) = t["id"].as_i64() {
                    missing_ids.push(tid);
                }
            }
        }
        for chunk in missing_ids.chunks(50) {
            let ids_csv = chunk
                .iter()
                .map(|id| id.to_string())
                .collect::<Vec<_>>()
                .join(",");
            let batch_url = format!(
                "https://api-v2.soundcloud.com/tracks?ids={ids_csv}&client_id={cid}"
            );
            if let Ok(resp) = http.get(&batch_url).header("User-Agent", UA).send().await {
                if let Ok(arr) = resp.json::<Vec<Value>>().await {
                    for t in &arr {
                        if let Some(e) = sc_track_to_entry(t) {
                            items.push(e);
                        }
                    }
                }
            }
        }
        let cover = val["artwork_url"]
            .as_str()
            .map(|u| u.replace("-large.", "-t500x500."))
            .or_else(|| items.first().and_then(|i| i.thumbnail.clone()));
        return Ok(InspectResponse {
            kind: "playlist".to_string(),
            platform: "soundcloud".to_string(),
            title: val["title"].as_str().unwrap_or("SoundCloud Плейлист").to_string(),
            author: val["user"]["username"].as_str().unwrap_or("SoundCloud").to_string(),
            cover_url: cover,
            release_year: None,
            items,
        });
    }

    let entry = sc_track_to_entry(&val)
        .ok_or_else(|| AppError::bad_gateway("Трек SoundCloud не найден"))?;
    Ok(InspectResponse {
        kind: "track".to_string(),
        platform: "soundcloud".to_string(),
        title: entry.title.clone(),
        author: entry.artist.clone(),
        cover_url: entry.thumbnail.clone(),
        release_year: None,
        items: vec![entry],
    })
}

async fn sc_download_hls_to_file(
    http: &Client,
    m3u8_url: &str,
    dest_dir: &Path,
    stem: &str,
    ext: &str,
) -> Result<(PathBuf, String), AppError> {
    let playlist_text = http
        .get(m3u8_url)
        .header("User-Agent", UA)
        .send()
        .await?
        .text()
        .await?;
    let base = Url::parse(m3u8_url).map_err(|e| AppError::bad_gateway(e.to_string()))?;

    let mut urls: Vec<String> = Vec::new();
    for line in playlist_text.lines() {
        let tr = line.trim();
        if tr.is_empty() {
            continue;
        }
        if let Some(rest) = tr.strip_prefix("#EXT-X-MAP:") {
            if let Some(pos) = rest.find("URI=\"") {
                let tail = &rest[pos + 5..];
                if let Some(end_q) = tail.find('"') {
                    if let Ok(resolved) = base.join(&tail[..end_q]) {
                        urls.push(resolved.to_string());
                    }
                }
            }
            continue;
        }
        if tr.starts_with('#') {
            continue;
        }
        if let Ok(resolved) = base.join(tr) {
            urls.push(resolved.to_string());
        }
    }

    if urls.is_empty() {
        return Err(AppError::bad_gateway("Пустой HLS плейлист SoundCloud"));
    }

    let seg_count = urls.len();
    let results: Arc<Mutex<Vec<Option<Vec<u8>>>>> = Arc::new(Mutex::new(vec![None; seg_count]));
    let sem = Arc::new(Semaphore::new(6));
    let mut handles = Vec::new();
    for (idx, seg_url) in urls.into_iter().enumerate() {
        let http_c = http.clone();
        let res_c = results.clone();
        let sem_c = sem.clone();
        handles.push(tokio::spawn(async move {
            let _permit = sem_c.acquire_owned().await.map_err(|e| AppError::internal(e.to_string()))?;
            let resp = http_c.get(&seg_url).header("User-Agent", UA).send().await?;
            if !resp.status().is_success() {
                return Err(AppError::bad_gateway(format!("HLS segment HTTP {}", resp.status())));
            }
            let bytes = resp.bytes().await?.to_vec();
            let mut g = res_c.lock().await;
            g[idx] = Some(bytes);
            Ok::<(), AppError>(())
        }));
    }
    for h in handles {
        h.await.map_err(|e| AppError::internal(e.to_string()))??;
    }

    let dest_path = dest_dir.join(format!("{stem}.{ext}"));
    let tmp_path = dest_path.with_extension("part");
    let mut file = tokio::fs::File::create(&tmp_path).await?;
    {
        let g = results.lock().await;
        for chunk_opt in g.iter() {
            if let Some(chunk) = chunk_opt {
                file.write_all(chunk).await?;
            }
        }
    }
    file.flush().await?;
    drop(file);
    tokio::fs::rename(&tmp_path, &dest_path).await?;
    let mime = mime_for_ext(ext).to_string();
    Ok((dest_path, mime))
}

pub enum ScIosAudio {
    HlsPlaylist(String),
    Progressive(RemoteStreamInfo),
}

struct ScResolvedCandidates {
    cid: String,
    track_auth: String,
    prog_urls: Vec<String>,
    hls_entries: Vec<(i32, String, &'static str)>,
}

impl ScResolvedCandidates {
    fn build_tc_url(&self, base_url: &str) -> String {
        let sep = if base_url.contains('?') { '&' } else { '?' };
        if self.track_auth.is_empty() {
            format!("{base_url}{sep}client_id={}", self.cid)
        } else {
            let auth_enc: String = url::form_urlencoded::byte_serialize(self.track_auth.as_bytes()).collect();
            format!("{base_url}{sep}client_id={}&track_authorization={auth_enc}", self.cid)
        }
    }
}

async fn sc_fetch_candidates(http: &Client, source_url: &str) -> Result<ScResolvedCandidates, AppError> {
    let encoded: String = url::form_urlencoded::byte_serialize(source_url.as_bytes()).collect();
    let api_url = format!("https://api-v2.soundcloud.com/resolve?url={encoded}");
    let (val, cid) = sc_get_json_with_cid(http, &api_url).await?;
    let track_auth = val["track_authorization"].as_str().unwrap_or("").trim().to_string();
    let transcodings = val["media"]["transcodings"]
        .as_array()
        .ok_or_else(|| AppError::bad_gateway("Нет потоков воспроизведения SoundCloud"))?;

    let mut prog_urls: Vec<String> = Vec::new();
    let mut hls_entries: Vec<(i32, String, &'static str)> = Vec::new();

    for t in transcodings {
        let Some(u) = t["url"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        let proto = t["format"]["protocol"].as_str().unwrap_or("");
        let mime = t["format"]["mime_type"].as_str().unwrap_or("").to_lowercase();
        if proto == "progressive" {
            prog_urls.push(u.to_string());
        } else if proto == "hls" && !mime.contains("mpegurl") {
            let (prio, ext) = if mime.contains("mp4") {
                (0, "m4a")
            } else if mime.starts_with("audio/mpeg") {
                (1, "mp3")
            } else {
                (2, "mp3")
            };
            hls_entries.push((prio, u.to_string(), ext));
        }
    }
    hls_entries.sort_by_key(|x| x.0);
    Ok(ScResolvedCandidates {
        cid,
        track_auth,
        prog_urls,
        hls_entries,
    })
}

async fn sc_try_progressive(http: &Client, cands: &ScResolvedCandidates) -> Option<RemoteStreamInfo> {
    for p_url in &cands.prog_urls {
        if let Ok(resp) = http
            .get(cands.build_tc_url(p_url))
            .header("User-Agent", UA)
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Some(direct) = v["url"].as_str().filter(|s| !s.is_empty()) {
                        return Some(RemoteStreamInfo {
                            url: direct.to_string(),
                            mime: "audio/mpeg".to_string(),
                            headers: HashMap::new(),
                            expires_at: chrono::Utc::now() + chrono::Duration::hours(2),
                        });
                    }
                }
            }
        }
    }
    None
}

async fn sc_resolve_m3u8_url(
    http: &Client,
    cands: &ScResolvedCandidates,
    hls_api: &str,
) -> Result<String, AppError> {
    let resp = http
        .get(cands.build_tc_url(hls_api))
        .header("User-Agent", UA)
        .send()
        .await?;
    if !resp.status().is_success() {
        return Err(AppError::bad_gateway(format!(
            "SoundCloud HLS HTTP {}",
            resp.status()
        )));
    }
    let meta_val: Value = resp.json().await?;
    meta_val["url"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(String::from)
        .ok_or_else(|| AppError::bad_gateway("SoundCloud не вернул m3u8 ссылку"))
}

pub async fn native_sc_extract_ios_hls_or_progressive(
    http: &Client,
    source_url: &str,
) -> Result<ScIosAudio, AppError> {
    let cands = sc_fetch_candidates(http, source_url).await?;
    if let Some(prog) = sc_try_progressive(http, &cands).await {
        return Ok(ScIosAudio::Progressive(prog));
    }
    if cands.hls_entries.is_empty() {
        return Err(AppError::bad_gateway("Совместимый поток SoundCloud не найден"));
    }
    let mut last_err: Option<AppError> = None;
    for (_, hls_api, _) in &cands.hls_entries {
        match sc_resolve_m3u8_url(http, &cands, hls_api).await {
            Ok(m3u8_url) => {
                if let Ok(resp) = http.get(&m3u8_url).header("User-Agent", UA).send().await {
                    if resp.status().is_success() {
                        if let Ok(raw_pl) = resp.text().await {
                            let resolved = resolve_m3u8_urls(&raw_pl, &m3u8_url);
                            let has_seg = resolved
                                .lines()
                                .any(|l| !l.trim().is_empty() && !l.trim().starts_with('#'));
                            if resolved.contains("#EXTM3U") && has_seg {
                                return Ok(ScIosAudio::HlsPlaylist(resolved));
                            }
                        }
                    }
                }
                last_err = Some(AppError::bad_gateway("Не удалось загрузить m3u8 SoundCloud"));
            }
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| AppError::bad_gateway("SoundCloud HLS недоступен")))
}

pub async fn native_sc_resolve_audio(
    media: &MediaService,
    source_url: &str,
    dest_dir: &Path,
    stem: &str,
    allow_hls_download: bool,
) -> Result<StreamTarget, AppError> {
    let cands = sc_fetch_candidates(&media.http, source_url).await?;
    if let Some(prog) = sc_try_progressive(&media.http, &cands).await {
        return Ok(StreamTarget::Remote(prog));
    }

    if cands.hls_entries.is_empty() {
        return Err(AppError::bad_gateway("Совместимый поток SoundCloud не найден"));
    }
    if !allow_hls_download {
        return Err(AppError::bad_gateway("HLS stream requires segment cache"));
    }

    let mut last_err: Option<AppError> = None;
    for (_, hls_api, ext) in &cands.hls_entries {
        match sc_resolve_m3u8_url(&media.http, &cands, hls_api).await {
            Ok(m3u8_url) => {
                match sc_download_hls_to_file(&media.http, &m3u8_url, dest_dir, stem, ext).await {
                    Ok((saved, mime)) => return Ok(StreamTarget::File(saved, mime)),
                    Err(e) => last_err = Some(e),
                }
            }
            Err(e) => last_err = Some(e),
        }
    }

    Err(last_err.unwrap_or_else(|| AppError::bad_gateway("SoundCloud не вернул m3u8 ссылку")))
}

pub async fn native_download_audio_from_url(
    media: &MediaService,
    dest_dir: &Path,
    stem: &str,
    url_str: &str,
) -> Result<(PathBuf, Option<i64>), AppError> {
    if is_youtube_url(url_str) {
        let info = native_yt_extract_audio(&media.http, url_str, false).await?;
        let ext = ext_for_mime(&info.mime);
        let dest_path = dest_dir.join(format!("{stem}.{ext}"));
        media.download_direct_fast(&info, &dest_path).await?;
        if is_nonempty(&dest_path) {
            return Ok((dest_path, None));
        }
        return Err(AppError::bad_gateway("Не удалось скачать YouTube аудио"));
    }
    if url_str.to_lowercase().contains("soundcloud.com") {
        match native_sc_resolve_audio(media, url_str, dest_dir, stem, true).await? {
            StreamTarget::File(p, _) => return Ok((p, None)),
            StreamTarget::Remote(info) => {
                let ext = ext_for_mime(&info.mime);
                let dest_path = dest_dir.join(format!("{stem}.{ext}"));
                media.download_direct_fast(&info, &dest_path).await?;
                if is_nonempty(&dest_path) {
                    return Ok((dest_path, None));
                }
            }
        }
    }
    Err(AppError::bad_gateway("Источник не поддерживается без yt-dlp"))
}
