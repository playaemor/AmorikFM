use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{json, Value};
use spotik_core::config::{AppPaths, AppSettings};
use spotik_core::db::BulkTrackInsert;
use spotik_core::media::{
    classify_url, is_streamable_source_url, parse_import_text, sanitize_track_filename,
    score_candidate, MediaEntry,
};
use spotik_core::{build_router, AppState};
use std::fs;
use tempfile::TempDir;
use tower::ServiceExt;

fn setup_isolated_app() -> (TempDir, axum::Router) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let paths = AppPaths::from_data_dir(root);
    paths.ensure_dirs().unwrap();

    let seed = json!({
        "playlist": {
            "spotify_id": "pl_test_1",
            "name": "Тест AmorikFM",
            "author": "Tester",
            "cover_file": null
        },
        "tracks": [
            {
                "spotify_id": "sp_t1",
                "spotify_uri": "spotify:track:sp_t1",
                "title": "Demo Track",
                "artist": "Demo Artist",
                "duration_ms": 140000,
                "is_explicit": false,
                "cover_file": null
            }
        ]
    });
    fs::write(&paths.seed_path, serde_json::to_string(&seed).unwrap()).unwrap();
    let state = AppState::init(paths).unwrap();
    let router = build_router(state);
    (dir, router)
}

#[tokio::test]
async fn test_health_settings_and_data_saver() {
    let (_dir, app) = setup_isolated_app();

    let resp = app
        .clone()
        .oneshot(Request::get("/api/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let health: Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(health["ok"], true);
    assert_eq!(health["app"], "AmorikFM");
    assert_eq!(health["track_count"], 1);

    // Enable data_saver + auto_download + custom theme colors
    let upd = app
        .clone()
        .oneshot(
            Request::put("/api/settings")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "data_saver": true,
                        "auto_download": false,
                        "perf_mode": true,
                        "theme": "custom",
                        "custom_colors": {
                            "accent": "#ff00aa",
                            "bg_base": "#111111",
                            "bg_elevated": "#1d1d1d",
                            "text_primary": "#ffffff"
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(upd.status(), StatusCode::OK);
    let upd_json: Value =
        serde_json::from_slice(&axum::body::to_bytes(upd.into_body(), usize::MAX).await.unwrap())
            .unwrap();
    assert_eq!(upd_json["data_saver"], true);
    assert_eq!(upd_json["perf_mode"], true);
    assert_eq!(upd_json["custom_colors"]["accent"], "#ff00aa");

    // In data_saver mode, uncached video-info must return video_url = null immediately
    let vinfo = app
        .clone()
        .oneshot(
            Request::get("/api/tracks/1/video-info")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(vinfo.status(), StatusCode::OK);
    let vjson: Value =
        serde_json::from_slice(&axum::body::to_bytes(vinfo.into_body(), usize::MAX).await.unwrap())
            .unwrap();
    assert_eq!(vjson["has_video"], false);
    assert!(vjson["video_url"].is_null());
}

#[tokio::test]
async fn test_profile_json_export_and_import() {
    let (_dir_src, app_src) = setup_isolated_app();

    // Update theme on source device
    let _ = app_src
        .clone()
        .oneshot(
            Request::put("/api/settings")
                .header("content-type", "application/json")
                .body(Body::from(json!({ "theme": "violet" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();

    // Export portable profile JSON
    let export_resp = app_src
        .clone()
        .oneshot(
            Request::get("/api/profile/export?include_theme=true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(export_resp.status(), StatusCode::OK);
    let export_bytes = axum::body::to_bytes(export_resp.into_body(), usize::MAX)
        .await
        .unwrap();
    let exported: Value = serde_json::from_slice(&export_bytes).unwrap();
    assert_eq!(exported["app"], "AmorikFM");
    assert_eq!(exported["theme"], "violet");
    assert_eq!(exported["playlists"][0]["tracks"][0]["title"], "Demo Track");

    // Clean empty destination instance (no seed)
    let dir_dst = tempfile::tempdir().unwrap();
    let paths_dst = AppPaths::from_data_dir(dir_dst.path().to_path_buf());
    paths_dst.ensure_dirs().unwrap();
    let state_dst = AppState::init(paths_dst).unwrap();
    let app_dst = build_router(state_dst);

    let import_resp = app_dst
        .clone()
        .oneshot(
            Request::post("/api/profile/import")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "mode": "merge",
                        "apply_theme": true,
                        "snapshot": exported
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(import_resp.status(), StatusCode::OK);
    let import_json: Value = serde_json::from_slice(
        &axum::body::to_bytes(import_resp.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(import_json["ok"], true);
    assert_eq!(import_json["added_playlists"], 1);
    assert_eq!(import_json["added_tracks"], 1);
    assert_eq!(import_json["applied_theme"], "violet");

    let pls_resp = app_dst
        .clone()
        .oneshot(Request::get("/api/playlists").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let pls: Vec<Value> = serde_json::from_slice(
        &axum::body::to_bytes(pls_resp.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(pls.len(), 1);
    assert_eq!(pls[0]["name"], "Тест AmorikFM");
}

#[test]
fn test_url_classification_csv_and_scoring() {
    assert_eq!(classify_url("https://www.youtube.com/watch?v=KwOdIVN-BYE"), "youtube_track");
    assert_eq!(classify_url("https://www.youtube.com/playlist?list=PL123"), "youtube_playlist");
    assert_eq!(classify_url("https://soundcloud.com/artist/track"), "soundcloud_track");
    assert_eq!(classify_url("https://soundcloud.com/artist/sets/mix"), "soundcloud_playlist");
    assert_eq!(
        classify_url("https://open.spotify.com/playlist/60pWw6GJlAAw3TfiJmUA7B"),
        "spotify_playlist"
    );

    let csv = "Track Name,Artist Name(s),Duration (ms)\n\"in the sea\",\"kensuke ushio\",66250\n\"Втюрилась\",\"Дора\",124000\n";
    let parsed_csv = parse_import_text(csv);
    assert_eq!(parsed_csv.len(), 2);
    assert_eq!(parsed_csv[0], ("kensuke ushio".to_string(), "in the sea".to_string(), 66250));

    let good = MediaEntry {
        platform: "youtube".to_string(),
        source_id: "1".to_string(),
        source_url: None,
        source_title: "in the sea".to_string(),
        uploader: "kensuke ushio - Topic".to_string(),
        title: "in the sea".to_string(),
        artist: "kensuke ushio".to_string(),
        duration_ms: 67000,
        thumbnail: None,
        spotify_id: None,
        view_count: 100,
        description: "Provided to YouTube".to_string(),
        is_live: false,
    };
    let bad = MediaEntry {
        source_title: "in the sea (slowed + reverb 1 hour)".to_string(),
        uploader: "Random".to_string(),
        duration_ms: 3600000,
        description: String::new(),
        ..good.clone()
    };
    assert!(score_candidate("kensuke ushio", "in the sea", 66250, &good) > score_candidate("kensuke ushio", "in the sea", 66250, &bad));
}

#[tokio::test]
async fn test_legacy_settings_compatibility_and_cover_repair_update() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_data_dir(dir.path().to_path_buf());
    paths.ensure_dirs().unwrap();

    // Simulate legacy v2.0 settings.json lacking newer fields (minimize_to_tray, cover_repair_v21)
    let legacy_settings = json!({
        "theme": "amber",
        "auto_download": true,
        "data_saver": false
    });
    fs::write(&paths.settings_path, serde_json::to_string(&legacy_settings).unwrap()).unwrap();

    let state = AppState::init(paths.clone()).unwrap();
    {
        let s = state.settings.read().await;
        assert_eq!(s.theme, "amber");
        assert!(s.auto_download);
        assert!(s.minimize_to_tray);
        assert!(!s.cover_repair_v21);
    }

    // Simulate legacy track with tr_1.jpg and verify non-destructive update_track_cover preserves metadata
    let pl = state
        .db
        .create_playlist("Старый плейлист".into(), "".into(), "User".into(), None)
        .await
        .unwrap();
    let tr = state
        .db
        .create_or_find_track(
            "Track A".into(),
            "Artist A".into(),
            120000,
            "youtube".into(),
            Some("https://www.youtube.com/watch?v=test".into()),
            Some("test".into()),
            None,
            Some("tr_1.jpg".into()),
            Some("https://example.com/old.jpg".into()),
            None,
            None,
            Some("sp_legacy_1".into()),
        )
        .await
        .unwrap();
    state.db.add_track_to_playlist(pl.id, tr.id).await.unwrap();

    fs::write(paths.covers_dir.join("cov_abcdef0123456789.jpg"), b"fakejpeg").unwrap();
    let updated = state
        .db
        .update_track_cover(
            tr.id,
            Some("cov_abcdef0123456789.jpg".into()),
            Some("https://example.com/new.jpg".into()),
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(updated.cover_url.as_deref(), Some("/api/covers/cov_abcdef0123456789.jpg"));
    assert_eq!(updated.title, "Track A");
    assert_eq!(updated.spotify_id.as_deref(), Some("sp_legacy_1"));
}

#[tokio::test]
async fn test_generic_url_classification_and_legacy_description_cleanup() {
    assert_eq!(classify_url("https://artist.bandcamp.com/album/demo"), "generic_url");
    assert_eq!(classify_url("https://cdn.example.com/audio/song.mp3"), "generic_url");
    assert_eq!(
        classify_url("https://www.youtube.com/watch?v=abc&list=PLxyz123"),
        "youtube_playlist"
    );
    assert_eq!(
        classify_url("https://open.spotify.com/album/4aawyAB9vmqN3uQ7FjRGTy"),
        "spotify_playlist"
    );
    assert_eq!(classify_url("not-a-valid-url"), "unknown");

    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_data_dir(dir.path().to_path_buf());
    paths.ensure_dirs().unwrap();

    {
        let st1 = AppState::init(paths.clone()).unwrap();
        let pl = st1
            .db
            .create_playlist(
                "My Spotify".into(),
                "Импортировано (spotify_import)".into(),
                "Author".into(),
                None,
            )
            .await
            .unwrap();
        assert_eq!(pl.description, "Импортировано (spotify_import)");
    }

    // Reinitializing AppState on existing DB must strip legacy parenthetical tag
    let st2 = AppState::init(paths).unwrap();
    let pls = st2.db.list_playlists().await.unwrap();
    assert_eq!(pls.len(), 1);
    assert_eq!(pls[0].description, "");
}

#[tokio::test]
async fn test_yandex_url_classification_and_bulk_large_playlist_import() {
    assert_eq!(
        classify_url("https://music.yandex.ru/users/yamusic-daily/playlists/1036"),
        "yandex_playlist"
    );
    assert_eq!(
        classify_url("https://music.yandex.ru/playlists/f1cc465f-2333-8cf8-a886-a8d9a4ad2d8f"),
        "yandex_playlist"
    );
    assert_eq!(
        classify_url("https://music.yandex.kz/album/12345"),
        "yandex_album"
    );
    assert_eq!(
        classify_url("https://music.yandex.ru/album/12345/track/67890"),
        "yandex_track"
    );
    assert_eq!(
        classify_url("https://music.yandex.ru/track/67890"),
        "yandex_track"
    );
    assert_eq!(
        classify_url("https://music.yandex.ru/artist/41114"),
        "yandex_artist"
    );

    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_data_dir(dir.path().to_path_buf());
    paths.ensure_dirs().unwrap();
    let st = AppState::init(paths).unwrap();

    let pl = st
        .db
        .create_playlist("Большой плейлист 2500".into(), "".into(), "Friend".into(), None)
        .await
        .unwrap();

    let items: Vec<BulkTrackInsert> = (0..2500)
        .map(|i| BulkTrackInsert {
            title: format!("Track #{i}"),
            artist: format!("Artist {}", i % 50),
            duration_ms: 180_000 + (i as i64) * 100,
            source_type: "yandex_import".into(),
            source_url: Some(format!("https://music.yandex.ru/track/{}", 100000 + i)),
            source_id: Some(format!("ym_{}", 100000 + i)),
            source_title: Some(format!("Artist {} - Track #{i}", i % 50)),
            cover_file: None,
            cover_remote_url: Some(format!("https://avatars.yandex.net/get-music-content/1/cov_{i}/600x600")),
            spotify_id: None,
        })
        .collect();

    let inserted = st
        .db
        .bulk_import_tracks_to_playlist(Some(pl.id), items)
        .await
        .unwrap();
    assert_eq!(inserted.len(), 2500);

    // Re-importing overlapping batch must deduplicate without creating duplicates in playlist
    let dup_items: Vec<BulkTrackInsert> = (0..100)
        .map(|i| BulkTrackInsert {
            title: format!("Track #{i}"),
            artist: format!("Artist {}", i % 50),
            duration_ms: 180_000,
            source_type: "yandex_import".into(),
            source_url: Some(format!("https://music.yandex.ru/track/{}", 100000 + i)),
            source_id: Some(format!("ym_{}", 100000 + i)),
            source_title: None,
            cover_file: None,
            cover_remote_url: None,
            spotify_id: None,
        })
        .collect();
    st.db
        .bulk_import_tracks_to_playlist(Some(pl.id), dup_items)
        .await
        .unwrap();

    let full_pl = st.db.get_playlist(pl.id).await.unwrap().unwrap();
    let pl_tracks = full_pl.tracks.unwrap();
    assert_eq!(pl_tracks.len(), 2500);
    assert_eq!(pl_tracks[0].title, "Track #0");
    assert_eq!(pl_tracks[2499].title, "Track #2499");
}

#[tokio::test]
async fn test_v215_settings_compat_playlist_count_lyrics_and_scoring() {
    // 1. Legacy AppSettings JSON missing new v2.1.5 fields deserializes cleanly with defaults
    let legacy: AppSettings = serde_json::from_str(r#"{"theme":"obsidian","auto_download":false}"#).unwrap();
    assert_eq!(legacy.download_format, "mp3");
    assert!(legacy.export_to_music);
    assert!(legacy.auto_cache_frequent);

    // 2. Sanitized track export filenames preserve Cyrillic and strip invalid path chars
    assert_eq!(
        sanitize_track_filename("Miyagi & Эндшпиль", "Kosandra / Remix?", "mp3"),
        "Miyagi & Эндшпиль - Kosandra _ Remix_.mp3"
    );

    // 3. Scoring avoids live & wordless/instrumental variants unless explicitly requested
    let studio = MediaEntry {
        platform: "youtube".into(),
        source_id: "s1".into(),
        source_url: Some("https://www.youtube.com/watch?v=s1".into()),
        source_title: "Miyagi - Kosandra (Official Audio)".into(),
        title: "Kosandra".into(),
        artist: "Miyagi".into(),
        uploader: "Miyagi - Topic".into(),
        duration_ms: 215_000,
        thumbnail: None,
        spotify_id: None,
        view_count: 1000,
        description: "Provided to YouTube".into(),
        is_live: false,
    };
    let live = MediaEntry {
        source_id: "l1".into(),
        source_title: "Miyagi - Kosandra (Live at Stadium Concert 2024)".into(),
        uploader: "Concert TV".into(),
        description: String::new(),
        ..studio.clone()
    };
    let wordless = MediaEntry {
        source_id: "w1".into(),
        source_title: "Miyagi - Kosandra (Instrumental Без слов Karaoke)".into(),
        uploader: "Beats".into(),
        description: String::new(),
        ..studio.clone()
    };
    assert!(score_candidate("Miyagi", "Kosandra", 215_000, &studio) > score_candidate("Miyagi", "Kosandra", 215_000, &live));
    assert!(score_candidate("Miyagi", "Kosandra", 215_000, &studio) > score_candidate("Miyagi", "Kosandra", 215_000, &wordless));

    // When the requested song itself asks for Live, it shouldn't lose to an unrelated Instrumental
    assert!(score_candidate("Miyagi", "Kosandra Live", 215_000, &live) > score_candidate("Miyagi", "Kosandra Live", 215_000, &wordless));

    // Long 1+ hour mix candidate tolerance (6% tolerance)
    let hour_mix = MediaEntry {
        duration_ms: 3_780_000, // 63 min vs 60 min (5% diff <= 6%)
        ..studio.clone()
    };
    assert!(score_candidate("Miyagi", "Kosandra", 3_600_000, &hour_mix) > 0.0);

    // Live broadcasts (is_live=true or broadcast/cover/minus tags) must be rejected heavily
    let live_stream = MediaEntry {
        source_id: "ls1".into(),
        source_title: "Miyagi - Kosandra (Прямой эфир трансляция 24/7)".into(),
        uploader: "Radio FM".into(),
        duration_ms: 0,
        is_live: true,
        description: String::new(),
        ..studio.clone()
    };
    let cover_ru = MediaEntry {
        source_id: "cv1".into(),
        source_title: "Miyagi - Kosandra (кавер на гитаре)".into(),
        uploader: "Cover Channel".into(),
        description: String::new(),
        ..studio.clone()
    };
    let minus_ru = MediaEntry {
        source_id: "mn1".into(),
        source_title: "Miyagi - Kosandra (минус без голоса)".into(),
        uploader: "Karaoke Minus".into(),
        description: String::new(),
        ..studio.clone()
    };
    assert!(score_candidate("Miyagi", "Kosandra", 215_000, &live_stream) < -5000.0);
    assert!(score_candidate("Miyagi", "Kosandra", 215_000, &studio) > score_candidate("Miyagi", "Kosandra", 215_000, &cover_ru) + 100.0);
    assert!(score_candidate("Miyagi", "Kosandra", 215_000, &studio) > score_candidate("Miyagi", "Kosandra", 215_000, &minus_ru) + 100.0);

    // Non-streamable reference URLs (Yandex/Spotify catalog pages) must resolve to real audio streams
    assert!(!is_streamable_source_url("https://music.yandex.ru/track/123456"));
    assert!(!is_streamable_source_url("https://open.spotify.com/track/abc123"));
    assert!(is_streamable_source_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ"));
    assert!(is_streamable_source_url("https://soundcloud.com/artist/track"));

    // Pure-HTTP YouTube ID & Playlist ID extraction (used by iOS native extractors without yt-dlp)
    assert_eq!(
        spotik_core::native_extract::extract_youtube_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=PL123"),
        Some("dQw4w9WgXcQ".to_string())
    );
    assert_eq!(
        spotik_core::native_extract::extract_youtube_video_id("https://youtu.be/abc123XYZ?si=test"),
        Some("abc123XYZ".to_string())
    );
    assert_eq!(
        spotik_core::native_extract::extract_youtube_playlist_id("https://youtube.com/playlist?list=PL4fGSI1pDJn6"),
        Some("PL4fGSI1pDJn6".to_string())
    );

    // 4. Isolated app: settings PUT, playlist remove & delete track count updates, source canonicalization & lyrics
    let (_dir, app) = setup_isolated_app();

    let pl_resp = app
        .clone()
        .oneshot(
            Request::post("/api/playlists")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"name":"Test Mix","description":"","author":"Me"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(pl_resp.status(), StatusCode::OK);
    let pl: Value = serde_json::from_slice(&axum::body::to_bytes(pl_resp.into_body(), usize::MAX).await.unwrap()).unwrap();
    let pl_id = pl["id"].as_i64().unwrap();

    // Update new settings fields
    let s_resp = app
        .clone()
        .oneshot(
            Request::put("/api/settings")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"download_format":"flac","export_to_music":false,"auto_cache_frequent":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(s_resp.status(), StatusCode::OK);
    let s_val: Value = serde_json::from_slice(&axum::body::to_bytes(s_resp.into_body(), usize::MAX).await.unwrap()).unwrap();
    assert_eq!(s_val["download_format"], "flac");
    assert_eq!(s_val["export_to_music"], false);
    assert_eq!(s_val["auto_cache_frequent"], true);

    // Add 2 tracks to playlist (even with stale source_type mismatch check!)
    let add_one = |url: &str, plat: &str, title: &str| {
        let app_c = app.clone();
        let body_str = json!({
            "platform": plat,
            "source_url": url,
            "title": title,
            "artist": "Artist",
            "duration_ms": 180_000,
            "auto_cache": false
        })
        .to_string();
        async move {
            let r = app_c
                .oneshot(
                    Request::post(format!("/api/playlists/{pl_id}/tracks"))
                        .header("content-type", "application/json")
                        .body(Body::from(body_str))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(r.status(), StatusCode::OK);
            let v: Value = serde_json::from_slice(&axum::body::to_bytes(r.into_body(), usize::MAX).await.unwrap()).unwrap();
            v["track"].clone()
        }
    };

    // Intentionally supply platform="soundcloud" with a YouTube watch URL -> must canonicalize to youtube!
    let t1 = add_one("https://www.youtube.com/watch?v=dQw4w9WgXcQ", "soundcloud", "YT Canonical").await;
    assert_eq!(t1["source_type"], "youtube");
    let t1_id = t1["id"].as_i64().unwrap();

    let t2 = add_one("https://soundcloud.com/artist/track-2", "soundcloud", "SC Track").await;
    let t2_id = t2["id"].as_i64().unwrap();

    // Verify playlist track_count == 2
    let list1: Value = serde_json::from_slice(
        &axum::body::to_bytes(
            app.clone().oneshot(Request::get("/api/playlists").body(Body::empty()).unwrap()).await.unwrap().into_body(),
            usize::MAX,
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let pl_entry1 = list1.as_array().unwrap().iter().find(|p| p["id"] == pl_id).unwrap();
    assert_eq!(pl_entry1["track_count"], 2);

    // Save custom LRC lyrics on track 1 & fetch back
    let lyr_save = app
        .clone()
        .oneshot(
            Request::post(format!("/api/tracks/{t1_id}/lyrics"))
                .header("content-type", "application/json")
                .body(Body::from(r#"{"plain_lyrics":"Line 1\nLine 2","synced_lyrics":"[00:05.00] Line 1\n[00:10.00] Line 2"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(lyr_save.status(), StatusCode::OK);

    let lyr_get: Value = serde_json::from_slice(
        &axum::body::to_bytes(
            app.clone().oneshot(Request::get(format!("/api/tracks/{t1_id}/lyrics")).body(Body::empty()).unwrap()).await.unwrap().into_body(),
            usize::MAX,
        )
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(lyr_get["synced_lyrics"], "[00:05.00] Line 1\n[00:10.00] Line 2");

    // Local listening statistics: /play, /listen, /api/stats, and /api/stats/reset
    let play_resp = app
        .clone()
        .oneshot(Request::post(format!("/api/tracks/{t1_id}/play")).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(play_resp.status(), StatusCode::OK);

    let listen_resp = app
        .clone()
        .oneshot(
            Request::post(format!("/api/tracks/{t1_id}/listen"))
                .header("content-type", "application/json")
                .body(Body::from(r#"{"ms":42000}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(listen_resp.status(), StatusCode::OK);

    let stats_resp: Value = serde_json::from_slice(
        &axum::body::to_bytes(
            app.clone().oneshot(Request::get("/api/stats").body(Body::empty()).unwrap()).await.unwrap().into_body(),
            usize::MAX,
        )
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stats_resp["total_plays"], 1);
    assert_eq!(stats_resp["played_tracks"], 1);
    assert_eq!(stats_resp["total_listened_ms"], 42_000);
    assert_eq!(stats_resp["top_tracks"][0]["id"], t1_id);
    assert_eq!(stats_resp["top_tracks"][0]["listened_ms"], 42_000);
    assert_eq!(stats_resp["top_artists"][0]["artist"], "Artist");
    assert_eq!(stats_resp["top_artists"][0]["listened_ms"], 42_000);

    let reset_resp = app
        .clone()
        .oneshot(Request::post("/api/stats/reset").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(reset_resp.status(), StatusCode::OK);

    let stats_after_reset: Value = serde_json::from_slice(
        &axum::body::to_bytes(
            app.clone().oneshot(Request::get("/api/stats").body(Body::empty()).unwrap()).await.unwrap().into_body(),
            usize::MAX,
        )
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stats_after_reset["total_plays"], 0);
    assert_eq!(stats_after_reset["played_tracks"], 0);
    assert_eq!(stats_after_reset["total_listened_ms"], 0);

    // Remove track 2 from playlist -> track_count must drop immediately to 1 in BOTH /api/playlists and /api/playlists/{id}
    let rm_resp = app
        .clone()
        .oneshot(
            Request::delete(format!("/api/playlists/{pl_id}/tracks/{t2_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rm_resp.status(), StatusCode::OK);

    let list2: Value = serde_json::from_slice(
        &axum::body::to_bytes(
            app.clone().oneshot(Request::get("/api/playlists").body(Body::empty()).unwrap()).await.unwrap().into_body(),
            usize::MAX,
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let pl_entry2 = list2.as_array().unwrap().iter().find(|p| p["id"] == pl_id).unwrap();
    assert_eq!(pl_entry2["track_count"], 1);

    // Delete track 1 from library -> playlist track_count must immediately become 0
    let del_resp = app
        .clone()
        .oneshot(
            Request::delete(format!("/api/tracks/{t1_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_resp.status(), StatusCode::OK);

    let pl_after_del: Value = serde_json::from_slice(
        &axum::body::to_bytes(
            app.clone().oneshot(Request::get(format!("/api/playlists/{pl_id}")).body(Body::empty()).unwrap()).await.unwrap().into_body(),
            usize::MAX,
        )
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(pl_after_del["track_count"], 0);
}
