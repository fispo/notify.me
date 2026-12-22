use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, Path as AxumPath, Query, State};
use axum::http::{header, StatusCode};
use axum::middleware;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;
use tracing::{info, warn};

use crate::adb;
use crate::config::AppConfig;
use crate::launcher::ProgramLauncher;
use crate::media::{self, control_session, MediaAction, MediaStore};
use crate::notifications::{ImageSource, NotificationStore};
use crate::security::{
    detect_safe_raster_mime, host_and_csrf_guard, validate_local_image_path, RateLimiter,
};
use crate::system::{self, SystemAction};
use crate::theme::ThemeStore;

pub const MAX_BODY_BYTES: usize = 64 * 1024;
pub const MAX_SSE_CLIENTS: usize = 64;

const EMBED_INDEX_HTML: &[u8] = include_bytes!("../static/index.html");
const EMBED_STYLE_CSS: &[u8] = include_bytes!("../static/style.css");
const EMBED_APP_JS: &[u8] = include_bytes!("../static/app.js");
const EMBED_SW_JS: &[u8] = include_bytes!("../static/sw.js");
const EMBED_MANIFEST: &[u8] = include_bytes!("../static/manifest.webmanifest");
const EMBED_ICON_192: &[u8] = include_bytes!("../static/icons/icon-192.png");
const EMBED_ICON_512: &[u8] = include_bytes!("../static/icons/icon-512.png");
const EMBED_ICON_MASKABLE_512: &[u8] = include_bytes!("../static/icons/icon-maskable-512.png");

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<AppConfig>,
    pub expected_port: u16,
    pub notif_store: Arc<NotificationStore>,
    pub media_store: Arc<MediaStore>,
    pub theme_store: Arc<ThemeStore>,
    pub launcher: Arc<ProgramLauncher>,
    pub root_dir: PathBuf,
    pub static_dir: PathBuf,
    pub sse_tx: broadcast::Sender<(String, String)>,
    pub sse_clients: Arc<AtomicUsize>,
    pub rate_limiter: Arc<RateLimiter>,
}

impl AppState {
    pub fn new(
        config: AppConfig,
        notif_store: Arc<NotificationStore>,
        media_store: Arc<MediaStore>,
        launcher: Arc<ProgramLauncher>,
        static_dir: PathBuf,
    ) -> Self {
        let root_dir = static_dir
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        Self::with_theme(
            config,
            notif_store,
            media_store,
            Arc::new(ThemeStore::new()),
            launcher,
            root_dir,
            static_dir,
        )
    }

    pub fn with_theme(
        config: AppConfig,
        notif_store: Arc<NotificationStore>,
        media_store: Arc<MediaStore>,
        theme_store: Arc<ThemeStore>,
        launcher: Arc<ProgramLauncher>,
        root_dir: PathBuf,
        static_dir: PathBuf,
    ) -> Self {
        let expected_port = config.effective_port();
        let (sse_tx, _) = broadcast::channel(64);
        Self {
            config: Arc::new(config),
            expected_port,
            notif_store,
            media_store,
            theme_store,
            launcher,
            root_dir,
            static_dir,
            sse_tx,
            sse_clients: Arc::new(AtomicUsize::new(0)),
            rate_limiter: Arc::new(RateLimiter::default()),
        }
    }

    pub fn broadcast_json<T: serde::Serialize>(&self, event_name: &str, payload: &T) {
        if self.sse_clients.load(Ordering::Relaxed) == 0 {
            return;
        }
        if let Ok(data) = serde_json::to_string(payload) {
            let _ = self.sse_tx.send((event_name.to_string(), data));
        }
    }
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/manifest.webmanifest", get(manifest))
        .route("/sw.js", get(service_worker))
        .route("/favicon.ico", get(favicon))
        .route("/static/{*path}", get(serve_static))
        .route("/api/notifications", get(get_notifications))
        .route("/api/health", get(health))
        .route("/api/stream", get(stream))
        .route("/api/image", get(get_image))
        .route("/api/theme", get(get_theme))
        .route("/api/theme/wallpaper", get(get_theme_wallpaper))
        .route("/api/adb/connect", post(post_adb_connect))
        .route("/api/media", get(get_media))
        .route("/api/media/thumb", get(get_media_thumb))
        .route("/api/media/control", post(post_media_control))
        .route("/api/media/volume", post(post_media_volume))
        .route("/api/programs", get(get_programs))
        .route("/api/programs/launch", post(post_launch_program))
        .route("/api/programs/pin", post(post_pin_program))
        .route("/api/system/stats", get(get_system_stats))
        .route("/api/system/action", post(post_system_action))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            host_and_csrf_guard,
        ))
        .with_state(state)
}

pub async fn poll_loop(state: AppState, mut shutdown: tokio::sync::watch::Receiver<bool>) {
    let interval = Duration::from_secs_f64(state.config.effective_media_poll_seconds());
    let mut last_sig = None;
    let mut cycle: u64 = 0;

    while !*shutdown.borrow() {
        // 1. Notifications (only when wpndatabase signature changes)
        let sig = state.notif_store.file_signature();
        if last_sig.as_ref() != Some(&sig) {
            let store = state.notif_store.clone();
            let changed = tokio::task::spawn_blocking(move || store.refresh(false))
                .await
                .unwrap_or(false);
            last_sig = Some(sig);
            let n_state = state.notif_store.public_state();
            if changed {
                state.broadcast_json("snapshot", &n_state);
                info!("Notificacoes atualizadas: {}", n_state.count);
            }
            if n_state.error.is_some() {
                last_sig = None;
            }
        }

        // 2. Media sessions and volume
        if state.media_store.refresh(false).await {
            let m_state = state.media_store.public_state();
            state.broadcast_json("media", &m_state);
        }

        // 3. Windows theme and desktop wallpaper (~every 3 cycles)
        if cycle % 3 == 0 {
            let ts = state.theme_store.clone();
            let changed = tokio::task::spawn_blocking(move || ts.refresh(false))
                .await
                .unwrap_or(false);
            if changed {
                let t_state = state.theme_store.public_state();
                state.broadcast_json("theme", &t_state);
            }
        }
        cycle = cycle.wrapping_add(1);

        tokio::select! {
            _ = tokio::time::sleep(interval) => {}
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    break;
                }
            }
        }
    }
}

async fn serve_asset(
    disk_path: PathBuf,
    embedded: &'static [u8],
    content_type: &'static str,
    extra_headers: &[(&'static str, &'static str)],
) -> Response {
    let bytes = tokio::fs::read(&disk_path)
        .await
        .unwrap_or_else(|_| embedded.to_vec());
    let mut resp = ([(header::CONTENT_TYPE, content_type)], bytes).into_response();
    let headers = resp.headers_mut();
    for (k, v) in extra_headers {
        if let (Ok(name), Ok(val)) = (
            header::HeaderName::from_bytes(k.as_bytes()),
            header::HeaderValue::from_str(v),
        ) {
            headers.insert(name, val);
        }
    }
    resp
}

async fn index(State(state): State<AppState>) -> Response {
    serve_asset(
        state.static_dir.join("index.html"),
        EMBED_INDEX_HTML,
        "text/html; charset=utf-8",
        &[("Cache-Control", "no-cache")],
    )
    .await
}

async fn manifest(State(state): State<AppState>) -> Response {
    serve_asset(
        state.static_dir.join("manifest.webmanifest"),
        EMBED_MANIFEST,
        "application/manifest+json; charset=utf-8",
        &[],
    )
    .await
}

async fn service_worker(State(state): State<AppState>) -> Response {
    serve_asset(
        state.static_dir.join("sw.js"),
        EMBED_SW_JS,
        "text/javascript; charset=utf-8",
        &[
            ("Cache-Control", "no-cache"),
            ("Service-Worker-Allowed", "/"),
        ],
    )
    .await
}

async fn favicon(State(state): State<AppState>) -> Response {
    serve_asset(
        state.static_dir.join("icons").join("icon-192.png"),
        EMBED_ICON_192,
        "image/png",
        &[("Cache-Control", "public, max-age=86400")],
    )
    .await
}

async fn serve_static(State(state): State<AppState>, AxumPath(rel): AxumPath<String>) -> Response {
    let clean = rel.trim_start_matches('/');
    let (disk_rel, embedded, content_type, cache): (&str, &'static [u8], &'static str, &'static str) =
        match clean {
            "style.css" => ("style.css", EMBED_STYLE_CSS, "text/css; charset=utf-8", "no-cache"),
            "app.js" => ("app.js", EMBED_APP_JS, "text/javascript; charset=utf-8", "no-cache"),
            "sw.js" => ("sw.js", EMBED_SW_JS, "text/javascript; charset=utf-8", "no-cache"),
            "index.html" => ("index.html", EMBED_INDEX_HTML, "text/html; charset=utf-8", "no-cache"),
            "manifest.webmanifest" => (
                "manifest.webmanifest",
                EMBED_MANIFEST,
                "application/manifest+json; charset=utf-8",
                "public, max-age=3600",
            ),
            "icons/icon-192.png" => ("icons/icon-192.png", EMBED_ICON_192, "image/png", "public, max-age=86400"),
            "icons/icon-512.png" => ("icons/icon-512.png", EMBED_ICON_512, "image/png", "public, max-age=86400"),
            "icons/icon-maskable-512.png" => (
                "icons/icon-maskable-512.png",
                EMBED_ICON_MASKABLE_512,
                "image/png",
                "public, max-age=86400",
            ),
            _ => return StatusCode::NOT_FOUND.into_response(),
        };

    serve_asset(
        state.static_dir.join(disk_rel),
        embedded,
        content_type,
        &[("Cache-Control", cache)],
    )
    .await
}

async fn get_theme(State(state): State<AppState>) -> Response {
    Json(state.theme_store.public_state()).into_response()
}

async fn get_theme_wallpaper(State(state): State<AppState>) -> Response {
    let Some((bytes, mime)) = state.theme_store.get_wallpaper() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(verified) = detect_safe_raster_mime(&bytes) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let ctype = if verified.is_empty() {
        mime.as_str()
    } else {
        verified
    };
    (
        [
            (header::CONTENT_TYPE, ctype),
            (header::CACHE_CONTROL, "public, max-age=300"),
        ],
        bytes,
    )
        .into_response()
}

async fn post_adb_connect(State(state): State<AppState>) -> Response {
    let root = state.root_dir.clone();
    let port = state.expected_port;
    let res = tokio::task::spawn_blocking(move || adb::connect_device(&root, port))
        .await
        .unwrap_or_else(|e| Err(format!("Erro interno: {e}")));
    match res {
        Ok(msg) => Json(json!({ "ok": true, "message": msg })).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": err })),
        )
            .into_response(),
    }
}

async fn get_notifications(State(state): State<AppState>) -> Response {
    Json(state.notif_store.public_state()).into_response()
}

async fn health(State(state): State<AppState>) -> Response {
    let n_state = state.notif_store.public_state();
    let m_state = state.media_store.public_state();
    let p_count = state.launcher.list_programs("", false).total;

    Json(json!({
        "ok": n_state.error.is_none(),
        "db": state.notif_store.db_path().to_string_lossy(),
        "count": n_state.count,
        "updated_at": n_state.updated_at,
        "error": n_state.error,
        "media_sessions": m_state.count,
        "media_error": m_state.error,
        "volume_available": m_state.volume.available,
        "programs_count": p_count,
        "subscribers": state.sse_clients.load(Ordering::Relaxed),
        "title": state.config.title,
    }))
    .into_response()
}

struct SseClientGuard(Arc<AtomicUsize>);
impl Drop for SseClientGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

async fn stream(State(state): State<AppState>) -> Response {
    let current = state.sse_clients.fetch_add(1, Ordering::Relaxed);
    if current >= MAX_SSE_CLIENTS {
        state.sse_clients.fetch_sub(1, Ordering::Relaxed);
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "ok": false, "error": "Limite de conexoes SSE atingido" })),
        )
            .into_response();
    }

    let guard = SseClientGuard(state.sse_clients.clone());
    let rx = state.sse_tx.subscribe();

    let n_json = serde_json::to_string(&state.notif_store.public_state()).unwrap_or_else(|_| "{}".to_string());
    let m_json = serde_json::to_string(&state.media_store.public_state()).unwrap_or_else(|_| "{}".to_string());
    let t_json = serde_json::to_string(&state.theme_store.public_state()).unwrap_or_else(|_| "{}".to_string());

    let initial = futures_util::stream::iter([
        Ok::<Event, Infallible>(Event::default().event("theme").data(t_json)),
        Ok::<Event, Infallible>(Event::default().event("snapshot").data(n_json)),
        Ok::<Event, Infallible>(Event::default().event("media").data(m_json)),
    ]);

    let updates = BroadcastStream::new(rx).filter_map(move |msg| {
        let _keep = &guard;
        match msg {
            Ok((ev, data)) => Some(Ok::<Event, Infallible>(Event::default().event(ev).data(data))),
            Err(_) => None,
        }
    });

    let combined = initial.chain(updates);
    let mut resp = Sse::new(combined)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)).text("ping"))
        .into_response();
    let headers = resp.headers_mut();
    headers.insert(header::CACHE_CONTROL, "no-cache".parse().unwrap());
    headers.insert(header::HeaderName::from_static("x-accel-buffering"), "no".parse().unwrap());
    resp
}

#[derive(Deserialize)]
struct ImageQuery {
    key: String,
    #[serde(default = "default_kind")]
    kind: String,
}

fn default_kind() -> String {
    "preview".to_string()
}

async fn get_image(State(state): State<AppState>, Query(q): Query<ImageQuery>) -> Response {
    let Some(src) = state.notif_store.get_image_source(&q.key, &q.kind) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match src {
        ImageSource::File(path) => {
            let safe_path = match validate_local_image_path(&path.to_string_lossy()) {
                Some(p) => p,
                None => return StatusCode::NOT_FOUND.into_response(),
            };
            let Ok(bytes) = tokio::fs::read(&safe_path).await else {
                return StatusCode::NOT_FOUND.into_response();
            };
            let Some(mime) = detect_safe_raster_mime(&bytes) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            (
                [
                    (header::CONTENT_TYPE, mime),
                    (header::CACHE_CONTROL, "public, max-age=3600"),
                ],
                bytes,
            )
                .into_response()
        }
        ImageSource::Remote(url) => match state.notif_store.fetch_remote_cached(&url).await {
            Some((bytes, mime)) => (
                [
                    (header::CONTENT_TYPE, mime),
                    (header::CACHE_CONTROL, "public, max-age=600".to_string()),
                ],
                bytes,
            )
                .into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        },
    }
}

async fn get_media(State(state): State<AppState>) -> Response {
    Json(state.media_store.public_state()).into_response()
}

#[derive(Deserialize)]
struct ThumbQuery {
    id: String,
}

async fn get_media_thumb(State(state): State<AppState>, Query(q): Query<ThumbQuery>) -> Response {
    let Some((bytes, mime)) = state.media_store.get_thumbnail(&q.id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(verified) = detect_safe_raster_mime(&bytes) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let content_type = if verified.is_empty() { mime.as_str() } else { verified };
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "public, max-age=300"),
        ],
        bytes,
    )
        .into_response()
}

async fn parse_json_body<T: serde::de::DeserializeOwned>(
    bytes: axum::body::Bytes,
) -> Result<T, Response> {
    serde_json::from_slice::<T>(&bytes).map_err(|e| {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({ "ok": false, "error": format!("JSON invalido: {e}") })),
        )
            .into_response()
    })
}

#[derive(Deserialize)]
struct MediaControlRequest {
    id: Option<String>,
    action: MediaAction,
}

async fn post_media_control(
    State(state): State<AppState>,
    body_bytes: axum::body::Bytes,
) -> Response {
    let body: MediaControlRequest = match parse_json_body(body_bytes).await {
        Ok(b) => b,
        Err(resp) => return resp,
    };

    let result = control_session(body.id, body.action).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    state.media_store.refresh(true).await;
    let m_state = state.media_store.public_state();
    state.broadcast_json("media", &m_state);

    let status = if result.ok {
        StatusCode::OK
    } else {
        StatusCode::INTERNAL_SERVER_ERROR
    };
    (
        status,
        Json(json!({
            "ok": result.ok,
            "method": result.method,
            "error": result.error,
            "state": m_state,
        })),
    )
        .into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum VolumeAction {
    Set,
    Step,
    ToggleMute,
}

#[derive(Deserialize)]
struct VolumeRequest {
    action: VolumeAction,
    level: Option<i32>,
    delta: Option<i32>,
    pid: Option<u32>,
}

async fn post_media_volume(
    State(state): State<AppState>,
    body_bytes: axum::body::Bytes,
) -> Response {
    let body: VolumeRequest = match parse_json_body(body_bytes).await {
        Ok(b) => b,
        Err(resp) => return resp,
    };

    if let Some(level) = body.level {
        if !(0..=100).contains(&level) {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({ "ok": false, "error": "'level' deve estar entre 0 e 100" })),
            )
                .into_response();
        }
    }
    if let Some(delta) = body.delta {
        if !(-50..=50).contains(&delta) {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({ "ok": false, "error": "'delta' deve estar entre -50 e 50" })),
            )
                .into_response();
        }
    }
    if let Some(pid) = body.pid {
        if pid == 0 {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({ "ok": false, "error": "'pid' deve ser maior que zero" })),
            )
                .into_response();
        }
    }

    let result = match body.action {
        VolumeAction::Set => {
            let Some(level) = body.level else {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "ok": false, "error": "Informe 'level' (0-100)" })),
                )
                    .into_response();
            };
            let pid = body.pid;
            tokio::task::spawn_blocking(move || match pid {
                Some(p) => media::set_app_volume(p, level),
                None => media::set_volume(level),
            })
            .await
            .unwrap_or(media::VolumeResult {
                ok: false,
                error: Some("Falha interna ao ajustar volume".to_string()),
            })
        }
        VolumeAction::Step => {
            let delta = body.delta.unwrap_or(5);
            let pid = body.pid;
            tokio::task::spawn_blocking(move || match pid {
                Some(p) => media::step_app_volume(p, delta),
                None => media::step_volume(delta),
            })
            .await
            .unwrap_or(media::VolumeResult {
                ok: false,
                error: Some("Falha interna ao ajustar volume".to_string()),
            })
        }
        VolumeAction::ToggleMute => {
            let pid = body.pid;
            tokio::task::spawn_blocking(move || match pid {
                Some(p) => media::toggle_app_mute(p),
                None => media::toggle_mute(),
            })
            .await
            .unwrap_or(media::VolumeResult {
                ok: false,
                error: Some("Falha interna ao alternar mudo".to_string()),
            })
        }
    };

    state.media_store.refresh(true).await;
    let m_state = state.media_store.public_state();
    state.broadcast_json("media", &m_state);

    let status = if result.ok {
        StatusCode::OK
    } else {
        StatusCode::INTERNAL_SERVER_ERROR
    };
    (
        status,
        Json(json!({
            "ok": result.ok,
            "error": result.error,
            "state": m_state,
        })),
    )
        .into_response()
}

#[derive(Deserialize)]
struct ProgramsQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    refresh: i32,
}

async fn get_programs(State(state): State<AppState>, Query(q): Query<ProgramsQuery>) -> Response {
    let launcher = state.launcher.clone();
    let query = q.q;
    let force = q.refresh != 0;
    let data = tokio::task::spawn_blocking(move || launcher.list_programs(&query, force))
        .await
        .unwrap_or_else(|_| crate::launcher::ProgramListResponse {
            pinned: Vec::new(),
            all: Vec::new(),
            total: 0,
            updated_at: None,
        });
    Json(data).into_response()
}

#[derive(Deserialize)]
struct LaunchRequest {
    id: String,
}

async fn post_launch_program(
    State(state): State<AppState>,
    body_bytes: axum::body::Bytes,
) -> Response {
    let body: LaunchRequest = match parse_json_body(body_bytes).await {
        Ok(b) => b,
        Err(resp) => return resp,
    };
    let trimmed = body.id.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({ "ok": false, "error": "ID de programa invalido" })),
        )
            .into_response();
    }

    let id = trimmed.to_string();
    let launcher = state.launcher.clone();
    let res = tokio::task::spawn_blocking(move || launcher.launch(&id))
        .await
        .unwrap_or_else(|e| Err((String::new(), e.to_string())));

    match res {
        Ok(name) => {
            info!("Programa aberto: {name}");
            Json(json!({ "ok": true, "name": name })).into_response()
        }
        Err((name, err)) => {
            let status = if err.to_ascii_lowercase().contains("nao encontrado") {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            };
            warn!("Falha ao abrir programa '{name}': {err}");
            (status, Json(json!({ "ok": false, "name": name, "error": err }))).into_response()
        }
    }
}

#[derive(Deserialize)]
struct PinRequest {
    id: String,
    pinned: bool,
}

async fn post_pin_program(
    State(state): State<AppState>,
    body_bytes: axum::body::Bytes,
) -> Response {
    let body: PinRequest = match parse_json_body(body_bytes).await {
        Ok(b) => b,
        Err(resp) => return resp,
    };
    let trimmed = body.id.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({ "ok": false, "error": "ID de programa invalido" })),
        )
            .into_response();
    }

    let id = trimmed.to_string();
    let pinned = body.pinned;
    let launcher = state.launcher.clone();
    let res = tokio::task::spawn_blocking(move || launcher.set_pinned(&id, pinned))
        .await
        .unwrap_or_else(|e| Err(e.to_string()));

    match res {
        Ok(()) => {
            let launcher2 = state.launcher.clone();
            let list = tokio::task::spawn_blocking(move || launcher2.list_programs("", false))
                .await
                .unwrap_or_else(|_| crate::launcher::ProgramListResponse {
                    pinned: Vec::new(),
                    all: Vec::new(),
                    total: 0,
                    updated_at: None,
                });
            let mut val = serde_json::to_value(list).unwrap_or_else(|_| Value::Object(Default::default()));
            if let Some(obj) = val.as_object_mut() {
                obj.insert("ok".to_string(), Value::Bool(true));
            }
            Json(val).into_response()
        }
        Err(err) => {
            let status = if err.to_ascii_lowercase().contains("nao encontrado") {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            };
            (status, Json(json!({ "ok": false, "error": err }))).into_response()
        }
    }
}

async fn get_system_stats() -> Response {
    let stats = tokio::task::spawn_blocking(system::get_system_stats)
        .await
        .unwrap_or(system::SystemStats {
            ram_percent: 0,
            ram_used_mb: 0,
            ram_total_mb: 0,
            battery_percent: None,
            on_ac_power: None,
            uptime_secs: 0,
        });
    Json(stats).into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SystemActionRequest {
    action: SystemAction,
}

async fn post_system_action(body_bytes: axum::body::Bytes) -> Response {
    let body: SystemActionRequest = match serde_json::from_slice(&body_bytes) {
        Ok(b) => b,
        Err(_) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({
                    "ok": false,
                    "error": "Acao invalida; use 'lock' ou 'screen_off'"
                })),
            )
                .into_response();
        }
    };

    let action = body.action;
    let res = tokio::task::spawn_blocking(move || system::execute_system_action(action))
        .await
        .unwrap_or_else(|_| Err("Falha interna ao executar acao de sistema".to_string()));

    match res {
        Ok(()) => {
            info!("Acao de sistema executada: {}", action.as_str());
            Json(json!({ "ok": true, "action": action.as_str() })).into_response()
        }
        Err(err) => {
            warn!("Falha ao executar acao de sistema '{}': {err}", action.as_str());
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": err })),
            )
                .into_response()
        }
    }
}
