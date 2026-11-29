use axum::body::Body;
use axum::extract::{Multipart, Path as AxumPath, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use std::io::SeekFrom;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::Semaphore;
use tokio_util::io::ReaderStream;
use uuid::Uuid;

use crate::config::{set_windows_autostart, user_music_export_dir, CustomColors};
use crate::db::{BulkTrackInsert, ProfileSnapshot, TrackDto};
use crate::error::AppError;
use crate::media::{classify_url, mime_for_path, parse_import_text, sanitize_track_filename, sha16, MediaEntry, StreamTarget};
use crate::AppState;

pub fn api_router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/covers/{filename}", get(get_cover))
        // Playlists
        .route("/api/playlists", get(list_playlists).post(create_playlist))
        .route(
            "/api/playlists/{id}",
            get(get_playlist).patch(update_playlist).delete(delete_playlist),
        )
        .route("/api/playlists/{id}/cover", post(upload_playlist_cover))
        .route("/api/playlists/{id}/tracks", post(add_track_to_playlist))
        .route(
            "/api/playlists/{id}/tracks/{track_id}",
            delete(remove_track_from_playlist),
        )
        .route("/api/playlists/{id}/reorder", put(reorder_playlist))
        .route("/api/playlists/{id}/cache-all", post(cache_playlist))
        .route("/api/playlists/{id}/recommendations", get(playlist_recommendations))
        .route("/api/jobs/{job_id}", get(get_job))
        // Tracks
        .route("/api/tracks", get(list_tracks))
        .route("/api/tracks/upload", post(upload_track))
        .route("/api/tracks/{id}", get(get_track).patch(update_track).delete(delete_track))
        .route("/api/tracks/{id}/like", post(toggle_like))
        .route("/api/tracks/{id}/play", post(record_play))
        .route("/api/tracks/{id}/listen", post(record_listen))
        .route("/api/stats", get(get_stats))
        .route("/api/stats/reset", post(reset_stats))
        .route("/api/tracks/{id}/prepare", post(prepare_track_stream))
        .route("/api/tracks/{id}/cache", post(cache_track))
        .route("/api/tracks/{id}/download-file", get(download_track_file))
        .route("/api/tracks/{id}/export-music", post(export_track_music))
        .route("/api/tracks/{id}/lyrics", get(get_track_lyrics).post(save_track_lyrics))
        .route(
            "/api/tracks/{id}/cache-video",
            post(cache_track_video).delete(delete_track_video_cache),
        )
        .route("/api/tracks/{id}/loudness", get(get_track_loudness))
        .route("/api/tracks/{id}/source", post(switch_track_source))
        .route("/api/tracks/{id}/ios-media", get(ios_track_media))
        .route("/api/tracks/{id}/hls.m3u8", get(ios_track_hls))
        .route("/api/tracks/{id}/stream", get(stream_track))
        .route("/api/tracks/{id}/video-info", get(get_track_video_info))
        .route("/api/tracks/{id}/video", get(stream_track_video))
        // Discovery & External Media
        .route("/api/media/search", get(search_media))
        .route("/api/media/albums", get(search_albums))
        .route("/api/media/feed", get(discovery_feed))
        // Share / Deep links & Native Taskbar Bridge
        .route("/api/share", post(create_share))
        .route("/api/share/{token}", get(get_share))
        .route("/api/share/decode-qr", post(decode_qr_image))
        .route("/api/native/playback-state", post(update_native_playback_state))
        .route("/api/native/pending-link", get(take_pending_deep_link))
        .route("/api/media/lyrics", get(get_external_lyrics))
        .route("/api/media/inspect", post(inspect_url))
        .route("/api/media/import-url", post(import_url))
        .route("/api/media/import-text", post(import_text))
        .route("/api/media/preview", get(preview_media))
        .route("/api/media/ios-media-external", get(ios_external_media))
        .route("/api/media/hls-external.m3u8", get(ios_external_hls))
        .route("/api/media/stream-external", get(stream_external_media))
        .route("/api/media/video-info-external", get(video_info_external_media))
        .route("/api/media/video-external", get(video_external_media))
        .route("/api/media/cover-proxy", get(cover_proxy))
        // Portable Profile Export / Import (.json)
        .route("/api/profile/export", get(export_profile))
        .route("/api/profile/import", post(import_profile))
        // Settings, Updates & Repair
        .route("/api/settings", get(get_settings).put(update_settings))
        .route(
            "/api/settings/background",
            post(upload_custom_bg).delete(delete_custom_bg),
        )
        .route("/api/settings/clear-video-cache", post(clear_video_cache))
        .route("/api/app/update-check", get(check_app_update))
        .route("/api/app/update-install", post(install_app_update))
        .route("/api/app/repair-covers", post(repair_covers_endpoint))
        .route("/api/app/open-music-folder", post(open_music_folder))
}

// ---------------------------------------------------------------------------
// Payloads
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct PlaylistCreate {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default = "default_author")]
    author: String,
    #[serde(default = "default_playlist_kind")]
    kind: String,
    release_year: Option<String>,
}
fn default_author() -> String {
    "Вы".to_string()
}
fn default_playlist_kind() -> String {
    "playlist".to_string()
}

#[derive(Deserialize)]
struct PlaylistUpdate {
    name: Option<String>,
    description: Option<String>,
    kind: Option<String>,
    author: Option<String>,
}

#[derive(Deserialize)]
struct PlaylistReorder {
    track_ids: Vec<i64>,
}

#[derive(Deserialize)]
struct AddTrackPayload {
    track_id: Option<i64>,
    platform: Option<String>,
    source_url: Option<String>,
    source_id: Option<String>,
    source_title: Option<String>,
    title: Option<String>,
    artist: Option<String>,
    #[serde(default)]
    duration_ms: i64,
    thumbnail: Option<String>,
    spotify_id: Option<String>,
    auto_cache: Option<bool>,
}

#[derive(Deserialize)]
struct TrackUpdate {
    title: Option<String>,
    artist: Option<String>,
}

#[derive(Deserialize)]
struct LikePayload {
    liked: Option<bool>,
}

#[derive(Deserialize)]
struct SwitchSourcePayload {
    platform: String,
    source_url: String,
    source_id: Option<String>,
    source_title: Option<String>,
    duration_ms: Option<i64>,
    thumbnail: Option<String>,
    #[serde(default)]
    update_metadata: bool,
}

#[derive(Deserialize)]
struct TracksQuery {
    #[serde(default)]
    liked: bool,
    #[serde(default)]
    q: String,
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
    #[serde(default = "default_all")]
    platform: String,
    #[serde(default = "default_one")]
    page: usize,
    #[serde(default = "default_ten")]
    limit: usize,
}
fn default_all() -> String {
    "all".to_string()
}
fn default_one() -> usize {
    1
}
fn default_ten() -> usize {
    10
}

#[derive(Deserialize)]
struct FeedQuery {
    #[serde(default = "default_for_you")]
    category: String,
    #[serde(default = "default_all")]
    platform: String,
    #[serde(default = "default_one")]
    page: usize,
    #[serde(default)]
    seeds: String,
}
fn default_for_you() -> String {
    "for_you".to_string()
}

#[derive(Deserialize)]
struct InspectPayload {
    url: String,
}

#[derive(Deserialize)]
struct ImportUrlPayload {
    url: String,
    playlist_id: Option<i64>,
    new_playlist_name: Option<String>,
    auto_cache: Option<bool>,
    #[serde(default)]
    async_job: bool,
}

#[derive(Deserialize)]
struct ImportTextPayload {
    text: String,
    playlist_id: Option<i64>,
    new_playlist_name: Option<String>,
    #[serde(default)]
    async_job: bool,
}

#[derive(Deserialize)]
struct TrackVideoQuery {
    #[serde(default, deserialize_with = "deserialize_flexible_bool")]
    force: bool,
}

#[derive(Deserialize)]
struct UrlOnlyQuery {
    url: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    artist: String,
    #[serde(default, deserialize_with = "deserialize_flexible_bool")]
    recover: bool,
}

#[derive(Deserialize)]
struct ProfileExportQuery {
    #[serde(default = "default_true")]
    include_theme: bool,
}
fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
struct ExternalVideoQuery {
    url: String,
    #[serde(default, deserialize_with = "deserialize_flexible_bool")]
    force: bool,
}

#[derive(Deserialize)]
struct UpdateSettingsPayload {
    auto_download: Option<bool>,
    data_saver: Option<bool>,
    video_bg_mode: Option<String>,
    glass_blur: Option<bool>,
    perf_mode: Option<bool>,
    theme: Option<String>,
    surface_style: Option<String>,
    custom_colors: Option<CustomColors>,
    autostart: Option<bool>,
    minimize_to_tray: Option<bool>,
    download_format: Option<String>,
    export_to_music: Option<bool>,
    auto_cache_frequent: Option<bool>,
    loudness_normalization: Option<bool>,
    auto_download_video: Option<bool>,
}

fn deserialize_flexible_bool<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum BoolOrStr {
        B(bool),
        S(String),
        I(i64),
    }
    match BoolOrStr::deserialize(deserializer)? {
        BoolOrStr::B(b) => Ok(b),
        BoolOrStr::I(i) => Ok(i != 0),
        BoolOrStr::S(s) => {
            let clean = s.trim().to_lowercase();
            Ok(matches!(clean.as_str(), "1" | "true" | "yes" | "on"))
        }
    }
}

#[derive(Deserialize, Default)]
struct TrackStreamQuery {
    #[serde(default, deserialize_with = "deserialize_flexible_bool")]
    recover: bool,
}

#[derive(Deserialize, Default)]
struct CacheTrackPayload {
    format: Option<String>,
    export_music: Option<bool>,
}

#[derive(Deserialize, Default)]
struct LyricsQuery {
    #[serde(default, deserialize_with = "deserialize_flexible_bool")]
    refresh: bool,
}

#[derive(Deserialize)]
struct ExternalLyricsQuery {
    title: String,
    #[serde(default)]
    artist: String,
    #[serde(default)]
    duration_ms: i64,
    source_url: Option<String>,
}

#[derive(Deserialize)]
struct SaveLyricsPayload {
    lyrics: Option<String>,
    synced_lyrics: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BatchJob {
    pub job_id: String,
    pub job_type: String,
    pub label: String,
    pub total: usize,
    pub completed: usize,
    pub failed: usize,
    pub percent: u8,
    pub status_text: String,
    pub current_track: Option<String>,
    pub playlist_id: Option<i64>,
    pub follow_up_job_id: Option<String>,
    pub error: Option<String>,
    pub errors: Vec<Value>,
    pub done: bool,
}

// ---------------------------------------------------------------------------
// Range Streaming (Local File + Fast Direct CDN Range Proxy)
// ---------------------------------------------------------------------------

async fn stream_target(
    state: &Arc<AppState>,
    headers: &HeaderMap,
    target: StreamTarget,
) -> Result<Response, AppError> {
    match target {
        StreamTarget::File(path, mime) => stream_file_range(headers, &path, &mime).await,
        StreamTarget::Remote(info) => {
            let client = &state.media.stream_http;
            let raw_range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
            // Window open-ended Range requests on googlevideo to quick initial 2 MB then 6 MB slices for fast mobile start & seek
            let windowed_range: Option<String> = if info.url.contains("googlevideo.com") {
                if let Some(rv) = raw_range.filter(|r| r.starts_with("bytes=") && r.trim().ends_with('-')) {
                    if let Ok(start) = rv.trim().trim_start_matches("bytes=").trim_end_matches('-').parse::<u64>() {
                        let win_bytes = if start == 0 { 2 * 1024 * 1024 } else { 6 * 1024 * 1024 };
                        Some(format!("bytes={}-{}", start, start + win_bytes - 1))
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };

            let mut req = client.get(&info.url);
            for (k, v) in &info.headers {
                req = req.header(k, v);
            }
            if let Some(ref wr) = windowed_range {
                req = req.header(header::RANGE, wr);
            } else if let Some(range) = headers.get(header::RANGE) {
                req = req.header(header::RANGE, range);
            }
            let mut resp = req.send().await?;
            if windowed_range.is_some() && resp.status() == StatusCode::RANGE_NOT_SATISFIABLE {
                let mut retry = client.get(&info.url);
                for (k, v) in &info.headers {
                    retry = retry.header(k, v);
                }
                if let Some(range) = headers.get(header::RANGE) {
                    retry = retry.header(header::RANGE, range);
                }
                resp = retry.send().await?;
            }
            let status = StatusCode::from_u16(resp.status().as_u16())
                .unwrap_or(StatusCode::OK);
            let is_mp4 = info.mime.starts_with("audio/mp4");
            let starts_at_zero = status == StatusCode::OK
                || resp
                    .headers()
                    .get(header::CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                    .map(|cr| cr.trim().starts_with("bytes 0-"))
                    .unwrap_or(false);
            let mut builder = Response::builder()
                .status(status)
                .header(header::CONTENT_TYPE, info.mime)
                .header(header::ACCEPT_RANGES, "bytes")
                .header(header::CACHE_CONTROL, "no-cache");

            if let Some(cl) = resp.headers().get(header::CONTENT_LENGTH) {
                builder = builder.header(header::CONTENT_LENGTH, cl);
            }
            if let Some(cr) = resp.headers().get(header::CONTENT_RANGE) {
                builder = builder.header(header::CONTENT_RANGE, cr);
            }
            let body = if is_mp4 && starts_at_zero {
                let (reader, mut writer) = tokio::io::duplex(64 * 1024);
                tokio::spawn(async move {
                    let mut patched = false;
                    let mut head_buf: Vec<u8> = Vec::with_capacity(16);
                    while let Ok(Some(chunk)) = resp.chunk().await {
                        if !patched {
                            head_buf.extend_from_slice(&chunk);
                            if head_buf.len() < 12 {
                                continue;
                            }
                            crate::media::patch_ftyp_dash_header(&mut head_buf);
                            patched = true;
                            if writer.write_all(&head_buf).await.is_err() {
                                return;
                            }
                            head_buf.clear();
                        } else if writer.write_all(&chunk).await.is_err() {
                            return;
                        }
                    }
                    if !head_buf.is_empty() {
                        crate::media::patch_ftyp_dash_header(&mut head_buf);
                        let _ = writer.write_all(&head_buf).await;
                    }
                    let _ = writer.shutdown().await;
                });
                Body::from_stream(ReaderStream::with_capacity(reader, 64 * 1024))
            } else {
                Body::from_stream(resp.bytes_stream())
            };
            Ok(builder.body(body).unwrap())
        }
    }
}

async fn open_file_slice_body(
    mut file: tokio::fs::File,
    file_size: u64,
    start: u64,
    len: u64,
    mime_type: &str,
) -> Result<Body, AppError> {
    if mime_type.starts_with("audio/mp4") && start < 12 && file_size >= 12 {
        let mut head = [0u8; 12];
        file.seek(SeekFrom::Start(0)).await?;
        if file.read_exact(&mut head).await.is_ok() && &head[4..12] == b"ftypdash" {
            crate::media::patch_ftyp_dash_header(&mut head);
            let prefix_end = (start + len).min(12) as usize;
            let prefix = head[start as usize..prefix_end].to_vec();
            let rem_start = prefix_end as u64;
            let rem_len = len.saturating_sub(prefix.len() as u64);
            file.seek(SeekFrom::Start(rem_start)).await?;
            let (reader, mut writer) = tokio::io::duplex(64 * 1024);
            tokio::spawn(async move {
                if writer.write_all(&prefix).await.is_err() {
                    return;
                }
                if rem_len > 0 {
                    let mut limited = file.take(rem_len);
                    if tokio::io::copy(&mut limited, &mut writer).await.is_err() {
                        return;
                    }
                }
                let _ = writer.shutdown().await;
            });
            return Ok(Body::from_stream(ReaderStream::with_capacity(reader, 64 * 1024)));
        }
    }
    file.seek(SeekFrom::Start(start)).await?;
    let limited = file.take(len);
    Ok(Body::from_stream(ReaderStream::with_capacity(limited, 64 * 1024)))
}

async fn stream_file_range(
    headers: &HeaderMap,
    file_path: &PathBuf,
    mime_type: &str,
) -> Result<Response, AppError> {
    let meta = tokio::fs::metadata(file_path)
        .await
        .map_err(|_| AppError::not_found("Файл не найден"))?;
    if !meta.is_file() {
        return Err(AppError::not_found("Файл не найден"));
    }
    let file_size = meta.len();
    let range_header = headers.get(header::RANGE).and_then(|v| v.to_str().ok());

    if let Some(range_val) = range_header.filter(|r| r.starts_with("bytes=")) {
        let spec = range_val
            .trim_start_matches("bytes=")
            .split(',')
            .next()
            .unwrap_or("")
            .trim();
        let (start_s, end_s) = spec.split_once('-').unwrap_or(("", ""));
        let (start, end) = if start_s.is_empty() {
            let suffix: u64 = end_s
                .parse()
                .map_err(|_| AppError::bad_request("Некорректный Range"))?;
            let s = file_size.saturating_sub(suffix);
            (s, file_size.saturating_sub(1))
        } else {
            let s: u64 = start_s
                .parse()
                .map_err(|_| AppError::bad_request("Некорректный Range"))?;
            let e: u64 = if end_s.is_empty() {
                file_size.saturating_sub(1)
            } else {
                end_s
                    .parse()
                    .map_err(|_| AppError::bad_request("Некорректный Range"))?
            };
            (s, e)
        };

        if file_size == 0 || start >= file_size || end < start {
            return Ok(Response::builder()
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{file_size}"))
                .body(Body::empty())
                .unwrap());
        }

        let end = end.min(file_size - 1);
        let len = end - start + 1;
        let file = tokio::fs::File::open(file_path).await?;
        let body = open_file_slice_body(file, file_size, start, len, mime_type).await?;

        return Ok(Response::builder()
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_TYPE, mime_type)
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CONTENT_LENGTH, len.to_string())
            .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{file_size}"))
            .header(header::CACHE_CONTROL, "no-cache")
            .body(body)
            .unwrap());
    }

    let file = tokio::fs::File::open(file_path).await?;
    let body = open_file_slice_body(file, file_size, 0, file_size, mime_type).await?;
    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime_type)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, file_size.to_string())
        .body(body)
        .unwrap())
}

// ---------------------------------------------------------------------------
// Core Endpoints
// ---------------------------------------------------------------------------

async fn health(State(state): State<Arc<AppState>>) -> Result<Json<Value>, AppError> {
    let tracks = state.db.list_tracks(false, String::new()).await?;
    let cached_count = tracks.iter().filter(|t| t.is_cached).count();
    Ok(Json(json!({
        "ok": true,
        "app": "AmorikFM",
        "version": crate::config::APP_VERSION,
        "ytdlp": state.paths.ytdlp_bin.is_file() || cfg!(target_os = "ios"),
        "ffmpeg": state.paths.ffmpeg_bin.is_file(),
        "track_count": tracks.len(),
        "cached_count": cached_count
    })))
}

async fn get_cover(
    State(state): State<Arc<AppState>>,
    AxumPath(filename): AxumPath<String>,
) -> Result<Response, AppError> {
    let safe = PathBuf::from(&filename)
        .file_name()
        .ok_or_else(|| AppError::bad_request("Некорректное имя файла"))?
        .to_os_string();
    let path = state.paths.covers_dir.join(safe);
    if !path.is_file() {
        return Err(AppError::not_found("Обложка не найдена"));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("jpg")
        .to_lowercase();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "webp" => "image/webp",
        _ => "image/jpeg",
    };
    let bytes = tokio::fs::read(&path).await?;
    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "public, max-age=604800")
        .body(Body::from(bytes))
        .unwrap())
}

async fn list_playlists(State(state): State<Arc<AppState>>) -> Result<Json<Value>, AppError> {
    Ok(Json(json!(state.db.list_playlists().await?)))
}

async fn create_playlist(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<PlaylistCreate>,
) -> Result<Json<Value>, AppError> {
    if payload.name.trim().is_empty() {
        return Err(AppError::bad_request("Укажите название плейлиста"));
    }
    let pl = state
        .db
        .create_playlist_with_kind(
            payload.name,
            payload.description,
            payload.author,
            None,
            payload.kind,
            payload.release_year,
        )
        .await?;
    Ok(Json(json!(pl)))
}

async fn get_playlist(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
) -> Result<Json<Value>, AppError> {
    let pl = state
        .db
        .get_playlist(id)
        .await?
        .ok_or_else(|| AppError::not_found("Плейлист не найден"))?;
    Ok(Json(json!(pl)))
}

async fn update_playlist(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
    Json(payload): Json<PlaylistUpdate>,
) -> Result<Json<Value>, AppError> {
    let pl = state
        .db
        .update_playlist_full(id, payload.name, payload.description, None, payload.kind, payload.author)
        .await?
        .ok_or_else(|| AppError::not_found("Плейлист не найден"))?;
    Ok(Json(json!(pl)))
}

async fn delete_playlist(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
) -> Result<Json<Value>, AppError> {
    if !state.db.delete_playlist(id).await? {
        return Err(AppError::not_found("Плейлист не найден"));
    }
    Ok(Json(json!({ "ok": true })))
}

async fn upload_playlist_cover(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
    mut multipart: Multipart,
) -> Result<Json<Value>, AppError> {
    state
        .db
        .get_playlist(id)
        .await?
        .ok_or_else(|| AppError::not_found("Плейлист не найден"))?;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::bad_request(e.to_string()))?
    {
        if field.name() == Some("file") {
            let fname = field.file_name().unwrap_or("cover.jpg").to_string();
            let ext = PathBuf::from(&fname)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("jpg")
                .to_lowercase();
            if !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp") {
                return Err(AppError::bad_request("Поддерживаются JPG, PNG или WEBP"));
            }
            let bytes = field
                .bytes()
                .await
                .map_err(|e| AppError::bad_request(e.to_string()))?;
            let dest_name = format!("pl_{id}_{}.{}", &Uuid::new_v4().simple().to_string()[..6], ext);
            let dest_path = state.paths.covers_dir.join(&dest_name);
            tokio::fs::write(&dest_path, &bytes).await?;
            let updated = state
                .db
                .update_playlist(id, None, None, Some(dest_name))
                .await?
                .ok_or_else(|| AppError::not_found("Плейлист не найден"))?;
            return Ok(Json(json!(updated)));
        }
    }
    Err(AppError::bad_request("Файл не передан"))
}

async fn import_single_entry(
    state: &Arc<AppState>,
    mut entry: MediaEntry,
    playlist_id: Option<i64>,
    auto_cache: bool,
) -> Result<TrackDto, AppError> {
    // Convert Spotify-imported tracks into permanent YouTube/SoundCloud sources right away
    if entry.source_url.as_deref().unwrap_or("").is_empty() && !entry.title.trim().is_empty() {
        if let Ok(Some(matched)) = state
            .media
            .resolve_best_match(&entry.artist, &entry.title, entry.duration_ms)
            .await
        {
            entry.platform = matched.platform;
            entry.source_url = matched.source_url;
            if !matched.source_id.is_empty() {
                entry.source_id = matched.source_id;
            }
            if !matched.source_title.is_empty() {
                entry.source_title = matched.source_title;
            }
            if entry.duration_ms <= 0 && matched.duration_ms > 0 {
                entry.duration_ms = matched.duration_ms;
            }
            if entry.thumbnail.is_none() {
                entry.thumbnail = matched.thumbnail;
            }
        }
    }

    let mut track = state
        .db
        .create_or_find_track(
            entry.title.clone(),
            entry.artist.clone(),
            entry.duration_ms,
            entry.platform.clone(),
            entry.source_url.clone(),
            if entry.source_id.is_empty() {
                None
            } else {
                Some(entry.source_id.clone())
            },
            Some(entry.source_title.clone()),
            None,
            entry.thumbnail.clone(),
            None,
            None,
            entry.spotify_id.clone(),
        )
        .await?;

    let data_saver = state.settings.read().await.data_saver;
    let needs_cover = track.cover_url.is_none()
        || track
            .cover_url
            .as_deref()
            .map(|u| u.starts_with("/api/covers/tr_"))
            .unwrap_or(false)
        || (track.cover_url.as_deref() == entry.thumbnail.as_deref() && !data_saver);
    if needs_cover {
        if let Some(cover_name) = state
            .media
            .download_cover_hashed(entry.thumbnail.as_deref())
            .await
        {
            if let Some(upd) = state
                .db
                .update_track_cover(track.id, Some(cover_name), entry.thumbnail.clone())
                .await?
            {
                track = upd;
            }
        }
    }

    if let Some(pl_id) = playlist_id {
        state.db.add_track_to_playlist(pl_id, track.id).await?;
    }

    if auto_cache && !track.is_cached {
        track = state.media.cache_track_audio(track.id).await?;
    }
    Ok(track)
}

async fn add_track_to_playlist(
    State(state): State<Arc<AppState>>,
    AxumPath(playlist_id): AxumPath<i64>,
    Json(payload): Json<AddTrackPayload>,
) -> Result<Json<Value>, AppError> {
    state
        .db
        .get_playlist(playlist_id)
        .await?
        .ok_or_else(|| AppError::not_found("Плейлист не найден"))?;

    if let Some(tid) = payload.track_id {
        let track = state
            .db
            .get_track(tid)
            .await?
            .ok_or_else(|| AppError::not_found("Трек не найден"))?;
        let added = state.db.add_track_to_playlist(playlist_id, tid).await?;
            return Ok(Json(json!({ "track": track, "added": added })));
    }

    if payload.source_url.is_none() && payload.title.is_none() {
        return Err(AppError::bad_request("Укажите track_id или данные трека"));
    }

    let auto_cache = payload
        .auto_cache
        .unwrap_or(state.settings.read().await.auto_download);

    let entry = MediaEntry {
        platform: payload.platform.unwrap_or_else(|| "youtube".to_string()),
        source_id: payload.source_id.unwrap_or_default(),
        source_url: payload.source_url,
        source_title: payload
            .source_title
            .or_else(|| payload.title.clone())
            .unwrap_or_else(|| "Без названия".to_string()),
        uploader: payload.artist.clone().unwrap_or_default(),
        title: payload.title.unwrap_or_else(|| "Без названия".to_string()),
        artist: payload
            .artist
            .unwrap_or_else(|| "Неизвестный исполнитель".to_string()),
        duration_ms: payload.duration_ms,
        thumbnail: payload.thumbnail,
        spotify_id: payload.spotify_id,
        view_count: 0,
        description: String::new(),
        is_live: false,
    };

    let track = import_single_entry(&state, entry, Some(playlist_id), auto_cache).await?;
    Ok(Json(json!({ "track": track, "added": true })))
}

async fn remove_track_from_playlist(
    State(state): State<Arc<AppState>>,
    AxumPath((playlist_id, track_id)): AxumPath<(i64, i64)>,
) -> Result<Json<Value>, AppError> {
    if !state
        .db
        .remove_track_from_playlist(playlist_id, track_id)
        .await?
    {
        return Err(AppError::not_found("Трек не найден в плейлисте"));
    }
    Ok(Json(json!({ "ok": true })))
}

async fn reorder_playlist(
    State(state): State<Arc<AppState>>,
    AxumPath(playlist_id): AxumPath<i64>,
    Json(payload): Json<PlaylistReorder>,
) -> Result<Json<Value>, AppError> {
    state
        .db
        .get_playlist(playlist_id)
        .await?
        .ok_or_else(|| AppError::not_found("Плейлист не найден"))?;
    state.db.reorder_playlist(playlist_id, payload.track_ids).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn start_batch_cache_job(
    state: &Arc<AppState>,
    track_ids: Vec<i64>,
    label: String,
) -> String {
    let job_id = Uuid::new_v4().simple().to_string()[..10].to_string();
    let total = track_ids.len();
    {
        let mut jobs = state.jobs.lock().await;
        jobs.insert(
            job_id.clone(),
            BatchJob {
                job_id: job_id.clone(),
                job_type: "cache".to_string(),
                label,
                total,
                completed: 0,
                failed: 0,
                percent: if total == 0 { 100 } else { 0 },
                status_text: if total == 0 { "Готово".to_string() } else { format!("0 из {total}") },
                current_track: None,
                playlist_id: None,
                follow_up_job_id: None,
                error: None,
                errors: Vec::new(),
                done: total == 0,
            },
        );
    }

    if !track_ids.is_empty() {
        let st = state.clone();
        let jid = job_id.clone();
        tokio::spawn(async move {
            let sem = Arc::new(Semaphore::new(6));
            let mut handles = Vec::new();
            for tid in track_ids {
                let st2 = st.clone();
                let jid2 = jid.clone();
                let sem2 = sem.clone();
                handles.push(tokio::spawn(async move {
                    let _permit = sem2.acquire().await.ok();
                    if let Ok(Some(t)) = st2.db.get_track(tid).await {
                        let mut jobs = st2.jobs.lock().await;
                        if let Some(j) = jobs.get_mut(&jid2) {
                            j.current_track = Some(format!("{} — {}", t.artist, t.title));
                        }
                    }
                    let res = st2.media.cache_track_audio(tid).await;
                    let mut jobs = st2.jobs.lock().await;
                    if let Some(j) = jobs.get_mut(&jid2) {
                        match res {
                            Ok(_) => j.completed += 1,
                            Err(err) => {
                                j.failed += 1;
                                j.errors.push(json!({ "track_id": tid, "error": err.message }));
                            }
                        }
                        let done_cnt = j.completed + j.failed;
                        j.percent = ((done_cnt * 100) / j.total.max(1)).min(100) as u8;
                        j.status_text = format!("{done_cnt} из {}", j.total);
                    }
                }));
            }
            for h in handles {
                let _ = h.await;
            }
            let mut jobs = st.jobs.lock().await;
            if let Some(j) = jobs.get_mut(&jid) {
                j.current_track = None;
                j.percent = 100;
                j.done = true;
                j.status_text = format!("Скачано {} из {}", j.completed, j.total);
            }
        });
    }
    job_id
}

async fn cache_playlist(
    State(state): State<Arc<AppState>>,
    AxumPath(playlist_id): AxumPath<i64>,
) -> Result<Json<Value>, AppError> {
    let pl = state
        .db
        .get_playlist(playlist_id)
        .await?
        .ok_or_else(|| AppError::not_found("Плейлист не найден"))?;
    let (auto_vid, ds) = {
        let s = state.settings.read().await;
        (s.auto_download_video, s.data_saver)
    };
    let uncached: Vec<i64> = pl
        .tracks
        .unwrap_or_default()
        .into_iter()
        .filter(|t| !t.is_cached || (auto_vid && !ds && !t.is_video_cached && t.has_video != Some(false)))
        .map(|t| t.id)
        .collect();
    let queued = uncached.len();
    let job_id = start_batch_cache_job(&state, uncached, pl.name).await;
    Ok(Json(json!({ "job_id": job_id, "queued": queued })))
}

async fn get_job(
    State(state): State<Arc<AppState>>,
    AxumPath(job_id): AxumPath<String>,
) -> Result<Json<Value>, AppError> {
    let jobs = state.jobs.lock().await;
    let job = jobs
        .get(&job_id)
        .ok_or_else(|| AppError::not_found("Задача не найдена"))?;
    Ok(Json(json!(job)))
}

async fn list_tracks(
    State(state): State<Arc<AppState>>,
    Query(q): Query<TracksQuery>,
) -> Result<Json<Value>, AppError> {
    let items = state.db.list_tracks(q.liked, q.q).await?;
    Ok(Json(json!(items)))
}

async fn get_track(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
) -> Result<Json<Value>, AppError> {
    let tr = state
        .db
        .get_track(id)
        .await?
        .ok_or_else(|| AppError::not_found("Трек не найден"))?;
    Ok(Json(json!(tr)))
}

async fn update_track(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
    Json(payload): Json<TrackUpdate>,
) -> Result<Json<Value>, AppError> {
    let tr = state
        .db
        .update_track_metadata(id, payload.title, payload.artist)
        .await?
        .ok_or_else(|| AppError::not_found("Трек не найден"))?;
    Ok(Json(json!(tr)))
}

async fn toggle_like(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
    payload: Option<Json<LikePayload>>,
) -> Result<Json<Value>, AppError> {
    let liked = payload.and_then(|p| p.liked);
    let tr = state
        .db
        .set_track_liked(id, liked)
        .await?
        .ok_or_else(|| AppError::not_found("Трек не найден"))?;
    Ok(Json(json!(tr)))
}

async fn record_play(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
) -> Result<Json<Value>, AppError> {
    let tr = state
        .db
        .increment_play_count(id)
        .await?
        .ok_or_else(|| AppError::not_found("Трек не найден"))?;
    let (auto_freq, fmt, exp) = {
        let s = state.settings.read().await;
        (s.auto_cache_frequent, s.download_format.clone(), s.export_to_music)
    };
    if auto_freq && tr.play_count >= 3 && !tr.is_cached {
        let st_bg = state.clone();
        tokio::spawn(async move {
            let _ = st_bg.media.cache_track_audio_with_opts(id, Some(&fmt), exp).await;
        });
    }
    Ok(Json(json!(tr)))
}

#[derive(Deserialize)]
struct ListenPayload {
    #[serde(default)]
    ms: i64,
}

async fn record_listen(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
    Json(payload): Json<ListenPayload>,
) -> Result<Json<Value>, AppError> {
    let tr = state
        .db
        .add_listen_ms(id, payload.ms)
        .await?
        .ok_or_else(|| AppError::not_found("Трек не найден"))?;
    Ok(Json(json!(tr)))
}

async fn get_stats(State(state): State<Arc<AppState>>) -> Result<Json<Value>, AppError> {
    let stats = state.db.get_listening_stats().await?;
    Ok(Json(json!(stats)))
}

async fn reset_stats(State(state): State<Arc<AppState>>) -> Result<Json<Value>, AppError> {
    state.db.reset_listening_stats().await?;
    Ok(Json(json!({ "ok": true })))
}

async fn prepare_track_stream(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
) -> Result<Json<Value>, AppError> {
    let data_saver = state.settings.read().await.data_saver;
    if cfg!(target_os = "ios") {
        let _ = state
            .media
            .resolve_ios_track_playback(id, false, data_saver, false)
            .await?;
    } else {
        let _ = state
            .media
            .resolve_track_audio_stream_opts(id, false, data_saver, false)
            .await?;
    }
    let tr = state.db.get_track(id).await?;
    Ok(Json(json!({ "ok": true, "track": tr })))
}

async fn cache_track(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
    Query(q): Query<CacheTrackPayload>,
    payload: Option<Json<CacheTrackPayload>>,
) -> Result<Json<Value>, AppError> {
    let body = payload.map(|p| p.0).unwrap_or_default();
    let (def_fmt, def_exp) = {
        let s = state.settings.read().await;
        (s.download_format.clone(), s.export_to_music)
    };
    let fmt = body.format.or(q.format).unwrap_or(def_fmt);
    let exp = body.export_music.or(q.export_music).unwrap_or(def_exp);
    let tr = state.media.cache_track_audio_with_opts(id, Some(&fmt), exp).await?;
    Ok(Json(json!(tr)))
}

async fn export_track_music(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
    payload: Option<Json<CacheTrackPayload>>,
) -> Result<Json<Value>, AppError> {
    let body = payload.map(|p| p.0).unwrap_or_default();
    let def_fmt = state.settings.read().await.download_format.clone();
    let fmt = body.format.unwrap_or(def_fmt);
    let tr = state.media.cache_track_audio_with_opts(id, Some(&fmt), true).await?;
    let file_name = tr
        .audio_file
        .as_deref()
        .map(|af| {
            let p = PathBuf::from(af);
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("mp3");
            sanitize_track_filename(&tr.artist, &tr.title, ext)
        })
        .unwrap_or_else(|| sanitize_track_filename(&tr.artist, &tr.title, "mp3"));
    let exported_path = user_music_export_dir(&state.paths).join(&file_name);
    Ok(Json(json!({
        "ok": true,
        "track": tr,
        "file_path": exported_path.to_string_lossy().to_string(),
        "file_name": file_name,
    })))
}

async fn download_track_file(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
    Query(q): Query<CacheTrackPayload>,
) -> Result<Response, AppError> {
    let (def_fmt, def_exp) = {
        let s = state.settings.read().await;
        (s.download_format.clone(), s.export_to_music)
    };
    let fmt = q.format.unwrap_or(def_fmt);
    let tr = state.media.cache_track_audio_with_opts(id, Some(&fmt), def_exp).await?;
    let af = tr
        .audio_file
        .ok_or_else(|| AppError::not_found("Аудиофайл не найден"))?;
    let path = state.paths.audio_dir.join(&af);
    let bytes = tokio::fs::read(&path).await?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("mp3");
    let mime = mime_for_path(&path);
    let safe_name = sanitize_track_filename(&tr.artist, &tr.title, ext);
    let encoded_name: String = url::form_urlencoded::byte_serialize(safe_name.as_bytes())
        .collect::<String>()
        .replace('+', "%20");
    let ascii_name: String = safe_name
        .chars()
        .map(|c| if c.is_ascii() && c != '"' { c } else { '_' })
        .collect();
    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime)
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{ascii_name}\"; filename*=UTF-8''{encoded_name}"),
        )
        .header(header::CONTENT_LENGTH, bytes.len().to_string())
        .body(Body::from(bytes))
        .unwrap())
}

async fn get_track_lyrics(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
    Query(q): Query<LyricsQuery>,
) -> Result<Json<Value>, AppError> {
    let res = state.media.get_or_fetch_track_lyrics(id, q.refresh).await?;
    Ok(Json(json!(res)))
}

async fn save_track_lyrics(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
    Json(payload): Json<SaveLyricsPayload>,
) -> Result<Json<Value>, AppError> {
    let tr = state
        .db
        .save_track_lyrics(id, payload.lyrics, payload.synced_lyrics)
        .await?
        .ok_or_else(|| AppError::not_found("Трек не найден"))?;
    Ok(Json(json!(tr)))
}

async fn get_external_lyrics(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ExternalLyricsQuery>,
) -> Result<Json<Value>, AppError> {
    let res = state
        .media
        .lookup_external_lyrics(&q.title, &q.artist, q.duration_ms, q.source_url.as_deref())
        .await?;
    Ok(Json(json!(res)))
}

async fn cache_track_video(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
) -> Result<Json<Value>, AppError> {
    let tr = state.media.cache_track_video(id).await?;
    Ok(Json(json!(tr)))
}

async fn switch_track_source(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
    Json(payload): Json<SwitchSourcePayload>,
) -> Result<Json<Value>, AppError> {
    let track = state
        .db
        .get_track(id)
        .await?
        .ok_or_else(|| AppError::not_found("Трек не найден"))?;
    if let Some(af) = track.audio_file {
        let _ = tokio::fs::remove_file(state.paths.audio_dir.join(af)).await;
    }
    if let Some(vf) = track.video_file {
        let _ = tokio::fs::remove_file(state.paths.video_dir.join(vf)).await;
    }

    let cover_name = if track.cover_url.is_none() {
        state
            .media
            .download_cover_image(payload.thumbnail.as_deref(), &format!("tr_{id}"))
            .await
    } else {
        None
    };

    state
        .db
        .update_track_media(
            id,
            Some(payload.source_url),
            payload.source_id,
            payload.source_title.clone(),
            cover_name,
            Some(None),
            Some(None),
            Some(None),
            Some(None),
            payload.duration_ms,
        )
        .await?;

    let _ = state
        .db
        .set_track_source_type(id, payload.platform)
        .await;

    if payload.update_metadata {
        if let Some(st) = payload.source_title {
            let _ = state.db.update_track_metadata(id, Some(st), None).await;
        }
    }

    let auto_dl = state.settings.read().await.auto_download;
    let updated = if auto_dl {
        state.media.cache_track_audio(id).await?
    } else {
        state
            .db
            .get_track(id)
            .await?
            .ok_or_else(|| AppError::not_found("Трек не найден"))?
    };
    Ok(Json(json!(updated)))
}

async fn delete_track(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
) -> Result<Json<Value>, AppError> {
    if !state.db.delete_track(id).await? {
        return Err(AppError::not_found("Трек не найден"));
    }
    Ok(Json(json!({ "ok": true })))
}

fn m3u8_response(playlist: String) -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/vnd.apple.mpegurl")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Body::from(playlist))
        .unwrap()
}

async fn ios_track_media(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
    Query(q): Query<TrackStreamQuery>,
) -> Result<Json<Value>, AppError> {
    let (auto_dl, data_saver) = {
        let s = state.settings.read().await;
        (s.auto_download, s.data_saver)
    };
    let resolved = state
        .media
        .resolve_ios_track_playback(id, auto_dl, data_saver, q.recover)
        .await?;
    Ok(Json(json!(resolved)))
}

async fn ios_track_hls(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
) -> Result<Response, AppError> {
    let data_saver = state.settings.read().await.data_saver;
    let pl = state.media.get_track_hls_m3u8(id, data_saver).await?;
    Ok(m3u8_response(pl))
}

async fn stream_track(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
    Query(q): Query<TrackStreamQuery>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let (auto_dl, data_saver) = {
        let s = state.settings.read().await;
        (s.auto_download, s.data_saver)
    };
    let target = state
        .media
        .resolve_track_audio_stream_opts(id, auto_dl, data_saver, q.recover)
        .await?;
    let first_try = stream_target(&state, &headers, target).await;
    let need_retry = match &first_try {
        Ok(resp) => {
            resp.status() == StatusCode::FORBIDDEN
                || resp.status() == StatusCode::GONE
                || resp.status().is_server_error()
        }
        Err(_) => true,
    };
    if need_retry {
        if let Ok(Some(tr)) = state.db.get_track(id).await {
            if let Some(url) = tr.source_url {
                state
                    .media
                    .invalidate_cached_remote(&format!("audio:{url}:{data_saver}"))
                    .await;
            }
        }
        let fresh = state
            .media
            .resolve_track_audio_stream_opts(id, auto_dl, data_saver, false)
            .await?;
        let second_try = stream_target(&state, &headers, fresh).await;
        let need_recover = match &second_try {
            Ok(resp) => {
                resp.status() == StatusCode::FORBIDDEN
                    || resp.status() == StatusCode::GONE
                    || resp.status().is_server_error()
            }
            Err(_) => true,
        };
        if need_recover && !q.recover {
            let recovered = state
                .media
                .resolve_track_audio_stream_opts(id, auto_dl, data_saver, true)
                .await?;
            return stream_target(&state, &headers, recovered).await;
        }
        return second_try;
    }
    first_try
}

async fn get_track_video_info(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
    Query(q): Query<TrackVideoQuery>,
) -> Result<Json<Value>, AppError> {
    let data_saver = state.settings.read().await.data_saver;
    let info = state
        .media
        .get_track_video_info(id, q.force, data_saver)
        .await?;
    Ok(Json(json!(info)))
}

async fn stream_track_video(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let target = state.media.resolve_track_video_stream(id).await?;
    let first_try = stream_target(&state, &headers, target).await;
    let need_retry = match &first_try {
        Ok(resp) => {
            resp.status() == StatusCode::FORBIDDEN
                || resp.status() == StatusCode::GONE
                || resp.status().is_server_error()
        }
        Err(_) => true,
    };
    if need_retry {
        state
            .media
            .invalidate_cached_remote(&format!("video:track:{id}"))
            .await;
        if let Ok(Some(tr)) = state.db.get_track(id).await {
            if let Some(url) = tr.source_url {
                state
                    .media
                    .invalidate_cached_remote(&format!("video:{url}"))
                    .await;
            }
        }
        let fresh = state.media.resolve_track_video_stream(id).await?;
        return stream_target(&state, &headers, fresh).await;
    }
    first_try
}

async fn upload_track(
    State(state): State<Arc<AppState>>,
    mut multipart: Multipart,
) -> Result<Json<Value>, AppError> {
    state.paths.ensure_dirs()?;
    let mut file_bytes: Option<(String, Vec<u8>)> = None;
    let mut title = String::new();
    let mut artist = "Локальный файл".to_string();
    let mut playlist_id: Option<i64> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::bad_request(e.to_string()))?
    {
        match field.name() {
            Some("title") => title = field.text().await.unwrap_or_default(),
            Some("artist") => {
                let a = field.text().await.unwrap_or_default();
                if !a.trim().is_empty() {
                    artist = a.trim().to_string();
                }
            }
            Some("playlist_id") => {
                if let Ok(v) = field.text().await.unwrap_or_default().trim().parse::<i64>() {
                    playlist_id = Some(v);
                }
            }
            Some("file") => {
                let fname = field.file_name().unwrap_or("audio.mp3").to_string();
                let bytes = field
                    .bytes()
                    .await
                    .map_err(|e| AppError::bad_request(e.to_string()))?;
                file_bytes = Some((fname, bytes.to_vec()));
            }
            _ => {}
        }
    }

    let (orig_name, bytes) = file_bytes.ok_or_else(|| AppError::bad_request("Файл не выбран"))?;
    let ext = PathBuf::from(&orig_name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    if !matches!(
        ext.as_str(),
        "mp3" | "m4a" | "mp4" | "wav" | "ogg" | "flac" | "webm" | "opus"
    ) {
        return Err(AppError::bad_request(format!("Неподдерживаемый формат: .{ext}")));
    }

    let clean_title = if title.trim().is_empty() {
        PathBuf::from(&orig_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Трек")
            .to_string()
    } else {
        title.trim().to_string()
    };

    let track = state
        .db
        .create_or_find_track(
            clean_title,
            artist,
            0,
            "local".to_string(),
            None,
            None,
            Some(orig_name),
            None,
            None,
            None,
            None,
            None,
        )
        .await?;

    let dest_name = format!("tr_{}.{}", track.id, ext);
    let dest_path = state.paths.audio_dir.join(&dest_name);
    tokio::fs::write(&dest_path, &bytes).await?;
    let mime = mime_for_path(&dest_path).to_string();
    let updated = state
        .db
        .update_track_media(
            track.id,
            None,
            None,
            None,
            None,
            Some(Some(dest_name)),
            Some(Some(mime)),
            None,
            None,
            None,
        )
        .await?
        .unwrap_or(track);

    if let Some(pl_id) = playlist_id {
        state.db.add_track_to_playlist(pl_id, updated.id).await?;
    }
    Ok(Json(json!(updated)))
}

// ---------------------------------------------------------------------------
// Discovery, Search, Import & Preview
// ---------------------------------------------------------------------------

async fn search_media(
    State(state): State<Arc<AppState>>,
    Query(q): Query<SearchQuery>,
) -> Result<Json<Value>, AppError> {
    let items = state
        .media
        .search_media(&q.q, &q.platform, q.page, q.limit)
        .await?;
    let has_more = items.len() >= q.limit && q.page * q.limit < 60;
    Ok(Json(json!({
        "query": q.q,
        "platform": q.platform,
        "page": q.page,
        "has_more": has_more,
        "items": items
    })))
}

async fn discovery_feed(
    State(state): State<Arc<AppState>>,
    Query(q): Query<FeedQuery>,
) -> Result<Json<Value>, AppError> {
    let mut seeds: Vec<String> = q
        .seeds
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if seeds.is_empty() {
        if let Ok(top) = state.db.list_top_seed_artists(14).await {
            seeds.extend(top);
        }
        if seeds.is_empty() {
            if let Ok(tracks) = state.db.list_tracks(false, String::new()).await {
                for t in tracks.into_iter().take(15) {
                    if !seeds.contains(&t.artist) {
                        seeds.push(t.artist);
                    }
                }
            }
        }
    }
    let items = state
        .media
        .discovery_feed(&q.category, &q.platform, q.page, seeds)
        .await?;
    Ok(Json(json!({
        "category": q.category,
        "platform": q.platform,
        "page": q.page,
        "has_more": !items.is_empty() && q.page < 20,
        "items": items
    })))
}

async fn inspect_url(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<InspectPayload>,
) -> Result<Json<Value>, AppError> {
    let info = state.media.inspect_url(&payload.url).await?;
    Ok(Json(json!(info)))
}

async fn update_import_job(
    state: &Arc<AppState>,
    job_id: Option<&str>,
    f: impl FnOnce(&mut BatchJob),
) {
    if let Some(jid) = job_id {
        let mut jobs = state.jobs.lock().await;
        if let Some(job) = jobs.get_mut(jid) {
            f(job);
        }
    }
}

async fn import_url(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<ImportUrlPayload>,
) -> Result<Json<Value>, AppError> {
    let kind = classify_url(&payload.url);
    if kind == "unknown" {
        return Err(AppError::bad_request(
            "Укажите корректную ссылку (http:// или https://)",
        ));
    }

    if payload.async_job {
        let jid = Uuid::new_v4().simple().to_string()[..10].to_string();
        {
            let mut jobs = state.jobs.lock().await;
            jobs.insert(
                jid.clone(),
                BatchJob {
                    job_id: jid.clone(),
                    job_type: "import".to_string(),
                    label: "Импорт по ссылке".to_string(),
                    total: 0,
                    completed: 0,
                    failed: 0,
                    percent: 5,
                    status_text: "Подключение к источнику...".to_string(),
                    current_track: None,
                    playlist_id: payload.playlist_id,
                    follow_up_job_id: None,
                    error: None,
                    errors: Vec::new(),
                    done: false,
                },
            );
        }
        let st = state.clone();
        let job_id_bg = jid.clone();
        tokio::spawn(async move {
            if let Err(err) = run_import_url_core(&st, payload, Some(&job_id_bg)).await {
                update_import_job(&st, Some(&job_id_bg), |j| {
                    j.error = Some(err.message.clone());
                    j.status_text = err.message.clone();
                    j.current_track = None;
                    j.percent = 100;
                    j.done = true;
                })
                .await;
            }
        });
        return Ok(Json(json!({ "job_id": jid, "async_job": true })));
    }

    let val = run_import_url_core(&state, payload, None).await?;
    Ok(Json(val))
}

async fn run_import_url_core(
    state: &Arc<AppState>,
    payload: ImportUrlPayload,
    job_id: Option<&str>,
) -> Result<Value, AppError> {
    update_import_job(state, job_id, |j| {
        j.percent = 10;
        j.status_text = "Чтение ссылки и списка треков...".to_string();
    })
    .await;

    let info = state.media.inspect_url(&payload.url).await?;
    let total_items = info.items.len();
    update_import_job(state, job_id, |j| {
        j.label = info.title.clone();
        j.total = total_items;
        j.percent = 20;
        j.status_text = if total_items > 1 {
            format!("Найдено треков: {total_items}. Создание плейлиста...")
        } else {
            "Подготовка трека...".to_string()
        };
    })
    .await;

    let mut target_pl_id = payload.playlist_id;
    if target_pl_id.is_none()
        && (info.kind == "playlist" || info.kind == "album" || payload.new_playlist_name.is_some())
    {
        let pl_name = payload.new_playlist_name.unwrap_or_else(|| info.title.clone());
        let cover_file = state
            .media
            .download_cover_image(
                info.cover_url.as_deref(),
                &format!("pl_{}", &Uuid::new_v4().simple().to_string()[..8]),
            )
            .await;
        let kind_str = if info.kind == "album" {
            "album".to_string()
        } else {
            "playlist".to_string()
        };
        let new_pl = state
            .db
            .create_playlist_with_kind(
                pl_name,
                String::new(),
                info.author.clone(),
                cover_file,
                kind_str,
                info.release_year.clone(),
            )
            .await?;
        target_pl_id = Some(new_pl.id);
    }

    update_import_job(state, job_id, |j| {
        j.playlist_id = target_pl_id;
        j.percent = 25;
        j.status_text = format!("Импорт треков: 0 из {}", total_items.max(1));
    })
    .await;

    let auto_cache = payload
        .auto_cache
        .unwrap_or(state.settings.read().await.auto_download);
    let is_single = info.items.len() == 1;
    let imported = import_entries_concurrent(
        state,
        info.items,
        target_pl_id,
        auto_cache && is_single,
        job_id,
    )
    .await?;

    let mut follow_job_id = None;
    if auto_cache && !is_single {
        let uncached: Vec<i64> = imported
            .iter()
            .filter(|t| !t.is_cached)
            .map(|t| t.id)
            .collect();
        if !uncached.is_empty() {
            follow_job_id = Some(start_batch_cache_job(state, uncached, info.title).await);
        }
    }

    let imported_len = imported.len();
    let follow_clone = follow_job_id.clone();
    update_import_job(state, job_id, |j| {
        j.completed = imported_len;
        j.percent = 100;
        j.current_track = None;
        j.playlist_id = target_pl_id;
        j.follow_up_job_id = follow_clone;
        j.status_text = format!("Импортировано треков: {imported_len}");
        j.done = true;
    })
    .await;

    Ok(json!({
        "kind": info.kind,
        "playlist_id": target_pl_id,
        "tracks": imported,
        "job_id": follow_job_id
    }))
}

async fn import_text(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<ImportTextPayload>,
) -> Result<Json<Value>, AppError> {
    let parsed = parse_import_text(&payload.text);
    if parsed.is_empty() {
        return Err(AppError::bad_request("Не найдено строк для импорта"));
    }

    if payload.async_job {
        let jid = Uuid::new_v4().simple().to_string()[..10].to_string();
        let total = parsed.len();
        {
            let mut jobs = state.jobs.lock().await;
            jobs.insert(
                jid.clone(),
                BatchJob {
                    job_id: jid.clone(),
                    job_type: "import".to_string(),
                    label: payload
                        .new_playlist_name
                        .clone()
                        .unwrap_or_else(|| "Импорт списка".to_string()),
                    total,
                    completed: 0,
                    failed: 0,
                    percent: 10,
                    status_text: format!("Импорт списка: 0 из {total}"),
                    current_track: None,
                    playlist_id: payload.playlist_id,
                    follow_up_job_id: None,
                    error: None,
                    errors: Vec::new(),
                    done: false,
                },
            );
        }
        let st = state.clone();
        let job_id_bg = jid.clone();
        tokio::spawn(async move {
            if let Err(err) = run_import_text_core(&st, parsed, payload, Some(&job_id_bg)).await {
                update_import_job(&st, Some(&job_id_bg), |j| {
                    j.error = Some(err.message.clone());
                    j.status_text = err.message.clone();
                    j.current_track = None;
                    j.percent = 100;
                    j.done = true;
                })
                .await;
            }
        });
        return Ok(Json(json!({ "job_id": jid, "async_job": true })));
    }

    let val = run_import_text_core(&state, parsed, payload, None).await?;
    Ok(Json(val))
}

async fn run_import_text_core(
    state: &Arc<AppState>,
    parsed: Vec<(String, String, i64)>,
    payload: ImportTextPayload,
    job_id: Option<&str>,
) -> Result<Value, AppError> {
    let entries: Vec<MediaEntry> = parsed
        .into_iter()
        .map(|(artist, title, duration_ms)| MediaEntry {
            platform: "spotify_import".to_string(),
            source_id: String::new(),
            source_url: None,
            source_title: title.clone(),
            uploader: artist.clone(),
            title,
            artist: if artist.is_empty() {
                "Неизвестный исполнитель".to_string()
            } else {
                artist
            },
            duration_ms,
            thumbnail: None,
            spotify_id: None,
            view_count: 0,
            description: String::new(),
            is_live: false,
        })
        .collect();

    let pl_id = match payload.playlist_id {
        Some(id) => id,
        None => {
            let new_pl = state
                .db
                .create_playlist(
                    payload
                        .new_playlist_name
                        .unwrap_or_else(|| "Импорт списка".to_string()),
                    String::new(),
                    "Импорт".to_string(),
                    None,
                )
                .await?;
            new_pl.id
        }
    };

    let total_len = entries.len();
    update_import_job(state, job_id, |j| {
        j.playlist_id = Some(pl_id);
        j.total = total_len;
        j.percent = 20;
    })
    .await;

    let imported = import_entries_concurrent(state, entries, Some(pl_id), false, job_id).await?;
    let imported_len = imported.len();
    update_import_job(state, job_id, |j| {
        j.completed = imported_len;
        j.percent = 100;
        j.current_track = None;
        j.status_text = format!("Импортировано треков: {imported_len}");
        j.done = true;
    })
    .await;

    Ok(json!({
        "kind": "playlist",
        "playlist_id": pl_id,
        "tracks": imported
    }))
}

async fn import_entries_concurrent(
    state: &Arc<AppState>,
    entries: Vec<MediaEntry>,
    playlist_id: Option<i64>,
    auto_cache: bool,
    job_id: Option<&str>,
) -> Result<Vec<TrackDto>, AppError> {
    let total = entries.len();
    if total > 40 {
        let mut all_out = Vec::with_capacity(total);
        let total_denom = total.max(1);
        for chunk in entries.chunks(500) {
            let last_preview = chunk
                .last()
                .map(|item| format!("{} — {}", item.artist, item.title));
            let batch: Vec<BulkTrackInsert> = chunk
                .iter()
                .map(|item| BulkTrackInsert {
                    title: item.title.clone(),
                    artist: item.artist.clone(),
                    duration_ms: item.duration_ms,
                    source_type: item.platform.clone(),
                    source_url: item.source_url.clone(),
                    source_id: if item.source_id.is_empty() {
                        None
                    } else {
                        Some(item.source_id.clone())
                    },
                    source_title: if item.source_title.is_empty() {
                        None
                    } else {
                        Some(item.source_title.clone())
                    },
                    cover_file: None,
                    cover_remote_url: item.thumbnail.clone(),
                    spotify_id: item.spotify_id.clone(),
                })
                .collect();
            let inserted = state
                .db
                .bulk_import_tracks_to_playlist(playlist_id, batch)
                .await?;
            all_out.extend(inserted);
            let done_cnt = all_out.len();
            let pct = (25 + ((done_cnt * 70) / total_denom)).min(95) as u8;
            update_import_job(state, job_id, |j| {
                j.completed = done_cnt;
                j.current_track = last_preview;
                j.percent = pct;
                j.status_text = format!("Импорт треков: {done_cnt} из {total_denom}");
            })
            .await;
        }
        return Ok(all_out);
    }

    let total = total.max(1);
    let sem = Arc::new(Semaphore::new(8));
    let mut handles = Vec::with_capacity(entries.len());
    for (idx, item) in entries.into_iter().enumerate() {
        let st = state.clone();
        let sem2 = sem.clone();
        let jid_owned = job_id.map(|s| s.to_string());
        let label_preview = format!("{} — {}", item.artist, item.title);
        handles.push(tokio::spawn(async move {
            let _permit = sem2.acquire().await.ok();
            let tr = import_single_entry(&st, item, None, auto_cache).await?;
            if let Some(jid) = jid_owned {
                let mut jobs = st.jobs.lock().await;
                if let Some(j) = jobs.get_mut(&jid) {
                    j.completed += 1;
                    j.current_track = Some(label_preview);
                    let done_cnt = j.completed + j.failed;
                    j.percent = (25 + ((done_cnt * 70) / total)).min(95) as u8;
                    j.status_text = format!("Импорт треков: {done_cnt} из {total}");
                }
            }
            Ok::<(usize, TrackDto), AppError>((idx, tr))
        }));
    }

    let mut results = Vec::with_capacity(handles.len());
    for h in handles {
        let pair = h.await.map_err(|e| AppError::internal(e.to_string()))??;
        results.push(pair);
    }
    results.sort_by_key(|(idx, _)| *idx);

    let mut out = Vec::with_capacity(results.len());
    for (_, tr) in results {
        if let Some(pl_id) = playlist_id {
            state.db.add_track_to_playlist(pl_id, tr.id).await?;
        }
        out.push(tr);
    }
    Ok(out)
}

async fn preview_media(
    State(state): State<Arc<AppState>>,
    Query(q): Query<UrlOnlyQuery>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let (path, mime) = state.media.ensure_preview_audio(&q.url).await?;
    stream_file_range(&headers, &path, &mime).await
}

async fn ios_external_media(
    State(state): State<Arc<AppState>>,
    Query(q): Query<UrlOnlyQuery>,
) -> Result<Json<Value>, AppError> {
    let data_saver = state.settings.read().await.data_saver;
    let resolved = state
        .media
        .resolve_ios_external_playback(&q.url, data_saver, &q.title, &q.artist, q.recover)
        .await?;
    Ok(Json(json!(resolved)))
}

async fn ios_external_hls(
    State(state): State<Arc<AppState>>,
    Query(q): Query<UrlOnlyQuery>,
) -> Result<Response, AppError> {
    let data_saver = state.settings.read().await.data_saver;
    let pl = state
        .media
        .get_external_hls_m3u8(&q.url, data_saver, &q.title, &q.artist)
        .await?;
    Ok(m3u8_response(pl))
}

async fn stream_external_media(
    State(state): State<Arc<AppState>>,
    Query(q): Query<UrlOnlyQuery>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let data_saver = state.settings.read().await.data_saver;
    let target = state
        .media
        .resolve_external_audio_stream(&q.url, data_saver, &q.title, &q.artist, q.recover)
        .await?;
    let resp = stream_target(&state, &headers, target).await?;
    if resp.status() == StatusCode::FORBIDDEN || resp.status() == StatusCode::GONE {
        state
            .media
            .invalidate_cached_remote(&format!("audio:{}:{}", q.url, data_saver))
            .await;
        let fresh = state
            .media
            .resolve_external_audio_stream(&q.url, data_saver, &q.title, &q.artist, true)
            .await?;
        return stream_target(&state, &headers, fresh).await;
    }
    Ok(resp)
}

async fn video_info_external_media(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ExternalVideoQuery>,
) -> Result<Json<Value>, AppError> {
    let data_saver = state.settings.read().await.data_saver;
    let info = state
        .media
        .get_external_video_info(&q.url, q.force, data_saver)
        .await?;
    Ok(Json(json!(info)))
}

async fn video_external_media(
    State(state): State<Arc<AppState>>,
    Query(q): Query<UrlOnlyQuery>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let target = state.media.resolve_external_video_stream(&q.url).await?;
    let resp = stream_target(&state, &headers, target).await?;
    if resp.status() == StatusCode::FORBIDDEN || resp.status() == StatusCode::GONE {
        state
            .media
            .invalidate_cached_remote(&format!("video:{}", q.url))
            .await;
        let fresh = state.media.resolve_external_video_stream(&q.url).await?;
        return stream_target(&state, &headers, fresh).await;
    }
    Ok(resp)
}

async fn cover_proxy(
    State(state): State<Arc<AppState>>,
    Query(q): Query<UrlOnlyQuery>,
) -> Result<Response, AppError> {
    let stem = format!("ext_{}", sha16(&q.url));
    let fname = state
        .media
        .download_cover_image(Some(&q.url), &stem)
        .await
        .ok_or_else(|| AppError::not_found("Не удалось загрузить обложку"))?;
    let bytes = tokio::fs::read(state.paths.covers_dir.join(fname)).await?;
    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "image/jpeg")
        .header(header::CACHE_CONTROL, "public, max-age=604800")
        .body(Body::from(bytes))
        .unwrap())
}

// ---------------------------------------------------------------------------
// Portable JSON Profile Export / Import
// ---------------------------------------------------------------------------

async fn export_profile(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ProfileExportQuery>,
) -> Result<Response, AppError> {
    let s = state.settings.read().await.clone();
    let (theme, custom_colors) = if q.include_theme {
        (Some(s.theme), Some(s.custom_colors))
    } else {
        (None, None)
    };
    let snap = state.db.export_profile_snapshot(theme, custom_colors).await?;
    let body = serde_json::to_vec_pretty(&snap)?;
    let filename = format!(
        "amorikfm-profile-{}.json",
        chrono::Utc::now().format("%Y-%m-%d")
    );
    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{filename}\""),
        )
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(body))
        .unwrap())
}

async fn import_profile(
    State(state): State<Arc<AppState>>,
    Json(raw): Json<Value>,
) -> Result<Json<Value>, AppError> {
    let mode = raw
        .get("mode")
        .and_then(|v| v.as_str())
        .unwrap_or("merge")
        .to_lowercase();
    let replace = mode == "replace";
    let apply_theme = raw
        .get("apply_theme")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    let snap_val = raw.get("snapshot").cloned().unwrap_or(raw);
    let snap: ProfileSnapshot = serde_json::from_value(snap_val)
        .map_err(|e| AppError::bad_request(format!("Некорректный JSON профиля AmorikFM: {e}")))?;

    let mut applied_theme: Option<String> = None;
    if apply_theme && (snap.theme.is_some() || snap.custom_colors.is_some()) {
        let mut s = state.settings.write().await;
        if let Some(ref t) = snap.theme {
            s.theme = t.clone();
            applied_theme = Some(t.clone());
        }
        if let Some(ref cc) = snap.custom_colors {
            s.custom_colors = cc.clone();
        }
        state.paths.save_settings(&s)?;
    }

    let (added_playlists, added_tracks) = state.db.import_profile_snapshot(snap, replace).await?;
    Ok(Json(json!({
        "ok": true,
        "mode": if replace { "replace" } else { "merge" },
        "added_playlists": added_playlists,
        "added_tracks": added_tracks,
        "applied_theme": applied_theme
    })))
}

// ---------------------------------------------------------------------------
// Settings & Custom Background
// ---------------------------------------------------------------------------

async fn get_settings(State(state): State<Arc<AppState>>) -> Result<Json<Value>, AppError> {
    let s = state.settings.read().await.clone();
    let video_cache_bytes = dir_bytes(&state.paths.video_dir);
    let audio_cache_bytes = dir_bytes(&state.paths.audio_dir);
    let custom_bg_url = s
        .custom_bg_file
        .as_ref()
        .filter(|f| state.paths.covers_dir.join(f).is_file())
        .map(|f| format!("/api/covers/{f}"));

    Ok(Json(json!({
        "version": crate::config::APP_VERSION,
        "platform": if cfg!(windows) { "windows" } else if cfg!(target_os = "ios") { "ios" } else { std::env::consts::OS },
        "auto_download": s.auto_download,
        "data_saver": s.data_saver,
        "video_bg_mode": s.video_bg_mode,
        "glass_blur": s.glass_blur,
        "perf_mode": s.perf_mode,
        "theme": s.theme,
        "surface_style": s.surface_style,
        "custom_colors": s.custom_colors,
        "custom_bg_url": custom_bg_url,
        "autostart": s.autostart,
        "minimize_to_tray": s.minimize_to_tray,
        "download_format": s.download_format,
        "export_to_music": s.export_to_music,
        "auto_cache_frequent": s.auto_cache_frequent,
        "loudness_normalization": s.loudness_normalization,
        "auto_download_video": s.auto_download_video,
        "music_dir": user_music_export_dir(&state.paths).to_string_lossy().to_string(),
        "video_cache_mb": ((video_cache_bytes as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0,
        "audio_cache_mb": ((audio_cache_bytes as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0,
    })))
}

async fn update_settings(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<UpdateSettingsPayload>,
) -> Result<Json<Value>, AppError> {
    let mut s = state.settings.write().await;
    if let Some(v) = payload.auto_download {
        s.auto_download = v;
    }
    if let Some(v) = payload.data_saver {
        s.data_saver = v;
    }
    if let Some(v) = payload.video_bg_mode {
        s.video_bg_mode = v;
    }
    if let Some(v) = payload.glass_blur {
        s.glass_blur = v;
    }
    if let Some(v) = payload.perf_mode {
        s.perf_mode = v;
    }
    if let Some(v) = payload.theme {
        s.theme = v;
    }
    if let Some(v) = payload.surface_style {
        let low = v.trim().to_lowercase();
        if matches!(low.as_str(), "glass" | "matte" | "oled" | "neon" | "retro") {
            s.surface_style = low;
        }
    }
    if let Some(v) = payload.custom_colors {
        s.custom_colors = v;
    }
    if let Some(v) = payload.autostart {
        s.autostart = v;
        let _ = set_windows_autostart(v);
    }
    if let Some(v) = payload.minimize_to_tray {
        s.minimize_to_tray = v;
    }
    if let Some(v) = payload.download_format {
        let low = v.trim().to_lowercase();
        if matches!(low.as_str(), "mp3" | "flac" | "original") {
            s.download_format = low;
        }
    }
    if let Some(v) = payload.export_to_music {
        s.export_to_music = v;
    }
    if let Some(v) = payload.auto_cache_frequent {
        s.auto_cache_frequent = v;
    }
    if let Some(v) = payload.loudness_normalization {
        s.loudness_normalization = v;
    }
    if let Some(v) = payload.auto_download_video {
        s.auto_download_video = v;
    }
    state.paths.save_settings(&s)?;
    drop(s);
    get_settings(State(state)).await
}

async fn upload_custom_bg(
    State(state): State<Arc<AppState>>,
    mut multipart: Multipart,
) -> Result<Json<Value>, AppError> {
    state.paths.ensure_dirs()?;
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::bad_request(e.to_string()))?
    {
        if field.name() == Some("file") {
            let fname = field.file_name().unwrap_or("bg.jpg").to_string();
            let ext = PathBuf::from(&fname)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("jpg")
                .to_lowercase();
            if !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp") {
                return Err(AppError::bad_request("Поддерживаются JPG, PNG или WEBP"));
            }
            let bytes = field
                .bytes()
                .await
                .map_err(|e| AppError::bad_request(e.to_string()))?;
            let dest_name = format!("custom_bg_{}.{}", &Uuid::new_v4().simple().to_string()[..6], ext);
            let dest_path = state.paths.covers_dir.join(&dest_name);
            tokio::fs::write(&dest_path, &bytes).await?;

            let mut s = state.settings.write().await;
            if let Some(old) = s.custom_bg_file.take() {
                let _ = tokio::fs::remove_file(state.paths.covers_dir.join(old)).await;
            }
            s.custom_bg_file = Some(dest_name);
            state.paths.save_settings(&s)?;
            drop(s);
            return get_settings(State(state)).await;
        }
    }
    Err(AppError::bad_request("Изображение не выбрано"))
}

async fn delete_custom_bg(State(state): State<Arc<AppState>>) -> Result<Json<Value>, AppError> {
    let mut s = state.settings.write().await;
    if let Some(old) = s.custom_bg_file.take() {
        let _ = tokio::fs::remove_file(state.paths.covers_dir.join(old)).await;
    }
    state.paths.save_settings(&s)?;
    drop(s);
    get_settings(State(state)).await
}

async fn clear_video_cache(State(state): State<Arc<AppState>>) -> Result<Json<Value>, AppError> {
    let mut removed = 0usize;
    if let Ok(rd) = std::fs::read_dir(&state.paths.video_dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_file() && std::fs::remove_file(&p).is_ok() {
                removed += 1;
            }
        }
    }
    let _ = state
        .db
        .call(|conn, _| {
            conn.execute("UPDATE tracks SET video_file = NULL", [])?;
            Ok(())
        })
        .await;
    Ok(Json(json!({ "ok": true, "removed": removed })))
}

fn dir_bytes(dir: &PathBuf) -> u64 {
    std::fs::read_dir(dir)
        .ok()
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| e.metadata().ok().filter(|m| m.is_file()).map(|m| m.len()))
                .sum()
        })
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Legacy Cover Repair Migration & GitHub Self-Updater
// ---------------------------------------------------------------------------

pub async fn run_cover_repair_if_needed(state: Arc<AppState>) {
    let already_done = state.settings.read().await.cover_repair_v21;
    if already_done {
        return;
    }
    let _ = repair_legacy_covers_inner(&state).await;
    let mut s = state.settings.write().await;
    s.cover_repair_v21 = true;
    let _ = state.paths.save_settings(&s);
}

async fn repair_legacy_covers_inner(state: &Arc<AppState>) -> Result<usize, AppError> {
    let tracks = state.db.list_tracks(false, String::new()).await?;
    if tracks.is_empty() {
        return Ok(0);
    }

    let mut cover_counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for tr in &tracks {
        if let Some(ref cu) = tr.cover_url {
            *cover_counts.entry(cu.clone()).or_insert(0) += 1;
        }
    }

    let mut targets: Vec<TrackDto> = Vec::new();
    for tr in tracks {
        let is_legacy_tr = tr
            .cover_url
            .as_deref()
            .map(|u| u.starts_with("/api/covers/tr_"))
            .unwrap_or(false);
        let is_shared = tr
            .cover_url
            .as_deref()
            .and_then(|u| cover_counts.get(u))
            .copied()
            .unwrap_or(0)
            >= 3;
        let missing = tr.cover_url.is_none();
        let has_spotify = tr.spotify_id.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false);
        if (has_spotify && (missing || is_legacy_tr || is_shared))
            || (is_legacy_tr && tr.cover_remote_url.is_some())
        {
            targets.push(tr);
        }
    }

    if targets.is_empty() {
        return Ok(0);
    }

    let sem = Arc::new(Semaphore::new(6));
    let mut handles = Vec::with_capacity(targets.len());
    for tr in targets {
        let st = state.clone();
        let sem2 = sem.clone();
        handles.push(tokio::spawn(async move {
            let _permit = sem2.acquire().await.ok();
            let mut target_url = if let Some(ref sp_id) = tr.spotify_id {
                st.media
                    .fetch_spotify_track_thumb(sp_id)
                    .await
                    .ok()
                    .flatten()
            } else {
                None
            };
            if target_url.is_none() {
                if let Some(ref remote) = tr.cover_remote_url {
                    let is_tr = tr
                        .cover_url
                        .as_deref()
                        .map(|u| u.starts_with("/api/covers/tr_"))
                        .unwrap_or(false);
                    if !is_tr || tr.spotify_id.is_none() {
                        target_url = Some(remote.clone());
                    }
                }
            }
            if target_url.is_none() {
                target_url = st
                    .media
                    .resolve_track_cover_url(
                        tr.spotify_id.as_deref(),
                        &tr.artist,
                        &tr.title,
                        tr.duration_ms,
                    )
                    .await;
            }
            if let Some(url) = target_url {
                if let Some(fname) = st.media.download_cover_hashed(Some(&url)).await {
                    let _ = st.db.update_track_cover(tr.id, Some(fname), Some(url)).await;
                    return 1usize;
                }
            }
            0usize
        }));
    }

    let mut fixed = 0usize;
    for h in handles {
        if let Ok(n) = h.await {
            fixed += n;
        }
    }
    Ok(fixed)
}

async fn repair_covers_endpoint(State(state): State<Arc<AppState>>) -> Result<Json<Value>, AppError> {
    let repaired = repair_legacy_covers_inner(&state).await?;
    {
        let mut s = state.settings.write().await;
        s.cover_repair_v21 = true;
        let _ = state.paths.save_settings(&s);
    }
    Ok(Json(json!({ "ok": true, "repaired": repaired })))
}

#[derive(Deserialize, Default)]
struct RecsQuery {
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Deserialize)]
struct AlbumSearchQuery {
    q: String,
    #[serde(default = "default_one")]
    page: usize,
    #[serde(default = "default_ten")]
    limit: usize,
}

#[derive(Deserialize)]
struct NativePlaybackPayload {
    playing: bool,
    #[serde(default)]
    has_track: bool,
}

async fn delete_track_video_cache(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
) -> Result<Json<Value>, AppError> {
    let tr = state.media.remove_track_video_cache(id).await?;
    Ok(Json(json!(tr)))
}

async fn get_track_loudness(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
) -> Result<Json<Value>, AppError> {
    let gain = state.media.resolve_track_loudness_gain(id).await;
    Ok(Json(json!({ "ok": true, "track_id": id, "loudness_gain": gain })))
}

async fn playlist_recommendations(
    State(state): State<Arc<AppState>>,
    AxumPath(playlist_id): AxumPath<i64>,
    Query(q): Query<RecsQuery>,
) -> Result<Json<Value>, AppError> {
    let pl = state
        .db
        .get_playlist(playlist_id)
        .await?
        .ok_or_else(|| AppError::not_found("Плейлист не найден"))?;
    let pl_tracks = pl.tracks.unwrap_or_default();
    let mut seeds: Vec<(String, String)> = Vec::new();
    let mut existing_keys = std::collections::HashSet::new();
    let mut existing_urls = std::collections::HashSet::new();
    for t in &pl_tracks {
        existing_keys.insert(format!(
            "{}|{}",
            t.artist.trim().to_lowercase(),
            t.title.trim().to_lowercase()
        ));
        if let Some(ref u) = t.source_url {
            existing_urls.insert(u.clone());
        }
        seeds.push((t.artist.clone(), t.title.clone()));
    }
    if seeds.is_empty() {
        if let Ok(top) = state.db.list_top_seed_artists(8).await {
            for a in top {
                seeds.push((a, String::new()));
            }
        }
    }
    let limit = q.limit.unwrap_or(10).clamp(4, 24);
    let items = state
        .media
        .playlist_recommendations(seeds, existing_keys, existing_urls, q.offset, limit)
        .await?;
    Ok(Json(json!({ "playlist_id": playlist_id, "items": items })))
}

async fn search_albums(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AlbumSearchQuery>,
) -> Result<Json<Value>, AppError> {
    let items = state.media.search_albums(&q.q, q.page, q.limit).await?;
    Ok(Json(json!({
        "query": q.q,
        "page": q.page,
        "has_more": items.len() >= q.limit,
        "items": items
    })))
}

async fn create_share(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<Value>,
) -> Result<Json<Value>, AppError> {
    let token = Uuid::new_v4().simple().to_string()[..10].to_string();
    let port = *state.bound_port.read().await;
    {
        let mut guard = state.shares.lock().await;
        if guard.len() > 64 {
            guard.clear();
        }
        guard.insert(token.clone(), payload);
    }
    Ok(Json(json!({
        "ok": true,
        "token": token,
        "port": port,
        "path": format!("/api/share/{token}")
    })))
}

async fn get_share(
    State(state): State<Arc<AppState>>,
    AxumPath(token): AxumPath<String>,
) -> Result<Json<Value>, AppError> {
    let guard = state.shares.lock().await;
    let data = guard
        .get(&token)
        .cloned()
        .ok_or_else(|| AppError::not_found("Общая ссылка не найдена или устарела"))?;
    Ok(Json(data))
}

async fn decode_qr_image(mut multipart: Multipart) -> Result<Json<Value>, AppError> {
    let mut raw_bytes: Option<Vec<u8>> = None;
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::bad_request(e.to_string()))?
    {
        if field.name() == Some("file") {
            let bytes = field
                .bytes()
                .await
                .map_err(|e| AppError::bad_request(e.to_string()))?;
            raw_bytes = Some(bytes.to_vec());
            break;
        }
    }
    let bytes = raw_bytes.ok_or_else(|| AppError::bad_request("Выберите изображение с QR-кодом"))?;
    let decoded = tokio::task::spawn_blocking(move || -> Result<String, AppError> {
        let img = image::load_from_memory(&bytes)
            .map_err(|e| AppError::bad_request(format!("Не удалось прочитать изображение: {e}")))?;
        let luma = img.to_luma8();
        let mut prepared = rqrr::PreparedImage::prepare(luma);
        for grid in prepared.detect_grids() {
            if let Ok((_, content)) = grid.decode() {
                if !content.trim().is_empty() {
                    return Ok(content.trim().to_string());
                }
            }
        }
        Err(AppError::bad_request("QR-код на изображении не распознан"))
    })
    .await
    .map_err(|e| AppError::internal(format!("Task join error: {e}")))??;
    Ok(Json(json!({ "ok": true, "text": decoded })))
}

async fn update_native_playback_state(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<NativePlaybackPayload>,
) -> Result<Json<Value>, AppError> {
    let guard = state.taskbar_tx.read().await;
    if let Some(ref tx) = *guard {
        let _ = tx.send((payload.playing, payload.has_track));
    }
    Ok(Json(json!({ "ok": true })))
}

async fn take_pending_deep_link(State(state): State<Arc<AppState>>) -> Result<Json<Value>, AppError> {
    let link = state.pending_deep_link.lock().await.take();
    Ok(Json(json!({ "link": link })))
}

async fn open_music_folder(State(state): State<Arc<AppState>>) -> Result<Json<Value>, AppError> {
    let dir = user_music_export_dir(&state.paths);
    let _ = tokio::fs::create_dir_all(&dir).await;
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer.exe").arg(&dir).spawn();
    }
    Ok(Json(json!({ "ok": true, "path": dir.to_string_lossy().to_string() })))
}

fn parse_semver(raw: &str) -> (u64, u64, u64) {
    let clean = raw.trim().trim_start_matches('v').split(['-', '+']).next().unwrap_or("");
    let mut parts = clean.split('.').filter_map(|p| p.parse::<u64>().ok());
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

async fn fetch_latest_github_info(client: &reqwest::Client) -> Result<Value, AppError> {
    let cur = crate::config::APP_VERSION;
    let releases_latest = format!("https://github.com/{}/releases/latest", crate::config::GITHUB_REPO);
    let fallback_release_url = format!("https://github.com/{}/releases", crate::config::GITHUB_REPO);
    let target_asset = if cfg!(target_os = "ios") { "AmorikFM.ipa" } else { "AmorikFM_Setup.exe" };
    let can_self_install = cfg!(windows);

    // 1) Primary: follow GitHub /releases/latest redirect (zero API rate limit, exact published tag)
    if let Ok(resp) = client
        .head(&releases_latest)
        .header("User-Agent", format!("AmorikFM/{cur}"))
        .send()
        .await
    {
        if resp.status().is_success() {
            let final_url = resp.url().to_string();
            if let Some((_, raw_tag)) = final_url.rsplit_once("/releases/tag/") {
                let tag = raw_tag.split(['?', '#']).next().unwrap_or(raw_tag).trim().to_string();
                let latest = tag.trim_start_matches('v').to_string();
                if !latest.is_empty() && parse_semver(&latest) != (0, 0, 0) {
                    let asset_url = format!(
                        "https://github.com/{}/releases/download/{tag}/{target_asset}",
                        crate::config::GITHUB_REPO
                    );
                    let asset_ok = client
                        .head(&asset_url)
                        .header("User-Agent", format!("AmorikFM/{cur}"))
                        .send()
                        .await
                        .map(|r| r.status().is_success())
                        .unwrap_or(false);
                    let dl_url = if asset_ok { Some(asset_url) } else { None };
                    let tag_ver_url = format!(
                        "https://raw.githubusercontent.com/{}/{tag}/version.json",
                        crate::config::GITHUB_REPO
                    );
                    let notes = match client
                        .get(&tag_ver_url)
                        .header("User-Agent", format!("AmorikFM/{cur}"))
                        .send()
                        .await
                    {
                        Ok(r) if r.status().is_success() => r
                            .json::<Value>()
                            .await
                            .ok()
                            .and_then(|v| v["notes"].as_str().map(String::from))
                            .unwrap_or_default(),
                        _ => String::new(),
                    };
                    let has_update = parse_semver(&latest) > parse_semver(cur);
                    return Ok(json!({
                        "app_version": cur,
                        "latest_version": latest,
                        "has_update": has_update,
                        "download_url": dl_url,
                        "release_url": final_url,
                        "notes": notes,
                        "can_auto_install": dl_url.is_some() && can_self_install,
                    }));
                }
            }
        }
    }

    // 2) Secondary: GitHub REST API (exact published tag & browser_download_url)
    let rel_api = format!(
        "https://api.github.com/repos/{}/releases/latest",
        crate::config::GITHUB_REPO
    );
    if let Ok(resp) = client
        .get(&rel_api)
        .header("User-Agent", format!("AmorikFM/{cur}"))
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<Value>().await {
                let tag = val["tag_name"].as_str().unwrap_or(cur);
                let latest = tag.trim_start_matches('v').to_string();
                let mut dl_url: Option<String> = None;
                if let Some(assets) = val["assets"].as_array() {
                    for a in assets {
                        let name = a["name"].as_str().unwrap_or("");
                        if name.eq_ignore_ascii_case(target_asset) {
                            dl_url = a["browser_download_url"].as_str().map(String::from);
                            break;
                        }
                    }
                }
                let release_url = val["html_url"]
                    .as_str()
                    .map(String::from)
                    .unwrap_or_else(|| fallback_release_url.clone());
                let has_update = parse_semver(&latest) > parse_semver(cur);
                return Ok(json!({
                    "app_version": cur,
                    "latest_version": latest,
                    "has_update": has_update,
                    "download_url": dl_url,
                    "release_url": release_url,
                    "notes": val["body"].as_str().unwrap_or(""),
                    "can_auto_install": dl_url.is_some() && can_self_install,
                }));
            }
        }
    }

    // 3) Last resort: version.json on main, ALWAYS pinned to the exact tag URL (never /releases/latest/download/)
    let raw_ver_url = format!(
        "https://raw.githubusercontent.com/{}/main/version.json",
        crate::config::GITHUB_REPO
    );
    let resp = client
        .get(&raw_ver_url)
        .header("User-Agent", format!("AmorikFM/{cur}"))
        .send()
        .await
        .map_err(|e| AppError::bad_gateway(format!("Не удалось проверить GitHub: {e}")))?;
    if !resp.status().is_success() {
        return Err(AppError::bad_gateway(format!(
            "GitHub вернул ошибку {}",
            resp.status()
        )));
    }
    let val: Value = resp.json().await?;
    let latest = val["version"]
        .as_str()
        .unwrap_or(cur)
        .trim_start_matches('v')
        .to_string();
    let tag_asset_url = format!(
        "https://github.com/{}/releases/download/v{latest}/{target_asset}",
        crate::config::GITHUB_REPO
    );
    let head_ok = client
        .head(&tag_asset_url)
        .header("User-Agent", format!("AmorikFM/{cur}"))
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false);
    let dl_url = if head_ok { Some(tag_asset_url) } else { None };
    let release_url = val["release_url"]
        .as_str()
        .map(String::from)
        .unwrap_or(fallback_release_url);
    let has_update = parse_semver(&latest) > parse_semver(cur);
    Ok(json!({
        "app_version": cur,
        "latest_version": latest,
        "has_update": has_update,
        "download_url": dl_url,
        "release_url": release_url,
        "notes": val["notes"].as_str().unwrap_or(""),
        "can_auto_install": dl_url.is_some() && can_self_install,
    }))
}

async fn check_app_update(State(state): State<Arc<AppState>>) -> Result<Json<Value>, AppError> {
    if cfg!(target_os = "ios") {
        return Ok(Json(json!({
            "app_version": crate::config::APP_VERSION,
            "latest_version": crate::config::APP_VERSION,
            "has_update": false,
            "download_url": serde_json::Value::Null,
            "release_url": "",
            "notes": "",
            "can_auto_install": false,
        })));
    }
    let info = fetch_latest_github_info(&state.media.http).await?;
    Ok(Json(info))
}

#[derive(Deserialize, Default)]
struct UpdateInstallPayload {
    download_url: Option<String>,
}

async fn install_app_update(
    State(state): State<Arc<AppState>>,
    payload: Option<Json<UpdateInstallPayload>>,
) -> Result<Json<Value>, AppError> {
    if cfg!(target_os = "ios") {
        return Err(AppError::bad_request(
            "На iOS скачайте AmorikFM.ipa из GitHub Releases и установите поверх через Sideloadly",
        ));
    }
    let mut url = payload.and_then(|p| p.0.download_url).unwrap_or_default();
    if url.trim().is_empty() {
        let info = fetch_latest_github_info(&state.media.http).await?;
        url = info["download_url"]
            .as_str()
            .unwrap_or("")
            .to_string();
    }
    if !url.starts_with("http") {
        return Err(AppError::bad_gateway(
            "Ссылка на установщик не найдена в GitHub Releases",
        ));
    }

    let dl_client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .user_agent(format!("AmorikFM/{}", crate::config::APP_VERSION))
        .build()
        .map_err(|e| AppError::internal(e.to_string()))?;
    let resp = dl_client.get(&url).send().await?;
    if !resp.status().is_success() {
        return Err(AppError::bad_gateway(format!(
            "Не удалось скачать обновление ({})",
            resp.status()
        )));
    }
    let bytes = resp.bytes().await?;
    if bytes.len() < 1_000_000 || &bytes[..2] != b"MZ" {
        return Err(AppError::bad_gateway(
            "Скачанный файл не является установщиком Windows",
        ));
    }

    let setup_path = std::env::temp_dir().join("AmorikFM_Setup_update.exe");
    tokio::fs::write(&setup_path, &bytes).await?;

    let install_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .filter(|d| {
            let low = d.to_string_lossy().to_lowercase();
            !low.contains("\\target\\") && !low.ends_with("\\target")
        })
        .unwrap_or_else(|| state.paths.root_dir.clone());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let exe_name = std::env::current_exe()
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
            .filter(|n| n.eq_ignore_ascii_case("AmorikFMServer.exe"))
            .unwrap_or_else(|| "AmorikFM.exe".to_string());

        let cur_pid = std::process::id();
        let target_dir = install_dir
            .to_string_lossy()
            .trim_end_matches('\\')
            .to_string();
        let setup_str = setup_path.to_string_lossy().to_string();
        let ps_escape = |s: &str| s.replace('\'', "''");

        let ps_script = format!(
            "$pidToWait = {pid}\r\n\
             $installDir = '{dir}'\r\n\
             $setupExe = '{setup}'\r\n\
             $relaunchName = '{exe}'\r\n\
             $deadline = (Get-Date).AddSeconds(10)\r\n\
             while ((Get-Date) -lt $deadline) {{\r\n\
               if (-not (Get-Process -Id $pidToWait -ErrorAction SilentlyContinue)) {{ break }}\r\n\
               Start-Sleep -Milliseconds 150\r\n\
             }}\r\n\
             $normDir = $installDir.TrimEnd('\\').ToLowerInvariant()\r\n\
             Get-Process -ErrorAction SilentlyContinue | Where-Object {{\r\n\
               $_.ProcessName -in @('AmorikFM', 'AmorikFMServer', 'yt-dlp', 'ffmpeg')\r\n\
             }} | ForEach-Object {{\r\n\
               try {{\r\n\
                 $p = $_.Path\r\n\
                 if ($p -and $p.ToLowerInvariant().StartsWith($normDir)) {{\r\n\
                   Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue\r\n\
                 }}\r\n\
               }} catch {{}}\r\n\
             }}\r\n\
             Start-Sleep -Milliseconds 400\r\n\
             $dirArg = '/DIR=\"' + $installDir + '\"'\r\n\
             Start-Process -FilePath $setupExe -ArgumentList @('/SILENT', '/SP-', '/CLOSEAPPLICATIONS', '/FORCECLOSEAPPLICATIONS', '/NORESTART', $dirArg) -Wait\r\n\
             Start-Sleep -Milliseconds 300\r\n\
             $launchExe = Join-Path $installDir $relaunchName\r\n\
             if (-not (Test-Path $launchExe)) {{ $launchExe = Join-Path $installDir 'AmorikFM.exe' }}\r\n\
             if (Test-Path $launchExe) {{\r\n\
               $procName = [System.IO.Path]::GetFileNameWithoutExtension($launchExe)\r\n\
               $running = Get-Process -Name $procName -ErrorAction SilentlyContinue | Where-Object {{\r\n\
                 try {{ $_.Path -and $_.Path.ToLowerInvariant().StartsWith($normDir) }} catch {{ $false }}\r\n\
               }}\r\n\
               if (-not $running) {{ Start-Process -FilePath $launchExe }}\r\n\
             }}\r\n",
            pid = cur_pid,
            dir = ps_escape(&target_dir),
            setup = ps_escape(&setup_str),
            exe = ps_escape(&exe_name),
        );
        let ps_path = std::env::temp_dir().join("amorikfm_apply_update.ps1");
        tokio::fs::write(&ps_path, ps_script.as_bytes()).await?;

        std::process::Command::new("powershell.exe")
            .arg("-NoProfile")
            .arg("-NonInteractive")
            .arg("-ExecutionPolicy")
            .arg("Bypass")
            .arg("-WindowStyle")
            .arg("Hidden")
            .arg("-File")
            .arg(&ps_path)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| AppError::internal(format!("Не удалось запустить установщик: {e}")))?;
    }

    #[cfg(not(windows))]
    {
        let target_dir = install_dir.to_string_lossy().to_string();
        std::process::Command::new(&setup_path)
            .arg("/SILENT")
            .arg("/SP-")
            .arg("/CLOSEAPPLICATIONS")
            .arg("/FORCECLOSEAPPLICATIONS")
            .arg("/RESTARTAPPLICATIONS")
            .arg(format!("/DIR={target_dir}"))
            .spawn()
            .map_err(|e| AppError::internal(format!("Не удалось запустить установщик: {e}")))?;
    }

    tokio::spawn(async {
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        std::process::exit(0);
    });

    Ok(Json(json!({ "ok": true, "restarting": true })))
}
