use image::imageops::FilterType;
use regex::Regex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, OnceLock};
use tokio::process::Command;
use tokio::sync::{Mutex, Semaphore};
use url::Url;

use crate::config::AppPaths;
use crate::db::{Database, TrackDto};
use crate::error::AppError;

pub(crate) const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// Normalize MP4 `ftypdash` major brand to `iso6` in-place so Apple CoreMedia plays DASH/fMP4 audio cleanly.
pub fn patch_ftyp_dash_header(buf: &mut [u8]) {
    if buf.len() >= 12 && &buf[4..12] == b"ftypdash" {
        buf[8..12].copy_from_slice(b"iso6");
    }
}

const PENALTY_PHRASES: &[&str] = &[
    "sped up",
    "speed up",
    "1 hour",
    "10 hours",
    "bass boosted",
    "live at",
    "live @",
    "live from",
    "live session",
    "live performance",
    "live version",
    "live lounge",
    "bbc radio",
    "tiny desk",
    "colors show",
    "без слов",
    "без голоса",
    "no vocals",
    "without vocals",
    "off vocal",
    "backing track",
    "type beat",
    "живой звук",
    "живое выступление",
    "прямой эфир",
    "прямая трансляция",
    "live stream",
    "24/7",
    "cover by",
    "кавер на",
    "vocal cover",
    "guitar cover",
    "drum cover",
    "piano cover",
    "bass cover",
    "russian cover",
    "русский кавер",
    "на русском",
    "на пианино",
    "на гитаре",
    "in the style of",
    "made famous by",
    "ai cover",
    "ai version",
    "ai версия",
    "piano version",
    "guitar version",
    "music box",
];

const PENALTY_WORDS: &[&str] = &[
    "slowed",
    "reverb",
    "nightcore",
    "8d",
    "pitched",
    "karaoke",
    "reaction",
    "loop",
    "cover",
    "tribute",
    "parody",
    "remix",
    "mashup",
    "bootleg",
    "live",
    "livestream",
    "stream",
    "acoustic",
    "instrumental",
    "piano",
    "guitar",
    "orchestral",
    "chiptune",
    "lullaby",
    "tutorial",
    "chords",
    "tabs",
    "teaser",
    "trailer",
    "fanmade",
    "minus",
    "минус",
    "минусовка",
    "караоке",
    "реакция",
    "кавер",
    "перепевка",
    "пародия",
    "трибьют",
    "ремикс",
    "мэшап",
    "лайв",
    "концерт",
    "concert",
    "выступление",
    "festival",
    "фестиваль",
    "tour",
    "квартирник",
    "unplugged",
    "session",
    "трансляция",
    "эфир",
    "стрим",
    "радио",
    "инструментал",
    "инструментальная",
    "акустика",
    "acapella",
    "акапелла",
    "акапела",
    "разбор",
    "аккорды",
    "табы",
    "тизер",
    "трейлер",
    "нейросеть",
];

pub(crate) const LIVE_BROADCAST_PHRASES: &[&str] = &[
    "прямой эфир",
    "прямая трансляция",
    "трансляция",
    "livestream",
    "live stream",
    "24/7",
    "radio live",
    "в эфире",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MediaEntry {
    pub platform: String,
    pub source_id: String,
    pub source_url: Option<String>,
    pub source_title: String,
    pub uploader: String,
    pub title: String,
    pub artist: String,
    pub duration_ms: i64,
    pub thumbnail: Option<String>,
    pub spotify_id: Option<String>,
    pub view_count: i64,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub is_live: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InspectResponse {
    pub kind: String, // "track" | "playlist" | "album"
    pub platform: String,
    pub title: String,
    pub author: String,
    pub cover_url: Option<String>,
    #[serde(default)]
    pub release_year: Option<String>,
    pub items: Vec<MediaEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlbumEntry {
    pub id: String,
    pub platform: String,
    pub title: String,
    pub artist: String,
    pub year: Option<String>,
    pub track_count: i64,
    pub cover_url: Option<String>,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoInfoResponse {
    pub has_video: bool,
    pub is_full_video: bool,
    pub is_video_cached: bool,
    pub video_url: Option<String>,
    pub width: i64,
    pub height: i64,
}

#[derive(Debug, Clone)]
pub struct RemoteStreamInfo {
    pub url: String,
    pub mime: String,
    pub headers: HashMap<String, String>,
    pub expires_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone)]
pub enum StreamTarget {
    File(PathBuf, String),
    Remote(RemoteStreamInfo),
}

#[derive(Debug, Clone, Serialize)]
pub struct IosMediaResolved {
    pub mode: String, // "hls" | "stream"
    pub url: String,
    pub duration_ms: i64,
    pub loudness_gain: f64,
}

#[derive(Clone)]
pub struct MediaService {
    paths: AppPaths,
    db: Database,
    pub http: Client,
    pub stream_http: Client,
    locks: Arc<Mutex<HashMap<String, Arc<Mutex<()>>>>>,
    stream_cache: Arc<Mutex<HashMap<String, RemoteStreamInfo>>>,
    hls_cache: Arc<Mutex<HashMap<String, (String, std::time::Instant)>>>,
    failed_clients: Arc<Mutex<HashSet<String>>>,
}

impl MediaService {
    pub fn new(paths: AppPaths, db: Database) -> Self {
        let http = Client::builder()
            .user_agent(UA)
            .timeout(std::time::Duration::from_secs(60))
            .build()
            .unwrap_or_else(|_| Client::new());
        let stream_http = Client::builder()
            .user_agent(UA)
            .connect_timeout(std::time::Duration::from_secs(20))
            .tcp_nodelay(true)
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            paths,
            db,
            http,
            stream_http,
            locks: Arc::new(Mutex::new(HashMap::new())),
            stream_cache: Arc::new(Mutex::new(HashMap::new())),
            hls_cache: Arc::new(Mutex::new(HashMap::new())),
            failed_clients: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    async fn get_lock(&self, key: &str) -> Arc<Mutex<()>> {
        let mut map = self.locks.lock().await;
        map.entry(key.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    pub async fn run_ytdlp(&self, args: &[String], timeout_secs: u64) -> Result<String, AppError> {
        if !self.paths.ytdlp_bin.is_file() {
            return Err(AppError::internal(format!(
                "yt-dlp не найден по пути {:?}",
                self.paths.ytdlp_bin
            )));
        }

        let mut cmd = Command::new(&self.paths.ytdlp_bin);
        cmd.arg("--no-warnings")
            .arg("--no-cache-dir")
            .arg("--socket-timeout")
            .arg("15")
            .arg("--retries")
            .arg("2")
            .arg("--encoding")
            .arg("utf-8")
            .arg("--ffmpeg-location")
            .arg(&self.paths.bin_dir);

        for arg in args {
            cmd.arg(arg);
        }

        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let child = cmd.spawn().map_err(|e| AppError::internal(format!("Не удалось запустить yt-dlp: {e}")))?;
        let output = tokio::time::timeout(
            std::time::Duration::from_secs(timeout_secs),
            child.wait_with_output(),
        )
        .await
        .map_err(|_| AppError::bad_gateway("Превышено время ожидания yt-dlp"))??;

        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if !output.status.success() {
            let detail = stderr
                .lines()
                .last()
                .unwrap_or("Неизвестная ошибка загрузки");
            return Err(AppError::bad_gateway(format!("Ошибка источника: {detail}")));
        }
        Ok(stdout)
    }

    pub async fn search_media(
        &self,
        query: &str,
        platform: &str,
        page: usize,
        limit: usize,
    ) -> Result<Vec<MediaEntry>, AppError> {
        let clean = query.trim();
        if clean.is_empty() {
            return Ok(Vec::new());
        }
        let page = page.max(1);
        let limit = limit.clamp(1, 20);
        let start = (page - 1) * limit + 1;
        let end = start + limit - 1;
        let fetch_total = end.min(60);
        if start > 60 {
            return Ok(Vec::new());
        }

        let search_one = |prefix: &'static str, hint: &'static str| {
            let q = format!("{prefix}{fetch_total}:{clean}");
            let s_str = start.to_string();
            let e_str = fetch_total.to_string();
            let me = self.clone();
            let clean_own = clean.to_string();
            async move {
                if !me.paths.ytdlp_bin.is_file() {
                    if hint == "youtube" {
                        return crate::native_extract::native_yt_search(&me.http, &clean_own, fetch_total).await;
                    } else {
                        return crate::native_extract::native_sc_search(&me.http, &clean_own, start.saturating_sub(1), limit).await;
                    }
                }
                let raw = me
                    .run_ytdlp(
                        &[
                            "--dump-single-json".to_string(),
                            "--flat-playlist".to_string(),
                            "--playlist-start".to_string(),
                            s_str,
                            "--playlist-end".to_string(),
                            e_str,
                            q,
                        ],
                        45,
                    )
                    .await?;
                let val: Value = serde_json::from_str(&raw)?;
                let mut out = Vec::new();
                if let Some(entries) = val.get("entries").and_then(|v| v.as_array()) {
                    for e in entries {
                        if e.get("id").is_some() || e.get("url").is_some() {
                            out.push(normalize_entry(e, Some(hint)));
                        }
                    }
                }
                Ok::<Vec<MediaEntry>, AppError>(out)
            }
        };

        let mut lists: Vec<Vec<MediaEntry>> = Vec::new();
        let mut last_err: Option<AppError> = None;

        if platform == "all" {
            let (yt_res, sc_res) = tokio::join!(
                search_one("ytsearch", "youtube"),
                search_one("scsearch", "soundcloud")
            );
            match yt_res {
                Ok(v) => lists.push(v),
                Err(e) => last_err = Some(e),
            }
            match sc_res {
                Ok(v) => lists.push(v),
                Err(e) => last_err = Some(e),
            }
        } else if platform == "youtube" {
            match search_one("ytsearch", "youtube").await {
                Ok(v) => lists.push(v),
                Err(e) => last_err = Some(e),
            }
        } else {
            match search_one("scsearch", "soundcloud").await {
                Ok(v) => lists.push(v),
                Err(e) => last_err = Some(e),
            }
        }

        if lists.is_empty() {
            return Err(last_err.unwrap_or_else(|| AppError::bad_gateway("Поиск не дал результатов")));
        }

        let max_len = lists.iter().map(|l| l.len()).max().unwrap_or(0);
        let mut merged = Vec::new();
        for i in 0..max_len {
            for lst in &lists {
                if let Some(item) = lst.get(i) {
                    merged.push(item.clone());
                }
            }
        }
        // Push active livestreams & unrequested live/instrumental/cover variants below studio versions.
        let clean_low = clean.to_lowercase();
        let query_tokens = tokenize(&clean_low);
        merged.sort_by_key(|entry| {
            if entry.is_live {
                return 2i32;
            }
            let ct = entry.source_title.to_lowercase();
            let ct_tokens = tokenize(&ct);
            let penalty = unwanted_variant_penalty(&ct, &ct_tokens, &clean_low, &query_tokens);
            if penalty > 0.0 { 1i32 } else { 0i32 }
        });
        Ok(merged)
    }

    pub async fn discovery_feed(
        &self,
        category: &str,
        platform: &str,
        page: usize,
        seed_artists: Vec<String>,
    ) -> Result<Vec<MediaEntry>, AppError> {
        let page = page.max(1);
        let query = pick_feed_query(category, page, &seed_artists);
        let search_page = ((page - 1) / 3) + 1;
        let items = self.search_media(&query, platform, search_page, 8).await?;
        let mut seen = HashSet::new();
        let mut deduped = Vec::new();
        for item in items {
            let key = format!("{}:{}", item.platform, item.source_id);
            if !item.is_live && seen.insert(key) {
                deduped.push(item);
            }
        }
        Ok(deduped)
    }

    pub async fn search_albums(
        &self,
        query: &str,
        page: usize,
        limit: usize,
    ) -> Result<Vec<AlbumEntry>, AppError> {
        let clean = query.trim();
        if clean.is_empty() {
            return Ok(Vec::new());
        }
        let page = page.max(1);
        let limit = limit.clamp(4, 24);
        let enc: String = url::form_urlencoded::byte_serialize(clean.as_bytes()).collect();

        let ya_url = format!(
            "https://api.music.yandex.net/search?text={enc}&type=album&page={}&pageSize={limit}",
            page - 1
        );
        let it_url = format!(
            "https://itunes.apple.com/search?term={enc}&entity=album&limit={limit}&offset={}&country=RU",
            (page - 1) * limit
        );

        let me_ya = self.clone();
        let me_it = self.clone();
        let (ya_res, it_res) = tokio::join!(
            async move { me_ya.fetch_yandex_json(&ya_url).await },
            async move {
                me_it
                    .http
                    .get(&it_url)
                    .header(reqwest::header::USER_AGENT, "AmorikFM/2.2.0")
                    .send()
                    .await?
                    .json::<Value>()
                    .await
                    .map_err(AppError::from)
            }
        );

        let mut merged: Vec<AlbumEntry> = Vec::new();
        let mut seen = HashSet::new();

        if let Ok(val) = ya_res {
            if let Some(arr) = val["result"]["albums"]["results"].as_array() {
                for a in arr {
                    let Some(id) = a["id"].as_i64().map(|n| n.to_string()).or_else(|| a["id"].as_str().map(String::from)) else {
                        continue;
                    };
                    let title = clean_nbsp(a["title"].as_str().unwrap_or(""));
                    if title.is_empty() {
                        continue;
                    }
                    let artist = a["artists"]
                        .as_array()
                        .and_then(|arts| {
                            let names: Vec<String> = arts
                                .iter()
                                .filter_map(|x| x["name"].as_str().map(clean_nbsp))
                                .filter(|s| !s.is_empty())
                                .collect();
                            if names.is_empty() { None } else { Some(names.join(", ")) }
                        })
                        .unwrap_or_else(|| "Неизвестный исполнитель".to_string());
                    let year = a["year"].as_i64().filter(|&y| y > 1900).map(|y| y.to_string());
                    let cover = a["coverUri"]
                        .as_str()
                        .or_else(|| a["ogImage"].as_str())
                        .map(|u| yandex_cover_url(u, "600x600"));
                    let track_count = a["trackCount"].as_i64().unwrap_or(0);
                    let dedup_key = format!("{}|{}", artist.to_lowercase(), title.to_lowercase());
                    if seen.insert(dedup_key) {
                        merged.push(AlbumEntry {
                            id: id.clone(),
                            platform: "yandex".to_string(),
                            title,
                            artist,
                            year,
                            track_count,
                            cover_url: cover,
                            url: format!("https://music.yandex.ru/album/{id}"),
                        });
                    }
                }
            }
        }

        if let Ok(val) = it_res {
            if let Some(arr) = val["results"].as_array() {
                for a in arr {
                    let Some(cid) = a["collectionId"].as_i64().map(|n| n.to_string()) else {
                        continue;
                    };
                    let title = clean_nbsp(a["collectionName"].as_str().unwrap_or(""));
                    let artist = clean_nbsp(a["artistName"].as_str().unwrap_or(""));
                    if title.is_empty() || artist.is_empty() {
                        continue;
                    }
                    let year = a["releaseDate"]
                        .as_str()
                        .and_then(|s| s.get(..4))
                        .filter(|s| s.chars().all(|c| c.is_ascii_digit()))
                        .map(String::from);
                    let cover = a["artworkUrl100"]
                        .as_str()
                        .map(|u| u.replace("100x100bb", "600x600bb"));
                    let track_count = a["trackCount"].as_i64().unwrap_or(0);
                    let coll_url = a["collectionViewUrl"]
                        .as_str()
                        .map(String::from)
                        .unwrap_or_else(|| format!("https://music.apple.com/album/{cid}"));
                    let dedup_key = format!("{}|{}", artist.to_lowercase(), title.to_lowercase());
                    if seen.insert(dedup_key) {
                        merged.push(AlbumEntry {
                            id: cid,
                            platform: "apple".to_string(),
                            title,
                            artist,
                            year,
                            track_count,
                            cover_url: cover,
                            url: coll_url,
                        });
                    }
                }
            }
        }

        Ok(merged)
    }

    async fn inspect_apple_album(&self, raw_url: &str) -> Result<InspectResponse, AppError> {
        static APPLE_ID_RE: OnceLock<Regex> = OnceLock::new();
        let re = APPLE_ID_RE.get_or_init(|| Regex::new(r"(?:/id|\bid=|/album/(?:[^/]+/)?)(\d{5,15})").unwrap());
        let album_id = re
            .captures(raw_url)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string())
            .ok_or_else(|| AppError::bad_request("Не найден ID альбома Apple Music / iTunes"))?;

        let mut val: Option<Value> = None;
        for country in ["RU", "US"] {
            let api_url = format!("https://itunes.apple.com/lookup?id={album_id}&entity=song&country={country}&limit=200");
            if let Ok(resp) = self
                .http
                .get(&api_url)
                .header(reqwest::header::USER_AGENT, "AmorikFM/2.2.0")
                .send()
                .await
            {
                if let Ok(json_v) = resp.json::<Value>().await {
                    if json_v["results"].as_array().is_some_and(|a| a.len() > 1) {
                        val = Some(json_v);
                        break;
                    }
                }
            }
        }
        let val = val.ok_or_else(|| AppError::bad_gateway("Альбом не найден в каталоге Apple Music"))?;
        let results = val["results"].as_array().cloned().unwrap_or_default();
        let coll = results.iter().find(|r| r["wrapperType"].as_str() == Some("collection"));
        let album_title = coll
            .and_then(|c| c["collectionName"].as_str())
            .map(clean_nbsp)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Альбом".to_string());
        let album_artist = coll
            .and_then(|c| c["artistName"].as_str())
            .map(clean_nbsp)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Исполнитель".to_string());
        let cover_url = coll
            .and_then(|c| c["artworkUrl100"].as_str())
            .map(|u| u.replace("100x100bb", "600x600bb"));
        let release_year = coll
            .and_then(|c| c["releaseDate"].as_str())
            .and_then(|s| s.get(..4))
            .filter(|s| s.chars().all(|c| c.is_ascii_digit()))
            .map(String::from);

        let mut items = Vec::new();
        for r in &results {
            if r["wrapperType"].as_str() != Some("track") {
                continue;
            }
            let title = clean_nbsp(r["trackName"].as_str().unwrap_or(""));
            if title.is_empty() {
                continue;
            }
            let artist = clean_nbsp(r["artistName"].as_str().unwrap_or(&album_artist));
            let duration_ms = r["trackTimeMillis"].as_i64().unwrap_or(0);
            let thumb = r["artworkUrl100"]
                .as_str()
                .map(|u| u.replace("100x100bb", "600x600bb"))
                .or_else(|| cover_url.clone());
            let tid = r["trackId"].as_i64().map(|n| n.to_string()).unwrap_or_default();
            items.push(MediaEntry {
                platform: "spotify_import".to_string(),
                source_id: tid,
                source_url: None,
                source_title: title.clone(),
                uploader: artist.clone(),
                title,
                artist,
                duration_ms,
                thumbnail: thumb,
                spotify_id: None,
                view_count: 0,
                description: String::new(),
                is_live: false,
            });
        }
        if items.is_empty() {
            return Err(AppError::bad_gateway("В альбоме нет доступных треков"));
        }
        Ok(InspectResponse {
            kind: "album".to_string(),
            platform: "apple".to_string(),
            title: album_title,
            author: album_artist,
            cover_url,
            release_year,
            items,
        })
    }

    pub async fn playlist_recommendations(
        &self,
        seeds: Vec<(String, String)>,
        existing_keys: HashSet<String>,
        existing_urls: HashSet<String>,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<MediaEntry>, AppError> {
        let mut artists: Vec<String> = Vec::new();
        let mut seen_art = HashSet::new();
        for (art, _) in &seeds {
            let clean = art.trim();
            if !clean.is_empty()
                && clean != "Неизвестный исполнитель"
                && seen_art.insert(clean.to_lowercase())
            {
                artists.push(clean.to_string());
            }
        }
        let queries: Vec<String> = if !artists.is_empty() {
            let n = artists.len();
            let mut qlist = Vec::new();
            let a1 = &artists[offset % n];
            qlist.push(format!("{a1} official audio"));
            if n > 1 {
                let a2 = &artists[(offset + 1) % n];
                qlist.push(format!("{a2} mix music"));
            } else if let Some((_, tr_name)) = seeds.get(offset % seeds.len().max(1)) {
                if !tr_name.trim().is_empty() {
                    qlist.push(format!("{a1} {tr_name} similar"));
                }
            }
            qlist
        } else {
            vec!["top trending music hits official".to_string()]
        };

        let mut merged = Vec::new();
        for q in queries {
            if let Ok(items) = self.search_media(&q, "all", (offset / 3) + 1, 8).await {
                merged.extend(items);
            }
        }

        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for item in merged {
            if item.is_live {
                continue;
            }
            let tk = format!("{}|{}", item.artist.trim().to_lowercase(), item.title.trim().to_lowercase());
            if existing_keys.contains(&tk) {
                continue;
            }
            if item.source_url.as_deref().is_some_and(|u| existing_urls.contains(u)) {
                continue;
            }
            let uniq = format!("{}:{}", item.platform, item.source_id);
            if seen.insert(uniq) {
                out.push(item);
                if out.len() >= limit {
                    break;
                }
            }
        }
        Ok(out)
    }

    pub async fn resolve_track_loudness_gain(&self, track_id: i64) -> f64 {
        let Ok(Some(track)) = self.db.get_track(track_id).await else {
            return 1.0;
        };
        if track.loudness_db.is_some() {
            return track.loudness_gain;
        }
        if let Some(ref su) = track.source_url {
            if is_youtube_url(su) {
                if let Some(db_val) = crate::native_extract::native_yt_loudness_db(&self.http, su).await {
                    let _ = self.db.set_track_loudness_db(track_id, db_val).await;
                    return crate::db::loudness_db_to_gain(Some(db_val));
                }
            }
        }
        if track.is_cached && self.paths.ffmpeg_bin.is_file() {
            if let Some(ref af) = track.audio_file {
                let path = self.paths.audio_dir.join(af);
                if let Some(db_val) = self.measure_ffmpeg_loudness_db(&path).await {
                    let _ = self.db.set_track_loudness_db(track_id, db_val).await;
                    return crate::db::loudness_db_to_gain(Some(db_val));
                }
            }
        }
        1.0
    }

    pub async fn resolve_external_loudness_gain(&self, source_url: &str) -> f64 {
        if is_youtube_url(source_url) {
            if let Some(db_val) = crate::native_extract::native_yt_loudness_db(&self.http, source_url).await {
                return crate::db::loudness_db_to_gain(Some(db_val));
            }
        }
        1.0
    }

    async fn measure_ffmpeg_loudness_db(&self, path: &Path) -> Option<f64> {
        if !self.paths.ffmpeg_bin.is_file() || !is_nonempty(path) {
            return None;
        }
        static MEAN_VOL_RE: OnceLock<Regex> = OnceLock::new();
        let re = MEAN_VOL_RE.get_or_init(|| Regex::new(r"mean_volume:\s*([-+]?\d+(?:\.\d+)?)\s*dB").unwrap());
        let mut cmd = tokio::process::Command::new(&self.paths.ffmpeg_bin);
        #[cfg(windows)]
        {
            cmd.creation_flags(0x0800_0000);
        }
        let out = tokio::time::timeout(
            std::time::Duration::from_secs(6),
            cmd.args([
                "-hide_banner",
                "-t",
                "45",
                "-i",
                &path.to_string_lossy(),
                "-af",
                "volumedetect",
                "-f",
                "null",
                "-",
            ])
            .output(),
        )
        .await
        .ok()?
        .ok()?;
        let stderr = String::from_utf8_lossy(&out.stderr);
        let mean_db: f64 = re.captures(&stderr)?.get(1)?.as_str().parse().ok()?;
        // Reference -16 dBFS average RMS translates roughly to -14 LUFS loudnessDb
        Some((mean_db - (-16.0)).clamp(-16.0, 14.0))
    }

    pub async fn remove_track_video_cache(&self, track_id: i64) -> Result<TrackDto, AppError> {
        self.remove_track_video_files(track_id);
        let updated = self
            .db
            .update_track_media(
                track_id,
                None,
                None,
                None,
                None,
                None,
                None,
                Some(None),
                None,
                None,
            )
            .await?;
        updated.ok_or_else(|| AppError::not_found("Трек не найден"))
    }

    pub async fn inspect_url(&self, raw_url: &str) -> Result<InspectResponse, AppError> {
        let clean = raw_url.trim();
        let kind = classify_url(clean);
        if kind == "unknown" {
            return Err(AppError::bad_request("Укажите корректную ссылку (http:// или https://)"));
        }
        if kind == "spotify_track" || kind == "spotify_playlist" {
            return self.inspect_spotify_embed(clean, kind).await;
        }
        if kind == "apple_album" {
            return self.inspect_apple_album(clean).await;
        }
        if kind.starts_with("yandex_") {
            return self.inspect_yandex_url(clean, kind).await;
        }

        if let Some(direct) = self.try_inspect_direct_audio(clean).await {
            return Ok(direct);
        }

        let is_single_hint = kind == "youtube_track" || kind == "soundcloud_track";
        if !self.paths.ytdlp_bin.is_file() {
            if is_youtube_url(clean) || kind.starts_with("youtube_") {
                return crate::native_extract::native_yt_inspect(&self.http, clean, is_single_hint).await;
            }
            if clean.to_lowercase().contains("soundcloud.com") || kind.starts_with("soundcloud_") {
                return crate::native_extract::native_sc_inspect(&self.http, clean).await;
            }
            if let Some(page_audio) = self.try_inspect_html_audio(clean).await {
                return Ok(page_audio);
            }
            return Err(AppError::bad_gateway(
                "По этой ссылке не найден поддерживаемый трек или плейлист",
            ));
        }

        let mut args = vec!["--dump-single-json".to_string(), "--flat-playlist".to_string()];
        if is_single_hint {
            args.push("--no-playlist".to_string());
        }
        args.push(clean.to_string());

        let timeout_s = if is_single_hint { 60 } else { 300 };
        match self.run_ytdlp(&args, timeout_s).await {
            Ok(raw) => {
                let data: Value = serde_json::from_str(&raw)?;
                let hint = infer_platform_from_url_and_json(clean, Some(&data));

                if data.get("_type").and_then(|v| v.as_str()) == Some("playlist") {
                    if let Some(entries_arr) = data.get("entries").and_then(|v| v.as_array()) {
                        let items: Vec<MediaEntry> = entries_arr
                            .iter()
                            .filter(|e| {
                                e.get("id").is_some() || e.get("url").is_some() || e.get("webpage_url").is_some()
                            })
                            .map(|e| normalize_entry(e, Some(hint)))
                            .collect();
                        if !items.is_empty() {
                            let cover = pick_thumbnail(&data, hint)
                                .or_else(|| items.first().and_then(|i| i.thumbnail.clone()));
                            let pl_id_str = data["id"].as_str().unwrap_or("");
                            let is_yt_album = pl_id_str.starts_with("OLAK5uy_")
                                || clean.contains("OLAK5uy_");
                            return Ok(InspectResponse {
                                kind: if is_yt_album { "album" } else { "playlist" }.to_string(),
                                platform: hint.to_string(),
                                title: data["title"]
                                    .as_str()
                                    .unwrap_or("Импортированный плейлист")
                                    .to_string(),
                                author: data["uploader"]
                                    .as_str()
                                    .or_else(|| data["channel"].as_str())
                                    .unwrap_or("Внешний плейлист")
                                    .to_string(),
                                cover_url: cover,
                                release_year: None,
                                items,
                            });
                        }
                    }
                }

                let mut entry = normalize_entry(&data, Some(hint));
                if entry.source_url.as_deref().unwrap_or("").is_empty() {
                    entry.source_url = Some(clean.to_string());
                }
                Ok(InspectResponse {
                    kind: "track".to_string(),
                    platform: entry.platform.clone(),
                    title: entry.title.clone(),
                    author: entry.artist.clone(),
                    cover_url: entry.thumbnail.clone(),
                    release_year: None,
                    items: vec![entry],
                })
            }
            Err(yt_err) => {
                if kind == "generic_url" {
                    if let Some(page_audio) = self.try_inspect_html_audio(clean).await {
                        return Ok(page_audio);
                    }
                    return Err(AppError::bad_gateway(
                        "По этой ссылке не найден поддерживаемый трек или плейлист",
                    ));
                }
                Err(yt_err)
            }
        }
    }

    async fn try_inspect_direct_audio(&self, clean: &str) -> Option<InspectResponse> {
        let parsed = Url::parse(clean).ok()?;
        let path_low = parsed.path().to_lowercase();
        let has_audio_ext = [".mp3", ".m4a", ".aac", ".ogg", ".opus", ".wav", ".flac"]
            .iter()
            .any(|ext| path_low.ends_with(ext));
        let mut is_audio = false;
        if has_audio_ext {
            is_audio = true;
        } else if classify_url(clean) == "generic_url" {
            if let Ok(resp) = self.http.head(clean).send().await {
                if resp.status().is_success() {
                    let ct = resp
                        .headers()
                        .get(reqwest::header::CONTENT_TYPE)
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("")
                        .to_lowercase();
                    if ct.starts_with("audio/") || ct == "application/ogg" {
                        is_audio = true;
                    }
                }
            }
        }
        if !is_audio {
            return None;
        }
        let host = parsed.host_str().unwrap_or("Интернет").to_string();
        let file_name = parsed
            .path_segments()
            .and_then(|s| s.last())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or("Аудио по ссылке");
        let base_title = file_name
            .rsplit_once('.')
            .map(|(stem, _)| stem)
            .unwrap_or(file_name)
            .replace(['_', '-'], " ")
            .trim()
            .to_string();
        let (artist, title) = split_artist_title(&base_title, &host, "web");
        let entry = MediaEntry {
            platform: "web".to_string(),
            source_id: sha16(clean),
            source_url: Some(clean.to_string()),
            source_title: base_title,
            uploader: host.clone(),
            title: title.clone(),
            artist: artist.clone(),
            duration_ms: 0,
            thumbnail: None,
            spotify_id: None,
            view_count: 0,
            description: String::new(),
            is_live: false,
        };
        Some(InspectResponse {
            kind: "track".to_string(),
            platform: "web".to_string(),
            title,
            author: artist,
            cover_url: None,
            release_year: None,
            items: vec![entry],
        })
    }

    async fn try_inspect_html_audio(&self, clean: &str) -> Option<InspectResponse> {
        let base_url = Url::parse(clean).ok()?;
        let resp = self.http.get(clean).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let ct = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_lowercase();
        if ct.starts_with("audio/") || ct == "application/ogg" {
            return self.try_inspect_direct_audio_from_headers(clean, &base_url);
        }
        let html = resp.text().await.ok()?;
        static RE_OG_AUDIO: OnceLock<Regex> = OnceLock::new();
        static RE_AUDIO_SRC: OnceLock<Regex> = OnceLock::new();
        static RE_OG_TITLE: OnceLock<Regex> = OnceLock::new();
        static RE_OG_IMG: OnceLock<Regex> = OnceLock::new();
        static RE_TITLE: OnceLock<Regex> = OnceLock::new();

        let re_og_audio = RE_OG_AUDIO.get_or_init(|| {
            Regex::new(r#"(?is)<meta[^>]+property=["']og:audio(?::url|:secure_url)?["'][^>]+content=["']([^"']+)["']"#).unwrap()
        });
        let re_audio_src = RE_AUDIO_SRC.get_or_init(|| {
            Regex::new(r#"(?is)<(?:audio|source)[^>]+src=["']([^"']+)["']"#).unwrap()
        });
        let re_og_title = RE_OG_TITLE.get_or_init(|| {
            Regex::new(r#"(?is)<meta[^>]+property=["']og:title["'][^>]+content=["']([^"']+)["']"#).unwrap()
        });
        let re_og_img = RE_OG_IMG.get_or_init(|| {
            Regex::new(r#"(?is)<meta[^>]+property=["']og:image["'][^>]+content=["']([^"']+)["']"#).unwrap()
        });
        let re_title = RE_TITLE.get_or_init(|| Regex::new(r#"(?is)<title[^>]*>(.*?)</title>"#).unwrap());

        let raw_audio = re_og_audio
            .captures(&html)
            .or_else(|| re_audio_src.captures(&html))
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().trim().to_string())?;
        let audio_url = base_url.join(&raw_audio).ok()?.to_string();
        let host = base_url.host_str().unwrap_or("Интернет").to_string();
        let raw_title = re_og_title
            .captures(&html)
            .or_else(|| re_title.captures(&html))
            .and_then(|c| c.get(1))
            .map(|m| clean_nbsp(m.as_str()))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| host.clone());
        let cover_url = re_og_img
            .captures(&html)
            .and_then(|c| c.get(1))
            .and_then(|m| base_url.join(m.as_str().trim()).ok())
            .map(|u| u.to_string());
        let (artist, title) = split_artist_title(&raw_title, &host, "web");
        let entry = MediaEntry {
            platform: "web".to_string(),
            source_id: sha16(&audio_url),
            source_url: Some(audio_url),
            source_title: raw_title,
            uploader: host,
            title: title.clone(),
            artist: artist.clone(),
            duration_ms: 0,
            thumbnail: cover_url.clone(),
            spotify_id: None,
            view_count: 0,
            description: String::new(),
            is_live: false,
        };
        Some(InspectResponse {
            kind: "track".to_string(),
            platform: "web".to_string(),
            title,
            author: artist,
            cover_url,
            release_year: None,
            items: vec![entry],
        })
    }

    fn try_inspect_direct_audio_from_headers(&self, clean: &str, parsed: &Url) -> Option<InspectResponse> {
        let host = parsed.host_str().unwrap_or("Интернет").to_string();
        let raw_title = parsed
            .path_segments()
            .and_then(|s| s.last())
            .filter(|s| !s.is_empty())
            .unwrap_or(&host)
            .to_string();
        let (artist, title) = split_artist_title(&raw_title, &host, "web");
        let entry = MediaEntry {
            platform: "web".to_string(),
            source_id: sha16(clean),
            source_url: Some(clean.to_string()),
            source_title: raw_title,
            uploader: host,
            title: title.clone(),
            artist: artist.clone(),
            duration_ms: 0,
            thumbnail: None,
            spotify_id: None,
            view_count: 0,
            description: String::new(),
            is_live: false,
        };
        Some(InspectResponse {
            kind: "track".to_string(),
            platform: "web".to_string(),
            title,
            author: artist,
            cover_url: None,
            release_year: None,
            items: vec![entry],
        })
    }

    async fn inspect_spotify_embed(&self, url: &str, kind: &str) -> Result<InspectResponse, AppError> {
        let parsed = Url::parse(url).map_err(|_| AppError::bad_request("Некорректная ссылка Spotify"))?;
        let parts: Vec<&str> = parsed
            .path_segments()
            .map(|s| s.filter(|p| !p.is_empty()).collect())
            .unwrap_or_default();
        if parts.len() < 2 {
            return Err(AppError::bad_request("Некорректная ссылка Spotify"));
        }
        let entity_type = parts[0];
        let entity_id = parts[1];
        let embed_url = format!("https://open.spotify.com/embed/{entity_type}/{entity_id}");
        let payload = self.fetch_spotify_next_data(&embed_url).await?;
        let access_token = payload["props"]["pageProps"]["state"]["settings"]["session"]["accessToken"]
            .as_str()
            .unwrap_or("")
            .trim()
            .to_string();

        if kind == "spotify_playlist" && entity_type == "playlist" && !access_token.is_empty() {
            if let Ok(full_pl) = self.fetch_spotify_playlist_pathfinder(entity_id, &access_token).await {
                if !full_pl.items.is_empty() {
                    return Ok(full_pl);
                }
            }
        }

        let entity = &payload["props"]["pageProps"]["state"]["data"]["entity"];
        if entity.is_null() {
            return Err(AppError::bad_gateway(
                "Spotify не вернул метаданные (проверьте доступность или используйте импорт списком)",
            ));
        }

        if kind == "spotify_track" {
            let imgs = entity["visualIdentity"]["image"].as_array();
            let thumb = imgs
                .and_then(|a| a.last())
                .and_then(|v| v["url"].as_str())
                .map(String::from);
            let title = clean_nbsp(entity["name"].as_str().or_else(|| entity["title"].as_str()).unwrap_or(""));
            let artist = clean_nbsp(entity["subtitle"].as_str().unwrap_or(""));
            let duration_ms = entity["duration"].as_i64().unwrap_or(0);
            if title.is_empty() {
                return Err(AppError::bad_gateway("Spotify не вернул данные трека"));
            }
            return Ok(InspectResponse {
                kind: "track".to_string(),
                platform: "spotify_import".to_string(),
                title: title.clone(),
                author: artist.clone(),
                cover_url: thumb.clone(),
                release_year: None,
                items: vec![MediaEntry {
                    platform: "spotify_import".to_string(),
                    source_id: entity_id.to_string(),
                    source_url: None,
                    source_title: title.clone(),
                    uploader: artist.clone(),
                    title,
                    artist,
                    duration_ms,
                    thumbnail: thumb,
                    spotify_id: Some(entity_id.to_string()),
                    view_count: 0,
                    description: String::new(),
                    is_live: false,
                }],
            });
        }

        let cover = entity["visualIdentity"]["image"]
            .as_array()
            .and_then(|a| a.last())
            .and_then(|v| v["url"].as_str())
            .map(String::from)
            .or_else(|| {
                entity["coverArt"]["sources"]
                    .as_array()
                    .and_then(|a| a.first())
                    .and_then(|v| v["url"].as_str())
                    .map(String::from)
            });
        let pl_title = clean_nbsp(entity["name"].as_str().or_else(|| entity["title"].as_str()).unwrap_or("Плейлист Spotify"));
        let pl_author = clean_nbsp(entity["subtitle"].as_str().unwrap_or("Spotify"));
        let raw_tracks = entity["trackList"].as_array().cloned().unwrap_or_default();
        if raw_tracks.is_empty() {
            return Err(AppError::bad_gateway(
                "Плейлист Spotify пуст или недоступен для чтения",
            ));
        }

        // Only pre-fetch individual oEmbed covers on embed fallback for small lists;
        // Pathfinder playlist fetches already include album artwork for all tracks up to 10,000+.
        let fetch_thumbs_upfront = raw_tracks.len() <= 50;
        let sem = Arc::new(Semaphore::new(8));
        let mut handles = Vec::with_capacity(raw_tracks.len());
        for (idx, t) in raw_tracks.into_iter().enumerate() {
            let me = self.clone();
            let permit_sem = sem.clone();
            handles.push(tokio::spawn(async move {
                let uri = t["uri"].as_str().unwrap_or_default();
                let tid = uri.split(':').last().unwrap_or_default().to_string();
                let title = clean_nbsp(t["title"].as_str().unwrap_or(""));
                let artist = clean_nbsp(t["subtitle"].as_str().unwrap_or(""));
                let duration_ms = t["duration"].as_i64().unwrap_or(0);

                let mut thumb = None;
                if fetch_thumbs_upfront && !tid.is_empty() {
                    if let Ok(_permit) = permit_sem.acquire().await {
                        if let Ok(t_thumb) = me.fetch_spotify_track_thumb(&tid).await {
                            thumb = t_thumb;
                        }
                    }
                }
                (
                    idx,
                    MediaEntry {
                        platform: "spotify_import".to_string(),
                        source_id: tid.clone(),
                        source_url: None,
                        source_title: title.clone(),
                        uploader: artist.clone(),
                        title,
                        artist,
                        duration_ms,
                        thumbnail: thumb,
                        spotify_id: if tid.is_empty() { None } else { Some(tid) },
                        view_count: 0,
                        description: String::new(),
                        is_live: false,
                    },
                )
            }));
        }

        let mut indexed = Vec::new();
        for h in handles {
            if let Ok(pair) = h.await {
                indexed.push(pair);
            }
        }
        indexed.sort_by_key(|(idx, _)| *idx);
        let items: Vec<MediaEntry> = indexed.into_iter().map(|(_, e)| e).collect();

        let release_year = entity["releaseDate"]["isoString"]
            .as_str()
            .and_then(|s| s.get(..4))
            .filter(|y| y.chars().all(|c| c.is_ascii_digit()))
            .map(String::from);

        Ok(InspectResponse {
            kind: if entity_type == "album" { "album" } else { "playlist" }.to_string(),
            platform: "spotify_import".to_string(),
            title: pl_title,
            author: pl_author,
            cover_url: cover,
            release_year,
            items,
        })
    }

    async fn fetch_spotify_pathfinder_page(
        &self,
        playlist_id: &str,
        token: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Value, AppError> {
        let body = json!({
            "variables": {
                "uri": format!("spotify:playlist:{playlist_id}"),
                "offset": offset,
                "limit": limit,
                "enableWatchFeedEntrypoint": false
            },
            "operationName": "fetchPlaylist",
            "extensions": {
                "persistedQuery": {
                    "version": 1,
                    "sha256Hash": "7982b11e21535cd2594badc40030b745671b61a1fa66766e569d45e6364f3422"
                }
            }
        });
        let resp = self
            .http
            .post("https://api-partner.spotify.com/pathfinder/v2/query")
            .header(reqwest::header::AUTHORIZATION, format!("Bearer {token}"))
            .header(reqwest::header::USER_AGENT, "AmorikFM/2.1.3")
            .json(&body)
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(AppError::bad_gateway(format!(
                "Spotify Pathfinder HTTP {}",
                resp.status()
            )));
        }
        Ok(resp.json::<Value>().await?)
    }

    async fn fetch_spotify_playlist_pathfinder(
        &self,
        playlist_id: &str,
        token: &str,
    ) -> Result<InspectResponse, AppError> {
        const PAGE_SIZE: usize = 1000;
        let first = self
            .fetch_spotify_pathfinder_page(playlist_id, token, 0, PAGE_SIZE)
            .await?;
        let pv2 = &first["data"]["playlistV2"];
        if pv2.is_null() {
            return Err(AppError::bad_gateway("Spotify Pathfinder: empty playlistV2"));
        }
        let pl_title = clean_nbsp(pv2["name"].as_str().unwrap_or("Плейлист Spotify"));
        let pl_author = clean_nbsp(
            pv2["ownerV2"]["data"]["name"]
                .as_str()
                .unwrap_or("Spotify"),
        );
        let cover_url = pv2["images"]["items"]
            .as_array()
            .and_then(|arr| arr.first())
            .and_then(|it| it["sources"].as_array())
            .and_then(|srcs| srcs.last().or_else(|| srcs.first()))
            .and_then(|s| s["url"].as_str())
            .map(String::from);

        let content = &pv2["content"];
        let total = content["totalCount"].as_u64().unwrap_or(0) as usize;
        let mut all_pages: Vec<(usize, Vec<MediaEntry>)> = Vec::new();
        all_pages.push((0, parse_pathfinder_playlist_items(&content["items"])));

        if total > PAGE_SIZE {
            let sem = Arc::new(Semaphore::new(4));
            let mut handles = Vec::new();
            let mut off = PAGE_SIZE;
            while off < total {
                let me = self.clone();
                let pid = playlist_id.to_string();
                let tok = token.to_string();
                let p_sem = sem.clone();
                let cur_off = off;
                handles.push(tokio::spawn(async move {
                    let _permit = p_sem.acquire().await.ok();
                    let page_val = me
                        .fetch_spotify_pathfinder_page(&pid, &tok, cur_off, PAGE_SIZE)
                        .await?;
                    let items = parse_pathfinder_playlist_items(
                        &page_val["data"]["playlistV2"]["content"]["items"],
                    );
                    Ok::<(usize, Vec<MediaEntry>), AppError>((cur_off, items))
                }));
                off += PAGE_SIZE;
            }
            for h in handles {
                if let Ok(Ok(pair)) = h.await {
                    all_pages.push(pair);
                }
            }
        }

        all_pages.sort_by_key(|(off, _)| *off);
        let items: Vec<MediaEntry> = all_pages.into_iter().flat_map(|(_, v)| v).collect();
        Ok(InspectResponse {
            kind: "playlist".to_string(),
            platform: "spotify_import".to_string(),
            title: pl_title,
            author: pl_author,
            cover_url,
            release_year: None,
            items,
        })
    }

    async fn inspect_yandex_url(&self, raw_url: &str, kind: &str) -> Result<InspectResponse, AppError> {
        let parsed = Url::parse(raw_url).map_err(|_| AppError::bad_request("Некорректная ссылка Яндекс Музыки"))?;
        let segments: Vec<&str> = parsed
            .path_segments()
            .map(|s| s.filter(|p| !p.is_empty()).collect())
            .unwrap_or_default();

        match kind {
            "yandex_track" => {
                let tid = segments
                    .iter()
                    .position(|s| *s == "track")
                    .and_then(|i| segments.get(i + 1))
                    .copied()
                    .ok_or_else(|| AppError::bad_request("Не найден ID трека Яндекс Музыки"))?;
                let api_url = format!("https://api.music.yandex.net/tracks/{tid}");
                let val = self.fetch_yandex_json(&api_url).await?;
                let arr = val["result"]
                    .as_array()
                    .ok_or_else(|| AppError::bad_gateway("Яндекс Музыка: трек не найден"))?;
                let entry = arr
                    .first()
                    .and_then(yandex_track_to_entry)
                    .ok_or_else(|| AppError::bad_gateway("Не удалось прочитать трек Яндекс Музыки"))?;
                Ok(InspectResponse {
                    kind: "track".to_string(),
                    platform: "yandex_import".to_string(),
                    title: entry.title.clone(),
                    author: entry.artist.clone(),
                    cover_url: entry.thumbnail.clone(),
                    release_year: None,
                    items: vec![entry],
                })
            }
            "yandex_album" => {
                let aid = segments
                    .iter()
                    .position(|s| *s == "album")
                    .and_then(|i| segments.get(i + 1))
                    .copied()
                    .ok_or_else(|| AppError::bad_request("Не найден ID альбома Яндекс Музыки"))?;
                let api_url = format!("https://api.music.yandex.net/albums/{aid}/with-tracks");
                let val = self.fetch_yandex_json(&api_url).await?;
                let res = &val["result"];
                let title = clean_nbsp(res["title"].as_str().unwrap_or("Альбом Яндекс Музыки"));
                let release_year = res["year"]
                    .as_i64()
                    .filter(|&y| y > 1900)
                    .map(|y| y.to_string())
                    .or_else(|| {
                        res["releaseDate"]
                            .as_str()
                            .and_then(|s| s.get(..4))
                            .filter(|s| s.chars().all(|c| c.is_ascii_digit()))
                            .map(String::from)
                    });
                let author = res["artists"]
                    .as_array()
                    .and_then(|a| {
                        let names: Vec<String> = a
                            .iter()
                            .filter_map(|x| x["name"].as_str().map(clean_nbsp))
                            .filter(|s| !s.is_empty())
                            .collect();
                        if names.is_empty() { None } else { Some(names.join(", ")) }
                    })
                    .unwrap_or_else(|| "Яндекс Музыка".to_string());
                let cover = res["coverUri"]
                    .as_str()
                    .or_else(|| res["ogImage"].as_str())
                    .map(|u| yandex_cover_url(u, "600x600"));
                let mut items = Vec::new();
                if let Some(vols) = res["volumes"].as_array() {
                    for vol in vols {
                        if let Some(trs) = vol.as_array() {
                            for tr in trs {
                                if let Some(e) = yandex_track_to_entry(tr) {
                                    items.push(e);
                                }
                            }
                        }
                    }
                }
                if items.is_empty() {
                    return Err(AppError::bad_gateway("В альбоме Яндекс Музыки нет доступных треков"));
                }
                Ok(InspectResponse {
                    kind: "album".to_string(),
                    platform: "yandex_import".to_string(),
                    title,
                    author,
                    cover_url: cover,
                    release_year,
                    items,
                })
            }
            "yandex_artist" => {
                let art_id = segments
                    .iter()
                    .position(|s| *s == "artist")
                    .and_then(|i| segments.get(i + 1))
                    .copied()
                    .ok_or_else(|| AppError::bad_request("Не найден ID исполнителя Яндекс Музыки"))?;
                let brief = self
                    .fetch_yandex_json(&format!("https://api.music.yandex.net/artists/{art_id}/brief-info"))
                    .await
                    .ok();
                let artist_name = brief
                    .as_ref()
                    .and_then(|b| b["result"]["artist"]["name"].as_str())
                    .map(clean_nbsp)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "Исполнитель Яндекс Музыки".to_string());
                let cover = brief
                    .as_ref()
                    .and_then(|b| b["result"]["artist"]["cover"]["uri"].as_str())
                    .map(|u| yandex_cover_url(u, "600x600"));

                let mut items = Vec::new();
                let mut page = 0usize;
                let page_size = 200usize;
                loop {
                    let page_url = format!(
                        "https://api.music.yandex.net/artists/{art_id}/tracks?page={page}&page-size={page_size}"
                    );
                    let pval = self.fetch_yandex_json(&page_url).await?;
                    let res = &pval["result"];
                    let arr = res["tracks"].as_array().cloned().unwrap_or_default();
                    let count_in_page = arr.len();
                    for tr in arr {
                        if let Some(e) = yandex_track_to_entry(&tr) {
                            items.push(e);
                        }
                    }
                    let total = res["pager"]["total"].as_u64().unwrap_or(0) as usize;
                    if count_in_page == 0 || items.len() >= total || items.len() >= 25000 {
                        break;
                    }
                    page += 1;
                }
                if items.is_empty() {
                    return Err(AppError::bad_gateway("Треки исполнителя не найдены"));
                }
                Ok(InspectResponse {
                    kind: "playlist".to_string(),
                    platform: "yandex_import".to_string(),
                    title: artist_name.clone(),
                    author: artist_name,
                    cover_url: cover,
                    release_year: None,
                    items,
                })
            }
            _ => {
                // yandex_playlist: supports /users/{owner}/playlists/{kind} and /playlists/{uuid_or_lk}
                let api_url = if let (Some(u_pos), Some(p_pos)) = (
                    segments.iter().position(|s| *s == "users"),
                    segments.iter().position(|s| *s == "playlists" || *s == "playlist"),
                ) {
                    let owner = segments.get(u_pos + 1).copied().unwrap_or("");
                    let kind_id = segments.get(p_pos + 1).copied().unwrap_or("");
                    if owner.is_empty() || kind_id.is_empty() {
                        return Err(AppError::bad_request("Некорректная ссылка на плейлист Яндекс Музыки"));
                    }
                    format!("https://api.music.yandex.net/users/{owner}/playlists/{kind_id}")
                } else if let Some(p_pos) = segments.iter().position(|s| *s == "playlists" || *s == "playlist") {
                    let uuid = segments.get(p_pos + 1).copied().unwrap_or("");
                    if uuid.is_empty() {
                        return Err(AppError::bad_request("Некорректная ссылка на плейлист Яндекс Музыки"));
                    }
                    format!("https://api.music.yandex.net/playlist/{uuid}")
                } else {
                    return Err(AppError::bad_request("Не удалось разобрать ссылку Яндекс Музыки"));
                };

                let val = match self.fetch_yandex_json(&api_url).await {
                    Ok(v) => v,
                    Err(first_err) => {
                        if let Some(resolved_api) = self.resolve_yandex_short_playlist(raw_url).await {
                            self.fetch_yandex_json(&resolved_api).await?
                        } else {
                            return Err(first_err);
                        }
                    }
                };
                let res = &val["result"];
                if res.is_null() {
                    return Err(AppError::bad_gateway(
                        "Плейлист Яндекс Музыки не найден или закрыт настройками приватности",
                    ));
                }
                let pl_title = clean_nbsp(res["title"].as_str().unwrap_or("Плейлист Яндекс Музыки"));
                let pl_author = clean_nbsp(
                    res["owner"]["name"]
                        .as_str()
                        .or_else(|| res["owner"]["login"].as_str())
                        .unwrap_or("Яндекс Музыка"),
                );
                let cover = res["cover"]["uri"]
                    .as_str()
                    .or_else(|| res["ogImage"].as_str())
                    .or_else(|| {
                        res["cover"]["itemsUri"]
                            .as_array()
                            .and_then(|a| a.first())
                            .and_then(|v| v.as_str())
                    })
                    .map(|u| yandex_cover_url(u, "600x600"));

                let raw_tracks = res["tracks"].as_array().cloned().unwrap_or_default();
                let mut missing_ids: Vec<String> = Vec::new();
                for item in &raw_tracks {
                    if item["track"].is_null() || item["track"]["title"].is_null() {
                        if let Some(id_val) = item["id"].as_i64().map(|n| n.to_string()).or_else(|| item["id"].as_str().map(String::from)) {
                            if !id_val.is_empty() {
                                missing_ids.push(id_val);
                            }
                        }
                    }
                }

                let fetched_map = if !missing_ids.is_empty() {
                    self.fetch_yandex_tracks_batch(&missing_ids).await
                } else {
                    HashMap::new()
                };

                let mut items = Vec::with_capacity(raw_tracks.len());
                for item in &raw_tracks {
                    let tr_val = if !item["track"].is_null() && !item["track"]["title"].is_null() {
                        Some(&item["track"])
                    } else {
                        let id_key = item["id"]
                            .as_i64()
                            .map(|n| n.to_string())
                            .or_else(|| item["id"].as_str().map(String::from));
                        id_key.as_deref().and_then(|k| fetched_map.get(k))
                    };
                    if let Some(t) = tr_val {
                        if let Some(entry) = yandex_track_to_entry(t) {
                            items.push(entry);
                        }
                    }
                }
                if items.is_empty() {
                    return Err(AppError::bad_gateway(
                        "В плейлисте Яндекс Музыки нет треков или доступ ограничен",
                    ));
                }
                Ok(InspectResponse {
                    kind: "playlist".to_string(),
                    platform: "yandex_import".to_string(),
                    title: pl_title,
                    author: pl_author,
                    cover_url: cover,
                    release_year: None,
                    items,
                })
            }
        }
    }

    async fn fetch_yandex_json(&self, url: &str) -> Result<Value, AppError> {
        let resp = self
            .http
            .get(url)
            .header(reqwest::header::USER_AGENT, "AmorikFM/2.1.3")
            .header("Accept", "application/json")
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(AppError::bad_gateway(format!(
                "Яндекс Музыка вернула ошибку ({}) — проверьте, что плейлист публичный",
                resp.status()
            )));
        }
        Ok(resp.json::<Value>().await?)
    }

    async fn resolve_yandex_short_playlist(&self, raw_url: &str) -> Option<String> {
        let resp = self
            .http
            .get(raw_url)
            .header(reqwest::header::USER_AGENT, UA)
            .send()
            .await
            .ok()?;
        let final_url = resp.url().clone();
        let segs: Vec<&str> = final_url
            .path_segments()
            .map(|s| s.filter(|p| !p.is_empty()).collect())
            .unwrap_or_default();
        if let (Some(u), Some(p)) = (
            segs.iter().position(|s| *s == "users"),
            segs.iter().position(|s| *s == "playlists"),
        ) {
            if let (Some(owner), Some(kind)) = (segs.get(u + 1), segs.get(p + 1)) {
                return Some(format!("https://api.music.yandex.net/users/{owner}/playlists/{kind}"));
            }
        }
        let html = resp.text().await.ok()?;
        static RE_UUID: OnceLock<Regex> = OnceLock::new();
        let re_uuid = RE_UUID.get_or_init(|| {
            Regex::new(r#""playlistUuid"\s*:\s*"([^"]+)""#).unwrap()
        });
        if let Some(uuid) = re_uuid.captures(&html).and_then(|c| c.get(1)).map(|m| m.as_str()) {
            if !uuid.is_empty() && !uuid.starts_with("lk.") {
                return Some(format!("https://api.music.yandex.net/playlist/{uuid}"));
            }
        }
        None
    }

    async fn fetch_yandex_tracks_batch(&self, ids: &[String]) -> HashMap<String, Value> {
        let mut map = HashMap::with_capacity(ids.len());
        let sem = Arc::new(Semaphore::new(4));
        let mut handles = Vec::new();
        for chunk in ids.chunks(400) {
            let me = self.clone();
            let p_sem = sem.clone();
            let ids_param = chunk.join(",");
            handles.push(tokio::spawn(async move {
                let _permit = p_sem.acquire().await.ok();
                let resp = me
                    .http
                    .post("https://api.music.yandex.net/tracks")
                    .header(reqwest::header::USER_AGENT, "AmorikFM/2.1.3")
                    .form(&[("track-ids", ids_param.as_str())])
                    .send()
                    .await
                    .ok()?;
                if !resp.status().is_success() {
                    return None;
                }
                let val = resp.json::<Value>().await.ok()?;
                Some(val["result"].as_array().cloned().unwrap_or_default())
            }));
        }
        for h in handles {
            if let Ok(Some(arr)) = h.await {
                for t in arr {
                    if let Some(id_key) = t["id"]
                        .as_i64()
                        .map(|n| n.to_string())
                        .or_else(|| t["id"].as_str().map(String::from))
                    {
                        map.insert(id_key, t);
                    }
                }
            }
        }
        map
    }

    async fn fetch_spotify_next_data(&self, embed_url: &str) -> Result<Value, AppError> {
        // Spotify embed edge rejects generic desktop Chrome UA on some TLS stacks with a synthetic 404 page;
        // identifying as the app client (or WindowsPowerShell fallback) yields full __NEXT_DATA__.
        for ua in [
            "AmorikFM/2.1.1",
            "Mozilla/5.0 (Windows NT; Windows NT 10.0; en-US) WindowsPowerShell/5.1.19041",
        ] {
            let resp = self
                .http
                .get(embed_url)
                .header(reqwest::header::USER_AGENT, ua)
                .send()
                .await?;
            if !resp.status().is_success() {
                continue;
            }
            let html = resp.text().await?;
            let marker = "<script id=\"__NEXT_DATA__\" type=\"application/json\">";
            let Some(pos) = html.find(marker) else {
                continue;
            };
            let start = pos + marker.len();
            let Some(rel_end) = html[start..].find("</script>") else {
                continue;
            };
            let end = start + rel_end;
            if let Ok(json_val) = serde_json::from_str::<Value>(&html[start..end]) {
                if !json_val["props"]["pageProps"]["state"]["data"]["entity"].is_null() {
                    return Ok(json_val);
                }
            }
        }
        Err(AppError::bad_gateway(
            "Spotify не вернул метаданные — проверьте ссылку или доступность",
        ))
    }

    pub async fn fetch_spotify_track_thumb(&self, track_id: &str) -> Result<Option<String>, AppError> {
        let oe = format!(
            "https://open.spotify.com/oembed?url=https://open.spotify.com/track/{track_id}"
        );
        if let Ok(resp) = self
            .http
            .get(&oe)
            .header(reqwest::header::USER_AGENT, "AmorikFM/2.1.1")
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(val) = resp.json::<Value>().await {
                    if let Some(t) = val["thumbnail_url"].as_str() {
                        if !t.trim().is_empty() {
                            return Ok(Some(t.trim().to_string()));
                        }
                    }
                }
            }
        }
        let url = format!("https://open.spotify.com/embed/track/{track_id}");
        if let Ok(payload) = self.fetch_spotify_next_data(&url).await {
            if let Some(img) = payload["props"]["pageProps"]["state"]["data"]["entity"]
                ["visualIdentity"]["image"]
                .as_array()
                .and_then(|a| a.last())
                .and_then(|v| v["url"].as_str())
            {
                if !img.trim().is_empty() {
                    return Ok(Some(img.trim().to_string()));
                }
            }
        }
        Ok(None)
    }

    pub async fn resolve_track_cover_url(
        &self,
        spotify_id: Option<&str>,
        artist: &str,
        title: &str,
        duration_ms: i64,
    ) -> Option<String> {
        if let Some(sp_id) = spotify_id.filter(|s| !s.trim().is_empty()) {
            if let Ok(Some(u)) = self.fetch_spotify_track_thumb(sp_id.trim()).await {
                return Some(u);
            }
        }
        if let Ok(Some(matched)) = self.resolve_best_match(artist, title, duration_ms).await {
            return matched.thumbnail;
        }
        None
    }

    pub async fn download_cover_hashed(&self, url: Option<&str>) -> Option<String> {
        let u = url?.trim();
        if u.is_empty() {
            return None;
        }
        let stem = format!("cov_{}", sha16(u));
        self.download_cover_image(Some(u), &stem).await
    }

    pub async fn resolve_best_match(
        &self,
        artist: &str,
        title: &str,
        expected_ms: i64,
    ) -> Result<Option<MediaEntry>, AppError> {
        let base_query = format!("{artist} - {title}")
            .trim_matches(|c| c == ' ' || c == '-')
            .to_string();
        let audio_query = format!("{artist} {title} official audio").trim().to_string();
        let sc_query = format!("{artist} {title}").trim().to_string();
        let expected_low = format!("{artist} {title}").to_lowercase();
        let expected_tokens = tokenize(&expected_low);

        let mut best: Option<MediaEntry> = None;
        let mut best_score = -9999.0f64;

        let consider = |cand: MediaEntry,
                        best: &mut Option<MediaEntry>,
                        best_score: &mut f64| {
            if cand.is_live {
                return;
            }
            let s = score_candidate(artist, title, expected_ms, &cand);
            if s > *best_score {
                *best_score = s;
                *best = Some(cand);
            }
        };

        if let Ok(candidates) = self.search_media(&base_query, "youtube", 1, 8).await {
            for cand in candidates {
                consider(cand, &mut best, &mut best_score);
            }
        }

        // Only short-circuit early if we already have an unmistakable clean studio match
        let strong_studio = best.as_ref().is_some_and(|b| {
            let ct = b.source_title.to_lowercase();
            let ctok = tokenize(&ct);
            let clean_var = unwanted_variant_penalty(&ct, &ctok, &expected_low, &expected_tokens) <= 0.0;
            let dur_ok = expected_ms <= 0 || (b.duration_ms > 0 && (b.duration_ms - expected_ms).abs() <= 8_000);
            clean_var && dur_ok && best_score >= 105.0
        });
        if strong_studio {
            return Ok(best);
        }

        let (yt_audio_res, sc_res) = tokio::join!(
            self.search_media(&audio_query, "youtube", 1, 6),
            self.search_media(&sc_query, "soundcloud", 1, 6)
        );
        if let Ok(yt_cands) = yt_audio_res {
            for cand in yt_cands {
                consider(cand, &mut best, &mut best_score);
            }
        }
        if let Ok(sc_cands) = sc_res {
            for cand in sc_cands {
                consider(cand, &mut best, &mut best_score);
            }
        }

        Ok(best)
    }

    pub async fn download_cover_image(
        &self,
        url: Option<&str>,
        filename_stem: &str,
    ) -> Option<String> {
        let url = url?.trim();
        if url.is_empty() {
            return None;
        }
        let _ = self.paths.ensure_dirs();
        let dest_name = format!("{filename_stem}.jpg");
        let dest_path = self.paths.covers_dir.join(&dest_name);
        if is_nonempty(&dest_path) {
            return Some(dest_name);
        }

        let resp = self.http.get(url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let bytes = resp.bytes().await.ok()?;
        if bytes.is_empty() {
            return None;
        }

        let dest_clone = dest_path.clone();
        let saved = tokio::task::spawn_blocking(move || -> bool {
            let Ok(img) = image::load_from_memory(&bytes) else {
                return false;
            };
            let resized = if img.width() > 640 || img.height() > 640 {
                img.resize(640, 640, FilterType::Triangle)
            } else {
                img
            };
            let rgb = resized.to_rgb8();
            rgb.save_with_format(&dest_clone, image::ImageFormat::Jpeg).is_ok()
        })
        .await
        .unwrap_or(false);

        if saved {
            Some(dest_name)
        } else {
            None
        }
    }

    pub async fn cache_track_audio(&self, track_id: i64) -> Result<TrackDto, AppError> {
        let settings = self.paths.load_settings();
        self.cache_track_audio_with_opts(
            track_id,
            Some(settings.download_format.as_str()),
            settings.export_to_music,
        )
        .await
    }

    pub async fn cache_track_audio_with_opts(
        &self,
        track_id: i64,
        format_override: Option<&str>,
        export_music: bool,
    ) -> Result<TrackDto, AppError> {
        self.paths.ensure_dirs()?;
        let lock = self.get_lock(&format!("track:{track_id}")).await;
        let _guard = lock.lock().await;

        let target_fmt = match format_override.unwrap_or("mp3").to_lowercase().as_str() {
            "flac" => "flac",
            "original" => "original",
            _ => "mp3",
        };

        let track = self
            .db
            .get_track(track_id)
            .await?
            .ok_or_else(|| AppError::not_found("Трек не найден"))?;

        let stem = format!("tr_{track_id}");
        let existing_cached = track
            .audio_file
            .as_deref()
            .map(|f| self.paths.audio_dir.join(f))
            .filter(|p| is_nonempty(p))
            .or_else(|| find_existing_media(&self.paths.audio_dir, &stem));

        if let Some(existing) = existing_cached {
            let cur_ext = existing
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase();
            let final_path = if target_fmt != "original"
                && cur_ext != target_fmt
                && self.paths.ffmpeg_bin.is_file()
            {
                let converted = self.paths.audio_dir.join(format!("{stem}.{target_fmt}"));
                let cov_path = track_cover_path(&self.paths, &track);
                if self
                    .transcode_audio_file(
                        &existing,
                        &converted,
                        target_fmt,
                        &track.title,
                        &track.artist,
                        cov_path.as_deref(),
                    )
                    .await
                    .is_ok()
                    && is_nonempty(&converted)
                {
                    if converted != existing {
                        let _ = std::fs::remove_file(&existing);
                    }
                    converted
                } else {
                    let _ = std::fs::remove_file(&converted);
                    existing
                }
            } else {
                existing
            };

            let mime = mime_for_path(&final_path).to_string();
            let fname = final_path.file_name().unwrap().to_string_lossy().to_string();
            let updated = self
                .db
                .update_track_media(
                    track_id,
                    None,
                    None,
                    None,
                    None,
                    Some(Some(fname)),
                    Some(Some(mime)),
                    None,
                    None,
                    None,
                )
                .await?
                .ok_or_else(|| AppError::internal("Не удалось обновить трек"))?;
            if export_music {
                let _ = self.export_track_file_to_music(&updated, &final_path).await;
            }
            let cur_settings = self.paths.load_settings();
            if cur_settings.auto_download_video
                && !cur_settings.data_saver
                && !updated.is_video_cached
                && updated.has_video != Some(false)
            {
                if let Ok(vid_updated) = self.cache_track_video(track_id).await {
                    return Ok(vid_updated);
                }
            }
            return Ok(updated);
        }

        let mut source_url = track.source_url.clone();
        if !is_streamable_source_url(source_url.as_deref().unwrap_or("")) {
            let matched = self
                .resolve_best_match(&track.artist, &track.title, track.duration_ms)
                .await?
                .ok_or_else(|| {
                    AppError::bad_gateway(format!(
                        "Не удалось найти аудио для «{} — {}»",
                        track.artist, track.title
                    ))
                })?;
            source_url = matched.source_url.clone();
            let cover_name = if track.cover_url.is_none() {
                self.download_cover_hashed(matched.thumbnail.as_deref()).await
            } else {
                None
            };
            self.db
                .update_track_media(
                    track_id,
                    matched.source_url,
                    Some(matched.source_id),
                    Some(matched.source_title),
                    cover_name,
                    None,
                    None,
                    None,
                    None,
                    if track.duration_ms <= 0 && matched.duration_ms > 0 { Some(matched.duration_ms) } else { None },
                )
                .await?;
            let _ = self.db.set_track_source_type(track_id, matched.platform).await;
        }

        let url_str = source_url.ok_or_else(|| AppError::bad_gateway("Источник трека пуст"))?;
        let raw_stem = format!("tr_{track_id}_raw");
        let (raw_saved, new_duration) = match self
            .download_audio_from_url(&raw_stem, &url_str, track.duration_ms <= 0)
            .await
        {
            Ok(res) => res,
            Err(first_err) => {
                let candidates = self
                    .collect_fallback_candidates(&track.artist, &track.title, track.duration_ms, Some(url_str.as_str()))
                    .await;
                let mut recovered: Option<(MediaEntry, PathBuf, Option<i64>)> = None;
                for alt in candidates {
                    let Some(ref alt_url) = alt.source_url else {
                        continue;
                    };
                    if let Ok((p, dur)) = self
                        .download_audio_from_url(&raw_stem, alt_url, track.duration_ms <= 0)
                        .await
                    {
                        recovered = Some((alt, p, dur));
                        break;
                    }
                }
                let Some((alt, p, dur)) = recovered else {
                    return Err(first_err);
                };
                let alt_url = alt.source_url.clone().unwrap_or_default();
                if alt.platform != "youtube" {
                    self.remove_track_video_files(track_id);
                }
                let cover_name = if track.cover_url.is_none() {
                    self.download_cover_hashed(alt.thumbnail.as_deref()).await
                } else {
                    None
                };
                let _ = self
                    .db
                    .update_track_media(
                        track_id,
                        Some(alt_url),
                        Some(alt.source_id),
                        Some(alt.source_title),
                        cover_name,
                        None,
                        None,
                        if alt.platform != "youtube" { Some(None) } else { None },
                        if alt.platform != "youtube" { Some(None) } else { None },
                        if track.duration_ms <= 0 && alt.duration_ms > 0 {
                            Some(alt.duration_ms)
                        } else {
                            None
                        },
                    )
                    .await;
                let _ = self.db.set_track_source_type(track_id, alt.platform).await;
                (p, dur)
            }
        };

        let refreshed_track = self.db.get_track(track_id).await?.unwrap_or(track);
        let raw_ext = raw_saved
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("m4a")
            .to_lowercase();

        let saved = if target_fmt != "original" && self.paths.ffmpeg_bin.is_file() && raw_ext != target_fmt {
            let final_dest = self.paths.audio_dir.join(format!("{stem}.{target_fmt}"));
            let cov_path = track_cover_path(&self.paths, &refreshed_track);
            match self
                .transcode_audio_file(
                    &raw_saved,
                    &final_dest,
                    target_fmt,
                    &refreshed_track.title,
                    &refreshed_track.artist,
                    cov_path.as_deref(),
                )
                .await
            {
                Ok(()) if is_nonempty(&final_dest) => {
                    let _ = std::fs::remove_file(&raw_saved);
                    final_dest
                }
                _ => {
                    let _ = std::fs::remove_file(&final_dest);
                    let fallback_dest = self.paths.audio_dir.join(format!("{stem}.{raw_ext}"));
                    let _ = std::fs::rename(&raw_saved, &fallback_dest);
                    fallback_dest
                }
            }
        } else {
            let final_dest = self.paths.audio_dir.join(format!("{stem}.{raw_ext}"));
            if raw_saved != final_dest {
                let _ = std::fs::rename(&raw_saved, &final_dest);
            }
            final_dest
        };

        let fname = saved.file_name().unwrap().to_string_lossy().to_string();
        let mime = mime_for_path(&saved).to_string();

        let updated = self
            .db
            .update_track_media(
                track_id,
                None,
                None,
                None,
                None,
                Some(Some(fname)),
                Some(Some(mime)),
                None,
                None,
                new_duration,
            )
            .await?
            .ok_or_else(|| AppError::internal("Трек исчез после сохранения"))?;

        if export_music {
            let _ = self.export_track_file_to_music(&updated, &saved).await;
        }
        let cur_settings = self.paths.load_settings();
        if cur_settings.auto_download_video
            && !cur_settings.data_saver
            && !updated.is_video_cached
            && updated.has_video != Some(false)
        {
            if let Ok(vid_updated) = self.cache_track_video(track_id).await {
                return Ok(vid_updated);
            }
        }
        Ok(updated)
    }

    async fn download_audio_from_url(
        &self,
        stem: &str,
        url_str: &str,
        need_dur: bool,
    ) -> Result<(PathBuf, Option<i64>), AppError> {
        if let Ok(StreamTarget::Remote(info)) = self.extract_audio_remote(url_str, false).await {
            let ext = ext_for_mime(&info.mime);
            let dest_path = self.paths.audio_dir.join(format!("{stem}.{ext}"));
            if self.download_direct_fast(&info, &dest_path).await.is_ok() && is_nonempty(&dest_path) {
                return Ok((dest_path, None));
            }
            let _ = std::fs::remove_file(&dest_path);
        }

        if !self.paths.ytdlp_bin.is_file() {
            return crate::native_extract::native_download_audio_from_url(
                self,
                &self.paths.audio_dir,
                stem,
                url_str,
            )
            .await;
        }

        let out_tpl = self.paths.audio_dir.join(format!("{stem}.%(ext)s"));
        let raw = self
            .run_ytdlp_with_clients(
                &[
                    "--no-playlist".to_string(),
                    "-N".to_string(),
                    "4".to_string(),
                    "-f".to_string(),
                    "bestaudio[ext=m4a]/bestaudio[ext=mp3]/bestaudio[ext=webm]/bestaudio".to_string(),
                    "--output".to_string(),
                    out_tpl.to_string_lossy().to_string(),
                    "--print-json".to_string(),
                    url_str.to_string(),
                ],
                url_str,
                900,
            )
            .await?;

        let saved = find_largest_media(&self.paths.audio_dir, stem)
            .ok_or_else(|| AppError::bad_gateway("Аудиофайл не сохранился после загрузки"))?;
        let mut dur = None;
        if need_dur {
            if let Some(last_line) = raw.lines().last() {
                if let Ok(meta) = serde_json::from_str::<Value>(last_line) {
                    if let Some(d) = meta["duration"].as_f64() {
                        dur = Some((d * 1000.0) as i64);
                    }
                }
            }
        }
        Ok((saved, dur))
    }

    async fn run_ytdlp_with_clients(
        &self,
        base_args: &[String],
        source_url: &str,
        timeout_secs: u64,
    ) -> Result<String, AppError> {
        self.run_ytdlp_with_clients_opt(base_args, source_url, timeout_secs, false)
            .await
    }

    async fn run_ytdlp_with_clients_opt(
        &self,
        base_args: &[String],
        source_url: &str,
        timeout_secs: u64,
        prefer_alt: bool,
    ) -> Result<String, AppError> {
        let mut last_err: Option<AppError> = None;
        if !prefer_alt {
            match self.run_ytdlp(base_args, timeout_secs).await {
                Ok(ok) => return Ok(ok),
                Err(e) => {
                    if !is_youtube_url(source_url) {
                        return Err(e);
                    }
                    last_err = Some(e);
                }
            }
        }
        if is_youtube_url(source_url) {
            // Avoid android_vr because its googlevideo URLs frequently return HTTP 403;
            // plain `android` bypasses bot-check and returns HTTP 206 progressive streams.
            for client in ["youtube:player_client=android", "youtube:player_client=tv_embedded,ios"] {
                let mut args = vec![
                    "--extractor-args".to_string(),
                    client.to_string(),
                ];
                if !base_args.iter().any(|a| a == "-f") && base_args.iter().any(|a| a == "--dump-single-json") {
                    args.push("--ignore-no-formats-error".to_string());
                }
                args.extend_from_slice(base_args);
                match self.run_ytdlp(&args, timeout_secs).await {
                    Ok(res) => return Ok(res),
                    Err(e) => last_err = Some(e),
                }
            }
        }
        if prefer_alt {
            if let Ok(ok) = self.run_ytdlp(base_args, timeout_secs).await {
                return Ok(ok);
            }
        }
        Err(last_err.unwrap_or_else(|| AppError::bad_gateway("Не удалось получить поток")))
    }

    /// Extract direct CDN stream (or preview file for HLS) for any external track URL.
    async fn extract_audio_remote(
        &self,
        source_url: &str,
        data_saver: bool,
    ) -> Result<StreamTarget, AppError> {
        let cache_key = format!("audio:{}:{}", source_url, data_saver);
        if let Some(cached) = self.get_cached_remote(&cache_key).await {
            return Ok(StreamTarget::Remote(cached));
        }

        if let Ok(parsed) = Url::parse(source_url) {
            let path_low = parsed.path().to_lowercase();
            let direct_ext = [
                (".mp3", "audio/mpeg"),
                (".m4a", "audio/mp4"),
                (".aac", "audio/aac"),
                (".ogg", "audio/ogg"),
                (".opus", "audio/ogg"),
                (".wav", "audio/wav"),
                (".flac", "audio/flac"),
            ]
            .iter()
            .find(|(ext, _)| path_low.ends_with(ext));
            if let Some((_, mime)) = direct_ext {
                let info = RemoteStreamInfo {
                    url: source_url.to_string(),
                    mime: (*mime).to_string(),
                    headers: HashMap::new(),
                    expires_at: chrono::Utc::now() + chrono::Duration::hours(2),
                };
                self.put_cached_remote(cache_key, info.clone()).await;
                return Ok(StreamTarget::Remote(info));
            }
        }

        let prefer_alt = {
            let mut fc = self.failed_clients.lock().await;
            fc.remove(&cache_key)
        };

        if !self.paths.ytdlp_bin.is_file() {
            if is_youtube_url(source_url) {
                let info = crate::native_extract::native_yt_extract_audio(&self.http, source_url, data_saver).await?;
                self.put_cached_remote(cache_key, info.clone()).await;
                return Ok(StreamTarget::Remote(info));
            }
            if source_url.to_lowercase().contains("soundcloud.com") {
                let stem = format!("prev_{}", sha16(source_url));
                match crate::native_extract::native_sc_resolve_audio(
                    self,
                    source_url,
                    &self.paths.preview_dir,
                    &stem,
                    false,
                )
                .await
                {
                    Ok(StreamTarget::Remote(info)) => {
                        self.put_cached_remote(cache_key, info.clone()).await;
                        return Ok(StreamTarget::Remote(info));
                    }
                    Ok(StreamTarget::File(p, m)) => return Ok(StreamTarget::File(p, m)),
                    Err(_) => {
                        let (p, mime) = self.ensure_preview_audio(source_url).await?;
                        return Ok(StreamTarget::File(p, mime));
                    }
                }
            }
        }

        let fmt = if data_saver {
            "bestaudio[abr<=128][protocol^=http]/bestaudio[ext=m4a][protocol^=http]/bestaudio[protocol^=http]/bestaudio/best[acodec!=none][protocol^=http]/best[acodec!=none]"
        } else {
            "bestaudio[ext=m4a][protocol^=http]/bestaudio[ext=mp3][protocol^=http]/bestaudio[protocol^=http]/bestaudio/best[acodec!=none][protocol^=http]/best[acodec!=none]"
        };

        let raw = self
            .run_ytdlp_with_clients_opt(
                &[
                    "--dump-single-json".to_string(),
                    "--no-playlist".to_string(),
                    "-f".to_string(),
                    fmt.to_string(),
                    source_url.to_string(),
                ],
                source_url,
                25,
                prefer_alt,
            )
            .await?;
        let meta: Value = serde_json::from_str(&raw)?;
        let protocol = meta["protocol"].as_str().unwrap_or("");
        let direct_url = meta["url"].as_str().unwrap_or("");

        // SoundCloud HLS (.m3u8) cannot be played directly by HTML5 <audio> without remuxing
        if direct_url.is_empty() || protocol.contains("m3u8") {
            let (p, mime) = self.ensure_preview_audio(source_url).await?;
            return Ok(StreamTarget::File(p, mime));
        }

        let ext = meta["ext"].as_str().unwrap_or("m4a");
        let mime = mime_for_ext(ext).to_string();
        let headers = extract_http_headers(&meta);
        let info = RemoteStreamInfo {
            url: direct_url.to_string(),
            mime,
            headers,
            expires_at: chrono::Utc::now() + chrono::Duration::hours(2),
        };
        self.put_cached_remote(cache_key, info.clone()).await;
        Ok(StreamTarget::Remote(info))
    }

    pub async fn resolve_external_audio_stream(
        &self,
        source_url: &str,
        data_saver: bool,
        title: &str,
        artist: &str,
        force_recover: bool,
    ) -> Result<StreamTarget, AppError> {
        if !force_recover {
            if let Ok(target) = self.extract_audio_remote(source_url, data_saver).await {
                return Ok(target);
            }
        }
        let clean_title = if !title.trim().is_empty() {
            title.trim().to_string()
        } else {
            Url::parse(source_url)
                .ok()
                .and_then(|u| {
                    u.path_segments()
                        .and_then(|s| s.last())
                        .map(|seg| seg.replace(['-', '_'], " ").trim().to_string())
                })
                .unwrap_or_default()
        };
        if !clean_title.is_empty() || !artist.trim().is_empty() {
            let candidates = self
                .collect_fallback_candidates(artist, &clean_title, 0, Some(source_url))
                .await;
            for cand in candidates.into_iter().take(6) {
                if let Some(ref u) = cand.source_url {
                    if let Ok(target) = self.extract_audio_remote(u, data_saver).await {
                        return Ok(target);
                    }
                }
            }
        }
        self.extract_audio_remote(source_url, data_saver).await
    }

    pub(crate) async fn download_direct_fast(&self, info: &RemoteStreamInfo, dest_path: &Path) -> Result<(), AppError> {
        use tokio::io::{AsyncSeekExt, AsyncWriteExt};
        let mut req = self.stream_http.get(&info.url).header("Range", "bytes=0-65535");
        for (k, v) in &info.headers {
            req = req.header(k, v);
        }
        let first = req.send().await?;
        if !first.status().is_success() {
            return Err(AppError::bad_gateway(format!("HTTP {}", first.status())));
        }

        let content_range = first
            .headers()
            .get("content-range")
            .and_then(|v| v.to_str().ok())
            .map(String::from);
        let status = first.status();
        let tmp = dest_path.with_extension("part");
        let is_mp4 = info.mime.starts_with("audio/mp4");

        // Single streaming fallback without buffering entire file in RAM
        if status.as_u16() == 200 {
            let mut resp = first;
            let file = tokio::fs::File::create(&tmp).await?;
            let mut writer = tokio::io::BufWriter::new(file);
            let mut head_buf: Vec<u8> = Vec::with_capacity(16);
            let mut head_done = !is_mp4;
            while let Some(chunk) = resp.chunk().await? {
                if !head_done {
                    head_buf.extend_from_slice(&chunk);
                    if head_buf.len() >= 12 {
                        patch_ftyp_dash_header(&mut head_buf);
                        writer.write_all(&head_buf).await?;
                        head_buf.clear();
                        head_done = true;
                    }
                } else {
                    writer.write_all(&chunk).await?;
                }
            }
            if !head_buf.is_empty() {
                patch_ftyp_dash_header(&mut head_buf);
                writer.write_all(&head_buf).await?;
            }
            writer.flush().await?;
            drop(writer);
            tokio::fs::rename(&tmp, dest_path).await?;
            return Ok(());
        }

        if status.as_u16() == 206 {
            let mut first_bytes = first.bytes().await?.to_vec();
            if is_mp4 {
                patch_ftyp_dash_header(&mut first_bytes);
            }
            if let Some(total) = content_range
                .as_deref()
                .and_then(|cr| cr.split('/').nth(1))
                .and_then(|s| s.parse::<u64>().ok())
            {
                let first_len = first_bytes.len() as u64;
                if total <= first_len {
                    tokio::fs::write(&tmp, &first_bytes).await?;
                    tokio::fs::rename(&tmp, dest_path).await?;
                    return Ok(());
                }

                // Chunked Range download (4 MB slices, up to 4 concurrent) supporting 1+ hour FLAC/MP3 mixes
                let file = tokio::fs::OpenOptions::new()
                    .create(true)
                    .write(true)
                    .truncate(true)
                    .open(&tmp)
                    .await?;
                file.set_len(total).await?;
                drop(file);

                let file_arc = Arc::new(Mutex::new(
                    tokio::fs::OpenOptions::new().write(true).open(&tmp).await?,
                ));
                let mut fguard = file_arc.lock().await;
                fguard.seek(std::io::SeekFrom::Start(0)).await?;
                fguard.write_all(&first_bytes).await?;
                drop(fguard);

                let chunk_sz: u64 = 4 * 1024 * 1024;
                let sem = Arc::new(Semaphore::new(4));
                let mut handles = Vec::new();
                let mut offset = first_len;
                while offset < total {
                    let s = offset;
                    let e = (s + chunk_sz - 1).min(total - 1);
                    offset = e + 1;
                    let sem_c = sem.clone();
                    let client = self.stream_http.clone();
                    let url = info.url.clone();
                    let hdrs = info.headers.clone();
                    let f_arc = file_arc.clone();
                    handles.push(tokio::spawn(async move {
                        let _permit = sem_c.acquire_owned().await.map_err(|x| AppError::internal(x.to_string()))?;
                        let mut last_err = AppError::bad_gateway("Chunk failed");
                        for attempt in 0..3 {
                            let mut r = client.get(&url).header("Range", format!("bytes={s}-{e}"));
                            for (k, v) in &hdrs {
                                r = r.header(k, v);
                            }
                            match r.send().await {
                                Ok(resp) if resp.status().is_success() => {
                                    match resp.bytes().await {
                                        Ok(b) => {
                                            let expected = (e - s + 1) as usize;
                                            if b.len() >= expected || b.len() > 0 && attempt == 2 && b.len() as u64 == e - s + 1 {
                                                let mut fg = f_arc.lock().await;
                                                fg.seek(std::io::SeekFrom::Start(s)).await?;
                                                fg.write_all(&b[..expected.min(b.len())]).await?;
                                                return Ok::<(), AppError>(());
                                            }
                                            last_err = AppError::bad_gateway("Short Range chunk");
                                        }
                                        Err(er) => last_err = er.into(),
                                    }
                                }
                                Ok(resp) => last_err = AppError::bad_gateway(format!("Range HTTP {}", resp.status())),
                                Err(er) => last_err = er.into(),
                            }
                            tokio::time::sleep(std::time::Duration::from_millis(250 * (attempt as u64 + 1))).await;
                        }
                        Err(last_err)
                    }));
                }

                for h in handles {
                    h.await.map_err(|e| AppError::internal(e.to_string()))??;
                }
                file_arc.lock().await.flush().await?;
                drop(file_arc);
                tokio::fs::rename(&tmp, dest_path).await?;
                return Ok(());
            }
        }

        Err(AppError::bad_gateway("Range fallback to yt-dlp"))
    }

    /// Resolve audio for playback: local file if cached or auto_download, otherwise instant Range proxy with 18+/broken fallback.
    pub async fn resolve_track_audio_stream(
        &self,
        track_id: i64,
        auto_download: bool,
        data_saver: bool,
    ) -> Result<StreamTarget, AppError> {
        self.resolve_track_audio_stream_opts(track_id, auto_download, data_saver, false).await
    }

    pub async fn resolve_track_audio_stream_opts(
        &self,
        track_id: i64,
        auto_download: bool,
        data_saver: bool,
        force_recover: bool,
    ) -> Result<StreamTarget, AppError> {
        let track = self
            .db
            .get_track(track_id)
            .await?
            .ok_or_else(|| AppError::not_found("Трек не найден"))?;

        if !force_recover && track.is_cached {
            if let Some(ref af) = track.audio_file {
                let p = self.paths.audio_dir.join(af);
                if is_nonempty(&p) {
                    let mime = track
                        .audio_mime
                        .clone()
                        .unwrap_or_else(|| mime_for_path(&p).to_string());
                    return Ok(StreamTarget::File(p, mime));
                }
            }
        }

        if auto_download && !force_recover {
            let cached = self.cache_track_audio(track_id).await?;
            let af = cached
                .audio_file
                .ok_or_else(|| AppError::bad_gateway("Аудиофайл не найден"))?;
            let p = self.paths.audio_dir.join(af);
            let mime = cached
                .audio_mime
                .unwrap_or_else(|| mime_for_path(&p).to_string());
            return Ok(StreamTarget::File(p, mime));
        }

        if force_recover || !is_streamable_source_url(track.source_url.as_deref().unwrap_or("")) {
            let bad = if force_recover { track.source_url.as_deref() } else { None };
            if let Some((matched, target)) = self
                .resolve_working_fallback(track_id, &track, bad, data_saver)
                .await
            {
                let _ = matched;
                return Ok(target);
            }
            if !force_recover {
                return Err(AppError::bad_gateway("Не удалось подобрать рабочий аудиоисточник"));
            }
        }

        let source_url = track
            .source_url
            .clone()
            .ok_or_else(|| AppError::bad_gateway("Источник трека пуст"))?;
        match self.extract_audio_remote(&source_url, data_saver).await {
            Ok(target) => Ok(target),
            Err(first_err) => {
                if let Some((_, target)) = self
                    .resolve_working_fallback(track_id, &track, Some(source_url.as_str()), data_saver)
                    .await
                {
                    Ok(target)
                } else {
                    Err(first_err)
                }
            }
        }
    }

    async fn persist_fallback_track_match(&self, track_id: i64, track: &TrackDto, alt: &MediaEntry) {
        let Some(ref alt_url) = alt.source_url else {
            return;
        };
        if alt.platform != "youtube" {
            self.remove_track_video_files(track_id);
        }
        let cover_name = if track.cover_url.is_none() {
            self.download_cover_hashed(alt.thumbnail.as_deref()).await
        } else {
            None
        };
        let _ = self
            .db
            .update_track_media(
                track_id,
                Some(alt_url.clone()),
                Some(alt.source_id.clone()),
                Some(alt.source_title.clone()),
                cover_name,
                None,
                None,
                if alt.platform != "youtube" { Some(None) } else { None },
                if alt.platform != "youtube" { Some(None) } else { None },
                if track.duration_ms <= 0 && alt.duration_ms > 0 { Some(alt.duration_ms) } else { None },
            )
            .await;
        let _ = self.db.set_track_source_type(track_id, alt.platform.clone()).await;
    }

    async fn resolve_working_fallback(
        &self,
        track_id: i64,
        track: &TrackDto,
        bad_url: Option<&str>,
        data_saver: bool,
    ) -> Option<(MediaEntry, StreamTarget)> {
        let candidates = self
            .collect_fallback_candidates(&track.artist, &track.title, track.duration_ms, bad_url)
            .await;
        for alt in candidates.into_iter().take(6) {
            let Some(ref alt_url) = alt.source_url else {
                continue;
            };
            if let Ok(target) = self.extract_audio_remote(alt_url, data_saver).await {
                self.persist_fallback_track_match(track_id, track, &alt).await;
                return Some((alt, target));
            }
        }
        None
    }

    async fn collect_fallback_candidates(
        &self,
        artist: &str,
        title: &str,
        expected_ms: i64,
        bad_url: Option<&str>,
    ) -> Vec<MediaEntry> {
        let base_q = format!("{artist} - {title}").trim_matches(|c| c == ' ' || c == '-').to_string();
        let alt_q = format!("{artist} {title} audio").trim().to_string();
        let sc_q = format!("{artist} {title}").trim().to_string();
        let bad_was_yt = bad_url.map(is_youtube_url).unwrap_or(false);

        let mut seen: HashSet<String> = HashSet::new();
        if let Some(b) = bad_url {
            seen.insert(b.to_string());
        }
        let mut yt_cands = Vec::new();
        let mut sc_cands = Vec::new();

        if let Ok(list) = self.search_media(&base_q, "youtube", 1, 5).await {
            for item in list {
                if item.is_live {
                    continue;
                }
                if let Some(ref u) = item.source_url {
                    if !u.is_empty() && seen.insert(u.clone()) {
                        yt_cands.push(item);
                    }
                }
            }
        }

        let best_yt_score = yt_cands
            .iter()
            .map(|c| score_candidate(artist, title, expected_ms, c))
            .fold(0.0_f64, f64::max);

        if bad_was_yt || best_yt_score < 0.58 || yt_cands.is_empty() {
            let (yt2, sc1) = tokio::join!(
                self.search_media(&alt_q, "youtube", 1, 4),
                self.search_media(&sc_q, "soundcloud", 1, 4)
            );
            for res in [yt2, sc1] {
                if let Ok(list) = res {
                    for item in list {
                        if item.is_live {
                            continue;
                        }
                        if let Some(ref u) = item.source_url {
                            if !u.is_empty() && seen.insert(u.clone()) {
                                if item.platform == "soundcloud" {
                                    sc_cands.push(item);
                                } else {
                                    yt_cands.push(item);
                                }
                            }
                        }
                    }
                }
            }
        }
        yt_cands.sort_by(|a, b| {
            score_candidate(artist, title, expected_ms, b)
                .total_cmp(&score_candidate(artist, title, expected_ms, a))
        });
        sc_cands.sort_by(|a, b| {
            score_candidate(artist, title, expected_ms, b)
                .total_cmp(&score_candidate(artist, title, expected_ms, a))
        });

        let mut out = Vec::with_capacity(yt_cands.len() + sc_cands.len());
        let max_n = yt_cands.len().max(sc_cands.len());
        for i in 0..max_n {
            if bad_was_yt {
                if let Some(s) = sc_cands.get(i) { out.push(s.clone()); }
                if let Some(y) = yt_cands.get(i) { out.push(y.clone()); }
            } else {
                if let Some(y) = yt_cands.get(i) { out.push(y.clone()); }
                if let Some(s) = sc_cands.get(i) { out.push(s.clone()); }
            }
        }
        out
    }

    fn remove_track_video_files(&self, track_id: i64) {
        let stem = format!("vid_tr_{track_id}");
        if let Some(p) = find_existing_media(&self.paths.video_dir, &stem) {
            let _ = std::fs::remove_file(p);
        }
    }

    async fn get_cached_remote(&self, key: &str) -> Option<RemoteStreamInfo> {
        let guard = self.stream_cache.lock().await;
        guard
            .get(key)
            .filter(|v| v.expires_at > chrono::Utc::now() + chrono::Duration::minutes(5))
            .cloned()
    }

    async fn put_cached_remote(&self, key: String, val: RemoteStreamInfo) {
        let mut guard = self.stream_cache.lock().await;
        if guard.len() > 200 {
            let now = chrono::Utc::now();
            guard.retain(|_, v| v.expires_at > now);
        }
        guard.insert(key, val);
    }

    pub async fn invalidate_cached_remote(&self, key: &str) {
        {
            let mut guard = self.stream_cache.lock().await;
            guard.remove(key);
        }
        let mut fc = self.failed_clients.lock().await;
        if fc.len() > 200 {
            fc.clear();
        }
        fc.insert(key.to_string());
    }

    async fn get_cached_hls(&self, key: &str) -> Option<String> {
        let mut guard = self.hls_cache.lock().await;
        if let Some((pl, ts)) = guard.get(key) {
            if ts.elapsed() < std::time::Duration::from_secs(15 * 60) {
                return Some(pl.clone());
            }
        }
        guard.remove(key);
        None
    }

    async fn put_cached_hls(&self, key: String, playlist: String) {
        let mut guard = self.hls_cache.lock().await;
        if guard.len() > 150 {
            guard.retain(|_, (_, ts)| ts.elapsed() < std::time::Duration::from_secs(15 * 60));
        }
        guard.insert(key, (playlist, std::time::Instant::now()));
    }

    async fn invalidate_cached_hls(&self, key: &str) {
        let mut guard = self.hls_cache.lock().await;
        guard.remove(key);
    }

    async fn try_extract_ios_audio_for_url(
        &self,
        source_url: &str,
        data_saver: bool,
    ) -> Option<crate::native_extract::ScIosAudio> {
        if is_youtube_url(source_url) {
            if let Ok(pl) = crate::native_extract::native_yt_extract_hls_audio(&self.http, source_url, data_saver).await {
                return Some(crate::native_extract::ScIosAudio::HlsPlaylist(pl));
            }
            return None;
        }
        if source_url.to_lowercase().contains("soundcloud.com") {
            if let Ok(res) = crate::native_extract::native_sc_extract_ios_hls_or_progressive(&self.http, source_url).await {
                return Some(res);
            }
        }
        None
    }

    pub async fn resolve_ios_track_playback(
        &self,
        track_id: i64,
        auto_download: bool,
        data_saver: bool,
        force_recover: bool,
    ) -> Result<IosMediaResolved, AppError> {
        let track = self
            .db
            .get_track(track_id)
            .await?
            .ok_or_else(|| AppError::not_found("Трек не найден"))?;
        let gain_fut = self.resolve_track_loudness_gain(track_id);
        let gain = if track.loudness_db.is_some() {
            track.loudness_gain
        } else {
            tokio::time::timeout(std::time::Duration::from_millis(900), gain_fut)
                .await
                .unwrap_or(track.loudness_gain)
        };

        if !force_recover && track.is_cached {
            if let Some(ref af) = track.audio_file {
                let p = self.paths.audio_dir.join(af);
                if is_nonempty(&p) {
                    return Ok(IosMediaResolved {
                        mode: "stream".to_string(),
                        url: format!("/api/tracks/{track_id}/stream"),
                        duration_ms: track.duration_ms,
                        loudness_gain: gain,
                    });
                }
            }
        }

        let hls_key = format!("track:{track_id}:{data_saver}");
        if force_recover {
            self.invalidate_cached_hls(&hls_key).await;
            if let Some(ref su) = track.source_url {
                self.invalidate_cached_remote(&format!("audio:{su}:{data_saver}")).await;
                if let Some(vid) = crate::native_extract::extract_youtube_video_id(su) {
                    crate::native_extract::yt_invalidate_player_cache(&vid).await;
                }
            }
        } else if self.get_cached_hls(&hls_key).await.is_some() {
            return Ok(IosMediaResolved {
                mode: "hls".to_string(),
                url: format!("/api/tracks/{track_id}/hls.m3u8"),
                duration_ms: track.duration_ms,
                loudness_gain: gain,
            });
        }

        if auto_download && !force_recover && !track.is_cached {
            let me = self.clone();
            tokio::spawn(async move {
                let _ = me.cache_track_audio(track_id).await;
            });
        }

        let source_url_opt = track.source_url.as_deref().filter(|u| is_streamable_source_url(u));
        if !force_recover {
            if let Some(source_url) = source_url_opt {
                if let Some(res) = self.try_extract_ios_audio_for_url(source_url, data_saver).await {
                    let g2 = self.resolve_track_loudness_gain(track_id).await;
                    match res {
                        crate::native_extract::ScIosAudio::HlsPlaylist(pl) => {
                            self.put_cached_hls(hls_key, pl).await;
                            return Ok(IosMediaResolved {
                                mode: "hls".to_string(),
                                url: format!("/api/tracks/{track_id}/hls.m3u8"),
                                duration_ms: track.duration_ms,
                                loudness_gain: g2,
                            });
                        }
                        crate::native_extract::ScIosAudio::Progressive(info) => {
                            self.put_cached_remote(format!("audio:{source_url}:{data_saver}"), info).await;
                            return Ok(IosMediaResolved {
                                mode: "stream".to_string(),
                                url: format!("/api/tracks/{track_id}/stream"),
                                duration_ms: track.duration_ms,
                                loudness_gain: g2,
                            });
                        }
                    }
                }
            }
        }

        if force_recover || source_url_opt.is_none() || source_url_opt.is_some_and(|u| is_youtube_url(u) || u.to_lowercase().contains("soundcloud.com")) {
            let bad = if force_recover || source_url_opt.is_some() { track.source_url.as_deref() } else { None };
            let cands = self
                .collect_fallback_candidates(&track.artist, &track.title, track.duration_ms, bad)
                .await;
            for alt in cands.into_iter().take(5) {
                let Some(ref alt_url) = alt.source_url else {
                    continue;
                };
                if let Some(res) = self.try_extract_ios_audio_for_url(alt_url, data_saver).await {
                    self.persist_fallback_track_match(track_id, &track, &alt).await;
                    let dur = if track.duration_ms <= 0 && alt.duration_ms > 0 { alt.duration_ms } else { track.duration_ms };
                    let g2 = self.resolve_track_loudness_gain(track_id).await;
                    match res {
                        crate::native_extract::ScIosAudio::HlsPlaylist(pl) => {
                            self.put_cached_hls(hls_key, pl).await;
                            return Ok(IosMediaResolved {
                                mode: "hls".to_string(),
                                url: format!("/api/tracks/{track_id}/hls.m3u8"),
                                duration_ms: dur,
                                loudness_gain: g2,
                            });
                        }
                        crate::native_extract::ScIosAudio::Progressive(info) => {
                            self.put_cached_remote(format!("audio:{alt_url}:{data_saver}"), info).await;
                            return Ok(IosMediaResolved {
                                mode: "stream".to_string(),
                                url: format!("/api/tracks/{track_id}/stream"),
                                duration_ms: dur,
                                loudness_gain: g2,
                            });
                        }
                    }
                }
            }
        }

        let _ = self.resolve_track_audio_stream_opts(track_id, false, data_saver, force_recover).await?;
        Ok(IosMediaResolved {
            mode: "stream".to_string(),
            url: format!("/api/tracks/{track_id}/stream"),
            duration_ms: track.duration_ms,
            loudness_gain: gain,
        })
    }

    pub async fn get_track_hls_m3u8(&self, track_id: i64, data_saver: bool) -> Result<String, AppError> {
        let key = format!("track:{track_id}:{data_saver}");
        if let Some(pl) = self.get_cached_hls(&key).await {
            return Ok(pl);
        }
        let _ = self.resolve_ios_track_playback(track_id, false, data_saver, false).await?;
        self.get_cached_hls(&key)
            .await
            .ok_or_else(|| AppError::bad_gateway("HLS поток недоступен для данного трека"))
    }

    pub async fn resolve_ios_external_playback(
        &self,
        source_url: &str,
        data_saver: bool,
        title: &str,
        artist: &str,
        force_recover: bool,
    ) -> Result<IosMediaResolved, AppError> {
        let hls_key = format!("ext:{source_url}:{data_saver}");
        if force_recover {
            self.invalidate_cached_hls(&hls_key).await;
            self.invalidate_cached_remote(&format!("audio:{source_url}:{data_saver}")).await;
            if let Some(vid) = crate::native_extract::extract_youtube_video_id(source_url) {
                crate::native_extract::yt_invalidate_player_cache(&vid).await;
            }
        } else if self.get_cached_hls(&hls_key).await.is_some() {
            let ext_qs = format!(
                "/api/media/hls-external.m3u8?url={}&title={}&artist={}",
                url::form_urlencoded::byte_serialize(source_url.as_bytes()).collect::<String>(),
                url::form_urlencoded::byte_serialize(title.as_bytes()).collect::<String>(),
                url::form_urlencoded::byte_serialize(artist.as_bytes()).collect::<String>(),
            );
            let gain = self.resolve_external_loudness_gain(source_url).await;
            return Ok(IosMediaResolved {
                mode: "hls".to_string(),
                url: ext_qs,
                duration_ms: 0,
                loudness_gain: gain,
            });
        }

        let try_ext = |u: &str| {
            let ext_qs = format!(
                "/api/media/hls-external.m3u8?url={}&title={}&artist={}",
                url::form_urlencoded::byte_serialize(u.as_bytes()).collect::<String>(),
                url::form_urlencoded::byte_serialize(title.as_bytes()).collect::<String>(),
                url::form_urlencoded::byte_serialize(artist.as_bytes()).collect::<String>(),
            );
            let stream_qs = format!(
                "/api/media/stream-external?url={}&title={}&artist={}",
                url::form_urlencoded::byte_serialize(u.as_bytes()).collect::<String>(),
                url::form_urlencoded::byte_serialize(title.as_bytes()).collect::<String>(),
                url::form_urlencoded::byte_serialize(artist.as_bytes()).collect::<String>(),
            );
            (ext_qs, stream_qs)
        };

        if !force_recover {
            if let Some(res) = self.try_extract_ios_audio_for_url(source_url, data_saver).await {
                let (ext_qs, stream_qs) = try_ext(source_url);
                let gain = self.resolve_external_loudness_gain(source_url).await;
                match res {
                    crate::native_extract::ScIosAudio::HlsPlaylist(pl) => {
                        self.put_cached_hls(hls_key, pl).await;
                        return Ok(IosMediaResolved { mode: "hls".to_string(), url: ext_qs, duration_ms: 0, loudness_gain: gain });
                    }
                    crate::native_extract::ScIosAudio::Progressive(info) => {
                        self.put_cached_remote(format!("audio:{source_url}:{data_saver}"), info).await;
                        return Ok(IosMediaResolved { mode: "stream".to_string(), url: stream_qs, duration_ms: 0, loudness_gain: gain });
                    }
                }
            }
        }

        if !title.trim().is_empty() || !artist.trim().is_empty() {
            let cands = self
                .collect_fallback_candidates(artist, title, 0, Some(source_url))
                .await;
            for cand in cands.into_iter().take(4) {
                if let Some(ref u) = cand.source_url {
                    if let Some(res) = self.try_extract_ios_audio_for_url(u, data_saver).await {
                        let (ext_qs, stream_qs) = try_ext(u);
                        let gain = self.resolve_external_loudness_gain(u).await;
                        match res {
                            crate::native_extract::ScIosAudio::HlsPlaylist(pl) => {
                                self.put_cached_hls(format!("ext:{u}:{data_saver}"), pl.clone()).await;
                                self.put_cached_hls(hls_key, pl).await;
                                return Ok(IosMediaResolved { mode: "hls".to_string(), url: ext_qs, duration_ms: cand.duration_ms, loudness_gain: gain });
                            }
                            crate::native_extract::ScIosAudio::Progressive(info) => {
                                self.put_cached_remote(format!("audio:{u}:{data_saver}"), info).await;
                                return Ok(IosMediaResolved { mode: "stream".to_string(), url: stream_qs, duration_ms: cand.duration_ms, loudness_gain: gain });
                            }
                        }
                    }
                }
            }
        }

        let _ = self
            .resolve_external_audio_stream(source_url, data_saver, title, artist, force_recover)
            .await?;
        let (_, stream_qs) = try_ext(source_url);
        let gain = self.resolve_external_loudness_gain(source_url).await;
        Ok(IosMediaResolved {
            mode: "stream".to_string(),
            url: stream_qs,
            duration_ms: 0,
            loudness_gain: gain,
        })
    }

    pub async fn get_external_hls_m3u8(
        &self,
        source_url: &str,
        data_saver: bool,
        title: &str,
        artist: &str,
    ) -> Result<String, AppError> {
        let key = format!("ext:{source_url}:{data_saver}");
        if let Some(pl) = self.get_cached_hls(&key).await {
            return Ok(pl);
        }
        let _ = self
            .resolve_ios_external_playback(source_url, data_saver, title, artist, false)
            .await?;
        self.get_cached_hls(&key)
            .await
            .ok_or_else(|| AppError::bad_gateway("HLS поток недоступен"))
    }

    pub async fn ensure_preview_audio(&self, source_url: &str) -> Result<(PathBuf, String), AppError> {
        self.paths.ensure_dirs()?;
        let key = sha16(source_url);
        let lock = self.get_lock(&format!("prev:{key}")).await;
        let _guard = lock.lock().await;

        let stem = format!("prev_{key}");
        if let Some(p) = find_existing_media(&self.paths.preview_dir, &stem) {
            let mime = mime_for_path(&p).to_string();
            return Ok((p, mime));
        }

        if !self.paths.ytdlp_bin.is_file() {
            let (saved, _) = crate::native_extract::native_download_audio_from_url(
                self,
                &self.paths.preview_dir,
                &stem,
                source_url,
            )
            .await?;
            trim_oldest_files(&self.paths.preview_dir, 15);
            let mime = mime_for_path(&saved).to_string();
            return Ok((saved, mime));
        }

        let out_tpl = self.paths.preview_dir.join(format!("{stem}.%(ext)s"));
        self.run_ytdlp_with_clients(
            &[
                "--no-playlist".to_string(),
                "-f".to_string(),
                "bestaudio[ext=m4a]/bestaudio[ext=mp3]/bestaudio[ext=webm]/bestaudio".to_string(),
                "--output".to_string(),
                out_tpl.to_string_lossy().to_string(),
                source_url.to_string(),
            ],
            source_url,
            480,
        )
        .await?;

        let saved = find_largest_media(&self.paths.preview_dir, &stem)
            .ok_or_else(|| AppError::bad_gateway("Не удалось загрузить предпросмотр"))?;
        trim_oldest_files(&self.paths.preview_dir, 15);
        let mime = mime_for_path(&saved).to_string();
        Ok((saved, mime))
    }

    /// Inspect YouTube metadata and simultaneously cache direct 720p MP4 URL for instant streaming.
    pub async fn probe_youtube_video(&self, source_url: &str) -> Result<(bool, bool, i64, i64), AppError> {
        if !is_youtube_url(source_url) {
            return Ok((false, false, 0, 0));
        }
        if !self.paths.ytdlp_bin.is_file() {
            let (has_v, is_full, w, h, vid_stream) =
                crate::native_extract::native_yt_probe_video(&self.http, source_url).await?;
            if let Some(vs) = vid_stream {
                self.put_cached_remote(format!("video:{source_url}"), vs).await;
            }
            return Ok((has_v, is_full, w, h));
        }
        let raw = self
            .run_ytdlp_with_clients_opt(
                &[
                    "--dump-single-json".to_string(),
                    "--no-playlist".to_string(),
                    source_url.to_string(),
                ],
                source_url,
                45,
                false,
            )
            .await?;
        let data: Value = serde_json::from_str(&raw)?;
        let width = data["width"].as_i64().unwrap_or(0);
        let height = data["height"].as_i64().unwrap_or(0);
        let uploader = data["uploader"]
            .as_str()
            .or_else(|| data["channel"].as_str())
            .unwrap_or("");
        let is_topic = uploader.ends_with("- Topic");
        let is_full_video = width > height && width >= 320 && !is_topic;

        // Extract and cache a direct progressive MP4/WebM video stream URL from the same probe
        if let Some(vid_stream) = pick_best_video_stream(&data) {
            self.put_cached_remote(format!("video:{source_url}"), vid_stream)
                .await;
        }

        Ok((width > 0 && height > 0, is_full_video, width, height))
    }

    async fn find_youtube_video_candidate(&self, track: &TrackDto) -> Option<String> {
        let artist = clean_meta_for_lyrics(&track.artist);
        let title = clean_meta_for_lyrics(&track.title);
        let q = format!("{artist} {title}").trim().to_string();
        if q.len() < 2 {
            return None;
        }
        let cands = self.search_media(&q, "youtube", 1, 6).await.ok()?;
        let mut best_url: Option<String> = None;
        let mut best_score = 0.35_f64;
        for c in &cands {
            let Some(u) = c.source_url.as_deref().filter(|u| is_youtube_url(u)) else {
                continue;
            };
            let mut s = score_candidate(&track.artist, &track.title, track.duration_ms, c);
            let ch = c.uploader.as_str();
            if !ch.ends_with("- Topic") {
                s += 0.15;
            }
            if s > best_score {
                best_score = s;
                best_url = Some(u.to_string());
            }
        }
        best_url
    }

    pub async fn get_external_video_info(
        &self,
        source_url: &str,
        force: bool,
        data_saver: bool,
    ) -> Result<VideoInfoResponse, AppError> {
        if data_saver || !is_youtube_url(source_url) {
            return Ok(VideoInfoResponse {
                has_video: false,
                is_full_video: false,
                is_video_cached: false,
                video_url: None,
                width: 0,
                height: 0,
            });
        }
        let (has_v, is_full, w, h) = self.probe_youtube_video(source_url).await?;
        let allowed = is_full || (force && has_v);
        Ok(VideoInfoResponse {
            has_video: has_v,
            is_full_video: is_full,
            is_video_cached: false,
            video_url: if allowed {
                Some(format!(
                    "/api/media/video-external?url={}",
                    url::form_urlencoded::byte_serialize(source_url.as_bytes()).collect::<String>()
                ))
            } else {
                None
            },
            width: w,
            height: h,
        })
    }

    pub async fn resolve_external_video_stream(&self, source_url: &str) -> Result<StreamTarget, AppError> {
        if !is_youtube_url(source_url) {
            return Err(AppError::not_found("Видео доступно только для YouTube"));
        }
        if let Some(cached) = self.get_cached_remote(&format!("video:{source_url}")).await {
            return Ok(StreamTarget::Remote(cached));
        }
        if !self.paths.ytdlp_bin.is_file() {
            let (_, _, _, _, stream_opt) =
                crate::native_extract::native_yt_probe_video(&self.http, source_url).await?;
            let stream = stream_opt.ok_or_else(|| AppError::bad_gateway("Не удалось получить видеопоток"))?;
            self.put_cached_remote(format!("video:{source_url}"), stream.clone()).await;
            return Ok(StreamTarget::Remote(stream));
        }
        let raw = self
            .run_ytdlp_with_clients_opt(
                &[
                    "--dump-single-json".to_string(),
                    "--no-playlist".to_string(),
                    "-f".to_string(),
                    "bestvideo[height<=720][ext=mp4][protocol^=http]/best[height<=720][ext=mp4][protocol^=http]/bestvideo[height<=720][protocol^=http]/best[height<=720][protocol^=http]".to_string(),
                    source_url.to_string(),
                ],
                source_url,
                45,
                false,
            )
            .await?;
        let data: Value = serde_json::from_str(&raw)?;
        let stream = pick_best_video_stream(&data)
            .or_else(|| {
                data["url"].as_str().map(|u| RemoteStreamInfo {
                    url: u.to_string(),
                    mime: mime_for_video_ext(data["ext"].as_str().unwrap_or("mp4")).to_string(),
                    headers: extract_http_headers(&data),
                    expires_at: chrono::Utc::now() + chrono::Duration::hours(2),
                })
            })
            .ok_or_else(|| AppError::bad_gateway("Не удалось получить видеопоток"))?;
        self.put_cached_remote(format!("video:{source_url}"), stream.clone()).await;
        Ok(StreamTarget::Remote(stream))
    }

    pub async fn get_track_video_info(
        &self,
        track_id: i64,
        force: bool,
        data_saver: bool,
    ) -> Result<VideoInfoResponse, AppError> {
        let track = self
            .db
            .get_track(track_id)
            .await?
            .ok_or_else(|| AppError::not_found("Трек не найден"))?;

        let stem = format!("vid_tr_{track_id}");
        let is_vid_cached = find_existing_media(&self.paths.video_dir, &stem).is_some();

        // Data Saver: play already downloaded video, never fetch new video over network
        if data_saver {
            if is_vid_cached {
                return Ok(VideoInfoResponse {
                    has_video: true,
                    is_full_video: true,
                    is_video_cached: true,
                    video_url: Some(format!("/api/tracks/{track_id}/video")),
                    width: 1280,
                    height: 720,
                });
            }
            return Ok(VideoInfoResponse {
                has_video: false,
                is_full_video: false,
                is_video_cached: false,
                video_url: None,
                width: 0,
                height: 0,
            });
        }

        if is_vid_cached {
            return Ok(VideoInfoResponse {
                has_video: true,
                is_full_video: true,
                is_video_cached: true,
                video_url: Some(format!("/api/tracks/{track_id}/video")),
                width: 1280,
                height: 720,
            });
        }

        if track.source_type == "local" && !force {
            return Ok(VideoInfoResponse {
                has_video: false,
                is_full_video: false,
                is_video_cached: false,
                video_url: None,
                width: 0,
                height: 0,
            });
        }

        if track.has_video == Some(false) && !force {
            return Ok(VideoInfoResponse {
                has_video: false,
                is_full_video: false,
                is_video_cached: false,
                video_url: None,
                width: 0,
                height: 0,
            });
        }

        // If already known true AND we have a direct stream URL cached, return immediately
        if track.has_video == Some(true)
            && self
                .get_cached_remote(&format!("video:track:{track_id}"))
                .await
                .is_some()
        {
            return Ok(VideoInfoResponse {
                has_video: true,
                is_full_video: true,
                is_video_cached: false,
                video_url: Some(format!("/api/tracks/{track_id}/video")),
                width: 1280,
                height: 720,
            });
        }

        let yt_direct = track
            .source_url
            .as_deref()
            .filter(|u| is_youtube_url(u))
            .map(|u| u.to_string());

        let mut probed: Option<(String, bool, bool, i64, i64)> = None;
        if let Some(ref u) = yt_direct {
            if let Ok((has_v, is_full, w, h)) = self.probe_youtube_video(u).await {
                if has_v && (is_full || force) {
                    probed = Some((u.clone(), has_v, is_full, w, h));
                }
            }
        }
        if probed.is_none() {
            if let Some(fallback_yt) = self.find_youtube_video_candidate(&track).await {
                if yt_direct.as_deref() != Some(fallback_yt.as_str()) {
                    if let Ok((has_v, is_full, w, h)) = self.probe_youtube_video(&fallback_yt).await {
                        if has_v {
                            probed = Some((fallback_yt, has_v, is_full, w, h));
                        }
                    }
                }
            }
        }

        let Some((resolved_url, has_v, is_full, w, h)) = probed else {
            let _ = self
                .db
                .update_track_media(
                    track_id, None, None, None, None, None, None, None,
                    Some(Some(false)),
                    None,
                )
                .await;
            return Ok(VideoInfoResponse {
                has_video: false,
                is_full_video: false,
                is_video_cached: false,
                video_url: None,
                width: 0,
                height: 0,
            });
        };

        if let Some(stream) = self.get_cached_remote(&format!("video:{resolved_url}")).await {
            self.put_cached_remote(format!("video:track:{track_id}"), stream)
                .await;
        }

        let _ = self
            .db
            .update_track_media(
                track_id,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                Some(Some(is_full)),
                None,
            )
            .await;

        let allowed = is_full || (force && has_v);
        Ok(VideoInfoResponse {
            has_video: has_v,
            is_full_video: is_full,
            is_video_cached: false,
            video_url: if allowed {
                Some(format!("/api/tracks/{track_id}/video"))
            } else {
                None
            },
            width: w,
            height: h,
        })
    }

    pub async fn resolve_track_video_stream(&self, track_id: i64) -> Result<StreamTarget, AppError> {
        let stem = format!("vid_tr_{track_id}");
        if let Some(p) = find_existing_media(&self.paths.video_dir, &stem) {
            return Ok(StreamTarget::File(p.clone(), mime_for_video(&p).to_string()));
        }

        if let Some(cached) = self.get_cached_remote(&format!("video:track:{track_id}")).await {
            return Ok(StreamTarget::Remote(cached));
        }

        let track = self
            .db
            .get_track(track_id)
            .await?
            .ok_or_else(|| AppError::not_found("Трек не найден"))?;

        let mut candidate_urls: Vec<String> = Vec::new();
        if let Some(u) = track.source_url.as_deref().filter(|u| is_youtube_url(u)) {
            if let Some(cached) = self.get_cached_remote(&format!("video:{u}")).await {
                return Ok(StreamTarget::Remote(cached));
            }
            candidate_urls.push(u.to_string());
        }
        if let Some(alt_url) = self.find_youtube_video_candidate(&track).await {
            if !candidate_urls.iter().any(|u| u == &alt_url) {
                candidate_urls.push(alt_url);
            }
        }
        if candidate_urls.is_empty() {
            return Err(AppError::not_found("Видеоклип для трека не найден"));
        }

        let mut last_err: Option<AppError> = None;
        for url in &candidate_urls {
            if let Some(cached) = self.get_cached_remote(&format!("video:{url}")).await {
                self.put_cached_remote(format!("video:track:{track_id}"), cached.clone())
                    .await;
                return Ok(StreamTarget::Remote(cached));
            }
            if !self.paths.ytdlp_bin.is_file() {
                match crate::native_extract::native_yt_probe_video(&self.http, url).await {
                    Ok((_, _, _, _, Some(stream))) => {
                        self.put_cached_remote(format!("video:{url}"), stream.clone()).await;
                        self.put_cached_remote(format!("video:track:{track_id}"), stream.clone()).await;
                        return Ok(StreamTarget::Remote(stream));
                    }
                    Ok(_) => continue,
                    Err(e) => {
                        last_err = Some(e);
                        continue;
                    }
                }
            }
            let raw_res = self
                .run_ytdlp_with_clients_opt(
                    &[
                        "--dump-single-json".to_string(),
                        "--no-playlist".to_string(),
                        "-f".to_string(),
                        "bestvideo[height<=720][ext=mp4][protocol^=http]/best[height<=720][ext=mp4][protocol^=http]/bestvideo[height<=720][protocol^=http]/best[height<=720][protocol^=http]".to_string(),
                        url.clone(),
                    ],
                    url,
                    45,
                    false,
                )
                .await;
            match raw_res {
                Ok(raw) => {
                    if let Ok(data) = serde_json::from_str::<Value>(&raw) {
                        if let Some(stream) = pick_best_video_stream(&data).or_else(|| {
                            data["url"].as_str().map(|u| RemoteStreamInfo {
                                url: u.to_string(),
                                mime: mime_for_video_ext(data["ext"].as_str().unwrap_or("mp4"))
                                    .to_string(),
                                headers: extract_http_headers(&data),
                                expires_at: chrono::Utc::now() + chrono::Duration::hours(2),
                            })
                        }) {
                            self.put_cached_remote(format!("video:{url}"), stream.clone())
                                .await;
                            self.put_cached_remote(
                                format!("video:track:{track_id}"),
                                stream.clone(),
                            )
                            .await;
                            return Ok(StreamTarget::Remote(stream));
                        }
                    }
                    if let Ok(saved) = self.download_video_stem(url, &stem).await {
                        return Ok(StreamTarget::File(
                            saved.clone(),
                            mime_for_video(&saved).to_string(),
                        ));
                    }
                }
                Err(e) => last_err = Some(e),
            }
        }

        Err(last_err.unwrap_or_else(|| AppError::bad_gateway("Не удалось получить видеопоток")))
    }

    pub async fn cache_track_video(&self, track_id: i64) -> Result<TrackDto, AppError> {
        self.paths.ensure_dirs()?;
        let lock = self.get_lock(&format!("vid_tr:{track_id}")).await;
        let _guard = lock.lock().await;

        let track = self
            .db
            .get_track(track_id)
            .await?
            .ok_or_else(|| AppError::not_found("Трек не найден"))?;
        let stem = format!("vid_tr_{track_id}");
        let url = if let Some(u) = track.source_url.as_deref().filter(|u| is_youtube_url(u)) {
            u.to_string()
        } else {
            self.find_youtube_video_candidate(&track)
                .await
                .ok_or_else(|| AppError::not_found("Видеоклип для трека не найден"))?
        };
        let saved = if let Some(p) = find_existing_media(&self.paths.video_dir, &stem) {
            p
        } else {
            self.download_video_stem(&url, &stem).await?
        };
        let fname = saved.file_name().unwrap().to_string_lossy().to_string();
        let updated = self
            .db
            .update_track_media(
                track_id,
                None,
                None,
                None,
                None,
                None,
                None,
                Some(Some(fname)),
                Some(Some(true)),
                None,
            )
            .await?;
        updated.ok_or_else(|| AppError::internal("Трек не найден"))
    }

    async fn download_video_stem(&self, source_url: &str, stem: &str) -> Result<PathBuf, AppError> {
        if !self.paths.ytdlp_bin.is_file() {
            let (_, _, _, _, stream_opt) =
                crate::native_extract::native_yt_probe_video(&self.http, source_url).await?;
            let info = stream_opt.ok_or_else(|| AppError::bad_gateway("Не удалось скачать видеофон"))?;
            let dest_path = self.paths.video_dir.join(format!("{stem}.mp4"));
            self.download_direct_fast(&info, &dest_path).await?;
            trim_oldest_files(&self.paths.video_dir, 25);
            return Ok(dest_path);
        }
        let out_tpl = self.paths.video_dir.join(format!("{stem}.%(ext)s"));
        self.run_ytdlp_with_clients_opt(
            &[
                "--no-playlist".to_string(),
                "-f".to_string(),
                "bestvideo[height<=720][ext=mp4]/best[height<=720][ext=mp4]/bestvideo[height<=720]/best[height<=720]".to_string(),
                "--output".to_string(),
                out_tpl.to_string_lossy().to_string(),
                source_url.to_string(),
            ],
            source_url,
            180,
            false,
        )
        .await?;

        let saved = find_largest_media(&self.paths.video_dir, stem)
            .ok_or_else(|| AppError::bad_gateway("Не удалось скачать видеофон"))?;
        trim_oldest_files(&self.paths.video_dir, 25);
        Ok(saved)
    }
}

// ---------------------------------------------------------------------------
// Parsing, URL Classification & Scoring Helpers
// ---------------------------------------------------------------------------

pub fn classify_url(url: &str) -> &'static str {
    let Ok(parsed) = Url::parse(url.trim()) else {
        return "unknown";
    };
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return "unknown";
    }
    let host = parsed.host_str().unwrap_or("").to_lowercase();
    let path = parsed.path().to_lowercase();
    let list_val = parsed
        .query_pairs()
        .find(|(k, _)| k == "list")
        .map(|(_, v)| v.to_string());

    if host.contains("music.apple.com") || host.contains("itunes.apple.com") {
        if path.contains("/album/") || parsed.query().is_some_and(|q| q.contains("i=")) || host.contains("itunes.apple.com") {
            return "apple_album";
        }
    }
    if host.contains("spotify.com") {
        if path.contains("/playlist/") || path.contains("/album/") || path.contains("/artist/") {
            return "spotify_playlist";
        }
        if path.contains("/track/") {
            return "spotify_track";
        }
        return "unknown";
    }
    if host.contains("music.yandex.") {
        if path.contains("/playlist") {
            return "yandex_playlist";
        }
        if path.contains("/track/") {
            return "yandex_track";
        }
        if path.contains("/album/") {
            return "yandex_album";
        }
        if path.contains("/artist/") {
            return "yandex_artist";
        }
        return "yandex_playlist";
    }
    if host.contains("youtu.be") || host.contains("youtube.com") {
        let is_pl_list = list_val
            .as_deref()
            .is_some_and(|l| !path.starts_with("/watch") || l.starts_with("PL") || l.starts_with("OL"));
        if path.starts_with("/playlist") || is_pl_list {
            return "youtube_playlist";
        }
        return "youtube_track";
    }
    if host.contains("soundcloud.com") {
        if path.contains("/sets/") {
            return "soundcloud_playlist";
        }
        return "soundcloud_track";
    }
    "generic_url"
}

fn infer_platform_from_url_and_json(raw_url: &str, data: Option<&Value>) -> &'static str {
    let ie = data
        .and_then(|d| {
            d["ie_key"]
                .as_str()
                .or_else(|| d["extractor_key"].as_str())
                .or_else(|| d["extractor"].as_str())
        })
        .unwrap_or("")
        .to_lowercase();
    let low = raw_url.to_lowercase();
    if ie.contains("soundcloud") || low.contains("soundcloud.com") {
        "soundcloud"
    } else if ie.contains("youtube") || low.contains("youtube.com") || low.contains("youtu.be") {
        "youtube"
    } else if ie.contains("bandcamp") || low.contains("bandcamp.com") {
        "bandcamp"
    } else if ie.contains("mixcloud") || low.contains("mixcloud.com") {
        "mixcloud"
    } else if ie.contains("vimeo") || low.contains("vimeo.com") {
        "vimeo"
    } else if ie.contains("vk") || low.contains("vk.com") || low.contains("vkvideo.ru") {
        "vk"
    } else if ie.contains("tiktok") || low.contains("tiktok.com") {
        "tiktok"
    } else if low.contains("music.yandex.") {
        "yandex_import"
    } else {
        "web"
    }
}

fn parse_pathfinder_playlist_items(arr: &Value) -> Vec<MediaEntry> {
    let mut out = Vec::new();
    let Some(items) = arr.as_array() else {
        return out;
    };
    for it in items {
        let data = &it["itemV2"]["data"];
        let uri = data["uri"]
            .as_str()
            .or_else(|| it["itemV3"]["data"]["uri"].as_str())
            .unwrap_or_default();
        let tid = uri.split(':').last().unwrap_or_default().to_string();
        let raw_name = data["name"]
            .as_str()
            .or_else(|| it["itemV3"]["data"]["identityTrait"]["name"].as_str())
            .unwrap_or_default();
        let title = clean_nbsp(raw_name);
        if title.is_empty() {
            continue;
        }
        let mut artists_vec: Vec<String> = Vec::new();
        if let Some(a_arr) = data["artists"]["items"].as_array() {
            for a in a_arr {
                if let Some(n) = a["profile"]["name"].as_str() {
                    let cn = clean_nbsp(n);
                    if !cn.is_empty() {
                        artists_vec.push(cn);
                    }
                }
            }
        }
        if artists_vec.is_empty() {
            if let Some(c_arr) = it["itemV3"]["data"]["identityTrait"]["contributors"]["items"].as_array() {
                for c in c_arr {
                    if let Some(n) = c["name"].as_str() {
                        let cn = clean_nbsp(n);
                        if !cn.is_empty() {
                            artists_vec.push(cn);
                        }
                    }
                }
            }
        }
        let artist = if artists_vec.is_empty() {
            "Spotify".to_string()
        } else {
            artists_vec.join(", ")
        };
        let duration_ms = data["trackDuration"]["totalMilliseconds"]
            .as_i64()
            .or_else(|| {
                it["itemV3"]["data"]["consumptionExperienceTrait"]["duration"]["seconds"]
                    .as_i64()
                    .map(|s| s * 1000)
            })
            .unwrap_or(0);
        let thumbnail = data["albumOfTrack"]["coverArt"]["sources"]
            .as_array()
            .and_then(|srcs| srcs.iter().max_by_key(|s| s["width"].as_i64().unwrap_or(0)).or_else(|| srcs.first()))
            .and_then(|s| s["url"].as_str())
            .map(String::from);

        out.push(MediaEntry {
            platform: "spotify_import".to_string(),
            source_id: tid.clone(),
            source_url: None,
            source_title: title.clone(),
            uploader: artist.clone(),
            title,
            artist,
            duration_ms,
            thumbnail,
            spotify_id: if tid.is_empty() { None } else { Some(tid) },
            view_count: 0,
            description: String::new(),
            is_live: false,
        });
    }
    out
}

fn yandex_cover_url(raw_uri: &str, size: &str) -> String {
    let trimmed = raw_uri.trim();
    let with_scheme = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("https://{}", trimmed.trim_start_matches('/'))
    };
    if with_scheme.contains("%%") {
        with_scheme.replace("%%", size)
    } else {
        with_scheme
    }
}

fn yandex_track_to_entry(t: &Value) -> Option<MediaEntry> {
    let base_title = clean_nbsp(t["title"].as_str().unwrap_or_default());
    if base_title.is_empty() {
        return None;
    }
    let version = clean_nbsp(t["version"].as_str().unwrap_or_default());
    let title = if !version.is_empty() && !base_title.to_lowercase().contains(&version.to_lowercase()) {
        format!("{base_title} ({version})")
    } else {
        base_title
    };
    let mut artist_names = Vec::new();
    if let Some(arr) = t["artists"].as_array() {
        for a in arr {
            if let Some(n) = a["name"].as_str() {
                let cn = clean_nbsp(n);
                if !cn.is_empty() {
                    artist_names.push(cn);
                }
            }
        }
    }
    let artist = if artist_names.is_empty() {
        "Неизвестный исполнитель".to_string()
    } else {
        artist_names.join(", ")
    };
    let duration_ms = t["durationMs"].as_i64().unwrap_or(0);
    let id_str = t["id"]
        .as_i64()
        .map(|n| n.to_string())
        .or_else(|| t["id"].as_str().map(String::from))
        .unwrap_or_default();
    let cover_uri = t["coverUri"]
        .as_str()
        .or_else(|| t["ogImage"].as_str())
        .or_else(|| {
            t["albums"]
                .as_array()
                .and_then(|a| a.first())
                .and_then(|alb| alb["coverUri"].as_str())
        });
    let thumbnail = cover_uri.map(|u| yandex_cover_url(u, "400x400"));

    Some(MediaEntry {
        platform: "yandex_import".to_string(),
        source_id: if id_str.is_empty() {
            String::new()
        } else {
            format!("ym_{id_str}")
        },
        source_url: None,
        source_title: title.clone(),
        uploader: artist.clone(),
        title,
        artist,
        duration_ms,
        thumbnail,
        spotify_id: None,
        view_count: 0,
        description: String::new(),
        is_live: false,
    })
}

pub fn is_youtube_url(url: &str) -> bool {
    let low = url.to_lowercase();
    low.contains("youtube.com") || low.contains("youtu.be")
}

pub fn is_streamable_source_url(url: &str) -> bool {
    let clean = url.trim();
    if clean.is_empty() || !clean.starts_with("http") {
        return false;
    }
    let low = clean.to_lowercase();
    !low.contains("music.yandex.") && !low.contains("open.spotify.")
}

/// Parse Exportify CSV or plain `"Artist - Title"` lines for quick bulk import.
pub fn parse_import_text(raw: &str) -> Vec<(String, String, i64)> {
    let lines: Vec<&str> = raw.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
    if lines.is_empty() {
        return Vec::new();
    }

    // Check if Exportify CSV header
    let first_low = lines[0].to_lowercase();
    if first_low.contains("track name") && first_low.contains("artist") {
        let headers = parse_csv_row(lines[0]);
        let title_col = headers.iter().position(|h| h.to_lowercase().contains("track name"));
        let artist_col = headers.iter().position(|h| h.to_lowercase().contains("artist name"));
        let dur_col = headers.iter().position(|h| h.to_lowercase().contains("duration"));
        if let (Some(tc), Some(ac)) = (title_col, artist_col) {
            let mut items = Vec::new();
            for line in lines.iter().skip(1) {
                let cols = parse_csv_row(line);
                let title = cols.get(tc).cloned().unwrap_or_default();
                let artist = cols.get(ac).cloned().unwrap_or_default().replace(';', ", ");
                let dur = dur_col
                    .and_then(|dc| cols.get(dc))
                    .and_then(|v| v.parse::<i64>().ok())
                    .unwrap_or(0);
                if !title.is_empty() {
                    items.push((artist, title, dur));
                }
            }
            return items;
        }
    }

    let num_prefix = Regex::new(r"^\d+[.)]\s*").unwrap();
    let mut out = Vec::new();
    for line in lines {
        let cleaned = num_prefix.replace(line, "").trim().to_string();
        if cleaned.starts_with("http://") || cleaned.starts_with("https://") {
            continue;
        }
        if let Some((a, t)) = cleaned.split_once(" — ").or_else(|| cleaned.split_once(" - ")) {
            if !a.trim().is_empty() && !t.trim().is_empty() {
                out.push((a.trim().to_string(), t.trim().to_string(), 0));
                continue;
            }
        }
        out.push((String::new(), cleaned, 0));
    }
    out
}

fn parse_csv_row(line: &str) -> Vec<String> {
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                if in_quotes && chars.peek() == Some(&'"') {
                    cur.push('"');
                    chars.next();
                } else {
                    in_quotes = !in_quotes;
                }
            }
            ',' if !in_quotes => {
                cells.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    cells.push(cur.trim().to_string());
    cells
}

fn normalize_entry(entry: &Value, platform_hint: Option<&str>) -> MediaEntry {
    let ie_key = entry["ie_key"]
        .as_str()
        .or_else(|| entry["extractor_key"].as_str())
        .or_else(|| entry["extractor"].as_str())
        .unwrap_or("")
        .to_lowercase();
    let webpage_url = entry["webpage_url"].as_str().unwrap_or("");
    let raw_url = entry["url"].as_str().unwrap_or("");
    let url_hint = if !webpage_url.is_empty() { webpage_url } else { raw_url };

    let platform = if ie_key.contains("soundcloud") || url_hint.contains("soundcloud.com") {
        "soundcloud"
    } else if ie_key.contains("youtube") || url_hint.contains("youtu") {
        "youtube"
    } else if ie_key.contains("bandcamp") || url_hint.contains("bandcamp.com") {
        "bandcamp"
    } else if ie_key.contains("mixcloud") || url_hint.contains("mixcloud.com") {
        "mixcloud"
    } else if ie_key.contains("vimeo") || url_hint.contains("vimeo.com") {
        "vimeo"
    } else if ie_key.contains("vk") || url_hint.contains("vk.com") || url_hint.contains("vkvideo.ru") {
        "vk"
    } else if ie_key.contains("tiktok") || url_hint.contains("tiktok.com") {
        "tiktok"
    } else if let Some(h) = platform_hint {
        h
    } else {
        "web"
    };

    let source_id = entry["id"].as_str().unwrap_or("").to_string();
    let source_url = if platform == "youtube" {
        if webpage_url.starts_with("http") {
            webpage_url.to_string()
        } else if raw_url.starts_with("http") {
            raw_url.to_string()
        } else {
            format!("https://www.youtube.com/watch?v={source_id}")
        }
    } else if webpage_url.starts_with("http") {
        webpage_url.to_string()
    } else {
        raw_url.to_string()
    };

    let raw_title = entry["title"]
        .as_str()
        .or_else(|| entry["track"].as_str())
        .unwrap_or("Без названия");
    let raw_uploader = entry["artist"]
        .as_str()
        .or_else(|| entry["channel"].as_str())
        .or_else(|| entry["uploader"].as_str())
        .unwrap_or("");
    let (artist, clean_title) = split_artist_title(raw_title, raw_uploader, platform);
    let duration_ms = entry["duration"].as_f64().map(|d| (d * 1000.0) as i64).unwrap_or(0);
    let live_status = entry["live_status"].as_str().unwrap_or("");
    let title_low = raw_title.to_lowercase();
    let url_low = source_url.to_lowercase();
    let is_live = entry["is_live"].as_bool() == Some(true)
        || matches!(live_status, "is_live" | "is_upcoming" | "post_live")
        || url_low.contains("/live/")
        || (platform == "youtube" && (entry["duration"].is_null() || duration_ms <= 0))
        || LIVE_BROADCAST_PHRASES.iter().any(|p| title_low.contains(p));

    MediaEntry {
        platform: platform.to_string(),
        source_id,
        source_url: if source_url.is_empty() { None } else { Some(source_url) },
        source_title: raw_title.to_string(),
        uploader: raw_uploader.to_string(),
        title: clean_title,
        artist,
        duration_ms,
        thumbnail: pick_thumbnail(entry, platform),
        spotify_id: None,
        view_count: entry["view_count"].as_i64().unwrap_or(0),
        description: entry["description"].as_str().unwrap_or("").to_string(),
        is_live,
    }
}

fn pick_thumbnail(entry: &Value, platform: &str) -> Option<String> {
    if let Some(thumbs) = entry.get("thumbnails").and_then(|v| v.as_array()) {
        if platform == "soundcloud" {
            for pref in ["t500x500", "crop", "t300x300", "large", "original"] {
                for t in thumbs {
                    if t["id"].as_str() == Some(pref) {
                        if let Some(u) = t["url"].as_str() {
                            return Some(u.to_string());
                        }
                    }
                }
            }
        }
        for t in thumbs.iter().rev() {
            if let Some(u) = t["url"].as_str() {
                return Some(u.to_string());
            }
        }
    }
    if let Some(u) = entry["thumbnail"].as_str() {
        return Some(u.to_string());
    }
    if platform == "youtube" {
        if let Some(id) = entry["id"].as_str() {
            return Some(format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"));
        }
    }
    None
}

pub(crate) fn split_artist_title(raw_title: &str, raw_uploader: &str, platform: &str) -> (String, String) {
    let title = raw_title.trim();
    let uploader = raw_uploader.trim();
    if platform == "youtube" && uploader.ends_with(" - Topic") {
        let a = uploader.trim_end_matches(" - Topic").trim();
        return (
            if a.is_empty() { uploader } else { a }.to_string(),
            if title.is_empty() { "Без названия" } else { title }.to_string(),
        );
    }
    if let Some((left, right)) = title.split_once(" - ") {
        if !left.trim().is_empty() && !right.trim().is_empty() {
            return (left.trim().to_string(), right.trim().to_string());
        }
    }
    (
        if uploader.is_empty() {
            "Неизвестный исполнитель"
        } else {
            uploader
        }
        .to_string(),
        if title.is_empty() { "Без названия" } else { title }.to_string(),
    )
}

pub fn score_candidate(artist: &str, title: &str, expected_ms: i64, entry: &MediaEntry) -> f64 {
    if entry.is_live {
        return -10_000.0;
    }
    let mut score = 0.0;
    let artist_low = artist.to_lowercase();
    let title_low = title.to_lowercase();
    let expected_text = format!("{artist_low} {title_low}");
    let cand_title = entry.source_title.to_lowercase();
    let cand_uploader = entry.uploader.to_lowercase();
    let cand_desc = entry.description.to_lowercase();
    let cand_url = entry.source_url.as_deref().unwrap_or("").to_lowercase();
    let cand_all = format!("{cand_title} {cand_uploader}");

    if cand_url.contains("/shorts/") && (expected_ms <= 0 || expected_ms > 45_000) {
        score -= 250.0;
    }

    if expected_ms > 0 {
        if entry.duration_ms <= 0 {
            score -= 180.0;
        } else {
            let diff_s = (expected_ms - entry.duration_ms).abs() as f64 / 1000.0;
            let expected_s = expected_ms as f64 / 1000.0;
            if expected_s >= 1200.0 && diff_s <= expected_s * 0.06 {
                score += 55.0;
            } else if diff_s <= 3.0 {
                score += 70.0;
            } else if diff_s <= 8.0 {
                score += 48.0;
            } else if diff_s <= 15.0 {
                score += 20.0;
            } else if diff_s <= 30.0 {
                score -= 20.0;
            } else if diff_s <= 60.0 {
                score -= 90.0;
            } else {
                score -= 220.0;
            }
        }
    } else if entry.duration_ms > 720_000
        && !expected_text.contains("mix")
        && !expected_text.contains("concert")
        && !expected_text.contains("час")
    {
        // Reject multi-hour mixes/concerts when looking up a normal track without reference length
        score -= 140.0;
    }

    let artist_tokens = tokenize(&artist_low);
    let title_tokens = tokenize(&title_low);
    let uploader_tokens = tokenize(&cand_uploader);

    if cand_uploader.ends_with("- topic")
        || cand_desc.contains("provided to youtube")
        || cand_desc.contains("auto-generated by youtube")
    {
        score += 55.0;
    } else if !artist_tokens.is_empty() && artist_tokens.intersection(&uploader_tokens).count() > 0 {
        score += 20.0;
    }
    if cand_title.contains("official audio") || cand_title.contains("(audio)") || cand_title.contains("[audio]") {
        score += 24.0;
    } else if cand_title.contains("lyric") || cand_title.contains("текст") {
        score += 8.0;
    }
    if (cand_title.contains("official video") || cand_title.contains("official music video"))
        && !cand_title.contains("audio")
    {
        score -= 8.0;
    }

    let exp_tokens = tokenize(&expected_text);
    let cand_tokens = tokenize(&cand_all);
    let cand_title_tokens = tokenize(&cand_title);
    if !title_tokens.is_empty() {
        let t_cov = title_tokens.intersection(&cand_tokens).count() as f64 / title_tokens.len() as f64;
        score += t_cov * 42.0;
    }
    if !artist_tokens.is_empty() {
        let a_hits = artist_tokens.intersection(&cand_tokens).count();
        if a_hits == 0 {
            score -= 75.0;
        } else {
            score += (a_hits as f64 / artist_tokens.len() as f64) * 28.0;
        }
    }

    score -= unwanted_variant_penalty(&cand_title, &cand_title_tokens, &expected_text, &exp_tokens);
    score
}

fn unwanted_variant_penalty(
    cand_title_lower: &str,
    cand_title_tokens: &HashSet<String>,
    expected_lower: &str,
    expected_tokens: &HashSet<String>,
) -> f64 {
    let mut penalty = 0.0;
    for phrase in PENALTY_PHRASES {
        if cand_title_lower.contains(phrase) && !expected_lower.contains(phrase) {
            penalty += 145.0;
        }
    }
    for word in PENALTY_WORDS {
        if cand_title_tokens.contains(*word) && !expected_tokens.contains(*word) {
            penalty += 125.0;
        }
    }
    penalty
}

fn tokenize(s: &str) -> HashSet<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"[0-9a-zа-яё]+").unwrap());
    re.find_iter(&s.to_lowercase())
        .map(|m| m.as_str().to_string())
        .collect()
}

fn pick_feed_query(category: &str, page: usize, seed_artists: &[String]) -> String {
    match category {
        "for_you" if !seed_artists.is_empty() => {
            let idx = (page - 1) % seed_artists.len();
            let art = &seed_artists[idx];
            match page % 3 {
                1 => format!("{art} official audio"),
                2 => format!("{art} type mix similar tracks"),
                _ => format!("{art} best songs"),
            }
        }
        "new_releases" => {
            let q = ["new music release 2026 official", "fresh hits 2026 official audio", "новинки музыки 2026 официальный звук", "album single 2026 official"];
            q[(page - 1) % q.len()].to_string()
        }
        "indie" => {
            let q = ["indie rock post punk official", "sadsvit молчат дома инди", "alternative indie 2025", "dream pop bedroom pop"];
            q[(page - 1) % q.len()].to_string()
        }
        "rock" => {
            let q = ["alternative rock hits official", "modern rock band official audio", "русский рок классика новинки", "post grunge punk rock"];
            q[(page - 1) % q.len()].to_string()
        }
        "metal" => {
            let q = ["metalcore melodic metal official", "heavy metal nu metal hits", "symphonic metal official audio", "progressive metal"];
            q[(page - 1) % q.len()].to_string()
        }
        "hiphop" => {
            let q = ["hip hop trap hits official audio", "rap beats melodic rap 2026", "boom bap chill rap", "atlanta melodic hip hop"];
            q[(page - 1) % q.len()].to_string()
        }
        "rus_rap" => {
            let q = ["русский рэп новинки 2026", "русский хип хоп official audio", "miyagi скриптoнит atl", "лиричный рэп поп хиты"];
            q[(page - 1) % q.len()].to_string()
        }
        "pop" => {
            let q = ["pop hits 2026 official audio", "synth pop dance pop hits", "top chart pop vocal", "инди поп хиты"];
            q[(page - 1) % q.len()].to_string()
        }
        "electronic" => {
            let q = ["electronic edm future bass official", "melodic techno deep house", "drum and bass liquid", "synthwave cyberwave"];
            q[(page - 1) % q.len()].to_string()
        }
        "phonk" => {
            let q = ["phonk drift house", "electronic bass night drive", "hyperpop glitchcore", "brazilian phonk wave"];
            q[(page - 1) % q.len()].to_string()
        }
        "rnb" => {
            let q = ["rnb soul vibes official audio", "neo soul smooth rnb", "alternative rnb 2026", "chill rnb night"];
            q[(page - 1) % q.len()].to_string()
        }
        "jazz" => {
            let q = ["modern jazz nu jazz funk", "smooth saxophone jazz instrumental", "acid jazz soul groove", "city pop jazz fusion"];
            q[(page - 1) % q.len()].to_string()
        }
        "anime" => {
            let q = ["anime opening ost official", "j-rock sawano hiroyuki", "video game soundtrack epic ost", "vocaloid rock official"];
            q[(page - 1) % q.len()].to_string()
        }
        "rus" => {
            let q = ["новая русская музыка 2026", "русский рок поп хиты", "дора zhanulka монеточка", "русский андеграунд инди"];
            q[(page - 1) % q.len()].to_string()
        }
        "lofi" => {
            let q = ["lofi chill beats", "ambient instrumental focus", "late night chillhop", "piano calm soundtrack"];
            q[(page - 1) % q.len()].to_string()
        }
        _ => {
            let q = [
                "trending music hits 2026 official",
                "top soundcloud underground music",
                "popular indie pop rock tracks",
                "new music official audio",
            ];
            q[(page - 1) % q.len()].to_string()
        }
    }
}

pub(crate) fn clean_nbsp(s: &str) -> String {
    s.replace('\u{00a0}', " ").trim().to_string()
}

pub fn sha16(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    let hexed = hex::encode(hasher.finalize());
    hexed[..16].to_string()
}

pub fn mime_for_ext(ext: &str) -> &'static str {
    match ext.to_lowercase().as_str() {
        "m4a" | "mp4" => "audio/mp4",
        "aac" => "audio/aac",
        "mp3" => "audio/mpeg",
        "webm" => "audio/webm",
        "opus" | "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        _ => "application/octet-stream",
    }
}

pub(crate) fn ext_for_mime(mime: &str) -> &'static str {
    let low = mime.to_lowercase();
    if low.contains("flac") {
        "flac"
    } else if low.contains("mpeg") || low.contains("mp3") {
        "mp3"
    } else if low.contains("wav") {
        "wav"
    } else if low.contains("webm") {
        "webm"
    } else if low.contains("ogg") || low.contains("opus") {
        "ogg"
    } else {
        "m4a"
    }
}

pub fn mime_for_video_ext(ext: &str) -> &'static str {
    match ext.to_lowercase().as_str() {
        "webm" => "video/webm",
        _ => "video/mp4",
    }
}

pub fn mime_for_path(path: &Path) -> &'static str {
    mime_for_ext(path.extension().and_then(|e| e.to_str()).unwrap_or(""))
}

pub fn mime_for_video(path: &Path) -> &'static str {
    mime_for_video_ext(path.extension().and_then(|e| e.to_str()).unwrap_or(""))
}

fn extract_http_headers(meta: &Value) -> HashMap<String, String> {
    let mut map = HashMap::new();
    if let Some(obj) = meta["http_headers"].as_object() {
        for (k, v) in obj {
            if let Some(val) = v.as_str() {
                map.insert(k.clone(), val.to_string());
            }
        }
    }
    map
}

fn pick_best_video_stream(data: &Value) -> Option<RemoteStreamInfo> {
    if let Some(req_fmts) = data["requested_formats"].as_array() {
        for f in req_fmts {
            let vcodec = f["vcodec"].as_str().unwrap_or("none");
            let proto = f["protocol"].as_str().unwrap_or("");
            let ext = f["ext"].as_str().unwrap_or("");
            let url = f["url"].as_str().unwrap_or("");
            if vcodec != "none" && proto.starts_with("http") && (ext == "mp4" || ext == "webm") && !url.is_empty() {
                let mut headers = extract_http_headers(f);
                if headers.is_empty() {
                    headers = extract_http_headers(data);
                }
                return Some(RemoteStreamInfo {
                    url: url.to_string(),
                    mime: mime_for_video_ext(ext).to_string(),
                    headers,
                    expires_at: chrono::Utc::now() + chrono::Duration::hours(2),
                });
            }
        }
    }

    let formats = data["formats"].as_array()?;
    let mut candidates: Vec<(i64, &Value)> = Vec::new();
    for f in formats {
        let vcodec = f["vcodec"].as_str().unwrap_or("none");
        if vcodec == "none" {
            continue;
        }
        let note = f["format_note"].as_str().unwrap_or("").to_lowercase();
        if note.contains("storyboard") || note.contains("drc") {
            continue;
        }
        let proto = f["protocol"].as_str().unwrap_or("");
        if !proto.starts_with("http") {
            continue;
        }
        let url = f["url"].as_str().unwrap_or("");
        if url.is_empty() {
            continue;
        }
        let height = f["height"].as_i64().unwrap_or(0);
        if height <= 0 || height > 720 {
            continue;
        }
        let ext = f["ext"].as_str().unwrap_or("");
        if ext != "mp4" && ext != "webm" {
            continue;
        }
        let mut score = height;
        if ext == "mp4" {
            score += 50;
        }
        if vcodec.starts_with("avc1") {
            score += 500;
        }
        candidates.push((score, f));
    }
    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    let best = candidates.first()?.1;
    let url = best["url"].as_str()?.to_string();
    let ext = best["ext"].as_str().unwrap_or("mp4");
    let mut headers = extract_http_headers(best);
    if headers.is_empty() {
        headers = extract_http_headers(data);
    }
    Some(RemoteStreamInfo {
        url,
        mime: mime_for_video_ext(ext).to_string(),
        headers,
        expires_at: chrono::Utc::now() + chrono::Duration::hours(2),
    })
}

pub(crate) fn is_nonempty(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false)
}

fn find_existing_media(dir: &Path, stem: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        if p.extension().and_then(|e| e.to_str()) == Some("part") {
            let _ = std::fs::remove_file(&p);
            continue;
        }
        let file_stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if file_stem == stem && is_nonempty(&p) {
            return Some(p);
        }
    }
    None
}

fn find_largest_media(dir: &Path, stem: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut best: Option<(u64, PathBuf)> = None;
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() || p.extension().and_then(|e| e.to_str()) == Some("part") {
            continue;
        }
        if p.file_stem().and_then(|s| s.to_str()) == Some(stem) {
            if let Ok(meta) = p.metadata() {
                if meta.len() > 0 && best.as_ref().map(|b| meta.len() > b.0).unwrap_or(true) {
                    best = Some((meta.len(), p));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

fn trim_oldest_files(dir: &Path, max_keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_file() || p.extension().and_then(|x| x.to_str()) == Some("part") {
                return None;
            }
            let mtime = p.metadata().ok()?.modified().ok()?;
            Some((mtime, p))
        })
        .collect();
    if files.len() <= max_keep {
        return;
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, old_path) in files.into_iter().skip(max_keep) {
        let _ = std::fs::remove_file(old_path);
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct LyricsResult {
    pub lyrics: String,
    pub synced_lyrics: Option<String>,
    pub source: String,
    pub cached: bool,
}

fn track_cover_path(paths: &AppPaths, track: &TrackDto) -> Option<PathBuf> {
    let cov_url = track.cover_url.as_deref()?;
    let fname = cov_url.strip_prefix("/api/covers/")?;
    let p = paths.covers_dir.join(fname);
    if is_nonempty(&p) {
        Some(p)
    } else {
        None
    }
}

pub fn sanitize_track_filename(artist: &str, title: &str, ext: &str) -> String {
    let raw = if artist.trim().is_empty() {
        title.trim().to_string()
    } else {
        format!("{} - {}", artist.trim(), title.trim())
    };
    let sanitized: String = raw
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => ' ',
            _ => c,
        })
        .collect();
    let compact = sanitized.split_whitespace().collect::<Vec<_>>().join(" ");
    let base = if compact.is_empty() { "track".to_string() } else { compact };
    let limited: String = base.chars().take(120).collect();
    format!("{}.{}", limited.trim_matches('.'), ext.trim_start_matches('.'))
}

impl MediaService {
    async fn transcode_audio_file(
        &self,
        input_path: &Path,
        dest_path: &Path,
        target_fmt: &str,
        title: &str,
        artist: &str,
        cover_path: Option<&Path>,
    ) -> Result<(), AppError> {
        if !self.paths.ffmpeg_bin.is_file() {
            return Err(AppError::internal("ffmpeg не найден"));
        }
        let tmp_out = dest_path.with_extension(format!("tmp.{target_fmt}"));
        let _ = std::fs::remove_file(&tmp_out);

        let mut cmd = Command::new(&self.paths.ffmpeg_bin);
        cmd.arg("-hide_banner")
            .arg("-loglevel")
            .arg("error")
            .arg("-y")
            .arg("-i")
            .arg(input_path);

        let has_cov = cover_path.is_some_and(is_nonempty);
        if let Some(cov) = cover_path.filter(|p| is_nonempty(p)) {
            cmd.arg("-i").arg(cov);
        }

        if has_cov {
            cmd.args(["-map", "0:a:0", "-map", "1:v:0", "-disposition:v:0", "attached_pic"]);
        } else {
            cmd.arg("-vn");
        }

        if target_fmt == "flac" {
            cmd.args(["-c:a", "flac", "-compression_level", "8"]);
        } else {
            cmd.args(["-c:a", "libmp3lame", "-b:a", "320k", "-id3v2_version", "3"]);
        }
        if has_cov {
            cmd.args(["-c:v", "mjpeg"]);
        }
        if !title.trim().is_empty() {
            cmd.arg("-metadata").arg(format!("title={}", title.trim()));
        }
        if !artist.trim().is_empty() {
            cmd.arg("-metadata").arg(format!("artist={}", artist.trim()));
        }
        cmd.arg("-metadata").arg("album=AmorikFM");
        cmd.arg(&tmp_out);

        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let child = cmd
            .spawn()
            .map_err(|e| AppError::internal(format!("Не удалось запустить ffmpeg: {e}")))?;
        let out = tokio::time::timeout(std::time::Duration::from_secs(900), child.wait_with_output())
            .await
            .map_err(|_| AppError::bad_gateway("Превышено время конвертации аудио"))??;
        if !out.status.success() || !is_nonempty(&tmp_out) {
            let _ = std::fs::remove_file(&tmp_out);
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(AppError::bad_gateway(format!("Ошибка ffmpeg: {}", err.trim())));
        }
        tokio::fs::rename(&tmp_out, dest_path).await?;
        Ok(())
    }

    pub async fn export_track_file_to_music(
        &self,
        track: &TrackDto,
        src_path: &Path,
    ) -> Result<PathBuf, AppError> {
        let export_dir = crate::config::user_music_export_dir(&self.paths);
        tokio::fs::create_dir_all(&export_dir).await?;
        let ext = src_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("mp3");
        let name = sanitize_track_filename(&track.artist, &track.title, ext);
        let dest = export_dir.join(name);
        if src_path != dest {
            tokio::fs::copy(src_path, &dest).await?;
        }
        Ok(dest)
    }

    pub async fn get_or_fetch_track_lyrics(
        &self,
        track_id: i64,
        force_refresh: bool,
    ) -> Result<LyricsResult, AppError> {
        let track = self
            .db
            .get_track(track_id)
            .await?
            .ok_or_else(|| AppError::not_found("Трек не найден"))?;

        if !force_refresh {
            if let Some((plain, synced)) = self.db.get_track_lyrics(track_id).await? {
                if plain.as_deref().is_some_and(|s| !s.trim().is_empty())
                    || synced.as_deref().is_some_and(|s| !s.trim().is_empty())
                {
                    let display = plain
                        .clone()
                        .unwrap_or_else(|| strip_lrc_timestamps(synced.as_deref().unwrap_or("")));
                    return Ok(LyricsResult {
                        lyrics: display,
                        synced_lyrics: synced,
                        source: "Кэш медиатеки".to_string(),
                        cached: true,
                    });
                }
            }
        }

        let res = self
            .lookup_external_lyrics(
                &track.title,
                &track.artist,
                track.duration_ms,
                track.source_url.as_deref(),
            )
            .await?;

        let _ = self
            .db
            .save_track_lyrics(track_id, Some(res.lyrics.clone()), res.synced_lyrics.clone())
            .await;

        Ok(res)
    }

    pub async fn lookup_external_lyrics(
        &self,
        raw_title: &str,
        raw_artist: &str,
        duration_ms: i64,
        source_url: Option<&str>,
    ) -> Result<LyricsResult, AppError> {
        let clean_title = clean_meta_for_lyrics(raw_title);
        let clean_artist = clean_meta_for_lyrics(raw_artist);
        let primary_artist = clean_artist
            .split([',', '&'])
            .next()
            .unwrap_or(&clean_artist)
            .split(" feat")
            .next()
            .unwrap_or(&clean_artist)
            .trim()
            .to_string();

        // 1) Exact match via LRCLIB
        if let Some(res) = self.fetch_lrclib_exact(&clean_title, &clean_artist, duration_ms).await {
            return Ok(res);
        }

        // 2) Structured search via LRCLIB (track_name + artist_name, then primary artist, then broad query & swapped)
        let mut search_urls = vec![
            format!(
                "https://lrclib.net/api/search?track_name={}&artist_name={}",
                urlencoding_param(&clean_title),
                urlencoding_param(&clean_artist)
            ),
        ];
        if !primary_artist.is_empty() && primary_artist != clean_artist {
            search_urls.push(format!(
                "https://lrclib.net/api/search?track_name={}&artist_name={}",
                urlencoding_param(&clean_title),
                urlencoding_param(&primary_artist)
            ));
        }
        search_urls.push(format!(
            "https://lrclib.net/api/search?q={}",
            urlencoding_param(&format!("{primary_artist} {clean_title}"))
        ));
        if clean_title.chars().count() >= 4 {
            search_urls.push(format!(
                "https://lrclib.net/api/search?q={}",
                urlencoding_param(&clean_title)
            ));
        }

        for u in search_urls {
            if let Some(res) = self.fetch_lrclib_search(&u, &clean_title, &clean_artist, duration_ms).await {
                return Ok(res);
            }
        }

        // 3) Fallback: lyrics.ovh
        for art in [&clean_artist, &primary_artist] {
            if art.trim().is_empty() || clean_title.trim().is_empty() {
                continue;
            }
            let lovh = format!(
                "https://api.lyrics.ovh/v1/{}/{}",
                urlencoding_path_seg(art),
                urlencoding_path_seg(&clean_title)
            );
            if let Ok(resp) = self
                .http
                .get(&lovh)
                .header(reqwest::header::USER_AGENT, "AmorikFM/2.1.5")
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(val) = resp.json::<Value>().await {
                        if let Some(txt) = val["lyrics"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                            return Ok(LyricsResult {
                                lyrics: txt.to_string(),
                                synced_lyrics: None,
                                source: "Lyrics.ovh".to_string(),
                                cached: false,
                            });
                        }
                    }
                }
            }
        }

        // 4) Fallback: YouTube Subtitles (manual / auto captions) for live mixes, remixes, covers & rare tracks
        let yt_url = if let Some(u) = source_url.filter(|u| is_youtube_url(u)) {
            Some(u.to_string())
        } else {
            self.search_media(&format!("{clean_artist} {clean_title}"), "youtube", 1, 2)
                .await
                .ok()
                .and_then(|v| v.into_iter().find_map(|x| x.source_url))
        };
        if let Some(u) = yt_url {
            if let Some(res) = self.fetch_youtube_vtt_lyrics(&u).await {
                return Ok(res);
            }
        }

        Err(AppError::not_found("Текст для этого трека пока не найден — вы можете вставить его вручную"))
    }

    async fn fetch_lrclib_exact(&self, title: &str, artist: &str, duration_ms: i64) -> Option<LyricsResult> {
        if title.is_empty() || artist.is_empty() {
            return None;
        }
        let mut url = format!(
            "https://lrclib.net/api/get?track_name={}&artist_name={}",
            urlencoding_param(title),
            urlencoding_param(artist)
        );
        if duration_ms > 0 {
            url.push_str(&format!("&duration={}", (duration_ms / 1000).max(1)));
        }
        let resp = self
            .http
            .get(&url)
            .header(reqwest::header::USER_AGENT, "AmorikFM/2.1.5")
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let item: Value = resp.json().await.ok()?;
        lrclib_item_to_result(&item)
    }

    async fn fetch_lrclib_search(
        &self,
        url: &str,
        want_title: &str,
        want_artist: &str,
        duration_ms: i64,
    ) -> Option<LyricsResult> {
        let resp = self
            .http
            .get(url)
            .header(reqwest::header::USER_AGENT, "AmorikFM/2.1.5")
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let list: Value = resp.json().await.ok()?;
        let arr = list.as_array()?;
        let wt = want_title.to_lowercase();
        let wa = want_artist.to_lowercase();
        let mut best: Option<(i64, &Value)> = None;
        for it in arr {
            let has_text = it["syncedLyrics"].as_str().is_some_and(|s| !s.trim().is_empty())
                || it["plainLyrics"].as_str().is_some_and(|s| !s.trim().is_empty());
            if !has_text {
                continue;
            }
            let tn = it["trackName"].as_str().unwrap_or("").to_lowercase();
            let an = it["artistName"].as_str().unwrap_or("").to_lowercase();
            let mut sc = 0i64;
            if tn == wt {
                sc += 60;
            } else if tn.contains(&wt) || wt.contains(&tn) {
                sc += 30;
            }
            if !wa.is_empty() && (an == wa || an.contains(&wa) || wa.contains(&an)) {
                sc += 45;
            }
            if it["syncedLyrics"].as_str().is_some_and(|s| !s.trim().is_empty()) {
                sc += 20;
            }
            if duration_ms > 0 {
                if let Some(d_sec) = it["duration"].as_f64() {
                    let diff = ((duration_ms as f64 / 1000.0) - d_sec).abs();
                    if diff <= 5.0 {
                        sc += 25;
                    } else if diff > 40.0 {
                        sc -= 25;
                    }
                }
            }
            if best.map(|b| sc > b.0).unwrap_or(true) {
                best = Some((sc, it));
            }
        }
        best.and_then(|(sc, it)| if sc >= 20 { lrclib_item_to_result(it) } else { None })
    }

    async fn fetch_youtube_vtt_lyrics(&self, yt_url: &str) -> Option<LyricsResult> {
        if !self.paths.ytdlp_bin.is_file() {
            return crate::native_extract::native_yt_vtt_lyrics(&self.http, yt_url).await;
        }
        let tmp_dir = std::env::temp_dir().join(format!("amorik_subs_{}", sha16(yt_url)));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        let _ = std::fs::create_dir_all(&tmp_dir);
        let tpl = tmp_dir.join("sub.%(ext)s").to_string_lossy().to_string();

        let _ = self
            .run_ytdlp(
                &[
                    "--no-playlist".to_string(),
                    "--skip-download".to_string(),
                    "--write-sub".to_string(),
                    "--write-auto-sub".to_string(),
                    "--sub-langs".to_string(),
                    "ru,en,en-US,en-GB".to_string(),
                    "--sub-format".to_string(),
                    "vtt".to_string(),
                    "-o".to_string(),
                    tpl,
                    yt_url.to_string(),
                ],
                25,
            )
            .await;

        let mut picked: Option<PathBuf> = None;
        if let Ok(rd) = std::fs::read_dir(&tmp_dir) {
            let mut candidates: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("vtt") && is_nonempty(p))
                .collect();
            candidates.sort_by_key(|p| {
                let name = p.to_string_lossy().to_lowercase();
                if name.contains(".ru.") { 0 } else if name.contains(".en.") { 1 } else { 2 }
            });
            picked = candidates.into_iter().next();
        }
        let res = picked
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|raw| vtt_to_lyrics_result(&raw));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        res
    }
}

fn clean_meta_for_lyrics(s: &str) -> String {
    static BRACKETS_RE: OnceLock<Regex> = OnceLock::new();
    let br = BRACKETS_RE.get_or_init(|| {
        Regex::new(r"(?i)(\s*[\[(][^)\]]*(official|audio|video|lyrics|visualizer|remaster|explicit|slowed|reverb|speed up|feat\.?|ft\.?)[^)\]]*[\])])").unwrap()
    });
    let stripped = br.replace_all(s, "");
    stripped
        .replace("— Topic", "")
        .replace("- Topic", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn urlencoding_param(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

fn urlencoding_path_seg(s: &str) -> String {
    urlencoding_param(s).replace('+', "%20")
}

fn lrclib_item_to_result(item: &Value) -> Option<LyricsResult> {
    let synced = item["syncedLyrics"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let plain = item["plainLyrics"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .or_else(|| synced.as_deref().map(strip_lrc_timestamps));
    let plain_str = plain?;
    Some(LyricsResult {
        lyrics: plain_str,
        synced_lyrics: synced,
        source: "LRCLIB".to_string(),
        cached: false,
    })
}

fn strip_lrc_timestamps(lrc: &str) -> String {
    static LRC_TS: OnceLock<Regex> = OnceLock::new();
    let re = LRC_TS.get_or_init(|| Regex::new(r"^\s*\[[^\]]+\]\s*").unwrap());
    lrc.lines()
        .map(|l| re.replace(l, "").trim().to_string())
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

fn format_vtt_ts_to_lrc(ts_raw: &str) -> (String, f64) {
    let s = ts_raw.trim().split_whitespace().next().unwrap_or("00:00.000").replace(',', ".");
    let parts: Vec<&str> = s.split(':').collect();
    let (mins, secs_str) = match parts.len() {
        3 => {
            let h: u64 = parts[0].parse().unwrap_or(0);
            let m: u64 = parts[1].parse().unwrap_or(0);
            (h * 60 + m, parts[2])
        }
        2 => (parts[0].parse().unwrap_or(0), parts[1]),
        _ => (0, "00.00"),
    };
    let sec_f: f64 = secs_str.parse().unwrap_or(0.0);
    let total_sec = (mins as f64) * 60.0 + sec_f;
    let sec_short = format!("{:05.2}", sec_f.clamp(0.0, 59.99));
    (format!("{mins:02}:{sec_short}"), total_sec)
}

pub(crate) fn vtt_to_lyrics_result(vtt: &str) -> Option<LyricsResult> {
    static INLINE_WORD_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_RE: OnceLock<Regex> = OnceLock::new();
    let inline_word_re = INLINE_WORD_RE
        .get_or_init(|| Regex::new(r"<(\d{1,2}:\d{2}(?::\d{2})?[.,]\d{2,3})>").unwrap());
    let tag_re = TAG_RE.get_or_init(|| Regex::new(r"<[^>]+>").unwrap());
    let mut synced_lines: Vec<String> = Vec::new();
    let mut plain_lines: Vec<String> = Vec::new();
    let mut cur_span: Option<(String, f64, String, f64)> = None;
    let mut last_end: Option<(String, f64)> = None;

    for raw_line in vtt.lines() {
        let line = raw_line.trim();
        if line.is_empty()
            || line.starts_with("WEBVTT")
            || line.starts_with("Kind:")
            || line.starts_with("Language:")
        {
            continue;
        }
        if let Some((start_raw, end_raw)) = line.split_once("-->") {
            let (s_lrc, s_sec) = format_vtt_ts_to_lrc(start_raw);
            let (e_lrc, e_sec) = format_vtt_ts_to_lrc(end_raw);
            cur_span = Some((s_lrc, s_sec, e_lrc, e_sec));
            continue;
        }
        if line.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let plain_clean = tag_re
            .replace_all(line, "")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if plain_clean.is_empty() {
            continue;
        }
        if plain_lines.last().map(|x| x == &plain_clean).unwrap_or(false) {
            continue;
        }
        if let Some((s_lrc, s_sec, e_lrc, e_sec)) = cur_span.take() {
            if let Some((prev_e_lrc, prev_e_sec)) = last_end.take() {
                if s_sec - prev_e_sec > 0.35 {
                    synced_lines.push(format!("[{prev_e_lrc}]"));
                }
            }
            let with_word_ts = inline_word_re.replace_all(line, |caps: &regex::Captures| {
                let (w_lrc, _) = format_vtt_ts_to_lrc(&caps[1]);
                format!(" <<{w_lrc}>> ")
            });
            let enh_clean = tag_re
                .replace_all(&with_word_ts, "")
                .replace("<<", "<")
                .replace(">>", ">")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let body = if enh_clean.contains('<') { enh_clean } else { plain_clean.clone() };
            synced_lines.push(format!("[{s_lrc}] {body}"));
            if e_sec > s_sec + 0.25 {
                last_end = Some((e_lrc, e_sec));
            }
        }
        plain_lines.push(plain_clean);
    }
    if let Some((prev_e_lrc, _)) = last_end {
        synced_lines.push(format!("[{prev_e_lrc}]"));
    }

    if plain_lines.is_empty() {
        return None;
    }
    Some(LyricsResult {
        lyrics: plain_lines.join("\n"),
        synced_lyrics: if synced_lines.is_empty() {
            None
        } else {
            Some(synced_lines.join("\n"))
        },
        source: "Субтитры YouTube".to_string(),
        cached: false,
    })
}

#[cfg(test)]
mod tests {
    use super::patch_ftyp_dash_header;

    #[test]
    fn patches_ftypdash_in_place_without_touching_other_brands_or_short_slices() {
        let mut dash = b"\x00\x00\x00\x18ftypdash\x00\x00\x00\x00iso6mp41".to_vec();
        patch_ftyp_dash_header(&mut dash);
        assert_eq!(&dash[4..12], b"ftypiso6");
        assert_eq!(&dash[16..], b"iso6mp41");

        let mut isom = b"\x00\x00\x00\x18ftypisom\x00\x00\x02\x00isom".to_vec();
        let orig_isom = isom.clone();
        patch_ftyp_dash_header(&mut isom);
        assert_eq!(isom, orig_isom);

        let mut short = b"\x00\x00\x00\x18ftypd".to_vec();
        let orig_short = short.clone();
        patch_ftyp_dash_header(&mut short);
        assert_eq!(short, orig_short);
    }
}
