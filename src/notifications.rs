use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use quick_xml::escape::unescape;
use quick_xml::events::Event;
use quick_xml::Reader;
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use tracing::warn;

use crate::security::{fetch_remote_image, validate_local_image_path};

pub const DB_NAME: &str = "wpndatabase.db";
const MAX_REMOTE_CACHE_ITEMS: usize = 32;

const PALETTE: &[&str] = &[
    "#f97316", "#22c55e", "#3b82f6", "#a855f7", "#ec4899",
    "#eab308", "#14b8a6", "#ef4444", "#6366f1", "#0ea5e9",
];

fn known_app_name(aumid: &str) -> Option<&'static str> {
    match aumid {
        "Microsoft.ScreenSketch_8wekyb3d8bbwe!App" => Some("Captura de Tela"),
        "MSTeams_8wekyb3d8bbwe!MSTeams" => Some("Microsoft Teams"),
        "Microsoft.OutlookForWindows_8ekkyy281jhey!App" => Some("Outlook"),
        "Microsoft.WindowsStore_8wekyb3d8bbwe!App" => Some("Microsoft Store"),
        "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App" => Some("Calculadora"),
        "Microsoft.Windows.Explorer" => Some("Explorer"),
        "MSEdge" => Some("Microsoft Edge"),
        "Chrome" => Some("Google Chrome"),
        "com.squirrel.Discord.Discord" => Some("Discord"),
        "com.squirrel.Slack.Slack" => Some("Slack"),
        "com.squirrel.Telegram.Telegram" | "TelegramDesktop" => Some("Telegram"),
        "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify" | "Spotify.exe" => Some("Spotify"),
        "5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App" => Some("WhatsApp"),
        "Mozilla.Firefox" => Some("Firefox"),
        "Brave" => Some("Brave"),
        "Opera" => Some("Opera"),
        "VLC" => Some("VLC"),
        _ => None,
    }
}

pub fn default_wpn_dir() -> PathBuf {
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_default();
    local
        .join("Microsoft")
        .join("Windows")
        .join("Notifications")
}

pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize().into()
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(sha256_bytes(data))
}

pub fn color_for(identifier: &str) -> String {
    let digest = sha256_bytes(identifier.as_bytes());
    let num = u64::from_be_bytes([
        digest[0], digest[1], digest[2], digest[3],
        digest[4], digest[5], digest[6], digest[7],
    ]);
    PALETTE[(num as usize) % PALETTE.len()].to_string()
}

pub fn pretty_name(aumid: &str) -> String {
    let mut raw = aumid;
    if raw.contains('_') && raw.contains('!') {
        if let Some((head, _)) = raw.split_once('_') {
            raw = head;
        }
    }
    if let Some((head, _)) = raw.split_once('!') {
        raw = head;
    }
    let replaced = raw.replace('/', "\\");
    let mut s = replaced.rsplit('\\').next().unwrap_or(raw);
    if s.len() > 4 && s[s.len() - 4..].eq_ignore_ascii_case(".exe") {
        s = &s[..s.len() - 4];
    }
    if let Some((_, tail)) = s.rsplit_once('.') {
        s = tail;
    }

    // Replace '_' and '-' with spaces and split camelCase boundaries
    let mut expanded = String::with_capacity(s.len() + 8);
    let chars: Vec<char> = s.chars().collect();
    for i in 0..chars.len() {
        let c = chars[i];
        if c == '_' || c == '-' {
            expanded.push(' ');
            continue;
        }
        if i > 0 {
            let prev = chars[i - 1];
            let next = chars.get(i + 1).copied();
            let boundary_upper_to_title =
                prev.is_ascii_uppercase() && c.is_ascii_uppercase() && next.is_some_and(|n| n.is_ascii_lowercase());
            let boundary_lower_to_upper =
                (prev.is_ascii_lowercase() || prev.is_ascii_digit()) && c.is_ascii_uppercase();
            if boundary_upper_to_title || boundary_lower_to_upper {
                expanded.push(' ');
            }
        }
        expanded.push(c);
    }

    let words: Vec<String> = expanded
        .split_whitespace()
        .map(|w| {
            let all_upper = w.len() > 1 && w.chars().all(|c| !c.is_alphabetic() || c.is_uppercase());
            if all_upper {
                w.to_string()
            } else {
                let mut ch = w.chars();
                match ch.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + ch.as_str(),
                    None => String::new(),
                }
            }
        })
        .collect();

    if words.is_empty() {
        aumid.to_string()
    } else {
        words.join(" ")
    }
}

#[derive(Debug, Clone)]
pub struct AppInfo {
    pub name: String,
    pub icon_path: Option<PathBuf>,
    pub color: String,
}

static APP_CACHE: std::sync::OnceLock<RwLock<HashMap<String, AppInfo>>> = std::sync::OnceLock::new();

fn app_cache() -> &'static RwLock<HashMap<String, AppInfo>> {
    APP_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

#[cfg(windows)]
fn read_reg_aumid(aumid: &str) -> (Option<String>, Option<String>) {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
        KEY_READ, REG_VALUE_TYPE,
    };

    fn query_string(hkey: HKEY, name: &str) -> Option<String> {
        let name_w: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let mut val_type = REG_VALUE_TYPE(0);
        let mut size: u32 = 0;
        let status = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(name_w.as_ptr()),
                None,
                Some(&mut val_type),
                None,
                Some(&mut size),
            )
        };
        if status.is_err() || size < 2 || size > 16 * 1024 {
            return None;
        }
        let mut buf: Vec<u16> = vec![0u16; (size as usize).div_ceil(2)];
        let mut actual_size = (buf.len() * 2) as u32;
        let status = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(name_w.as_ptr()),
                None,
                Some(&mut val_type),
                Some(buf.as_mut_ptr() as *mut u8),
                Some(&mut actual_size),
            )
        };
        if status.is_err() {
            return None;
        }
        let len_u16 = (actual_size as usize) / 2;
        let slice = &buf[..len_u16.min(buf.len())];
        let trimmed = match slice.iter().position(|&c| c == 0) {
            Some(pos) => &slice[..pos],
            None => slice,
        };
        let s = String::from_utf16_lossy(trimmed).trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }

    let subkey = format!(r"Software\Classes\AppUserModelId\{aumid}");
    let subkey_w: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let mut display_name = None;
    let mut icon_uri = None;

    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let mut hkey = HKEY::default();
        let opened = unsafe { RegOpenKeyExW(root, PCWSTR(subkey_w.as_ptr()), Some(0), KEY_READ, &mut hkey) };
        if opened.is_ok() {
            if display_name.is_none() {
                display_name = query_string(hkey, "DisplayName");
            }
            if icon_uri.is_none() {
                icon_uri = query_string(hkey, "IconUri");
            }
            unsafe {
                let _ = RegCloseKey(hkey);
            }
        }
    }
    (display_name, icon_uri)
}

#[cfg(not(windows))]
fn read_reg_aumid(_aumid: &str) -> (Option<String>, Option<String>) {
    (None, None)
}

#[cfg(windows)]
fn resolve_indirect_string(value: &str) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::SHLoadIndirectString;

    if !value.starts_with('@') {
        return Some(value.to_string());
    }
    let src_w: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let mut out = vec![0u16; 1024];
    let hr = unsafe { SHLoadIndirectString(PCWSTR(src_w.as_ptr()), &mut out, None) };
    if hr.is_ok() {
        let end = out.iter().position(|&c| c == 0).unwrap_or(out.len());
        let s = String::from_utf16_lossy(&out[..end]).trim().to_string();
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

#[cfg(not(windows))]
fn resolve_indirect_string(value: &str) -> Option<String> {
    if value.starts_with('@') {
        None
    } else {
        Some(value.to_string())
    }
}

pub fn expand_windows_env_vars(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '%' {
            if let Some(rel_end) = chars[i + 1..].iter().position(|&c| c == '%') {
                let end = i + 1 + rel_end;
                let var_name: String = chars[i + 1..end].iter().collect();
                if !var_name.is_empty() {
                    if let Ok(val) = std::env::var(&var_name) {
                        out.push_str(&val);
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

pub fn app_info(aumid: &str) -> AppInfo {
    if let Ok(cache) = app_cache().read() {
        if let Some(info) = cache.get(aumid) {
            return info.clone();
        }
    }

    let (reg_name, reg_icon) = read_reg_aumid(aumid);
    let mut name = reg_name
        .as_deref()
        .and_then(resolve_indirect_string)
        .unwrap_or_default();
    if name.is_empty() {
        name = known_app_name(aumid)
            .map(|s| s.to_string())
            .unwrap_or_else(|| pretty_name(aumid));
    }

    let icon_path = reg_icon.and_then(|uri| {
        let resolved = if uri.starts_with('@') {
            resolve_indirect_string(&uri)?
        } else {
            expand_windows_env_vars(&uri)
        };
        validate_local_image_path(&resolved)
    });

    let info = AppInfo {
        name,
        icon_path,
        color: color_for(aumid),
    };
    if let Ok(mut cache) = app_cache().write() {
        cache.insert(aumid.to_string(), info.clone());
    }
    info
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedToast {
    pub title: String,
    pub body: String,
    pub preview: Option<String>,
    pub icon: Option<String>,
}

fn local_tag_name(name: &[u8]) -> &[u8] {
    match name.iter().rposition(|&b| b == b':') {
        Some(idx) => &name[idx + 1..],
        None => name,
    }
}

fn strip_tags_and_unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    unescape(&out)
        .map(|c| c.into_owned())
        .unwrap_or(out)
        .trim()
        .to_string()
}

fn fallback_parse_texts(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let low = text.to_ascii_lowercase();
    let mut pos = 0;
    while let Some(rel_start) = low[pos..].find("<text") {
        let start = pos + rel_start;
        let Some(rel_open_end) = low[start..].find('>') else {
            break;
        };
        let content_start = start + rel_open_end + 1;
        let Some(rel_close) = low[content_start..].find("</text>") else {
            break;
        };
        let content_end = content_start + rel_close;
        let cleaned = strip_tags_and_unescape(&text[content_start..content_end]);
        if !cleaned.is_empty() {
            out.push(cleaned);
        }
        pos = content_end + 7;
    }
    out
}

pub fn parse_payload(raw: &[u8]) -> ParsedToast {
    let text = String::from_utf8_lossy(raw);
    let trimmed = text.trim();

    let mut reader = Reader::from_str(trimmed);
    reader.config_mut().trim_text(false);

    let mut texts: Vec<String> = Vec::new();
    let mut in_text_depth: usize = 0;
    let mut current_text = String::new();
    let mut preview: Option<String> = None;
    let mut icon: Option<String> = None;
    let mut had_error = false;
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = e.name();
                let local = local_tag_name(name.as_ref());
                if local == b"text" {
                    in_text_depth += 1;
                } else if local == b"image" {
                    let mut src = None;
                    let mut placement = String::new();
                    for attr in e.attributes().flatten() {
                        let key = local_tag_name(attr.key.as_ref());
                        if let Ok(val) = attr.unescape_value() {
                            if key == b"src" {
                                let v = val.trim().to_string();
                                if !v.is_empty() {
                                    src = Some(v);
                                }
                            } else if key == b"placement" {
                                placement = val.trim().to_ascii_lowercase();
                            }
                        }
                    }
                    if let Some(s) = src {
                        if placement == "applogooverride" {
                            if icon.is_none() {
                                icon = Some(s);
                            }
                        } else if matches!(placement.as_str(), "" | "inline" | "hero") && preview.is_none() {
                            preview = Some(s);
                        }
                    }
                }
            }
            Ok(Event::Empty(e)) => {
                let name = e.name();
                let local = local_tag_name(name.as_ref());
                if local == b"image" {
                    let mut src = None;
                    let mut placement = String::new();
                    for attr in e.attributes().flatten() {
                        let key = local_tag_name(attr.key.as_ref());
                        if let Ok(val) = attr.unescape_value() {
                            if key == b"src" {
                                let v = val.trim().to_string();
                                if !v.is_empty() {
                                    src = Some(v);
                                }
                            } else if key == b"placement" {
                                placement = val.trim().to_ascii_lowercase();
                            }
                        }
                    }
                    if let Some(s) = src {
                        if placement == "applogooverride" {
                            if icon.is_none() {
                                icon = Some(s);
                            }
                        } else if matches!(placement.as_str(), "" | "inline" | "hero") && preview.is_none() {
                            preview = Some(s);
                        }
                    }
                }
            }
            Ok(Event::Text(e)) => {
                if in_text_depth > 0 {
                    if let Ok(val) = e.unescape() {
                        current_text.push_str(&val);
                    }
                }
            }
            Ok(Event::CData(e)) => {
                if in_text_depth > 0 {
                    current_text.push_str(&String::from_utf8_lossy(e.as_ref()));
                }
            }
            Ok(Event::End(e)) => {
                let name = e.name();
                if local_tag_name(name.as_ref()) == b"text" && in_text_depth > 0 {
                    in_text_depth -= 1;
                    if in_text_depth == 0 {
                        let val = current_text.trim().to_string();
                        if !val.is_empty() {
                            texts.push(val);
                        }
                        current_text.clear();
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => {
                had_error = true;
                break;
            }
            _ => {}
        }
        buf.clear();
    }

    if had_error || (texts.is_empty() && trimmed.to_ascii_lowercase().contains("<text")) {
        let fallback = fallback_parse_texts(trimmed);
        if !fallback.is_empty() {
            texts = fallback;
        }
    }

    let (title, body) = if texts.is_empty() {
        (String::new(), String::new())
    } else {
        (texts[0].clone(), texts[1..].join("\n"))
    };

    ParsedToast {
        title,
        body,
        preview,
        icon,
    }
}

#[derive(Debug, Clone)]
pub enum ImageSource {
    File(PathBuf),
    Remote(String),
}

pub fn classify_image_source(src: Option<&str>) -> Option<ImageSource> {
    let s = src?.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(path) = validate_local_image_path(s) {
        return Some(ImageSource::File(path));
    }
    let low = s.to_ascii_lowercase();
    if low.starts_with("http://") || low.starts_with("https://") {
        return Some(ImageSource::Remote(s.to_string()));
    }
    None
}

pub fn filetime_to_ms(value: Option<i64>) -> Option<i64> {
    value.map(|v| v / 10_000 - 11_644_473_600_000)
}

#[derive(Debug, Clone)]
pub struct RawNotificationRow {
    pub id: i64,
    pub order: i64,
    pub payload_type: String,
    pub payload: Vec<u8>,
    pub arrival: Option<i64>,
    pub aumid: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct NotificationItem {
    pub key: String,
    pub app: String,
    pub app_name: String,
    pub color: String,
    pub title: String,
    pub body: String,
    pub ts: Option<i64>,
    pub preview: Option<String>,
    pub icon: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct NotificationState {
    pub count: usize,
    pub updated_at: Option<f64>,
    pub items: Vec<NotificationItem>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct ItemMedia {
    preview: Option<ImageSource>,
    icon: Option<ImageSource>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSig(pub [Option<(u128, u64)>; 3]);

fn copy_db(tmp_dir: &Path, wpn_dir: &Path) -> Result<PathBuf, String> {
    let db = wpn_dir.join(DB_NAME);
    if !db.exists() {
        return Err(format!(
            "banco de notificacoes nao encontrado em {}",
            wpn_dir.display()
        ));
    }
    let dst = tmp_dir.join(DB_NAME);
    std::fs::copy(&db, &dst).map_err(|e| format!("falha ao copiar {DB_NAME}: {e}"))?;
    for suffix in ["-wal", "-shm"] {
        let src = PathBuf::from(format!("{}{}", db.display(), suffix));
        if src.exists() {
            let _ = std::fs::copy(&src, tmp_dir.join(format!("{DB_NAME}{suffix}")));
        }
    }
    Ok(dst)
}

fn read_rows(wpn_dir: &Path) -> Result<Vec<RawNotificationRow>, String> {
    let tmp = TempDir::new().map_err(|e| format!("falha ao criar pasta temporaria: {e}"))?;
    let copy_path = copy_db(tmp.path(), wpn_dir)?;

    let conn = Connection::open_with_flags(&copy_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("falha ao abrir sqlite: {e}"))?;
    let _ = conn.busy_timeout(std::time::Duration::from_secs(2));

    let mut stmt = conn
        .prepare(
            "SELECT n.Id, n.[Order], n.PayloadType, n.Payload, n.ArrivalTime, h.PrimaryId \
             FROM Notification n \
             LEFT JOIN NotificationHandler h ON h.RecordId = n.HandlerId \
             WHERE n.Type = 'toast' AND n.Payload IS NOT NULL \
             ORDER BY n.ArrivalTime DESC",
        )
        .map_err(|e| format!("falha na query de notificacoes: {e}"))?;

    let rows = stmt
        .query_map([], |row| {
            let id: i64 = row.get(0)?;
            let order: i64 = row.get::<_, Option<i64>>(1)?.unwrap_or(0);
            let payload_type: String = row.get::<_, Option<String>>(2)?.unwrap_or_default();
            let payload: Vec<u8> = row.get::<_, Option<Vec<u8>>>(3)?.unwrap_or_default();
            let arrival: Option<i64> = row.get(4)?;
            let aumid: Option<String> = row.get(5)?;
            Ok(RawNotificationRow {
                id,
                order,
                payload_type,
                payload,
                arrival,
                aumid,
            })
        })
        .map_err(|e| format!("falha ao executar query: {e}"))?;

    let mut out = Vec::new();
    for r in rows {
        if let Ok(item) = r {
            out.push(item);
        }
    }
    Ok(out)
}

pub fn filter_rows(rows: &[RawNotificationRow], max_items: usize) -> Vec<&RawNotificationRow> {
    rows.iter()
        .filter(|r| r.payload_type == "Xml" && !r.payload.is_empty())
        .take(max_items)
        .collect()
}

pub fn compute_fingerprint(rows: &[RawNotificationRow], max_items: usize) -> String {
    let mut hasher = Sha256::new();
    for r in filter_rows(rows, max_items) {
        hasher.update(r.id.to_be_bytes());
        hasher.update(r.order.to_be_bytes());
        hasher.update(r.arrival.unwrap_or(-1).to_be_bytes());
        hasher.update(sha256_bytes(&r.payload));
    }
    hex::encode(hasher.finalize())
}

pub fn build_items(
    rows: &[RawNotificationRow],
    max_items: usize,
) -> (Vec<NotificationItem>, HashMap<String, (Option<ImageSource>, Option<ImageSource>)>) {
    let mut items = Vec::new();
    let mut media = HashMap::new();

    for row in filter_rows(rows, max_items) {
        let key = row.id.to_string();
        let aumid = row.aumid.as_deref().unwrap_or("desconhecido");
        let parsed = parse_payload(&row.payload);
        let info = app_info(aumid);

        let preview = classify_image_source(parsed.preview.as_deref());
        let mut icon = classify_image_source(parsed.icon.as_deref());
        if icon.is_none() {
            if let Some(ref p) = info.icon_path {
                icon = Some(ImageSource::File(p.clone()));
            }
        }

        let ts = filetime_to_ms(row.arrival);
        let ver = ts.map(|v| v.to_string()).unwrap_or_else(|| "0".to_string());
        let preview_url = preview
            .as_ref()
            .map(|_| format!("/api/image?key={key}&kind=preview&v={ver}"));
        let icon_url = icon
            .as_ref()
            .map(|_| format!("/api/image?key={key}&kind=icon&v={ver}"));

        media.insert(key.clone(), (preview, icon));
        items.push(NotificationItem {
            key,
            app: aumid.to_string(),
            app_name: info.name.clone(),
            color: info.color,
            title: if parsed.title.is_empty() {
                info.name
            } else {
                parsed.title
            },
            body: parsed.body,
            ts,
            preview: preview_url,
            icon: icon_url,
        });
    }
    (items, media)
}

fn now_epoch_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

struct NotificationInner {
    items: Vec<NotificationItem>,
    media: HashMap<String, ItemMedia>,
    fingerprint: Option<String>,
    updated_at: Option<f64>,
    error: Option<String>,
}

struct RemoteCache {
    map: HashMap<String, (Vec<u8>, String)>,
    order: VecDeque<String>,
}

pub struct NotificationStore {
    max_items: usize,
    wpn_dir: PathBuf,
    inner: RwLock<NotificationInner>,
    remote_cache: Arc<Mutex<RemoteCache>>,
}

impl NotificationStore {
    pub fn new(max_items: usize, wpn_dir: PathBuf) -> Self {
        Self {
            max_items: max_items.max(1),
            wpn_dir,
            inner: RwLock::new(NotificationInner {
                items: Vec::new(),
                media: HashMap::new(),
                fingerprint: None,
                updated_at: None,
                error: None,
            }),
            remote_cache: Arc::new(Mutex::new(RemoteCache {
                map: HashMap::new(),
                order: VecDeque::new(),
            })),
        }
    }

    pub fn db_path(&self) -> PathBuf {
        self.wpn_dir.join(DB_NAME)
    }

    pub fn file_signature(&self) -> FileSig {
        let base = self.db_path();
        let mut sig = [None, None, None];
        for (idx, suffix) in ["", "-wal", "-shm"].iter().enumerate() {
            let p = PathBuf::from(format!("{}{}", base.display(), suffix));
            if let Ok(meta) = std::fs::metadata(&p) {
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                sig[idx] = Some((mtime, meta.len()));
            }
        }
        FileSig(sig)
    }

    /// Re-reads `wpndatabase.db`. Returns `true` if items OR error state changed.
    pub fn refresh(&self, force: bool) -> bool {
        let rows = match read_rows(&self.wpn_dir) {
            Ok(r) => r,
            Err(err) => {
                let msg: String = err.chars().take(200).collect();
                let mut inner = self.inner.write().unwrap();
                let changed = inner.error.as_deref() != Some(msg.as_str());
                if changed {
                    warn!("Falha ao ler notificacoes: {msg}");
                    inner.error = Some(msg);
                    inner.updated_at = Some(now_epoch_secs());
                }
                return changed;
            }
        };

        let fp = compute_fingerprint(&rows, self.max_items);
        {
            let mut inner = self.inner.write().unwrap();
            let had_error = inner.error.is_some();
            if !force && inner.fingerprint.as_deref() == Some(fp.as_str()) {
                if had_error {
                    inner.error = None;
                    inner.updated_at = Some(now_epoch_secs());
                    return true;
                }
                return false;
            }
        }

        let (items, raw_media) = build_items(&rows, self.max_items);
        let media = raw_media
            .into_iter()
            .map(|(k, (preview, icon))| (k, ItemMedia { preview, icon }))
            .collect();

        let mut inner = self.inner.write().unwrap();
        inner.items = items;
        inner.media = media;
        inner.fingerprint = Some(fp);
        inner.updated_at = Some(now_epoch_secs());
        inner.error = None;
        true
    }

    pub fn public_state(&self) -> NotificationState {
        let inner = self.inner.read().unwrap();
        NotificationState {
            count: inner.items.len(),
            updated_at: inner.updated_at,
            items: inner.items.clone(),
            error: inner.error.clone(),
        }
    }

    pub fn get_image_source(&self, key: &str, kind: &str) -> Option<ImageSource> {
        if kind != "preview" && kind != "icon" {
            return None;
        }
        let inner = self.inner.read().unwrap();
        let entry = inner.media.get(key)?;
        if kind == "preview" {
            entry.preview.clone()
        } else {
            entry.icon.clone()
        }
    }

    pub async fn fetch_remote_cached(&self, url: &str) -> Option<(Vec<u8>, String)> {
        if let Ok(cache) = self.remote_cache.lock() {
            if let Some(hit) = cache.map.get(url) {
                return Some(hit.clone());
            }
        }
        let fetched = fetch_remote_image(url).await?;
        if let Ok(mut cache) = self.remote_cache.lock() {
            if !cache.map.contains_key(url) {
                while cache.order.len() >= MAX_REMOTE_CACHE_ITEMS {
                    if let Some(oldest) = cache.order.pop_front() {
                        cache.map.remove(&oldest);
                    }
                }
                cache.order.push_back(url.to_string());
            }
            cache.map.insert(url.to_string(), fetched.clone());
        }
        Some(fetched)
    }
}
