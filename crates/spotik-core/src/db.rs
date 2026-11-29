use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::config::{AppPaths, CustomColors};
use crate::error::AppError;

#[derive(Debug, Clone)]
pub struct BulkTrackInsert {
    pub title: String,
    pub artist: String,
    pub duration_ms: i64,
    pub source_type: String,
    pub source_url: Option<String>,
    pub source_id: Option<String>,
    pub source_title: Option<String>,
    pub cover_file: Option<String>,
    pub cover_remote_url: Option<String>,
    pub spotify_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileTrack {
    pub title: String,
    pub artist: String,
    pub duration_ms: i64,
    pub source_type: String,
    pub source_url: Option<String>,
    pub source_id: Option<String>,
    pub source_title: Option<String>,
    pub spotify_id: Option<String>,
    pub spotify_uri: Option<String>,
    pub cover_remote_url: Option<String>,
    pub is_explicit: bool,
    pub is_liked: bool,
}

impl Default for ProfileTrack {
    fn default() -> Self {
        Self {
            title: String::new(),
            artist: String::new(),
            duration_ms: 0,
            source_type: "youtube".to_string(),
            source_url: None,
            source_id: None,
            source_title: None,
            spotify_id: None,
            spotify_uri: None,
            cover_remote_url: None,
            is_explicit: false,
            is_liked: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfilePlaylist {
    pub name: String,
    pub description: String,
    pub author: String,
    pub spotify_id: Option<String>,
    pub is_pinned: bool,
    pub kind: String,
    pub release_year: Option<String>,
    pub cover_remote_url: Option<String>,
    pub tracks: Vec<ProfileTrack>,
}

impl Default for ProfilePlaylist {
    fn default() -> Self {
        Self {
            name: "Плейлист".to_string(),
            description: String::new(),
            author: "Вы".to_string(),
            spotify_id: None,
            is_pinned: false,
            kind: "playlist".to_string(),
            release_year: None,
            cover_remote_url: None,
            tracks: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileSnapshot {
    pub app: String,
    pub schema_version: i64,
    pub updated_at: String,
    pub theme: Option<String>,
    pub custom_colors: Option<CustomColors>,
    pub playlists: Vec<ProfilePlaylist>,
    pub liked_tracks: Vec<ProfileTrack>,
}

impl Default for ProfileSnapshot {
    fn default() -> Self {
        Self {
            app: "AmorikFM".to_string(),
            schema_version: 2,
            updated_at: utc_now(),
            theme: None,
            custom_colors: None,
            playlists: Vec::new(),
            liked_tracks: Vec::new(),
        }
    }
}

pub fn utc_now() -> String {
    Utc::now().to_rfc3339()
}

pub fn loudness_db_to_gain(db: Option<f64>) -> f64 {
    match db {
        Some(v) if v.is_finite() => {
            let g = 10.0_f64.powf((-v).clamp(-15.0, 9.0) / 20.0);
            (g * 1000.0).round() / 1000.0
        }
        _ => 1.0,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackDto {
    pub id: i64,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_ms: i64,
    pub source_type: String,
    pub source_url: Option<String>,
    pub source_id: Option<String>,
    pub source_title: Option<String>,
    pub spotify_id: Option<String>,
    pub spotify_uri: Option<String>,
    pub cover_url: Option<String>,
    pub cover_remote_url: Option<String>,
    pub is_cached: bool,
    pub is_video_cached: bool,
    pub audio_file: Option<String>,
    pub audio_mime: Option<String>,
    pub stream_url: String,
    pub video_file: Option<String>,
    pub has_video: Option<bool>,
    pub loudness_db: Option<f64>,
    pub loudness_gain: f64,
    pub accent_color: Option<String>,
    pub is_explicit: bool,
    pub is_liked: bool,
    pub play_count: i64,
    #[serde(default)]
    pub listened_ms: i64,
    pub last_played_at: Option<String>,
    pub added_at: String,
    pub has_lyrics: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtistStatDto {
    pub artist: String,
    pub play_count: i64,
    pub listened_ms: i64,
    pub track_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListeningStatsDto {
    pub total_plays: i64,
    pub played_tracks: i64,
    pub total_tracks: i64,
    pub total_listened_ms: i64,
    pub top_tracks: Vec<TrackDto>,
    pub recent_tracks: Vec<TrackDto>,
    pub top_artists: Vec<ArtistStatDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistDto {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub author: String,
    pub kind: String,
    pub release_year: Option<String>,
    pub cover_url: Option<String>,
    pub cover_remote_url: Option<String>,
    pub spotify_id: Option<String>,
    pub is_pinned: bool,
    pub track_count: i64,
    pub cached_count: i64,
    pub total_duration_ms: i64,
    pub created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tracks: Option<Vec<TrackDto>>,
}

#[derive(Debug, Deserialize)]
struct SeedFile {
    playlist: SeedPlaylist,
    tracks: Vec<SeedTrack>,
}

#[derive(Debug, Deserialize)]
struct SeedPlaylist {
    spotify_id: Option<String>,
    name: Option<String>,
    author: Option<String>,
    cover_file: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SeedTrack {
    spotify_id: Option<String>,
    spotify_uri: Option<String>,
    title: String,
    artist: String,
    duration_ms: Option<i64>,
    is_explicit: Option<bool>,
    cover_file: Option<String>,
    accent_color: Option<String>,
}

#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
    paths: AppPaths,
}

impl Database {
    pub fn open(paths: &AppPaths) -> Result<Self, AppError> {
        paths.ensure_dirs()?;
        let conn = Connection::open(&paths.db_path)?;
        conn.execute_batch(
            "
            PRAGMA foreign_keys = ON;
            PRAGMA journal_mode = WAL;
            PRAGMA busy_timeout = 10000;
            ",
        )?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
            paths: paths.clone(),
        };
        db.init_schema_sync()?;
        Ok(db)
    }

    pub async fn call<F, T>(&self, f: F) -> Result<T, AppError>
    where
        F: FnOnce(&mut Connection, &AppPaths) -> Result<T, AppError> + Send + 'static,
        T: Send + 'static,
    {
        let conn = self.conn.clone();
        let paths = self.paths.clone();
        tokio::task::spawn_blocking(move || {
            let mut guard = conn
                .lock()
                .map_err(|_| AppError::internal("SQLite lock poisoned"))?;
            f(&mut guard, &paths)
        })
        .await
        .map_err(|e| AppError::internal(format!("Task join error: {e}")))?
    }

    fn init_schema_sync(&self) -> Result<(), AppError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| AppError::internal("SQLite lock poisoned"))?;

        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS playlists (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                description TEXT DEFAULT '',
                author TEXT DEFAULT 'Вы',
                kind TEXT DEFAULT 'playlist',
                release_year TEXT,
                cover_file TEXT,
                spotify_id TEXT UNIQUE,
                is_pinned INTEGER DEFAULT 0,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS tracks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                artist TEXT NOT NULL,
                duration_ms INTEGER DEFAULT 0,
                source_type TEXT NOT NULL,
                source_url TEXT,
                source_id TEXT,
                source_title TEXT,
                spotify_id TEXT UNIQUE,
                spotify_uri TEXT,
                cover_file TEXT,
                audio_file TEXT,
                audio_mime TEXT,
                accent_color TEXT,
                is_explicit INTEGER DEFAULT 0,
                is_liked INTEGER DEFAULT 0,
                play_count INTEGER DEFAULT 0,
                listened_ms INTEGER DEFAULT 0,
                last_played_at TEXT,
                added_at TEXT NOT NULL,
                lyrics TEXT,
                lyrics_synced TEXT
            );

            CREATE TABLE IF NOT EXISTS playlist_tracks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
                track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
                position INTEGER NOT NULL,
                added_at TEXT NOT NULL,
                UNIQUE(playlist_id, track_id)
            );

            CREATE INDEX IF NOT EXISTS idx_playlist_tracks_order
                ON playlist_tracks(playlist_id, position);
            CREATE INDEX IF NOT EXISTS idx_tracks_source
                ON tracks(source_type, source_id);
            CREATE INDEX IF NOT EXISTS idx_tracks_source_url
                ON tracks(source_url);
            CREATE INDEX IF NOT EXISTS idx_tracks_spotify_id
                ON tracks(spotify_id);
            ",
        )?;

        ensure_extra_columns(&conn)?;
        seed_spotify_playlist(&mut conn, &self.paths)?;
        Ok(())
    }

    pub async fn list_playlists(&self) -> Result<Vec<PlaylistDto>, AppError> {
        self.call(|conn, paths| {
            let mut stmt = conn.prepare(
                "
                SELECT
                    p.id, p.name, p.description, p.author, p.kind, p.release_year, p.cover_file, p.cover_remote_url,
                    p.spotify_id, p.is_pinned, p.created_at,
                    COUNT(t.id) AS track_count,
                    COALESCE(SUM(t.duration_ms), 0) AS total_duration_ms
                FROM playlists p
                LEFT JOIN playlist_tracks pt ON pt.playlist_id = p.id
                LEFT JOIN tracks t ON t.id = pt.track_id
                GROUP BY p.id
                ORDER BY p.is_pinned DESC, p.id ASC
                ",
            )?;
            let mut rows = stmt.query_map([], |row| {
                let id: i64 = row.get("id")?;
                let cover_file: Option<String> = row.get("cover_file")?;
                let cover_remote_url: Option<String> = row.get("cover_remote_url").unwrap_or(None);
                let has_cover = cover_file
                    .as_ref()
                    .map(|f| paths.covers_dir.join(f).is_file())
                    .unwrap_or(false);
                let kind_raw: Option<String> = row.get("kind").unwrap_or(None);
                let kind = match kind_raw.as_deref() {
                    Some("album") => "album".to_string(),
                    _ => "playlist".to_string(),
                };
                Ok(PlaylistDto {
                    id,
                    name: row.get("name")?,
                    description: row.get::<_, Option<String>>("description")?.unwrap_or_default(),
                    author: row
                        .get::<_, Option<String>>("author")?
                        .unwrap_or_else(|| "Вы".to_string()),
                    kind,
                    release_year: row.get("release_year").unwrap_or(None),
                    cover_url: if has_cover {
                        cover_file.map(|f| format!("/api/covers/{f}"))
                    } else {
                        cover_remote_url.clone()
                    },
                    cover_remote_url,
                    spotify_id: row.get("spotify_id")?,
                    is_pinned: row.get::<_, i64>("is_pinned")? != 0,
                    track_count: row.get("track_count")?,
                    cached_count: 0,
                    total_duration_ms: row.get("total_duration_ms")?,
                    created_at: row.get("created_at")?,
                    tracks: None,
                })
            })?;

            let mut list = Vec::new();
            for item in rows.by_ref() {
                list.push(item?);
            }
            drop(rows);
            drop(stmt);

            for pl in &mut list {
                let mut t_stmt = conn.prepare(
                    "SELECT t.audio_file FROM playlist_tracks pt JOIN tracks t ON t.id = pt.track_id WHERE pt.playlist_id = ?",
                )?;
                let files = t_stmt.query_map([pl.id], |r| r.get::<_, Option<String>>(0))?;
                let mut count = 0;
                for f in files {
                    if let Some(fname) = f? {
                        if paths.audio_dir.join(fname).is_file() {
                            count += 1;
                        }
                    }
                }
                pl.cached_count = count;
            }
            Ok(list)
        })
        .await
    }

    pub async fn get_playlist(&self, playlist_id: i64) -> Result<Option<PlaylistDto>, AppError> {
        self.call(move |conn, paths| get_playlist_sync(conn, paths, playlist_id))
            .await
    }

    pub async fn create_playlist(
        &self,
        name: String,
        description: String,
        author: String,
        cover_file: Option<String>,
    ) -> Result<PlaylistDto, AppError> {
        self.create_playlist_with_kind(
            name,
            description,
            author,
            cover_file,
            "playlist".to_string(),
            None,
        )
        .await
    }

    pub async fn create_playlist_with_kind(
        &self,
        name: String,
        description: String,
        author: String,
        cover_file: Option<String>,
        kind: String,
        release_year: Option<String>,
    ) -> Result<PlaylistDto, AppError> {
        self.call(move |conn, paths| {
            let now = utc_now();
            let clean_kind = if kind.trim() == "album" { "album" } else { "playlist" };
            let clean_year = release_year
                .map(|y| y.trim().to_string())
                .filter(|y| !y.is_empty());
            conn.execute(
                "INSERT INTO playlists (name, description, author, cover_file, kind, release_year, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    name.trim(),
                    description.trim(),
                    if author.trim().is_empty() { "Вы" } else { author.trim() },
                    cover_file,
                    clean_kind,
                    clean_year,
                    now
                ],
            )?;
            let id = conn.last_insert_rowid();
            get_playlist_sync(conn, paths, id)?
                .ok_or_else(|| AppError::internal("Не удалось прочитать созданный плейлист"))
        })
        .await
    }

    pub async fn update_playlist(
        &self,
        playlist_id: i64,
        name: Option<String>,
        description: Option<String>,
        cover_file: Option<String>,
    ) -> Result<Option<PlaylistDto>, AppError> {
        self.update_playlist_full(playlist_id, name, description, cover_file, None, None)
            .await
    }

    pub async fn update_playlist_full(
        &self,
        playlist_id: i64,
        name: Option<String>,
        description: Option<String>,
        cover_file: Option<String>,
        kind: Option<String>,
        author: Option<String>,
    ) -> Result<Option<PlaylistDto>, AppError> {
        self.call(move |conn, paths| {
            if let Some(n) = name {
                conn.execute(
                    "UPDATE playlists SET name = ?1 WHERE id = ?2",
                    params![n.trim(), playlist_id],
                )?;
            }
            if let Some(d) = description {
                conn.execute(
                    "UPDATE playlists SET description = ?1 WHERE id = ?2",
                    params![d.trim(), playlist_id],
                )?;
            }
            if let Some(c) = cover_file {
                conn.execute(
                    "UPDATE playlists SET cover_file = ?1 WHERE id = ?2",
                    params![c, playlist_id],
                )?;
            }
            if let Some(k) = kind {
                let ck = if k.trim() == "album" { "album" } else { "playlist" };
                conn.execute(
                    "UPDATE playlists SET kind = ?1 WHERE id = ?2",
                    params![ck, playlist_id],
                )?;
            }
            if let Some(a) = author {
                let ca = if a.trim().is_empty() { "Вы" } else { a.trim() };
                conn.execute(
                    "UPDATE playlists SET author = ?1 WHERE id = ?2",
                    params![ca, playlist_id],
                )?;
            }
            get_playlist_sync(conn, paths, playlist_id)
        })
        .await
    }

    pub async fn delete_playlist(&self, playlist_id: i64) -> Result<bool, AppError> {
        self.call(move |conn, _| {
            let changed = conn.execute("DELETE FROM playlists WHERE id = ?1", [playlist_id])?;
            Ok(changed > 0)
        })
        .await
    }

    pub async fn list_tracks(&self, liked_only: bool, query: String) -> Result<Vec<TrackDto>, AppError> {
        self.call(move |conn, paths| {
            let mut sql = String::from("SELECT * FROM tracks WHERE 1=1");
            if liked_only {
                sql.push_str(" AND is_liked = 1");
            }
            let q_trimmed = query.trim().to_lowercase();
            if !q_trimmed.is_empty() {
                sql.push_str(" AND (LOWER(title) LIKE ?1 OR LOWER(artist) LIKE ?1)");
            }
            sql.push_str(" ORDER BY id DESC");

            let mut stmt = conn.prepare(&sql)?;
            let rows = if q_trimmed.is_empty() {
                stmt.query_map([], |row| Ok(row_to_track(row, paths, None)))?
                    .collect::<Result<Vec<_>, _>>()?
            } else {
                let like = format!("%{q_trimmed}%");
                stmt.query_map([like], |row| Ok(row_to_track(row, paths, None)))?
                    .collect::<Result<Vec<_>, _>>()?
            };
            Ok(rows)
        })
        .await
    }

    pub async fn get_track(&self, track_id: i64) -> Result<Option<TrackDto>, AppError> {
        self.call(move |conn, paths| get_track_sync(conn, paths, track_id))
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_or_find_track(
        &self,
        title: String,
        artist: String,
        duration_ms: i64,
        source_type: String,
        source_url: Option<String>,
        source_id: Option<String>,
        source_title: Option<String>,
        cover_file: Option<String>,
        cover_remote_url: Option<String>,
        audio_file: Option<String>,
        audio_mime: Option<String>,
        spotify_id: Option<String>,
    ) -> Result<TrackDto, AppError> {
        self.call(move |conn, paths| {
            if let Some(ref sid) = source_id {
                if source_type == "youtube" || source_type == "soundcloud" || source_type == "yandex_import" {
                    let existing: Option<i64> = conn
                        .query_row(
                            "SELECT id FROM tracks WHERE source_type = ?1 AND source_id = ?2",
                            params![source_type, sid],
                            |r| r.get(0),
                        )
                        .optional()?;
                    if let Some(id) = existing {
                        return get_track_sync(conn, paths, id)?
                            .ok_or_else(|| AppError::internal("Track disappeared"));
                    }
                }
            }
            if let Some(ref su) = source_url {
                if !su.trim().is_empty() {
                    let existing: Option<i64> = conn
                        .query_row(
                            "SELECT id FROM tracks WHERE source_url = ?1",
                            [su.trim()],
                            |r| r.get(0),
                        )
                        .optional()?;
                    if let Some(id) = existing {
                        return get_track_sync(conn, paths, id)?
                            .ok_or_else(|| AppError::internal("Track disappeared"));
                    }
                }
            }
            if let Some(ref sp_id) = spotify_id {
                let existing: Option<i64> = conn
                    .query_row(
                        "SELECT id FROM tracks WHERE spotify_id = ?1",
                        [sp_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(id) = existing {
                    return get_track_sync(conn, paths, id)?
                        .ok_or_else(|| AppError::internal("Track disappeared"));
                }
            }

            let now = utc_now();
            let clean_title = if title.trim().is_empty() {
                "Без названия"
            } else {
                title.trim()
            };
            let clean_artist = if artist.trim().is_empty() {
                "Неизвестный исполнитель"
            } else {
                artist.trim()
            };
            conn.execute(
                "
                INSERT INTO tracks (
                    title, artist, duration_ms, source_type, source_url, source_id,
                    source_title, spotify_id, cover_file, cover_remote_url, audio_file, audio_mime, added_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                ",
                params![
                    clean_title,
                    clean_artist,
                    duration_ms.max(0),
                    source_type,
                    source_url,
                    source_id,
                    source_title,
                    spotify_id,
                    cover_file,
                    cover_remote_url,
                    audio_file,
                    audio_mime,
                    now
                ],
            )?;
            let id = conn.last_insert_rowid();
            get_track_sync(conn, paths, id)?
                .ok_or_else(|| AppError::internal("Failed to load created track"))
        })
        .await
    }

    pub async fn bulk_import_tracks_to_playlist(
        &self,
        playlist_id: Option<i64>,
        items: Vec<BulkTrackInsert>,
    ) -> Result<Vec<TrackDto>, AppError> {
        self.call(move |conn, paths| {
            let tx = conn.unchecked_transaction()?;
            let now = utc_now();
            let mut next_pos: i64 = if let Some(pl_id) = playlist_id {
                tx.query_row(
                    "SELECT COALESCE(MAX(position), -1) + 1 FROM playlist_tracks WHERE playlist_id = ?1",
                    [pl_id],
                    |r| r.get(0),
                )?
            } else {
                0
            };

            let mut out = Vec::with_capacity(items.len());
            {
                let mut stmt_by_url = tx.prepare_cached("SELECT id FROM tracks WHERE source_url = ?1")?;
                let mut stmt_by_src = tx.prepare_cached("SELECT id FROM tracks WHERE source_type = ?1 AND source_id = ?2")?;
                let mut stmt_by_sp = tx.prepare_cached("SELECT id FROM tracks WHERE spotify_id = ?1")?;
                let mut stmt_ins_tr = tx.prepare_cached(
                    "INSERT INTO tracks (title, artist, duration_ms, source_type, source_url, source_id, source_title, spotify_id, cover_file, cover_remote_url, added_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                )?;
                let mut stmt_upd_cov = tx.prepare_cached(
                    "UPDATE tracks SET cover_remote_url = COALESCE(cover_remote_url, ?1) WHERE id = ?2",
                )?;
                let mut stmt_ins_pt = tx.prepare_cached(
                    "INSERT OR IGNORE INTO playlist_tracks (playlist_id, track_id, position, added_at) VALUES (?1, ?2, ?3, ?4)",
                )?;
                let mut stmt_get_tr = tx.prepare_cached("SELECT * FROM tracks WHERE id = ?1")?;

                for item in items {
                    let mut track_id: Option<i64> = None;
                    if let Some(ref su) = item.source_url {
                        if !su.trim().is_empty() {
                            track_id = stmt_by_url.query_row([su.trim()], |r| r.get(0)).optional()?;
                        }
                    }
                    if track_id.is_none() {
                        if let Some(ref sid) = item.source_id {
                            if !sid.is_empty()
                                && (item.source_type == "youtube"
                                    || item.source_type == "soundcloud"
                                    || item.source_type == "yandex_import")
                            {
                                track_id = stmt_by_src
                                    .query_row(params![item.source_type, sid], |r| r.get(0))
                                    .optional()?;
                            }
                        }
                    }
                    if track_id.is_none() {
                        if let Some(ref sp) = item.spotify_id {
                            if !sp.trim().is_empty() {
                                track_id = stmt_by_sp.query_row([sp.trim()], |r| r.get(0)).optional()?;
                            }
                        }
                    }

                    let tid = if let Some(existing_id) = track_id {
                        if item.cover_remote_url.is_some() {
                            let _ = stmt_upd_cov.execute(params![item.cover_remote_url, existing_id]);
                        }
                        existing_id
                    } else {
                        let clean_title = if item.title.trim().is_empty() {
                            "Без названия"
                        } else {
                            item.title.trim()
                        };
                        let clean_artist = if item.artist.trim().is_empty() {
                            "Неизвестный исполнитель"
                        } else {
                            item.artist.trim()
                        };
                        stmt_ins_tr.execute(params![
                            clean_title,
                            clean_artist,
                            item.duration_ms.max(0),
                            item.source_type,
                            item.source_url,
                            item.source_id,
                            item.source_title,
                            item.spotify_id,
                            item.cover_file,
                            item.cover_remote_url,
                            now,
                        ])?;
                        tx.last_insert_rowid()
                    };

                    if let Some(pl_id) = playlist_id {
                        let inserted = stmt_ins_pt.execute(params![pl_id, tid, next_pos, now])?;
                        if inserted > 0 {
                            next_pos += 1;
                        }
                    }

                    if let Some(dto) = stmt_get_tr.query_row([tid], |r| Ok(row_to_track(r, paths, None))).optional()? {
                        out.push(dto);
                    }
                }
            }
            tx.commit()?;
            Ok(out)
        })
        .await
    }

    pub async fn add_track_to_playlist(&self, playlist_id: i64, track_id: i64) -> Result<bool, AppError> {
        self.call(move |conn, _| {
            let exists: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM playlist_tracks WHERE playlist_id = ?1 AND track_id = ?2",
                    params![playlist_id, track_id],
                    |r| r.get(0),
                )
                .optional()?;
            if exists.is_some() {
                return Ok(false);
            }
            let next_pos: i64 = conn.query_row(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM playlist_tracks WHERE playlist_id = ?1",
                [playlist_id],
                |r| r.get(0),
            )?;
            let now = utc_now();
            conn.execute(
                "INSERT INTO playlist_tracks (playlist_id, track_id, position, added_at) VALUES (?1, ?2, ?3, ?4)",
                params![playlist_id, track_id, next_pos, now],
            )?;
            Ok(true)
        })
        .await
    }

    pub async fn remove_track_from_playlist(&self, playlist_id: i64, track_id: i64) -> Result<bool, AppError> {
        self.call(move |conn, _| {
            let removed = conn.execute(
                "DELETE FROM playlist_tracks WHERE playlist_id = ?1 AND track_id = ?2",
                params![playlist_id, track_id],
            )?;
            if removed == 0 {
                return Ok(false);
            }
            let mut stmt = conn.prepare(
                "SELECT id FROM playlist_tracks WHERE playlist_id = ?1 ORDER BY position ASC, id ASC",
            )?;
            let ids: Vec<i64> = stmt
                .query_map([playlist_id], |r| r.get(0))?
                .collect::<Result<Vec<_>, _>>()?;
            drop(stmt);
            for (idx, row_id) in ids.iter().enumerate() {
                conn.execute(
                    "UPDATE playlist_tracks SET position = ?1 WHERE id = ?2",
                    params![idx as i64, row_id],
                )?;
            }
            Ok(true)
        })
        .await
    }

    pub async fn reorder_playlist(&self, playlist_id: i64, track_ids: Vec<i64>) -> Result<(), AppError> {
        self.call(move |conn, _| {
            for (idx, tid) in track_ids.iter().enumerate() {
                conn.execute(
                    "UPDATE playlist_tracks SET position = ?1 WHERE playlist_id = ?2 AND track_id = ?3",
                    params![idx as i64, playlist_id, tid],
                )?;
            }
            Ok(())
        })
        .await
    }

    pub async fn update_track_metadata(
        &self,
        track_id: i64,
        title: Option<String>,
        artist: Option<String>,
    ) -> Result<Option<TrackDto>, AppError> {
        self.call(move |conn, paths| {
            if let Some(t) = title {
                conn.execute("UPDATE tracks SET title = ?1 WHERE id = ?2", params![t.trim(), track_id])?;
            }
            if let Some(a) = artist {
                conn.execute("UPDATE tracks SET artist = ?1 WHERE id = ?2", params![a.trim(), track_id])?;
            }
            get_track_sync(conn, paths, track_id)
        })
        .await
    }

    pub async fn set_track_liked(&self, track_id: i64, liked: Option<bool>) -> Result<Option<TrackDto>, AppError> {
        self.call(move |conn, paths| {
            let current: Option<i64> = conn
                .query_row("SELECT is_liked FROM tracks WHERE id = ?1", [track_id], |r| r.get(0))
                .optional()?;
            let Some(cur) = current else {
                return Ok(None);
            };
            let next = liked.unwrap_or(cur == 0);
            conn.execute(
                "UPDATE tracks SET is_liked = ?1 WHERE id = ?2",
                params![if next { 1 } else { 0 }, track_id],
            )?;
            get_track_sync(conn, paths, track_id)
        })
        .await
    }

    pub async fn increment_play_count(&self, track_id: i64) -> Result<Option<TrackDto>, AppError> {
        self.call(move |conn, paths| {
            let now = utc_now();
            conn.execute(
                "UPDATE tracks SET play_count = COALESCE(play_count, 0) + 1, last_played_at = ?1 WHERE id = ?2",
                params![now, track_id],
            )?;
            get_track_sync(conn, paths, track_id)
        })
        .await
    }

    pub async fn add_listen_ms(&self, track_id: i64, delta_ms: i64) -> Result<Option<TrackDto>, AppError> {
        let clamped = delta_ms.clamp(0, 600_000);
        self.call(move |conn, paths| {
            if clamped > 0 {
                let now = utc_now();
                conn.execute(
                    "UPDATE tracks SET listened_ms = COALESCE(listened_ms, 0) + ?1, last_played_at = COALESCE(last_played_at, ?2) WHERE id = ?3",
                    params![clamped, now, track_id],
                )?;
            }
            get_track_sync(conn, paths, track_id)
        })
        .await
    }

    pub async fn get_listening_stats(&self) -> Result<ListeningStatsDto, AppError> {
        self.call(|conn, paths| {
            let (total_plays, played_tracks, total_tracks, total_listened_ms): (i64, i64, i64, i64) =
                conn.query_row(
                    "
                    SELECT
                        COALESCE(SUM(COALESCE(play_count, 0)), 0),
                        COALESCE(SUM(CASE WHEN COALESCE(play_count, 0) > 0 THEN 1 ELSE 0 END), 0),
                        COUNT(*),
                        COALESCE(SUM(
                            CASE
                                WHEN COALESCE(listened_ms, 0) > 0 THEN listened_ms
                                ELSE COALESCE(play_count, 0) * COALESCE(duration_ms, 0)
                            END
                        ), 0)
                    FROM tracks
                    ",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )?;

            let mut top_stmt = conn.prepare(
                "
                SELECT * FROM tracks
                WHERE COALESCE(play_count, 0) > 0 OR COALESCE(listened_ms, 0) > 0
                ORDER BY COALESCE(play_count, 0) DESC, COALESCE(listened_ms, 0) DESC, COALESCE(last_played_at, '') DESC, id DESC
                LIMIT 25
                ",
            )?;
            let top_tracks: Vec<TrackDto> = top_stmt
                .query_map([], |r| Ok(row_to_track(r, paths, None)))?
                .collect::<Result<Vec<_>, _>>()?;

            let mut recent_stmt = conn.prepare(
                "
                SELECT * FROM tracks
                WHERE last_played_at IS NOT NULL AND TRIM(last_played_at) != ''
                ORDER BY last_played_at DESC, id DESC
                LIMIT 12
                ",
            )?;
            let recent_tracks: Vec<TrackDto> = recent_stmt
                .query_map([], |r| Ok(row_to_track(r, paths, None)))?
                .collect::<Result<Vec<_>, _>>()?;

            let mut artist_stmt = conn.prepare(
                "
                SELECT
                    MIN(artist) AS artist_name,
                    COALESCE(SUM(COALESCE(play_count, 0)), 0) AS plays,
                    COALESCE(SUM(
                        CASE
                            WHEN COALESCE(listened_ms, 0) > 0 THEN listened_ms
                            ELSE COALESCE(play_count, 0) * COALESCE(duration_ms, 0)
                        END
                    ), 0) AS total_ms,
                    COUNT(*) AS tracks_cnt
                FROM tracks
                WHERE COALESCE(play_count, 0) > 0 OR COALESCE(listened_ms, 0) > 0
                GROUP BY LOWER(TRIM(artist))
                ORDER BY plays DESC, total_ms DESC, tracks_cnt DESC
                LIMIT 12
                ",
            )?;
            let top_artists: Vec<ArtistStatDto> = artist_stmt
                .query_map([], |r| {
                    Ok(ArtistStatDto {
                        artist: r.get::<_, String>(0)?,
                        play_count: r.get(1)?,
                        listened_ms: r.get(2)?,
                        track_count: r.get(3)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;

            Ok(ListeningStatsDto {
                total_plays,
                played_tracks,
                total_tracks,
                total_listened_ms,
                top_tracks,
                recent_tracks,
                top_artists,
            })
        })
        .await
    }

    pub async fn reset_listening_stats(&self) -> Result<(), AppError> {
        self.call(|conn, _| {
            conn.execute(
                "UPDATE tracks SET play_count = 0, listened_ms = 0, last_played_at = NULL",
                [],
            )?;
            Ok(())
        })
        .await
    }

    pub async fn update_track_media(
        &self,
        track_id: i64,
        source_url: Option<String>,
        source_id: Option<String>,
        source_title: Option<String>,
        cover_file: Option<String>,
        audio_file: Option<Option<String>>,
        audio_mime: Option<Option<String>>,
        video_file: Option<Option<String>>,
        has_video: Option<Option<bool>>,
        duration_ms: Option<i64>,
    ) -> Result<Option<TrackDto>, AppError> {
        self.call(move |conn, paths| {
            if let Some(v) = source_url {
                let canonical = canonical_source_type("", Some(&v));
                conn.execute("UPDATE tracks SET source_url = ?1 WHERE id = ?2", params![v, track_id])?;
                if !canonical.is_empty() {
                    conn.execute("UPDATE tracks SET source_type = ?1 WHERE id = ?2", params![canonical, track_id])?;
                    if canonical != "youtube" {
                        conn.execute("UPDATE tracks SET video_file = NULL, has_video = NULL WHERE id = ?1", [track_id])?;
                    }
                }
            }
            if let Some(v) = source_id {
                conn.execute("UPDATE tracks SET source_id = ?1 WHERE id = ?2", params![v, track_id])?;
            }
            if let Some(v) = source_title {
                conn.execute("UPDATE tracks SET source_title = ?1 WHERE id = ?2", params![v, track_id])?;
            }
            if let Some(v) = cover_file {
                conn.execute("UPDATE tracks SET cover_file = ?1 WHERE id = ?2", params![v, track_id])?;
            }
            if let Some(v) = audio_file {
                conn.execute("UPDATE tracks SET audio_file = ?1 WHERE id = ?2", params![v, track_id])?;
            }
            if let Some(v) = audio_mime {
                conn.execute("UPDATE tracks SET audio_mime = ?1 WHERE id = ?2", params![v, track_id])?;
            }
            if let Some(v) = video_file {
                conn.execute("UPDATE tracks SET video_file = ?1 WHERE id = ?2", params![v, track_id])?;
            }
            if let Some(v) = has_video {
                let flag = v.map(|b| if b { 1i64 } else { 0i64 });
                conn.execute("UPDATE tracks SET has_video = ?1 WHERE id = ?2", params![flag, track_id])?;
            }
            if let Some(d) = duration_ms {
                conn.execute("UPDATE tracks SET duration_ms = ?1 WHERE id = ?2", params![d, track_id])?;
            }
            get_track_sync(conn, paths, track_id)
        })
        .await
    }

    pub async fn update_track_cover(
        &self,
        track_id: i64,
        cover_file: Option<String>,
        cover_remote_url: Option<String>,
    ) -> Result<Option<TrackDto>, AppError> {
        self.call(move |conn, paths| {
            if let Some(v) = cover_file {
                conn.execute("UPDATE tracks SET cover_file = ?1 WHERE id = ?2", params![v, track_id])?;
            }
            if let Some(u) = cover_remote_url {
                conn.execute("UPDATE tracks SET cover_remote_url = ?1 WHERE id = ?2", params![u, track_id])?;
            }
            get_track_sync(conn, paths, track_id)
        })
        .await
    }

    pub async fn set_track_loudness_db(&self, track_id: i64, loudness_db: f64) -> Result<(), AppError> {
        self.call(move |conn, _| {
            if loudness_db.is_finite() {
                conn.execute(
                    "UPDATE tracks SET loudness_db = ?1 WHERE id = ?2",
                    params![loudness_db, track_id],
                )?;
            }
            Ok(())
        })
        .await
    }

    pub async fn set_track_album(&self, track_id: i64, album: Option<String>) -> Result<(), AppError> {
        self.call(move |conn, _| {
            let clean = album.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            conn.execute("UPDATE tracks SET album = ?1 WHERE id = ?2", params![clean, track_id])?;
            Ok(())
        })
        .await
    }

    pub async fn list_top_seed_artists(&self, limit: usize) -> Result<Vec<String>, AppError> {
        self.call(move |conn, _| {
            let mut stmt = conn.prepare(
                "
                SELECT artist,
                       SUM(play_count * 3 + CASE WHEN is_liked = 1 THEN 5 ELSE 0 END + (listened_ms / 60000) + 1) AS weight
                FROM tracks
                WHERE TRIM(artist) != '' AND artist != 'Неизвестный исполнитель'
                GROUP BY LOWER(artist)
                ORDER BY weight DESC, MAX(id) DESC
                LIMIT ?1
                ",
            )?;
            let rows = stmt
                .query_map([limit.max(1) as i64], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
        .await
    }

    pub async fn set_track_source_type(&self, track_id: i64, source_type: String) -> Result<(), AppError> {
        self.call(move |conn, _| {
            let src_url: Option<String> = conn
                .query_row("SELECT source_url FROM tracks WHERE id = ?1", [track_id], |r| r.get(0))
                .optional()?
                .flatten();
            let final_type = normalized_source_type(&source_type, src_url.as_deref());
            conn.execute(
                "UPDATE tracks SET source_type = ?1 WHERE id = ?2",
                params![final_type, track_id],
            )?;
            if final_type != "youtube" {
                let _ = conn.execute("UPDATE tracks SET video_file = NULL, has_video = NULL WHERE id = ?1", [track_id]);
            }
            Ok(())
        })
        .await
    }

    pub async fn get_track_lyrics(&self, track_id: i64) -> Result<Option<(Option<String>, Option<String>)>, AppError> {
        self.call(move |conn, _| {
            conn.query_row(
                "SELECT lyrics, lyrics_synced FROM tracks WHERE id = ?1",
                [track_id],
                |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?)),
            )
            .optional()
            .map_err(AppError::from)
        })
        .await
    }

    pub async fn save_track_lyrics(
        &self,
        track_id: i64,
        lyrics: Option<String>,
        lyrics_synced: Option<String>,
    ) -> Result<Option<TrackDto>, AppError> {
        self.call(move |conn, paths| {
            let clean_plain = lyrics.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            let clean_sync = lyrics_synced.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            conn.execute(
                "UPDATE tracks SET lyrics = ?1, lyrics_synced = ?2 WHERE id = ?3",
                params![clean_plain, clean_sync, track_id],
            )?;
            get_track_sync(conn, paths, track_id)
        })
        .await
    }

    pub async fn delete_track(&self, track_id: i64) -> Result<bool, AppError> {
        self.call(move |conn, paths| {
            let track = get_track_sync(conn, paths, track_id)?;
            let Some(tr) = track else {
                return Ok(false);
            };
            conn.execute("DELETE FROM playlist_tracks WHERE track_id = ?1", [track_id])?;
            conn.execute("DELETE FROM tracks WHERE id = ?1", [track_id])?;
            if let Some(af) = tr.audio_file {
                let _ = std::fs::remove_file(paths.audio_dir.join(af));
            }
            if let Some(vf) = tr.video_file {
                let _ = std::fs::remove_file(paths.video_dir.join(vf));
            }
            let legacy_cov = format!("tr_{track_id}.jpg");
            if tr.cover_url.as_deref() == Some(&format!("/api/covers/{legacy_cov}")) {
                let _ = std::fs::remove_file(paths.covers_dir.join(legacy_cov));
            }
            Ok(true)
        })
        .await
    }

    // --- Portable JSON Profile Snapshot Export / Import ---

    pub async fn export_profile_snapshot(
        &self,
        theme: Option<String>,
        custom_colors: Option<CustomColors>,
    ) -> Result<ProfileSnapshot, AppError> {
        self.call(move |conn, paths| {
            let mut pl_stmt = conn.prepare(
                "SELECT id, name, description, author, cover_remote_url, spotify_id, is_pinned, kind, release_year FROM playlists ORDER BY is_pinned DESC, id ASC",
            )?;
            let pl_rows: Vec<(i64, String, String, String, Option<String>, Option<String>, bool, String, Option<String>)> = pl_stmt
                .query_map([], |r| {
                    let kind_raw: Option<String> = r.get(7).unwrap_or(None);
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                        r.get::<_, Option<String>>(3)?.unwrap_or_else(|| "Вы".to_string()),
                        r.get(4)?,
                        r.get(5)?,
                        r.get::<_, i64>(6)? != 0,
                        if kind_raw.as_deref() == Some("album") { "album".to_string() } else { "playlist".to_string() },
                        r.get(8).unwrap_or(None),
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            drop(pl_stmt);

            let mut playlists = Vec::new();
            for (pl_id, name, description, author, cover_remote_url, spotify_id, is_pinned, kind, release_year) in pl_rows {
                let mut t_stmt = conn.prepare(
                    "SELECT t.* FROM playlist_tracks pt JOIN tracks t ON t.id = pt.track_id WHERE pt.playlist_id = ?1 ORDER BY pt.position ASC, pt.id ASC",
                )?;
                let tracks: Vec<ProfileTrack> = t_stmt
                    .query_map([pl_id], |r| Ok(track_to_profile(row_to_track(r, paths, None))))?
                    .collect::<Result<Vec<_>, _>>()?;
                playlists.push(ProfilePlaylist {
                    name,
                    description,
                    author,
                    spotify_id,
                    is_pinned,
                    kind,
                    release_year,
                    cover_remote_url,
                    tracks,
                });
            }

            let mut liked_stmt = conn.prepare("SELECT * FROM tracks WHERE is_liked = 1 ORDER BY id ASC")?;
            let liked_tracks: Vec<ProfileTrack> = liked_stmt
                .query_map([], |r| Ok(track_to_profile(row_to_track(r, paths, None))))?
                .collect::<Result<Vec<_>, _>>()?;

            Ok(ProfileSnapshot {
                app: "AmorikFM".to_string(),
                schema_version: 2,
                updated_at: utc_now(),
                theme,
                custom_colors,
                playlists,
                liked_tracks,
            })
        })
        .await
    }

    pub async fn import_profile_snapshot(
        &self,
        snap: ProfileSnapshot,
        replace: bool,
    ) -> Result<(usize, usize), AppError> {
        self.call(move |conn, _| {
            let now = utc_now();
            let mut added_playlists = 0usize;
            let mut added_tracks = 0usize;

            if replace {
                conn.execute("DELETE FROM playlist_tracks", [])?;
                conn.execute("DELETE FROM playlists", [])?;
                conn.execute("DELETE FROM tracks", [])?;
            }

            for pl in snap.playlists {
                let existing_pl: Option<i64> = if let Some(ref sp_id) = pl.spotify_id {
                    conn.query_row("SELECT id FROM playlists WHERE spotify_id = ?1", [sp_id], |r| r.get(0))
                        .optional()?
                } else {
                    conn.query_row("SELECT id FROM playlists WHERE name = ?1", [&pl.name], |r| r.get(0))
                        .optional()?
                };

                let pl_id = match existing_pl {
                    Some(id) => id,
                    None => {
                        conn.execute(
                            "INSERT INTO playlists (name, description, author, cover_remote_url, spotify_id, is_pinned, kind, release_year, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                            params![
                                pl.name,
                                pl.description,
                                pl.author,
                                pl.cover_remote_url,
                                pl.spotify_id,
                                if pl.is_pinned { 1i64 } else { 0i64 },
                                if pl.kind == "album" { "album" } else { "playlist" },
                                pl.release_year,
                                now
                            ],
                        )?;
                        added_playlists += 1;
                        conn.last_insert_rowid()
                    }
                };

                for (idx, tr) in pl.tracks.into_iter().enumerate() {
                    let (tid, inserted) = upsert_profile_track(conn, &tr, &now)?;
                    if inserted {
                        added_tracks += 1;
                    }
                    let pt_added = conn.execute(
                        "INSERT OR IGNORE INTO playlist_tracks (playlist_id, track_id, position, added_at) VALUES (?1, ?2, ?3, ?4)",
                        params![pl_id, tid, idx as i64, now],
                    )?;
                    if !inserted && pt_added > 0 {
                        added_tracks += 1;
                    }
                }
            }

            for liked in snap.liked_tracks {
                let (tid, inserted) = upsert_profile_track(conn, &liked, &now)?;
                if inserted {
                    added_tracks += 1;
                }
                conn.execute("UPDATE tracks SET is_liked = 1 WHERE id = ?1", [tid])?;
            }

            Ok((added_playlists, added_tracks))
        })
        .await
    }
}

fn track_to_profile(t: TrackDto) -> ProfileTrack {
    ProfileTrack {
        title: t.title,
        artist: t.artist,
        duration_ms: t.duration_ms,
        source_type: t.source_type,
        source_url: t.source_url,
        source_id: t.source_id,
        source_title: t.source_title,
        spotify_id: t.spotify_id,
        spotify_uri: t.spotify_uri,
        cover_remote_url: t.cover_remote_url,
        is_explicit: t.is_explicit,
        is_liked: t.is_liked,
    }
}

fn upsert_profile_track(
    conn: &mut Connection,
    tr: &ProfileTrack,
    now: &str,
) -> Result<(i64, bool), AppError> {
    if let Some(ref sp) = tr.spotify_id {
        if let Some(id) = conn
            .query_row("SELECT id FROM tracks WHERE spotify_id = ?1", [sp], |r| r.get::<_, i64>(0))
            .optional()?
        {
            if tr.is_liked {
                conn.execute("UPDATE tracks SET is_liked = 1 WHERE id = ?1", [id])?;
            }
            return Ok((id, false));
        }
    }
    if let Some(ref url) = tr.source_url {
        if let Some(id) = conn
            .query_row("SELECT id FROM tracks WHERE source_url = ?1", [url], |r| r.get::<_, i64>(0))
            .optional()?
        {
            if tr.is_liked {
                conn.execute("UPDATE tracks SET is_liked = 1 WHERE id = ?1", [id])?;
            }
            return Ok((id, false));
        }
    }
    if let Some(id) = conn
        .query_row(
            "SELECT id FROM tracks WHERE LOWER(title) = LOWER(?1) AND LOWER(artist) = LOWER(?2)",
            params![tr.title, tr.artist],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
    {
        return Ok((id, false));
    }

    conn.execute(
        "
        INSERT INTO tracks (
            title, artist, duration_ms, source_type, source_url, source_id,
            source_title, spotify_id, spotify_uri, cover_remote_url, is_explicit, is_liked, added_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
        ",
        params![
            tr.title,
            tr.artist,
            tr.duration_ms,
            tr.source_type,
            tr.source_url,
            tr.source_id,
            tr.source_title,
            tr.spotify_id,
            tr.spotify_uri,
            tr.cover_remote_url,
            if tr.is_explicit { 1i64 } else { 0i64 },
            if tr.is_liked { 1i64 } else { 0i64 },
            now
        ],
    )?;
    Ok((conn.last_insert_rowid(), true))
}

fn ensure_extra_columns(conn: &Connection) -> Result<(), AppError> {
    let mut stmt = conn.prepare("PRAGMA table_info(tracks)")?;
    let cols: HashSet<String> = stmt
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<Result<HashSet<_>, _>>()?;
    if !cols.contains("video_file") {
        conn.execute("ALTER TABLE tracks ADD COLUMN video_file TEXT", [])?;
    }
    if !cols.contains("has_video") {
        conn.execute("ALTER TABLE tracks ADD COLUMN has_video INTEGER", [])?;
    }
    if !cols.contains("cover_remote_url") {
        conn.execute("ALTER TABLE tracks ADD COLUMN cover_remote_url TEXT", [])?;
    }
    if !cols.contains("lyrics") {
        conn.execute("ALTER TABLE tracks ADD COLUMN lyrics TEXT", [])?;
    }
    if !cols.contains("lyrics_synced") {
        conn.execute("ALTER TABLE tracks ADD COLUMN lyrics_synced TEXT", [])?;
    }
    if !cols.contains("listened_ms") {
        conn.execute("ALTER TABLE tracks ADD COLUMN listened_ms INTEGER DEFAULT 0", [])?;
    }
    if !cols.contains("loudness_db") {
        conn.execute("ALTER TABLE tracks ADD COLUMN loudness_db REAL", [])?;
    }
    if !cols.contains("album") {
        conn.execute("ALTER TABLE tracks ADD COLUMN album TEXT", [])?;
    }
    drop(stmt);

    let mut pl_stmt = conn.prepare("PRAGMA table_info(playlists)")?;
    let pl_cols: HashSet<String> = pl_stmt
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<Result<HashSet<_>, _>>()?;
    if !pl_cols.contains("cover_remote_url") {
        conn.execute("ALTER TABLE playlists ADD COLUMN cover_remote_url TEXT", [])?;
    }
    if !pl_cols.contains("kind") {
        conn.execute("ALTER TABLE playlists ADD COLUMN kind TEXT DEFAULT 'playlist'", [])?;
    }
    if !pl_cols.contains("release_year") {
        conn.execute("ALTER TABLE playlists ADD COLUMN release_year TEXT", [])?;
    }
    let _ = conn.execute(
        "UPDATE playlists SET description = '' WHERE description LIKE 'Импортировано (%)' OR description LIKE '%(spotify_import)%'",
        [],
    );
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_tracks_source_url ON tracks(source_url)", []);
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_tracks_spotify_id ON tracks(spotify_id)", []);
    Ok(())
}

fn seed_spotify_playlist(conn: &mut Connection, paths: &AppPaths) -> Result<(), AppError> {
    if !paths.seed_path.is_file() {
        return Ok(());
    }
    let raw = std::fs::read_to_string(&paths.seed_path)?;
    let seed: SeedFile = serde_json::from_str(&raw)?;
    let Some(spotify_pl_id) = seed.playlist.spotify_id else {
        return Ok(());
    };

    let existing: Option<i64> = conn
        .query_row(
            "SELECT id FROM playlists WHERE spotify_id = ?1",
            [&spotify_pl_id],
            |r| r.get(0),
        )
        .optional()?;
    if existing.is_some() {
        return Ok(());
    }

    let now = utc_now();
    conn.execute(
        "
        INSERT INTO playlists (name, description, author, cover_file, spotify_id, is_pinned, created_at)
        VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6)
        ",
        params![
            seed.playlist.name.unwrap_or_else(|| "Импорт из Spotify".to_string()),
            "Сохранено из Spotify",
            seed.playlist.author.unwrap_or_else(|| "Spotify".to_string()),
            seed.playlist.cover_file,
            spotify_pl_id,
            now
        ],
    )?;
    let playlist_id = conn.last_insert_rowid();

    for (idx, item) in seed.tracks.into_iter().enumerate() {
        let mut track_id: Option<i64> = None;
        if let Some(ref sp_id) = item.spotify_id {
            track_id = conn
                .query_row(
                    "SELECT id FROM tracks WHERE spotify_id = ?1",
                    [sp_id],
                    |r| r.get(0),
                )
                .optional()?;
        }

        let tid = match track_id {
            Some(id) => id,
            None => {
                conn.execute(
                    "
                    INSERT INTO tracks (
                        title, artist, duration_ms, source_type, spotify_id, spotify_uri,
                        cover_file, accent_color, is_explicit, added_at
                    ) VALUES (?1, ?2, ?3, 'spotify_import', ?4, ?5, ?6, ?7, ?8, ?9)
                    ",
                    params![
                        item.title,
                        item.artist,
                        item.duration_ms.unwrap_or(0),
                        item.spotify_id,
                        item.spotify_uri,
                        item.cover_file,
                        item.accent_color,
                        if item.is_explicit.unwrap_or(false) { 1i64 } else { 0i64 },
                        now
                    ],
                )?;
                conn.last_insert_rowid()
            }
        };

        conn.execute(
            "INSERT OR IGNORE INTO playlist_tracks (playlist_id, track_id, position, added_at) VALUES (?1, ?2, ?3, ?4)",
            params![playlist_id, tid, idx as i64, now],
        )?;
    }

    Ok(())
}

fn canonical_source_type(raw_source: &str, url: Option<&str>) -> String {
    let low = url.unwrap_or("").trim().to_lowercase();
    if low.contains("soundcloud.com") || low.contains("sndcdn.com") {
        return "soundcloud".to_string();
    }
    if low.contains("youtube.com") || low.contains("youtu.be") {
        return "youtube".to_string();
    }
    if low.contains("music.yandex.") {
        return "yandex_import".to_string();
    }
    if low.contains("bandcamp.com") {
        return "bandcamp".to_string();
    }
    raw_source.to_string()
}

fn normalized_source_type(raw_source: &str, url: Option<&str>) -> String {
    let canonical = canonical_source_type(raw_source, url);
    if !canonical.is_empty() {
        canonical
    } else {
        raw_source.to_string()
    }
}

fn row_to_track(row: &Row<'_>, paths: &AppPaths, position: Option<i64>) -> TrackDto {
    let id: i64 = row.get("id").unwrap_or(0);
    let cover_file: Option<String> = row.get("cover_file").unwrap_or(None);
    let audio_file: Option<String> = row.get("audio_file").unwrap_or(None);
    let video_file: Option<String> = row.get("video_file").unwrap_or(None);
    let source_url: Option<String> = row.get("source_url").unwrap_or(None);
    let raw_source_type: String = row.get("source_type").unwrap_or_default();
    let source_type = normalized_source_type(&raw_source_type, source_url.as_deref());

    let has_cover = cover_file
        .as_ref()
        .map(|f| is_nonempty(&paths.covers_dir.join(f)))
        .unwrap_or(false);
    let is_cached = audio_file
        .as_ref()
        .map(|f| is_nonempty(&paths.audio_dir.join(f)))
        .unwrap_or(false);
    let valid_video = if source_type == "youtube" {
        video_file
            .as_ref()
            .filter(|f| is_nonempty(&paths.video_dir.join(f)))
            .cloned()
    } else {
        None
    };

    let has_video: Option<i64> = if source_type == "youtube" {
        row.get("has_video").unwrap_or(None)
    } else {
        Some(0)
    };

    let cover_remote_url: Option<String> = row.get("cover_remote_url").unwrap_or(None);
    let lyrics_plain: Option<String> = row.get("lyrics").unwrap_or(None);
    let lyrics_synced: Option<String> = row.get("lyrics_synced").unwrap_or(None);
    let has_lyrics = lyrics_plain.as_deref().is_some_and(|s| !s.trim().is_empty())
        || lyrics_synced.as_deref().is_some_and(|s| !s.trim().is_empty());
    let loudness_db: Option<f64> = row.get("loudness_db").unwrap_or(None);
    let loudness_gain = loudness_db_to_gain(loudness_db);

    TrackDto {
        id,
        title: row.get("title").unwrap_or_default(),
        artist: row.get("artist").unwrap_or_default(),
        album: row.get("album").unwrap_or(None),
        duration_ms: row.get::<_, Option<i64>>("duration_ms").unwrap_or(None).unwrap_or(0),
        source_type,
        source_url,
        source_id: row.get("source_id").unwrap_or(None),
        source_title: row.get("source_title").unwrap_or(None),
        spotify_id: row.get("spotify_id").unwrap_or(None),
        spotify_uri: row.get("spotify_uri").unwrap_or(None),
        cover_url: if has_cover {
            cover_file.map(|f| format!("/api/covers/{f}"))
        } else {
            cover_remote_url.clone()
        },
        cover_remote_url,
        is_cached,
        is_video_cached: valid_video.is_some(),
        audio_file: if is_cached { audio_file } else { None },
        audio_mime: row.get("audio_mime").unwrap_or(None),
        stream_url: format!("/api/tracks/{id}/stream"),
        video_file: valid_video,
        has_video: has_video.map(|v| v != 0),
        loudness_db,
        loudness_gain,
        accent_color: row.get("accent_color").unwrap_or(None),
        is_explicit: row.get::<_, Option<i64>>("is_explicit").unwrap_or(None).unwrap_or(0) != 0,
        is_liked: row.get::<_, Option<i64>>("is_liked").unwrap_or(None).unwrap_or(0) != 0,
        play_count: row.get::<_, Option<i64>>("play_count").unwrap_or(None).unwrap_or(0),
        listened_ms: row.get::<_, Option<i64>>("listened_ms").unwrap_or(None).unwrap_or(0),
        last_played_at: row.get("last_played_at").unwrap_or(None),
        added_at: row.get("added_at").unwrap_or_default(),
        has_lyrics,
        position,
    }
}

fn is_nonempty(path: &Path) -> bool {
    std::fs::metadata(path).map(|m| m.is_file() && m.len() > 0).unwrap_or(false)
}

fn get_track_sync(conn: &Connection, paths: &AppPaths, track_id: i64) -> Result<Option<TrackDto>, AppError> {
    conn.query_row("SELECT * FROM tracks WHERE id = ?1", [track_id], |r| {
        Ok(row_to_track(r, paths, None))
    })
    .optional()
    .map_err(AppError::from)
}

fn get_playlist_sync(
    conn: &Connection,
    paths: &AppPaths,
    playlist_id: i64,
) -> Result<Option<PlaylistDto>, AppError> {
    let base: Option<PlaylistDto> = conn
        .query_row(
            "SELECT id, name, description, author, kind, release_year, cover_file, cover_remote_url, spotify_id, is_pinned, created_at FROM playlists WHERE id = ?1",
            [playlist_id],
            |r| {
                let cover_file: Option<String> = r.get("cover_file")?;
                let cover_remote_url: Option<String> = r.get("cover_remote_url").unwrap_or(None);
                let has_cover = cover_file
                    .as_ref()
                    .map(|f| paths.covers_dir.join(f).is_file())
                    .unwrap_or(false);
                let kind_raw: Option<String> = r.get("kind").unwrap_or(None);
                let kind = if kind_raw.as_deref() == Some("album") {
                    "album".to_string()
                } else {
                    "playlist".to_string()
                };
                Ok(PlaylistDto {
                    id: r.get("id")?,
                    name: r.get("name")?,
                    description: r.get::<_, Option<String>>("description")?.unwrap_or_default(),
                    author: r.get::<_, Option<String>>("author")?.unwrap_or_else(|| "Вы".to_string()),
                    kind,
                    release_year: r.get("release_year").unwrap_or(None),
                    cover_url: if has_cover {
                        cover_file.map(|f| format!("/api/covers/{f}"))
                    } else {
                        cover_remote_url.clone()
                    },
                    cover_remote_url,
                    spotify_id: r.get("spotify_id")?,
                    is_pinned: r.get::<_, i64>("is_pinned")? != 0,
                    track_count: 0,
                    cached_count: 0,
                    total_duration_ms: 0,
                    created_at: r.get("created_at")?,
                    tracks: None,
                })
            },
        )
        .optional()?;

    let Some(mut pl) = base else {
        return Ok(None);
    };

    let mut stmt = conn.prepare(
        "
        SELECT t.*, pt.position AS pt_pos
        FROM playlist_tracks pt
        JOIN tracks t ON t.id = pt.track_id
        WHERE pt.playlist_id = ?1
        ORDER BY pt.position ASC, pt.id ASC
        ",
    )?;
    let tracks = stmt
        .query_map([playlist_id], |r| {
            let pos: i64 = r.get("pt_pos")?;
            Ok(row_to_track(r, paths, Some(pos)))
        })?
        .collect::<Result<Vec<_>, _>>()?;

    pl.track_count = tracks.len() as i64;
    pl.cached_count = tracks.iter().filter(|t| t.is_cached).count() as i64;
    pl.total_duration_ms = tracks.iter().map(|t| t.duration_ms).sum();
    pl.tracks = Some(tracks);
    Ok(Some(pl))
}
