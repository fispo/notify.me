use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::RwLock;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::{json, Value};
use tracing::warn;
use unicode_normalization::UnicodeNormalization;

use crate::config::{atomic_write_json, read_raw_json_object, CustomProgramConfig};
use crate::notifications::{color_for, expand_windows_env_vars, sha256_hex};

const DEFAULT_PIN_HINTS: &[&str] = &[
    "spotify",
    "google chrome",
    "chrome",
    "microsoft edge",
    "discord",
    "whatsapp",
    "calculadora",
    "calculator",
    "bloco de notas",
    "notepad",
    "explorador de arquivos",
    "file explorer",
    "windows terminal",
    "terminal",
    "visual studio code",
    "vlc",
];

fn normalize_text(text: &str) -> String {
    text.nfd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .collect::<String>()
        .to_lowercase()
        .trim()
        .to_string()
}

fn app_entry_id(app_id: &str) -> String {
    format!("app:{}", &sha256_hex(app_id.as_bytes())[..12])
}

fn custom_entry_id(name: &str, target: &str) -> String {
    let key = format!("{name}|{target}");
    format!("cfg:{}", &sha256_hex(key.as_bytes())[..12])
}

fn is_safe_app_id(app_id: &str) -> bool {
    if app_id.is_empty() || app_id.len() > 512 {
        return false;
    }
    if app_id.contains("..") || app_id.contains('"') || app_id.contains('/') {
        return false;
    }
    !app_id.chars().any(|c| c == '\0' || (c as u32) < 0x20)
}

fn is_safe_custom_target(target: &str) -> bool {
    let t = target.trim();
    if t.is_empty() || t.chars().any(|c| c == '\0' || (c as u32) < 0x20) {
        return false;
    }
    if t.starts_with("\\\\") || t.starts_with("//") {
        return false;
    }
    true
}

#[derive(Debug, Clone)]
pub struct CatalogEntry {
    pub id: String,
    pub name: String,
    pub app_id: String,
    pub target: String,
    pub args: Vec<String>,
    pub kind: String,
    pub category: String,
    pub color: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PublicProgram {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub category: String,
    pub color: String,
    pub pinned: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProgramListResponse {
    pub pinned: Vec<PublicProgram>,
    pub all: Vec<PublicProgram>,
    pub total: usize,
    pub updated_at: Option<f64>,
}

fn now_epoch_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Discovers installed Start Menu apps natively via Shell COM (`FOLDERID_AppsFolder`),
/// replacing the legacy PowerShell `Get-StartApps` subprocess.
#[cfg(windows)]
pub fn discover_start_apps() -> Vec<CatalogEntry> {
    use windows::core::{Interface, PWSTR};
    use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellItem2,
        SHGetKnownFolderItem, KF_FLAG_DEFAULT, SIGDN_NORMALDISPLAY,
    };

    use crate::media::win::ComGuard;

    unsafe fn take_pwstr(ptr: PWSTR) -> Option<String> {
        if ptr.is_null() {
            return None;
        }
        let s = ptr.to_string().ok();
        CoTaskMemFree(Some(ptr.0 as *const core::ffi::c_void));
        s.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
    }

    let _com = ComGuard::init_mta();
    let folder: IShellItem = match unsafe {
        SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)
    } {
        Ok(f) => f,
        Err(e) => {
            warn!("Falha ao abrir FOLDERID_AppsFolder: {e}");
            return Vec::new();
        }
    };

    let enumerator: IEnumShellItems = match unsafe { folder.BindToHandler(None, &BHID_EnumItems) } {
        Ok(e) => e,
        Err(e) => {
            warn!("Falha ao enumerar itens de AppsFolder: {e}");
            return Vec::new();
        }
    };

    let mut seen = HashSet::new();
    let mut items = Vec::new();

    loop {
        let mut slot: [Option<IShellItem>; 1] = [None];
        let mut fetched: u32 = 0;
        let hr = unsafe { enumerator.Next(&mut slot, Some(&mut fetched)) };
        if hr.is_err() || fetched == 0 {
            break;
        }
        let Some(item) = slot[0].take() else {
            continue;
        };
        let Ok(item2) = item.cast::<IShellItem2>() else {
            continue;
        };

        let name = unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }
            .ok()
            .and_then(|p| unsafe { take_pwstr(p) });
        let app_id = unsafe { item2.GetString(&PKEY_AppUserModel_ID) }
            .ok()
            .and_then(|p| unsafe { take_pwstr(p) });

        let (Some(name), Some(app_id)) = (name, app_id) else {
            continue;
        };
        if !is_safe_app_id(&app_id) || !seen.insert(app_id.clone()) {
            continue;
        }

        items.push(CatalogEntry {
            id: app_entry_id(&app_id),
            name,
            app_id: app_id.clone(),
            target: app_id.clone(),
            args: Vec::new(),
            kind: "start_app".to_string(),
            category: "Menu Iniciar".to_string(),
            color: color_for(&app_id),
        });
    }

    items.sort_by_key(|a| normalize_text(&a.name));
    items
}

#[cfg(not(windows))]
pub fn discover_start_apps() -> Vec<CatalogEntry> {
    Vec::new()
}

#[cfg(windows)]
pub fn open_with_shell(target: &str) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let op_w: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
    let target_w: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
    let res = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(op_w.as_ptr()),
            PCWSTR(target_w.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    if (res.0 as isize) <= 32 {
        return Err(format!("ShellExecuteW falhou (codigo {})", res.0 as isize));
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn open_with_shell(_target: &str) -> Result<(), String> {
    Err("Abertura de programas disponivel apenas no Windows".to_string())
}

fn explorer_exe_path() -> PathBuf {
    let sys_root = std::env::var_os("SYSTEMROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let full = sys_root.join("explorer.exe");
    if full.is_file() {
        full
    } else {
        PathBuf::from("explorer.exe")
    }
}

struct LauncherInner {
    catalog: HashMap<String, CatalogEntry>,
    ordered_ids: Vec<String>,
    pinned_keys: Vec<String>,
    updated_at: Option<f64>,
}

pub struct ProgramLauncher {
    config_path: PathBuf,
    inner: RwLock<LauncherInner>,
    discover_fn: Box<dyn Fn() -> Vec<CatalogEntry> + Send + Sync>,
}

impl ProgramLauncher {
    pub fn new(config_path: PathBuf) -> Self {
        Self::with_discoverer(config_path, Box::new(discover_start_apps))
    }

    pub fn with_discoverer(
        config_path: PathBuf,
        discover_fn: Box<dyn Fn() -> Vec<CatalogEntry> + Send + Sync>,
    ) -> Self {
        let inst = Self {
            config_path,
            inner: RwLock::new(LauncherInner {
                catalog: HashMap::new(),
                ordered_ids: Vec::new(),
                pinned_keys: Vec::new(),
                updated_at: None,
            }),
            discover_fn,
        };
        let _ = inst.load_config_pins();
        inst
    }

    fn load_config_pins(&self) -> (Vec<String>, bool, Vec<CatalogEntry>) {
        let raw = read_raw_json_object(&self.config_path);
        let has_pins = raw.get("pinned_apps").is_some_and(|v| v.is_array());
        let pins: Vec<String> = raw
            .get("pinned_apps")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();

        let custom: Vec<CatalogEntry> = raw
            .get("programs")
            .and_then(|v| serde_json::from_value::<Vec<CustomProgramConfig>>(v.clone()).ok())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|entry| {
                let name = entry.name.trim().to_string();
                let target = entry.target.trim().to_string();
                if name.is_empty() || !is_safe_custom_target(&target) {
                    return None;
                }
                let pid = entry
                    .id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| custom_entry_id(&name, &target));
                let category = entry
                    .category
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Personalizado")
                    .to_string();
                let color = color_for(&pid);
                Some(CatalogEntry {
                    id: pid,
                    name,
                    app_id: target.clone(),
                    target,
                    args: entry.args,
                    kind: "custom".to_string(),
                    category,
                    color,
                })
            })
            .collect();

        let mut inner = self.inner.write().unwrap();
        inner.pinned_keys = pins.clone();
        (pins, has_pins, custom)
    }

    fn auto_default_pins(items: &[CatalogEntry]) -> Vec<String> {
        let mut chosen = Vec::new();
        let mut seen = HashSet::new();
        for hint in DEFAULT_PIN_HINTS {
            for item in items {
                if seen.contains(&item.id) {
                    continue;
                }
                let norm = normalize_text(&item.name);
                if norm == *hint || norm.starts_with(&format!("{hint} ")) {
                    chosen.push(item.app_id.clone());
                    seen.insert(item.id.clone());
                    break;
                }
            }
            if chosen.len() >= 8 {
                break;
            }
        }
        chosen
    }

    pub fn refresh_catalog(&self) -> usize {
        let (_, has_pins, custom_items) = self.load_config_pins();
        let discovered = (self.discover_fn)();

        let mut catalog = HashMap::new();
        let mut ordered_ids = Vec::new();

        for item in custom_items {
            ordered_ids.push(item.id.clone());
            catalog.insert(item.id.clone(), item);
        }
        for item in &discovered {
            if !catalog.contains_key(&item.id) {
                ordered_ids.push(item.id.clone());
                catalog.insert(item.id.clone(), item.clone());
            }
        }

        let mut inner = self.inner.write().unwrap();
        if !has_pins && inner.pinned_keys.is_empty() && !discovered.is_empty() {
            inner.pinned_keys = Self::auto_default_pins(&discovered);
        }
        inner.catalog = catalog;
        inner.ordered_ids = ordered_ids;
        inner.updated_at = Some(now_epoch_secs());
        inner.catalog.len()
    }

    fn ensure_loaded(&self) {
        let loaded = self.inner.read().unwrap().updated_at.is_some();
        if !loaded {
            let _ = self.refresh_catalog();
        }
    }

    fn to_public(item: &CatalogEntry, pinned_set: &HashSet<&str>) -> PublicProgram {
        let pinned = item.kind == "custom"
            || pinned_set.contains(item.id.as_str())
            || pinned_set.contains(item.app_id.as_str());
        PublicProgram {
            id: item.id.clone(),
            name: item.name.clone(),
            kind: item.kind.clone(),
            category: item.category.clone(),
            color: item.color.clone(),
            pinned,
        }
    }

    pub fn list_programs(&self, query: &str, refresh: bool) -> ProgramListResponse {
        if refresh {
            let _ = self.refresh_catalog();
        } else {
            self.ensure_loaded();
        }

        let norm_q = normalize_text(query);
        let inner = self.inner.read().unwrap();
        let pinned_set: HashSet<&str> = inner.pinned_keys.iter().map(String::as_str).collect();

        let mut all: Vec<PublicProgram> = inner
            .ordered_ids
            .iter()
            .filter_map(|id| inner.catalog.get(id))
            .map(|entry| Self::to_public(entry, &pinned_set))
            .collect();

        if !norm_q.is_empty() {
            all.retain(|item| {
                normalize_text(&item.name).contains(&norm_q)
                    || normalize_text(&item.category).contains(&norm_q)
            });
        }

        let pinned: Vec<PublicProgram> = all.iter().filter(|i| i.pinned).cloned().collect();
        let total = all.len();

        ProgramListResponse {
            pinned,
            all,
            total,
            updated_at: inner.updated_at,
        }
    }

    pub fn set_pinned(&self, program_id: &str, pinned: bool) -> Result<(), String> {
        self.ensure_loaded();
        let new_pins = {
            let mut inner = self.inner.write().unwrap();
            let Some(entry) = inner.catalog.get(program_id).cloned() else {
                return Err("Programa nao encontrado".to_string());
            };
            if entry.kind == "custom" {
                return Ok(());
            }
            let key = entry.app_id;
            let mut updated: Vec<String> = inner
                .pinned_keys
                .iter()
                .filter(|k| k.as_str() != key && k.as_str() != program_id)
                .cloned()
                .collect();
            if pinned {
                updated.push(key);
            }
            inner.pinned_keys = updated.clone();
            updated
        };

        let mut raw = read_raw_json_object(&self.config_path);
        raw.insert("pinned_apps".to_string(), json!(new_pins));
        atomic_write_json(&self.config_path, &Value::Object(raw)).map_err(|e| {
            warn!("Nao consegui salvar pinned_apps em config.json: {e}");
            "Erro ao salvar favoritos".to_string()
        })
    }

    /// Launches strictly a program present in the server-side allowlist.
    pub fn launch(&self, program_id: &str) -> Result<String, (String, String)> {
        self.ensure_loaded();
        let entry = self
            .inner
            .read()
            .unwrap()
            .catalog
            .get(program_id)
            .cloned();
        let Some(entry) = entry else {
            return Err((
                String::new(),
                "Programa nao encontrado na lista permitida".to_string(),
            ));
        };

        let name = entry.name.clone();
        if entry.kind == "start_app" {
            if !is_safe_app_id(&entry.app_id) {
                return Err((name, "Identificador de app invalido".to_string()));
            }
            let explorer = explorer_exe_path();
            Command::new(explorer)
                .arg(format!("shell:AppsFolder\\{}", entry.app_id))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| {
                    warn!("Erro ao abrir {name}: {e}");
                    (name.clone(), e.to_string().chars().take(160).collect())
                })?;
            return Ok(name);
        }

        // Custom program from local config.json
        let target = expand_windows_env_vars(&entry.target).trim().to_string();
        if !is_safe_custom_target(&target) {
            return Err((name, "Caminho do programa invalido".to_string()));
        }
        let low = target.to_ascii_lowercase();
        if target.contains("://")
            || low.starts_with("ms-")
            || low.starts_with("shell:")
            || low.ends_with(".lnk")
        {
            open_with_shell(&target).map_err(|e| (name.clone(), e))?;
            return Ok(name);
        }

        let path = PathBuf::from(&target);
        if !path.is_file() {
            return Err((name, format!("Arquivo nao encontrado: {target}")));
        }

        let args: Vec<String> = entry
            .args
            .iter()
            .map(|a| expand_windows_env_vars(a))
            .collect();
        let mut cmd = Command::new(&path);
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Some(parent) = path.parent().filter(|p| p.exists()) {
            cmd.current_dir(parent);
        }
        cmd.spawn().map_err(|e| {
            warn!("Erro ao abrir {name}: {e}");
            (name.clone(), e.to_string().chars().take(160).collect())
        })?;
        Ok(name)
    }
}
