use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::Body;
use http::{header, Request, StatusCode};
use http_body_util::BodyExt;
use rusqlite::Connection;
use serde_json::{json, Value};
use tempfile::TempDir;
use tower::ServiceExt;

use companion::config::AppConfig;
use companion::launcher::{CatalogEntry, ProgramLauncher};
use companion::media::MediaStore;
use companion::notifications::{
    build_items, compute_fingerprint, parse_payload, NotificationStore, RawNotificationRow, DB_NAME,
};
use companion::security::{
    detect_safe_raster_mime, is_safe_public_ip, is_safe_public_url_syntax, validate_local_image_path,
};
use companion::server::{build_router, AppState};
use companion::theme::{abgr_dword_to_hex, argb_dword_to_hex};

fn create_wpn_db(folder: &Path, rows: &[(i64, i64, &str, &[u8], i64)]) -> PathBuf {
    let db = folder.join(DB_NAME);
    let conn = Connection::open(&db).unwrap();
    conn.execute(
        "CREATE TABLE NotificationHandler (RecordId INTEGER PRIMARY KEY, PrimaryId TEXT)",
        [],
    )
    .unwrap();
    conn.execute(
        "CREATE TABLE Notification (
            Id INTEGER PRIMARY KEY,
            [Order] INTEGER,
            PayloadType TEXT,
            Payload BLOB,
            ArrivalTime INTEGER,
            Type TEXT,
            HandlerId INTEGER
        )",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO NotificationHandler (RecordId, PrimaryId) VALUES (1, 'Spotify.exe')",
        [],
    )
    .unwrap();
    for (id, order, ptype, payload, arrival) in rows {
        conn.execute(
            "INSERT INTO Notification (Id, [Order], PayloadType, Payload, ArrivalTime, Type, HandlerId)
             VALUES (?1, ?2, ?3, ?4, ?5, 'toast', 1)",
            rusqlite::params![id, order, ptype, payload, arrival],
        )
        .unwrap();
    }
    db
}

fn make_test_app() -> axum::Router {
    let tmp = TempDir::new().unwrap();
    let cfg_path = tmp.path().join("config.json");
    std::fs::write(&cfg_path, r#"{"port":8100,"title":"Companion Teste"}"#).unwrap();

    // Keep temp dir alive for the lifetime of the test process via Box::leak (tests only).
    let leaked_path = Box::leak(Box::new(tmp)).path().to_path_buf();
    let cfg = AppConfig {
        port: 8100,
        poll_seconds: 1.0,
        max_items: 20,
        title: "Companion Teste".to_string(),
        pinned_apps: None,
        programs: None,
    };
    let notif_store = Arc::new(NotificationStore::new(20, leaked_path.clone()));
    let media_store = Arc::new(MediaStore::new());
    let launcher = Arc::new(ProgramLauncher::with_discoverer(
        leaked_path.join("config.json"),
        Box::new(|| {
            vec![
                CatalogEntry {
                    id: "app:111".to_string(),
                    name: "Spotify".to_string(),
                    app_id: "Spotify.exe".to_string(),
                    target: "Spotify.exe".to_string(),
                    args: Vec::new(),
                    kind: "start_app".to_string(),
                    category: "Menu Iniciar".to_string(),
                    color: "#22c55e".to_string(),
                },
                CatalogEntry {
                    id: "app:222".to_string(),
                    name: "Música".to_string(),
                    app_id: "Music.exe".to_string(),
                    target: "Music.exe".to_string(),
                    args: Vec::new(),
                    kind: "start_app".to_string(),
                    category: "Menu Iniciar".to_string(),
                    color: "#3b82f6".to_string(),
                },
            ]
        }),
    ));
    launcher.refresh_catalog();

    let static_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("static");
    let state = AppState::new(cfg, notif_store, media_store, launcher, static_dir);
    build_router(state)
}

#[test]
fn parse_payload_xml_and_broken_fallback() {
    let xml = br#"<toast><visual><binding template="ToastGeneric"><text>Titulo</text><text>Corpo &amp; detalhe</text><image placement="appLogoOverride" src="file:///C:/nao_existe.png"/><image placement="hero" src="https://example.com/img.png"/></binding></visual></toast>"#;
    let parsed = parse_payload(xml);
    assert_eq!(parsed.title, "Titulo");
    assert_eq!(parsed.body, "Corpo & detalhe");
    assert_eq!(parsed.icon.as_deref(), Some("file:///C:/nao_existe.png"));
    assert_eq!(parsed.preview.as_deref(), Some("https://example.com/img.png"));

    let broken = b"<toast><text>A &amp; B</text><text>C &lt; D &gt; E</text>";
    let parsed_broken = parse_payload(broken);
    assert_eq!(parsed_broken.title, "A & B");
    assert_eq!(parsed_broken.body, "C < D > E");
}

#[test]
fn local_path_blocks_unc_remote_and_non_images() {
    assert!(validate_local_image_path(r"\\evil-server\share\x.png").is_none());
    assert!(validate_local_image_path("//evil-server/share/x.png").is_none());
    assert!(validate_local_image_path("file://evil-server/share/x.png").is_none());
    assert!(validate_local_image_path("ms-appx:///Assets/icon.png").is_none());

    let tmp = TempDir::new().unwrap();
    let secret = tmp.path().join("secret.txt");
    std::fs::write(&secret, b"top-secret").unwrap();
    assert!(validate_local_image_path(&secret.to_string_lossy()).is_none());

    let img = tmp.path().join("valid.png");
    std::fs::write(&img, b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR").unwrap();
    assert!(validate_local_image_path(&img.to_string_lossy()).is_some());
}

#[test]
fn ssrf_blocks_loopback_private_link_local_and_cgnat() {
    for bad_ip in [
        "127.0.0.1",
        "10.0.0.1",
        "192.168.1.10",
        "172.16.0.1",
        "169.254.169.254",
        "100.64.0.1",
        "0.0.0.0",
        "::1",
        "fc00::1",
        "fe80::1",
        "::ffff:127.0.0.1",
    ] {
        let ip: IpAddr = bad_ip.parse().unwrap();
        assert!(!is_safe_public_ip(ip), "expected {bad_ip} to be blocked");
    }

    assert!(is_safe_public_ip("93.184.216.34".parse().unwrap()));

    for bad_url in [
        "http://127.0.0.1/a.png",
        "http://localhost:8100/a.png",
        "http://192.168.1.10/a.png",
        "http://169.254.169.254/latest/meta-data/",
        "file:///C:/Windows/win.ini",
        "ftp://example.com/a.png",
        "http://user:pass@example.com/a.png",
    ] {
        assert!(
            is_safe_public_url_syntax(bad_url).is_none(),
            "expected {bad_url} to be blocked"
        );
    }
}

#[test]
fn magic_bytes_accept_raster_and_reject_svg() {
    assert_eq!(
        detect_safe_raster_mime(b"\x89PNG\r\n\x1a\nrest"),
        Some("image/png")
    );
    assert_eq!(
        detect_safe_raster_mime(&[0xFF, 0xD8, 0xFF, 0xE0]),
        Some("image/jpeg")
    );
    assert_eq!(detect_safe_raster_mime(b"GIF89a..."), Some("image/gif"));
    assert_eq!(
        detect_safe_raster_mime(b"RIFF\x00\x00\x00\x00WEBP"),
        Some("image/webp")
    );
    assert_eq!(detect_safe_raster_mime(b"BM\x00\x00"), Some("image/bmp"));
    assert_eq!(
        detect_safe_raster_mime(&[0x00, 0x00, 0x01, 0x00, 0x01, 0x00]),
        Some("image/x-icon")
    );

    assert!(detect_safe_raster_mime(b"<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>").is_none());
    assert!(detect_safe_raster_mime(b"<html><body>hi</body></html>").is_none());
    assert!(detect_safe_raster_mime(b"plain text").is_none());
}

#[test]
fn fingerprint_detects_same_length_change_and_filters_before_slice() {
    let r1 = vec![RawNotificationRow {
        id: 1,
        order: 1,
        payload_type: "Xml".to_string(),
        payload: b"<toast><text>AAAA</text></toast>".to_vec(),
        arrival: Some(100),
        aumid: Some("App".to_string()),
    }];
    let r2 = vec![RawNotificationRow {
        id: 1,
        order: 1,
        payload_type: "Xml".to_string(),
        payload: b"<toast><text>BBBB</text></toast>".to_vec(),
        arrival: Some(100),
        aumid: Some("App".to_string()),
    }];
    assert_ne!(compute_fingerprint(&r1, 10), compute_fingerprint(&r2, 10));

    let rows = vec![
        RawNotificationRow {
            id: 1,
            order: 1,
            payload_type: "Json".to_string(),
            payload: b"{}".to_vec(),
            arrival: Some(300),
            aumid: Some("App".to_string()),
        },
        RawNotificationRow {
            id: 2,
            order: 2,
            payload_type: "Xml".to_string(),
            payload: Vec::new(),
            arrival: Some(200),
            aumid: Some("App".to_string()),
        },
        RawNotificationRow {
            id: 3,
            order: 3,
            payload_type: "Xml".to_string(),
            payload: b"<toast><text>Ok</text></toast>".to_vec(),
            arrival: Some(100),
            aumid: Some("App".to_string()),
        },
    ];
    let (items, _) = build_items(&rows, 1);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].key, "3");
}

#[test]
fn notification_store_error_recovery() {
    let tmp = TempDir::new().unwrap();
    let store = NotificationStore::new(10, tmp.path().to_path_buf());

    // Missing DB -> error (changed = true)
    assert!(store.refresh(false));
    assert!(store.public_state().error.is_some());

    // Same error -> changed = false
    assert!(!store.refresh(false));

    // Create valid DB -> recovered (changed = true)
    create_wpn_db(
        tmp.path(),
        &[(10, 1, "Xml", b"<toast><text>Oi</text></toast>", 1000)],
    );
    assert!(store.refresh(false));
    let state = store.public_state();
    assert!(state.error.is_none());
    assert_eq!(state.count, 1);
    assert_eq!(state.items[0].title, "Oi");
}

#[test]
fn launcher_search_pin_and_allowlist() {
    let tmp = TempDir::new().unwrap();
    let cfg_path = tmp.path().join("config.json");
    std::fs::write(&cfg_path, r#"{"port":8100,"title":"Teste"}"#).unwrap();

    let ln = ProgramLauncher::with_discoverer(
        cfg_path.clone(),
        Box::new(|| {
            vec![
                CatalogEntry {
                    id: "app:111".to_string(),
                    name: "Spotify".to_string(),
                    app_id: "Spotify.exe".to_string(),
                    target: "Spotify.exe".to_string(),
                    args: Vec::new(),
                    kind: "start_app".to_string(),
                    category: "Menu Iniciar".to_string(),
                    color: "#22c55e".to_string(),
                },
                CatalogEntry {
                    id: "app:222".to_string(),
                    name: "Música".to_string(),
                    app_id: "Music.exe".to_string(),
                    target: "Music.exe".to_string(),
                    args: Vec::new(),
                    kind: "start_app".to_string(),
                    category: "Menu Iniciar".to_string(),
                    color: "#3b82f6".to_string(),
                },
            ]
        }),
    );

    let res = ln.list_programs("musica", true);
    assert_eq!(res.all.len(), 1);
    assert_eq!(res.all[0].name, "Música");

    ln.set_pinned("app:222", true).unwrap();
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&cfg_path).unwrap()).unwrap();
    assert_eq!(saved["title"], "Teste");
    let pins = saved["pinned_apps"].as_array().unwrap();
    assert!(pins.iter().any(|v| v == "Music.exe"));

    let err = ln.launch("cmd.exe /c calc").unwrap_err();
    assert!(err.1.to_lowercase().contains("nao encontrado"));
}

#[tokio::test]
async fn host_guard_and_csrf_and_security_headers() {
    let app = make_test_app();

    // DNS rebinding attempt on GET
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/health")
                .header(header::HOST, "evil.com:8100")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        resp.headers().get(header::X_CONTENT_TYPE_OPTIONS).unwrap(),
        "nosniff"
    );

    // Cross-origin POST blocked
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/programs/launch")
                .header(header::HOST, "localhost:8100")
                .header(header::ORIGIN, "https://evil.example")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"id": "cmd.exe"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // Sec-Fetch-Site: cross-site blocked
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/programs/launch")
                .header(header::HOST, "localhost:8100")
                .header("sec-fetch-site", "cross-site")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"id": "cmd.exe"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // Allowed localhost origin passes CSRF and hits launcher allowlist (404)
    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/programs/launch")
                .header(header::HOST, "localhost:8100")
                .header(header::ORIGIN, "http://localhost:8100")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"id": "nao-existe"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn validation_and_core_get_endpoints() {
    let app = make_test_app();

    // Invalid media action -> 422
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/media/control")
                .header(header::HOST, "localhost:8100")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"action": "explode"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // Out-of-range volume level -> 422
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/media/volume")
                .header(header::HOST, "localhost:8100")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"action": "set", "level": 150}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // Missing volume level -> 400
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/media/volume")
                .header(header::HOST, "localhost:8100")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"action": "set"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // Core GET endpoints return 200 and carry security headers
    for path in [
        "/",
        "/manifest.webmanifest",
        "/sw.js",
        "/api/health",
        "/api/notifications",
        "/api/media",
        "/api/programs",
    ] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(path)
                    .header(header::HOST, "localhost:8100")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "failed on {path}");
        assert_eq!(resp.headers().get(header::X_FRAME_OPTIONS).unwrap(), "DENY");
        assert!(resp.headers().get(header::CONTENT_SECURITY_POLICY).is_some());
        if path == "/" {
            let body = resp.into_body().collect().await.unwrap().to_bytes();
            let html = String::from_utf8_lossy(&body);
            assert!(html.contains("clockWidget"));
            assert!(html.contains("clockWidgetPlay"));
            assert!(html.contains("clockOverlay"));
            assert!(html.contains("desktopWallpaperBg"));
            assert!(html.contains("mediaBackdrop"));
            assert!(html.contains("onboardingOverlay"));
            assert!(html.contains("helpBtn"));
            assert!(html.contains("app.js?v="));
        }
    }
}

#[test]
fn theme_color_dword_conversions() {
    assert_eq!(abgr_dword_to_hex(0x00_ff_a8_6e), "#6ea8ff");
    assert_eq!(abgr_dword_to_hex(0xff_00_00_ff), "#ff0000");
    assert_eq!(argb_dword_to_hex(0xc4_6e_a8_ff), "#6ea8ff");
    assert_eq!(argb_dword_to_hex(0xff_11_22_33), "#112233");
}

#[tokio::test]
async fn theme_endpoints_and_sandbox_csp() {
    let app = make_test_app();

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/theme")
                .header(header::HOST, "localhost:8100")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let json: Value = serde_json::from_slice(&body).unwrap();
    assert!(json["mode"] == "dark" || json["mode"] == "light");
    assert!(json["accent"].as_str().unwrap().starts_with('#'));

    let wp_resp = app
        .oneshot(
            Request::builder()
                .uri("/api/theme/wallpaper")
                .header(header::HOST, "localhost:8100")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(wp_resp.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        wp_resp.headers().get(header::CONTENT_SECURITY_POLICY).unwrap(),
        "default-src 'none'; sandbox"
    );
}

#[tokio::test]
async fn system_stats_returns_valid_fields() {
    let app = make_test_app();

    let resp = app
        .oneshot(
            Request::builder()
                .uri("/api/system/stats")
                .header(header::HOST, "localhost:8100")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers().get(header::X_CONTENT_TYPE_OPTIONS).unwrap(),
        "nosniff"
    );
    assert!(resp.headers().get(header::CONTENT_SECURITY_POLICY).is_some());

    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let json: Value = serde_json::from_slice(&body).unwrap();
    assert!(json["ram_percent"].is_u64());
    assert!(json["ram_percent"].as_u64().unwrap() <= 100);
    assert!(json["ram_used_mb"].is_u64());
    assert!(json["ram_total_mb"].is_u64());
    assert!(json["battery_percent"].is_null() || json["battery_percent"].as_u64().unwrap() <= 100);
    assert!(json["on_ac_power"].is_null() || json["on_ac_power"].is_boolean());
    assert!(json["uptime_secs"].is_u64());
}

#[tokio::test]
async fn system_action_validation_csrf_and_host_guard() {
    let app = make_test_app();

    // Spoofed Host blocked on GET /api/system/stats
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/system/stats")
                .header(header::HOST, "evil.example:8100")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // Spoofed Host blocked on POST /api/system/action
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/system/action")
                .header(header::HOST, "evil.example:8100")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"action": "lock"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // Cross-origin CSRF blocked on POST /api/system/action
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/system/action")
                .header(header::HOST, "localhost:8100")
                .header(header::ORIGIN, "https://evil.example")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"action": "lock"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // Sec-Fetch-Site: cross-site blocked on POST /api/system/action
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/system/action")
                .header(header::HOST, "localhost:8100")
                .header("sec-fetch-site", "cross-site")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"action": "screen_off"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // Invalid action -> 422
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/system/action")
                .header(header::HOST, "localhost:8100")
                .header(header::ORIGIN, "http://localhost:8100")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"action": "shutdown"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // Unexpected extra field -> 422
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/system/action")
                .header(header::HOST, "localhost:8100")
                .header(header::ORIGIN, "http://localhost:8100")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"action": "lock", "cmd": "calc.exe"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn rate_limiter_blocks_burst_with_429() {
    let app = make_test_app();

    // Cross-origin CSRF attempts must be rejected with 403 and must not consume quota.
    for _ in 0..12 {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/system/action")
                    .header(header::HOST, "localhost:8100")
                    .header(header::ORIGIN, "https://attacker.example")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(json!({"action": "invalid"}).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    }

    // First 10 allowed requests hit validation (422), 11th returns 429.
    for i in 0..10 {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/system/action")
                    .header(header::HOST, "localhost:8100")
                    .header(header::ORIGIN, "http://localhost:8100")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(json!({"action": "invalid"}).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "request {i} should pass rate limit"
        );
    }

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/system/action")
                .header(header::HOST, "localhost:8100")
                .header(header::ORIGIN, "http://localhost:8100")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"action": "invalid"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        resp.headers().get(header::X_CONTENT_TYPE_OPTIONS).unwrap(),
        "nosniff"
    );
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let json: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["ok"], false);
    assert_eq!(json["error"], "Muitas requisicoes; aguarde alguns segundos");

    // Trailing slash variant shares the same bucket and cannot bypass rate limit.
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/system/action/")
                .header(header::HOST, "localhost:8100")
                .header(header::ORIGIN, "http://localhost:8100")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"action": "invalid"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);

    // /api/programs/launch has its own bucket: 10 allowed (404), 11th -> 429.
    for i in 0..10 {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/programs/launch")
                    .header(header::HOST, "localhost:8100")
                    .header(header::ORIGIN, "http://localhost:8100")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(json!({"id": "nao-existe"}).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::NOT_FOUND,
            "launch request {i} should pass rate limit"
        );
    }

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/programs/launch")
                .header(header::HOST, "localhost:8100")
                .header(header::ORIGIN, "http://localhost:8100")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"id": "nao-existe"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
}
