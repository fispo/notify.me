use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::extract::{Request, State};
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use futures_util::StreamExt;
use reqwest::redirect::Policy;
use serde_json::json;
use url::Url;

use crate::server::AppState;

pub const MAX_REMOTE_IMAGE_BYTES: usize = 12 * 1024 * 1024;
pub const MAX_LOCAL_IMAGE_BYTES: u64 = 12 * 1024 * 1024;
pub const RATE_LIMIT_MAX_REQUESTS: usize = 10;
pub const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(10);
const MAX_REDIRECTS: usize = 3;

#[derive(Debug)]
pub struct RateLimiter {
    max_requests: usize,
    window: Duration,
    buckets: Mutex<HashMap<&'static str, VecDeque<Instant>>>,
}

impl Default for RateLimiter {
    fn default() -> Self {
        Self::new(RATE_LIMIT_MAX_REQUESTS, RATE_LIMIT_WINDOW)
    }
}

impl RateLimiter {
    pub fn new(max_requests: usize, window: Duration) -> Self {
        Self {
            max_requests,
            window,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    pub fn check(&self, key: &'static str) -> bool {
        let now = Instant::now();
        let mut map = self
            .buckets
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let deque = map.entry(key).or_default();
        while let Some(&front) = deque.front() {
            if now.duration_since(front) >= self.window {
                deque.pop_front();
            } else {
                break;
            }
        }
        if deque.len() >= self.max_requests {
            return false;
        }
        deque.push_back(now);
        true
    }
}

fn rate_limit_bucket(method: &Method, path: &str) -> Option<&'static str> {
    if *method != Method::POST {
        return None;
    }
    match path.trim_end_matches('/') {
        "/api/programs/launch" => Some("programs_launch"),
        "/api/system/action" => Some("system_action"),
        "/api/adb/connect" => Some("adb_connect"),
        _ => None,
    }
}

const ALLOWED_IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "bmp", "ico", "webp"];
const ALLOWED_RASTER_CONTENT_TYPES: &[&str] = &[
    "image/png",
    "image/jpeg",
    "image/jpg",
    "image/gif",
    "image/webp",
    "image/bmp",
    "image/x-ms-bmp",
    "image/x-icon",
    "image/vnd.microsoft.icon",
];

/// Parses a `Host` header into `(hostname_lowercase_without_brackets, optional_port)`.
fn parse_host_header(raw: &str) -> Option<(String, Option<u16>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains(char::is_whitespace) || trimmed.contains('/') {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('[') {
        let end = rest.find(']')?;
        let host = rest[..end].to_ascii_lowercase();
        let after = &rest[end + 1..];
        if after.is_empty() {
            return Some((host, None));
        }
        let port_str = after.strip_prefix(':')?;
        let port = port_str.parse::<u16>().ok()?;
        return Some((host, Some(port)));
    }
    if let Some((host, port_str)) = trimmed.rsplit_once(':') {
        if host.contains(':') {
            return None;
        }
        let port = port_str.parse::<u16>().ok()?;
        Some((host.to_ascii_lowercase(), Some(port)))
    } else {
        Some((trimmed.to_ascii_lowercase(), None))
    }
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

pub fn is_allowed_host(host_header: &str, expected_port: u16) -> bool {
    let Some((host, port)) = parse_host_header(host_header) else {
        return false;
    };
    if !is_loopback_host(&host) {
        return false;
    }
    if let Some(p) = port {
        return p == expected_port;
    }
    true
}

pub fn is_allowed_origin(origin_or_referer: &str, request_host: Option<&str>, expected_port: u16) -> bool {
    let Ok(parsed) = Url::parse(origin_or_referer.trim()) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let Some(host_str) = parsed.host_str() else {
        return false;
    };
    let host_norm = host_str
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    if !is_loopback_host(&host_norm) {
        return false;
    }
    let origin_port = parsed.port_or_known_default();
    if let Some(req_host) = request_host {
        if let Some((req_h, req_p)) = parse_host_header(req_host) {
            if is_loopback_host(&req_h) && req_h == host_norm && req_p == parsed.port() {
                return true;
            }
        }
    }
    origin_port == Some(expected_port)
}

fn is_state_changing(method: &Method) -> bool {
    matches!(
        *method,
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    )
}

fn apply_security_headers(resp: &mut Response, path: &str) {
    let headers = resp.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );

    if path == "/api/image" || path == "/api/media/thumb" || path == "/api/theme/wallpaper" {
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'none'; sandbox"),
        );
    } else if !headers.contains_key(header::CONTENT_SECURITY_POLICY) {
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(
                "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self'; connect-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'",
            ),
        );
    }
}

pub async fn host_and_csrf_guard(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let expected_port = state.expected_port;
    let path = req.uri().path().to_string();

    // 1. Host header validation (blocks DNS rebinding on ALL routes)
    let host_header = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    if let Some(ref host) = host_header {
        if !is_allowed_host(host, expected_port) {
            let mut resp = (
                StatusCode::FORBIDDEN,
                Json(json!({ "ok": false, "error": "Host nao permitido" })),
            )
                .into_response();
            apply_security_headers(&mut resp, &path);
            return resp;
        }
    }

    // 2. CSRF / Origin checks on state-changing requests
    if is_state_changing(req.method()) {
        if let Some(sfs) = req
            .headers()
            .get("sec-fetch-site")
            .and_then(|v| v.to_str().ok())
        {
            let sfs_low = sfs.trim().to_ascii_lowercase();
            if sfs_low != "same-origin" && sfs_low != "none" {
                let mut resp = (
                    StatusCode::FORBIDDEN,
                    Json(json!({ "ok": false, "error": "Requisicao cross-site bloqueada" })),
                )
                    .into_response();
                apply_security_headers(&mut resp, &path);
                return resp;
            }
        }

        if let Some(origin) = req
            .headers()
            .get(header::ORIGIN)
            .and_then(|v| v.to_str().ok())
        {
            if !is_allowed_origin(origin, host_header.as_deref(), expected_port) {
                let mut resp = (
                    StatusCode::FORBIDDEN,
                    Json(json!({ "ok": false, "error": "Origem nao permitida" })),
                )
                    .into_response();
                apply_security_headers(&mut resp, &path);
                return resp;
            }
        } else if let Some(referer) = req
            .headers()
            .get(header::REFERER)
            .and_then(|v| v.to_str().ok())
        {
            if !is_allowed_origin(referer, host_header.as_deref(), expected_port) {
                let mut resp = (
                    StatusCode::FORBIDDEN,
                    Json(json!({ "ok": false, "error": "Origem nao permitida" })),
                )
                    .into_response();
                apply_security_headers(&mut resp, &path);
                return resp;
            }
        }
    }

    // 3. Sliding-window rate limit on sensitive POST routes (after Host/CSRF checks)
    if let Some(bucket) = rate_limit_bucket(req.method(), &path) {
        if !state.rate_limiter.check(bucket) {
            let mut resp = (
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({
                    "ok": false,
                    "error": "Muitas requisicoes; aguarde alguns segundos"
                })),
            )
                .into_response();
            resp.headers_mut().insert(
                header::RETRY_AFTER,
                HeaderValue::from_static("10"),
            );
            apply_security_headers(&mut resp, &path);
            return resp;
        }
    }

    let mut resp = next.run(req).await;
    apply_security_headers(&mut resp, &path);
    resp
}

/// Strictly detects safe raster image MIME types via magic bytes.
/// Explicitly rejects SVG / HTML / arbitrary text.
pub fn detect_safe_raster_mime(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if data.len() >= 2 && data.starts_with(b"BM") {
        return Some("image/bmp");
    }
    if data.len() >= 4 && data.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
        return Some("image/x-icon");
    }
    None
}

pub fn guess_raster_mime(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "bmp" => Some("image/bmp"),
        "ico" => Some("image/x-icon"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

fn is_drive_letter_path(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

fn percent_decode_utf8(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Validates a local image reference from notification XML or Registry `IconUri`.
/// Blocks UNC/remote paths, device paths, non-image extensions, directories, and oversized files.
pub fn validate_local_image_path(src: &str) -> Option<PathBuf> {
    let trimmed = src.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    let low = trimmed.to_ascii_lowercase();
    if low.starts_with("ms-appx:") || low.starts_with("ms-appdata:") {
        return None;
    }
    // Block UNC (\\server\share, //server/share) and Windows device paths (\\.\, \\?\)
    if trimmed.starts_with("\\\\") || trimmed.starts_with("//") {
        return None;
    }

    let path_str = if low.starts_with("file://") {
        let parsed = Url::parse(trimmed).ok()?;
        if parsed.scheme() != "file" {
            return None;
        }
        if let Some(host) = parsed.host_str() {
            let h = host.to_ascii_lowercase();
            if !h.is_empty() && h != "localhost" {
                return None;
            }
        }
        let mut p = percent_decode_utf8(parsed.path())?;
        if p.starts_with('/') && p.len() > 2 && p.as_bytes()[2] == b':' {
            p.remove(0);
        }
        if p.contains('\0') || !is_drive_letter_path(&p) {
            return None;
        }
        p
    } else if is_drive_letter_path(trimmed) {
        trimmed.to_string()
    } else {
        return None;
    };

    let path = PathBuf::from(&path_str);
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if !ALLOWED_IMAGE_EXTENSIONS.contains(&ext.as_str()) {
        return None;
    }
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_LOCAL_IMAGE_BYTES {
        return None;
    }
    Some(path)
}

fn is_safe_public_ipv4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    if ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || ip.is_multicast()
    {
        return false;
    }
    // 0.0.0.0/8 ("this network")
    if octets[0] == 0 {
        return false;
    }
    // 100.64.0.0/10 (CGNAT / RFC 6598)
    if octets[0] == 100 && (64..=127).contains(&octets[1]) {
        return false;
    }
    // 192.0.0.0/24 (IETF Protocol Assignments)
    if octets[0] == 192 && octets[1] == 0 && octets[2] == 0 {
        return false;
    }
    // 198.18.0.0/15 (Benchmarking)
    if octets[0] == 198 && (octets[1] == 18 || octets[1] == 19) {
        return false;
    }
    // 240.0.0.0/4 (Reserved)
    if octets[0] >= 240 {
        return false;
    }
    true
}

fn is_safe_public_ipv6(ip: Ipv6Addr) -> bool {
    if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
        return false;
    }
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_safe_public_ipv4(v4);
    }
    let segs = ip.segments();
    // Unique local address fc00::/7
    if (segs[0] & 0xfe00) == 0xfc00 {
        return false;
    }
    // Link-local unicast fe80::/10
    if (segs[0] & 0xffc0) == 0xfe80 {
        return false;
    }
    // Documentation 2001:db8::/32
    if segs[0] == 0x2001 && segs[1] == 0x0db8 {
        return false;
    }
    // Teredo 2001::/32 and 6to4 2002::/16 (can tunnel private IPv4)
    if segs[0] == 0x2001 && segs[1] == 0x0000 {
        return false;
    }
    if segs[0] == 0x2002 {
        return false;
    }
    true
}

pub fn is_safe_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_safe_public_ipv4(v4),
        IpAddr::V6(v6) => is_safe_public_ipv6(v6),
    }
}

pub fn is_safe_public_url_syntax(raw: &str) -> Option<(Url, String, u16)> {
    let parsed = Url::parse(raw.trim()).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    let host_raw = parsed.host_str()?.trim();
    if host_raw.is_empty() {
        return None;
    }
    let host = host_raw
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    if matches!(
        host.as_str(),
        "localhost" | "localhost.localdomain" | "ip6-localhost" | "ip6-loopback"
    ) || host.ends_with(".localhost")
    {
        return None;
    }
    // Reject literal non-public IPs immediately without DNS lookup
    if let Ok(ip) = host.parse::<IpAddr>() {
        if !is_safe_public_ip(ip) {
            return None;
        }
    }
    let port = parsed.port_or_known_default()?;
    Some((parsed, host, port))
}

/// Validates URL syntax, resolves DNS, rejects if ANY resolved IP is non-public,
/// and returns `(parsed_url, host, pinned_socket_addr)` to prevent DNS rebinding.
pub fn resolve_and_validate_url(raw: &str) -> Result<(Url, String, SocketAddr), String> {
    let (parsed, host, port) =
        is_safe_public_url_syntax(raw).ok_or_else(|| "URL bloqueada por seguranca".to_string())?;

    let addrs: Vec<SocketAddr> = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| format!("Falha ao resolver host: {e}"))?
        .collect();

    if addrs.is_empty() {
        return Err("Nenhum endereco IP resolvido".to_string());
    }
    for addr in &addrs {
        if !is_safe_public_ip(addr.ip()) {
            return Err("Endereco IP nao publico bloqueado".to_string());
        }
    }
    Ok((parsed, host, addrs[0]))
}

/// Fetches a remote raster image safely with SSRF protection, DNS pinning,
/// manual redirect validation, strict Content-Type allowlist, hard size cap,
/// and magic-byte verification.
pub async fn fetch_remote_image(initial_url: &str) -> Option<(Vec<u8>, String)> {
    let mut current_url = initial_url.to_string();

    for _hop in 0..=MAX_REDIRECTS {
        let url_clone = current_url.clone();
        let (parsed, host, pinned) =
            tokio::task::spawn_blocking(move || resolve_and_validate_url(&url_clone))
                .await
                .ok()?
                .ok()?;

        let mut builder = reqwest::Client::builder()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(6));
        if host.parse::<IpAddr>().is_err() {
            builder = builder.resolve(&host, pinned);
        }
        let client = builder.build().ok()?;

        let resp = client.get(parsed.clone()).send().await.ok()?;
        let status = resp.status();

        if status.is_redirection() {
            let loc = resp.headers().get(header::LOCATION)?.to_str().ok()?;
            let next_url = parsed.join(loc).ok()?;
            current_url = next_url.to_string();
            continue;
        }

        if !status.is_success() {
            return None;
        }

        let ctype = resp
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();

        if !ALLOWED_RASTER_CONTENT_TYPES.contains(&ctype.as_str()) {
            return None;
        }

        if let Some(cl) = resp
            .headers()
            .get(header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<usize>().ok())
        {
            if cl > MAX_REMOTE_IMAGE_BYTES {
                return None;
            }
        }

        let mut stream = resp.bytes_stream();
        let mut buf = Vec::new();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.ok()?;
            if buf.len().saturating_add(chunk.len()) > MAX_REMOTE_IMAGE_BYTES {
                return None;
            }
            buf.extend_from_slice(&chunk);
        }

        let verified_mime = detect_safe_raster_mime(&buf)?;
        return Some((buf, verified_mime.to_string()));
    }

    None
}
