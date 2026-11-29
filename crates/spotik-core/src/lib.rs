pub mod config;
pub mod db;
pub mod error;
pub mod media;
pub mod native_extract;
pub mod routes;

use axum::body::Body;
use axum::extract::Path as AxumPath;
use axum::http::{header, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use rust_embed::RustEmbed;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::sync::{Mutex, RwLock};
use tower_http::cors::CorsLayer;

use crate::config::{AppPaths, AppSettings};
use crate::db::Database;
use crate::error::AppError;
use crate::media::MediaService;
use crate::routes::BatchJob;

#[derive(RustEmbed)]
#[folder = "../../frontend"]
struct EmbeddedFrontend;

pub struct AppState {
    pub paths: AppPaths,
    pub db: Database,
    pub media: MediaService,
    pub settings: RwLock<AppSettings>,
    pub bound_port: RwLock<u16>,
    pub jobs: Mutex<HashMap<String, BatchJob>>,
    pub shares: Mutex<HashMap<String, serde_json::Value>>,
    pub pending_deep_link: Mutex<Option<String>>,
    pub taskbar_tx: RwLock<Option<tokio::sync::watch::Sender<(bool, bool)>>>,
}

impl AppState {
    pub fn init(paths: AppPaths) -> Result<Arc<Self>, AppError> {
        paths.ensure_dirs()?;
        let db = Database::open(&paths)?;
        let media = MediaService::new(paths.clone(), db.clone());
        let settings = paths.load_settings();
        let port = settings.port;
        Ok(Arc::new(Self {
            paths,
            db,
            media,
            settings: RwLock::new(settings),
            bound_port: RwLock::new(port),
            jobs: Mutex::new(HashMap::new()),
            shares: Mutex::new(HashMap::new()),
            pending_deep_link: Mutex::new(None),
            taskbar_tx: RwLock::new(None),
        }))
    }
}

pub fn build_router(state: Arc<AppState>) -> Router {
    let static_paths = state.paths.clone();
    let static_paths_root = state.paths.clone();

    routes::api_router()
        .route(
            "/",
            get(move || {
                let p = static_paths_root.clone();
                async move { serve_frontend_asset(&p, "index.html", true).await }
            }),
        )
        .route(
            "/manifest.webmanifest",
            get({
                let p = state.paths.clone();
                move || {
                    let p = p.clone();
                    async move { serve_frontend_asset(&p, "manifest.webmanifest", true).await }
                }
            }),
        )
        .route(
            "/static/{*path}",
            get(move |AxumPath(req_path): AxumPath<String>| {
                let p = static_paths.clone();
                async move { serve_frontend_asset(&p, &req_path, false).await }
            }),
        )
        .layer(CorsLayer::permissive())
        .with_state(state)
}

async fn serve_frontend_asset(paths: &AppPaths, rel_path: &str, no_store: bool) -> Response {
    let clean = rel_path.trim_start_matches('/');
    if clean.contains("..") {
        return Response::builder()
            .status(StatusCode::BAD_REQUEST)
            .body(Body::empty())
            .unwrap();
    }

    let mime = mime_for_asset(clean);
    let cache = if no_store { "no-store" } else { "no-cache" };

    let disk_path = paths.frontend_dir.join(clean);
    if disk_path.is_file() {
        if let Ok(bytes) = tokio::fs::read(&disk_path).await {
            return Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, mime)
                .header(header::CACHE_CONTROL, cache)
                .body(Body::from(bytes))
                .unwrap();
        }
    }

    if let Some(file) = EmbeddedFrontend::get(clean) {
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime)
            .header(header::CACHE_CONTROL, cache)
            .body(Body::from(file.data.into_owned()))
            .unwrap();
    }

    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .body(Body::from("Not Found"))
        .unwrap()
}

fn mime_for_asset(path: &str) -> &'static str {
    let low = path.to_lowercase();
    if low.ends_with(".html") {
        "text/html; charset=utf-8"
    } else if low.ends_with(".css") {
        "text/css; charset=utf-8"
    } else if low.ends_with(".js") {
        "application/javascript; charset=utf-8"
    } else if low.ends_with(".webmanifest") || low.ends_with(".json") {
        "application/manifest+json; charset=utf-8"
    } else if low.ends_with(".svg") {
        "image/svg+xml"
    } else if low.ends_with(".png") {
        "image/png"
    } else if low.ends_with(".ico") {
        "image/x-icon"
    } else {
        "application/octet-stream"
    }
}

pub async fn start_server(
    paths: AppPaths,
    bind_override: Option<String>,
    port_override: Option<u16>,
) -> Result<(SocketAddr, Arc<AppState>, tokio::task::JoinHandle<()>), AppError> {
    let state = AppState::init(paths)?;
    let port = port_override.unwrap_or(state.settings.read().await.port);
    let host = bind_override.unwrap_or_else(|| "127.0.0.1".to_string());
    let addr: SocketAddr = format!("{host}:{port}")
        .parse()
        .map_err(|e| AppError::bad_request(format!("Некорректный адрес {host}:{port}: {e}")))?;

    let listener = match TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(_) => TcpListener::bind(format!("{host}:0")).await?,
    };
    let bound_addr = listener.local_addr()?;
    *state.bound_port.write().await = bound_addr.port();

    let repair_state = state.clone();
    tokio::spawn(async move {
        routes::run_cover_repair_if_needed(repair_state).await;
    });

    let warm_http = state.media.http.clone();
    tokio::spawn(async move {
        native_extract::warm_extractors(warm_http).await;
    });

    let router = build_router(state.clone());
    let handle = tokio::spawn(async move {
        if let Err(err) = axum::serve(listener, router).await {
            eprintln!("AmorikFM server error: {err}");
        }
    });

    Ok((bound_addr, state, handle))
}
