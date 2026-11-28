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

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

const PENALTY_KEYWORDS: &[&str] = &[
    "slowed",
    "reverb",
    "nightcore",
    "sped up",
    "speed up",
    "8d",
    "karaoke",
    "reaction",
    "1 hour",
    "10 hours",
    "loop",
    "cover",
    "remix",
    "live",
    "acoustic",
    "instrumental",
    "piano",
    "guitar",
    "tutorial",
    "bass boosted",
    "minus",
    "минус",
    "караоке",
    "реакция",
    "кавер",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InspectResponse {
    pub kind: String, // "track" | "playlist"
    pub platform: String,
    pub title: String,
    pub author: String,
    pub cover_url: Option<String>,
    pub items: Vec<MediaEntry>,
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

#[derive(Clone)]
pub struct MediaService {
    paths: AppPaths,
    db: Database,
    pub http: Client,
    locks: Arc<Mutex<HashMap<String, Arc<Mutex<()>>>>>,
    stream_cache: Arc<Mutex<HashMap<String, RemoteStreamInfo>>>,
}

impl MediaService {
    pub fn new(paths: AppPaths, db: Database) -> Self {
        let http = Client::builder()
            .user_agent(UA)
            .timeout(std::time::Duration::from_secs(60))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            paths,
            db,
            http,
            locks: Arc::new(Mutex::new(HashMap::new())),
            stream_cache: Arc::new(Mutex::new(HashMap::new())),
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
            async move {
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
            if seen.insert(key) {
                deduped.push(item);
            }
        }
        Ok(deduped)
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
        if kind.starts_with("yandex_") {
            return self.inspect_yandex_url(clean, kind).await;
        }

        if let Some(direct) = self.try_inspect_direct_audio(clean).await {
            return Ok(direct);
        }

        let is_single_hint = kind == "youtube_track" || kind == "soundcloud_track";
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
                            return Ok(InspectResponse {
                                kind: "playlist".to_string(),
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
        };
        Some(InspectResponse {
            kind: "track".to_string(),
            platform: "web".to_string(),
            title,
            author: artist,
            cover_url: None,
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
        };
        Some(InspectResponse {
            kind: "track".to_string(),
            platform: "web".to_string(),
            title,
            author: artist,
            cover_url,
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
        };
        Some(InspectResponse {
            kind: "track".to_string(),
            platform: "web".to_string(),
            title,
            author: artist,
            cover_url: None,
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

        Ok(InspectResponse {
            kind: "playlist".to_string(),
            platform: "spotify_import".to_string(),
            title: pl_title,
            author: pl_author,
            cover_url: cover,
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
                    kind: "playlist".to_string(),
                    platform: "yandex_import".to_string(),
                    title,
                    author,
                    cover_url: cover,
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
        let yt_query = format!("{artist} - {title}").trim_matches(|c| c == ' ' || c == '-').to_string();
        let mut best: Option<MediaEntry> = None;
        let mut best_score = -9999.0f64;

        if let Ok(candidates) = self.search_media(&yt_query, "youtube", 1, 4).await {
            for cand in candidates {
                let s = score_candidate(artist, title, expected_ms, &cand);
                if s > best_score {
                    best_score = s;
                    best = Some(cand);
                }
            }
        }

        if best.is_some() && best_score >= 70.0 {
            return Ok(best);
        }

        let sc_query = format!("{artist} {title}").trim().to_string();
        if let Ok(sc_candidates) = self.search_media(&sc_query, "soundcloud", 1, 4).await {
            for cand in sc_candidates {
                let s = score_candidate(artist, title, expected_ms, &cand);
                if s > best_score {
                    best_score = s;
                    best = Some(cand);
                }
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
        self.paths.ensure_dirs()?;
        let lock = self.get_lock(&format!("track:{track_id}")).await;
        let _guard = lock.lock().await;

        let track = self
            .db
            .get_track(track_id)
            .await?
            .ok_or_else(|| AppError::not_found("Трек не найден"))?;
        if track.is_cached && track.audio_file.is_some() {
            return Ok(track);
        }

        let mut source_url = track.source_url.clone();
        if source_url.as_deref().unwrap_or("").is_empty() {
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
        let stem = format!("tr_{track_id}");
        if let Some(existing) = find_existing_media(&self.paths.audio_dir, &stem) {
            let mime = mime_for_path(&existing).to_string();
            let fname = existing.file_name().unwrap().to_string_lossy().to_string();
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
                .await?;
            return updated.ok_or_else(|| AppError::internal("Не удалось обновить трек"));
        }

        let (saved, new_duration) = match self
            .download_audio_from_url(&stem, &url_str, track.duration_ms <= 0)
            .await
        {
            Ok(res) => res,
            Err(first_err) => {
                let alt_query = format!("{} - {}", track.artist, track.title)
                    .trim()
                    .trim_start_matches('-')
                    .trim()
                    .to_string();
                let alt_opt = self
                    .search_media(&alt_query, "youtube", 1, 6)
                    .await
                    .ok()
                    .and_then(|cands| {
                        cands
                            .into_iter()
                            .filter(|c| c.source_url.as_deref() != Some(url_str.as_str()))
                            .max_by(|a, b| {
                                score_candidate(&track.artist, &track.title, track.duration_ms, a)
                                    .total_cmp(&score_candidate(
                                        &track.artist,
                                        &track.title,
                                        track.duration_ms,
                                        b,
                                    ))
                            })
                    });
                let Some(alt) = alt_opt else {
                    return Err(first_err);
                };
                let Some(alt_url) = alt.source_url.clone() else {
                    return Err(first_err);
                };
                let res = self
                    .download_audio_from_url(&stem, &alt_url, track.duration_ms <= 0)
                    .await
                    .map_err(|_| first_err)?;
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
                        None,
                        None,
                        if track.duration_ms <= 0 && alt.duration_ms > 0 {
                            Some(alt.duration_ms)
                        } else {
                            None
                        },
                    )
                    .await;
                let _ = self.db.set_track_source_type(track_id, alt.platform).await;
                res
            }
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
            .await?;
        updated.ok_or_else(|| AppError::internal("Трек исчез после сохранения"))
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

        let out_tpl = self.paths.audio_dir.join(format!("{stem}.%(ext)s"));
        let raw = self
            .run_ytdlp(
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
                180,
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

        let fmt = if data_saver {
            "bestaudio[abr<=128][protocol^=http]/bestaudio[ext=m4a][protocol^=http]/bestaudio[protocol^=http]/bestaudio"
        } else {
            "bestaudio[ext=m4a][protocol^=http]/bestaudio[ext=mp3][protocol^=http]/bestaudio[protocol^=http]/bestaudio"
        };

        let raw = self
            .run_ytdlp(
                &[
                    "--dump-single-json".to_string(),
                    "--no-playlist".to_string(),
                    "-f".to_string(),
                    fmt.to_string(),
                    source_url.to_string(),
                ],
                45,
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
    ) -> Result<StreamTarget, AppError> {
        self.extract_audio_remote(source_url, data_saver).await
    }

    async fn download_direct_fast(&self, info: &RemoteStreamInfo, dest_path: &Path) -> Result<(), AppError> {
        let mut req = self.http.get(&info.url).header("Range", "bytes=0-65535");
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
        let first_bytes = first.bytes().await?;

        let tmp = dest_path.with_extension("part");
        if status.as_u16() == 206 {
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
                if total <= 20 * 1024 * 1024 {
                    // Parallel 4-chunk Range fetch for full speed bypassing single-stream throttle
                    let remaining_start = first_len;
                    let remaining = total - remaining_start;
                    let workers = 4u64;
                    let chunk_sz = (remaining + workers - 1) / workers;
                    let mut handles = Vec::new();
                    for idx in 0..workers {
                        let s = remaining_start + idx * chunk_sz;
                        if s >= total {
                            break;
                        }
                        let e = (s + chunk_sz - 1).min(total - 1);
                        let client = self.http.clone();
                        let url = info.url.clone();
                        let hdrs = info.headers.clone();
                        handles.push(tokio::spawn(async move {
                            let mut r = client.get(&url).header("Range", format!("bytes={s}-{e}"));
                            for (k, v) in &hdrs {
                                r = r.header(k, v);
                            }
                            let resp = r.send().await?;
                            if !resp.status().is_success() {
                                return Err(AppError::bad_gateway(format!("Range HTTP {}", resp.status())));
                            }
                            let b = resp.bytes().await?;
                            Ok::<Vec<u8>, AppError>(b.to_vec())
                        }));
                    }
                    let mut full = Vec::with_capacity(total as usize);
                    full.extend_from_slice(&first_bytes);
                    for h in handles {
                        let part = h.await.map_err(|e| AppError::internal(e.to_string()))??;
                        full.extend_from_slice(&part);
                    }
                    tokio::fs::write(&tmp, &full).await?;
                    tokio::fs::rename(&tmp, dest_path).await?;
                    return Ok(());
                }
            }
        }

        // Single non-range fallback if CDN ignored Range or returned 200
        if status.as_u16() == 200 {
            tokio::fs::write(&tmp, &first_bytes).await?;
            tokio::fs::rename(&tmp, dest_path).await?;
            return Ok(());
        }
        Err(AppError::bad_gateway("Range fallback to yt-dlp"))
    }

    /// Resolve audio for playback: local file if cached or auto_download, otherwise instant Range proxy.
    pub async fn resolve_track_audio_stream(
        &self,
        track_id: i64,
        auto_download: bool,
        data_saver: bool,
    ) -> Result<StreamTarget, AppError> {
        let mut track = self
            .db
            .get_track(track_id)
            .await?
            .ok_or_else(|| AppError::not_found("Трек не найден"))?;

        if track.is_cached {
            if let Some(af) = track.audio_file {
                let p = self.paths.audio_dir.join(af);
                if is_nonempty(&p) {
                    let mime = track
                        .audio_mime
                        .unwrap_or_else(|| mime_for_path(&p).to_string());
                    return Ok(StreamTarget::File(p, mime));
                }
            }
        }

        if auto_download {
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

        if track.source_url.as_deref().unwrap_or("").is_empty() {
            let matched = self
                .resolve_best_match(&track.artist, &track.title, track.duration_ms)
                .await?
                .ok_or_else(|| AppError::bad_gateway("Не удалось подобрать аудиоисточник"))?;
            let cover_name = if track.cover_url.is_none() {
                self.download_cover_hashed(matched.thumbnail.as_deref()).await
            } else {
                None
            };
            self.db
                .update_track_media(
                    track_id,
                    matched.source_url.clone(),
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
            track.source_url = matched.source_url;
        }

        let source_url = track
            .source_url
            .ok_or_else(|| AppError::bad_gateway("Источник трека пуст"))?;
        self.extract_audio_remote(&source_url, data_saver).await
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
        let mut guard = self.stream_cache.lock().await;
        guard.remove(key);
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

        let out_tpl = self.paths.preview_dir.join(format!("{stem}.%(ext)s"));
        self.run_ytdlp(
            &[
                "--no-playlist".to_string(),
                "-f".to_string(),
                "bestaudio[ext=m4a]/bestaudio[ext=mp3]/bestaudio[ext=webm]/bestaudio".to_string(),
                "--output".to_string(),
                out_tpl.to_string_lossy().to_string(),
                source_url.to_string(),
            ],
            120,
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
        let raw = self
            .run_ytdlp(
                &[
                    "--dump-single-json".to_string(),
                    "--no-playlist".to_string(),
                    source_url.to_string(),
                ],
                45,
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
        let is_full_video = width > height && width >= 480 && !is_topic;

        // Extract and cache a direct progressive MP4/WebM video stream URL from the same probe
        if let Some(vid_stream) = pick_best_video_stream(&data) {
            self.put_cached_remote(format!("video:{source_url}"), vid_stream)
                .await;
        }

        Ok((width > 0 && height > 0, is_full_video, width, height))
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
        let raw = self
            .run_ytdlp(
                &[
                    "--dump-single-json".to_string(),
                    "--no-playlist".to_string(),
                    "-f".to_string(),
                    "bestvideo[height<=720][ext=mp4][protocol^=http]/best[height<=720][ext=mp4][protocol^=http]/bestvideo[height<=720][protocol^=http]".to_string(),
                    source_url.to_string(),
                ],
                45,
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

        let Some(url) = track.source_url.as_deref().filter(|u| is_youtube_url(u)) else {
            return Ok(VideoInfoResponse {
                has_video: false,
                is_full_video: false,
                is_video_cached: false,
                video_url: None,
                width: 0,
                height: 0,
            });
        };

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

        if track.has_video == Some(false) && !force {
            return Ok(VideoInfoResponse {
                has_video: true,
                is_full_video: false,
                is_video_cached: false,
                video_url: None,
                width: 1080,
                height: 1080,
            });
        }

        // If already known true AND we have direct URL cached, return immediately
        if track.has_video == Some(true)
            && self.get_cached_remote(&format!("video:{url}")).await.is_some()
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

        let (has_v, is_full, w, h) = self.probe_youtube_video(url).await?;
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

        let track = self
            .db
            .get_track(track_id)
            .await?
            .ok_or_else(|| AppError::not_found("Трек не найден"))?;
        let url = track
            .source_url
            .filter(|u| is_youtube_url(u))
            .ok_or_else(|| AppError::not_found("Видео доступно только для треков с YouTube"))?;

        if let Some(cached) = self.get_cached_remote(&format!("video:{url}")).await {
            return Ok(StreamTarget::Remote(cached));
        }

        let raw = self
            .run_ytdlp(
                &[
                    "--dump-single-json".to_string(),
                    "--no-playlist".to_string(),
                    "-f".to_string(),
                    "bestvideo[height<=720][ext=mp4][protocol^=http]/best[height<=720][ext=mp4][protocol^=http]/bestvideo[height<=720][protocol^=http]".to_string(),
                    url.clone(),
                ],
                45,
            )
            .await?;
        let data: Value = serde_json::from_str(&raw)?;
        if let Some(stream) = pick_best_video_stream(&data)
            .or_else(|| {
                data["url"].as_str().map(|u| RemoteStreamInfo {
                    url: u.to_string(),
                    mime: mime_for_video_ext(data["ext"].as_str().unwrap_or("mp4")).to_string(),
                    headers: extract_http_headers(&data),
                    expires_at: chrono::Utc::now() + chrono::Duration::hours(2),
                })
            })
        {
            self.put_cached_remote(format!("video:{url}"), stream.clone()).await;
            return Ok(StreamTarget::Remote(stream));
        }

        let saved = self.download_video_stem(&url, &stem).await?;
        Ok(StreamTarget::File(saved.clone(), mime_for_video(&saved).to_string()))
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
        let url = track
            .source_url
            .filter(|u| is_youtube_url(u))
            .ok_or_else(|| AppError::not_found("Видео доступно только для треков с YouTube"))?;

        let stem = format!("vid_tr_{track_id}");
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
        let out_tpl = self.paths.video_dir.join(format!("{stem}.%(ext)s"));
        self.run_ytdlp(
            &[
                "--no-playlist".to_string(),
                "-f".to_string(),
                "bestvideo[height<=720][ext=mp4]/best[height<=720][ext=mp4]/bestvideo[height<=720]".to_string(),
                "--output".to_string(),
                out_tpl.to_string_lossy().to_string(),
                source_url.to_string(),
            ],
            180,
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
    })
}

pub fn is_youtube_url(url: &str) -> bool {
    let low = url.to_lowercase();
    low.contains("youtube.com") || low.contains("youtu.be")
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

fn split_artist_title(raw_title: &str, raw_uploader: &str, platform: &str) -> (String, String) {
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
    let mut score = 0.0;
    let expected_text = format!("{artist} {title}").to_lowercase();
    let cand_title = entry.source_title.to_lowercase();
    let cand_uploader = entry.uploader.to_lowercase();
    let cand_desc = entry.description.to_lowercase();
    let cand_all = format!("{cand_title} {cand_uploader}");

    if expected_ms > 0 && entry.duration_ms > 0 {
        let diff_s = (expected_ms - entry.duration_ms).abs() as f64 / 1000.0;
        if diff_s <= 3.0 {
            score += 65.0;
        } else if diff_s <= 8.0 {
            score += 45.0;
        } else if diff_s <= 15.0 {
            score += 20.0;
        } else if diff_s <= 30.0 {
            score -= 10.0;
        } else if diff_s <= 75.0 {
            score -= 55.0;
        } else {
            score -= 140.0;
        }
    }

    if cand_uploader.ends_with("- topic") || cand_desc.contains("provided to youtube") {
        score += 35.0;
    }
    if cand_title.contains("official audio") || cand_title.contains("(audio)") {
        score += 12.0;
    }

    let exp_tokens = tokenize(&expected_text);
    let cand_tokens = tokenize(&cand_all);
    if !exp_tokens.is_empty() {
        let overlap = exp_tokens.intersection(&cand_tokens).count() as f64 / exp_tokens.len() as f64;
        score += overlap * 40.0;
    }

    for kw in PENALTY_KEYWORDS {
        if cand_title.contains(kw) && !expected_text.contains(kw) {
            score -= 55.0;
        }
    }
    score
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
            format!("{} music", seed_artists[idx])
        }
        "indie" => {
            let q = ["indie rock post punk", "sadsvit молчат дома инди", "alternative indie 2025", "dream pop bedroom pop"];
            q[(page - 1) % q.len()].to_string()
        }
        "phonk" => {
            let q = ["phonk drift house", "electronic bass night drive", "hyperpop glitchcore", "synthwave darkwave"];
            q[(page - 1) % q.len()].to_string()
        }
        "anime" => {
            let q = ["anime opening ost official", "j-rock sawano hiroyuki", "japanese anime ending song", "vocaloid rock"];
            q[(page - 1) % q.len()].to_string()
        }
        "rus" => {
            let q = ["новая русская музыка 2026", "русский рок поп хиты", "дора zhanulka монеточка", "русский андеграунд инди"];
            q[(page - 1) % q.len()].to_string()
        }
        "lofi" => {
            let q = ["lofi chill beats", "ambient instrumental OST", "late night chillhop", "piano calm soundtrack"];
            q[(page - 1) % q.len()].to_string()
        }
        _ => {
            let q = [
                "trending music hits 2026",
                "top soundcloud underground music",
                "popular indie pop rock tracks",
                "new music official audio",
            ];
            q[(page - 1) % q.len()].to_string()
        }
    }
}

fn clean_nbsp(s: &str) -> String {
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
        "mp3" => "audio/mpeg",
        "webm" => "audio/webm",
        "opus" | "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        _ => "application/octet-stream",
    }
}

fn ext_for_mime(mime: &str) -> &'static str {
    let low = mime.to_lowercase();
    if low.contains("mpeg") || low.contains("mp3") {
        "mp3"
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
            score += 150;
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

fn is_nonempty(path: &Path) -> bool {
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
