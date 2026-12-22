use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::UNIX_EPOCH;

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::security::detect_safe_raster_mime;

pub const DEFAULT_ACCENT: &str = "#6ea8ff";
pub const MAX_WALLPAPER_BYTES: u64 = 25 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct ThemePublicState {
    pub mode: String,
    pub accent: String,
    pub has_wallpaper: bool,
    pub wallpaper_url: Option<String>,
}

/// Converts a Windows ABGR `REG_DWORD` (e.g. `HKCU\...\DWM\AccentColor`) to `#rrggbb`.
pub fn abgr_dword_to_hex(val: u32) -> String {
    let r = val & 0xFF;
    let g = (val >> 8) & 0xFF;
    let b = (val >> 16) & 0xFF;
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Converts a Windows ARGB `REG_DWORD` (e.g. `HKCU\...\DWM\ColorizationColor`) to `#rrggbb`.
pub fn argb_dword_to_hex(val: u32) -> String {
    let r = (val >> 16) & 0xFF;
    let g = (val >> 8) & 0xFF;
    let b = val & 0xFF;
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn short_hash(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())[..8].to_string()
}

fn file_sig(path: &Path) -> Option<(PathBuf, u128, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_WALLPAPER_BYTES {
        return None;
    }
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Some((path.to_path_buf(), mtime, meta.len()))
}

fn validate_wallpaper_candidate(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    // Block UNC / device paths
    if trimmed.starts_with("\\\\") || trimmed.starts_with("//") {
        return None;
    }
    let path = PathBuf::from(trimmed);
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_WALLPAPER_BYTES {
        return None;
    }
    Some(path)
}

#[cfg(windows)]
fn read_reg_dword(subkey: &str, value_name: &str) -> Option<u32> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD,
        REG_VALUE_TYPE,
    };

    let subkey_w: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let name_w: Vec<u16> = value_name.encode_utf16().chain(std::iter::once(0)).collect();
    let mut hkey = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey_w.as_ptr()), Some(0), KEY_READ, &mut hkey) }.is_err() {
        return None;
    }
    let mut val_type = REG_VALUE_TYPE(0);
    let mut data: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let res = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut val_type),
            Some(&mut data as *mut u32 as *mut u8),
            Some(&mut size),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if res.is_ok() && val_type == REG_DWORD {
        Some(data)
    } else {
        None
    }
}

#[cfg(windows)]
fn read_reg_string(subkey: &str, value_name: &str) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
        REG_VALUE_TYPE,
    };

    let subkey_w: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let name_w: Vec<u16> = value_name.encode_utf16().chain(std::iter::once(0)).collect();
    let mut hkey = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey_w.as_ptr()), Some(0), KEY_READ, &mut hkey) }.is_err() {
        return None;
    }
    let mut val_type = REG_VALUE_TYPE(0);
    let mut size: u32 = 0;
    let probe = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut val_type),
            None,
            Some(&mut size),
        )
    };
    if probe.is_err() || size < 2 || size > 16 * 1024 {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        return None;
    }
    let mut buf = vec![0u16; (size as usize).div_ceil(2)];
    let mut actual = (buf.len() * 2) as u32;
    let res = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut val_type),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut actual),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if res.is_err() {
        return None;
    }
    let len = (actual as usize) / 2;
    let slice = &buf[..len.min(buf.len())];
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    let s = String::from_utf16_lossy(&slice[..end]).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

#[cfg(windows)]
fn detect_mode() -> String {
    let subkey = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    let val = read_reg_dword(subkey, "AppsUseLightTheme")
        .or_else(|| read_reg_dword(subkey, "SystemUsesLightTheme"));
    match val {
        Some(1) => "light".to_string(),
        _ => "dark".to_string(),
    }
}

#[cfg(not(windows))]
fn detect_mode() -> String {
    "dark".to_string()
}

#[cfg(windows)]
fn detect_accent() -> String {
    let subkey = r"Software\Microsoft\Windows\DWM";
    if let Some(abgr) = read_reg_dword(subkey, "AccentColor") {
        return abgr_dword_to_hex(abgr);
    }
    if let Some(argb) = read_reg_dword(subkey, "ColorizationColor") {
        return argb_dword_to_hex(argb);
    }
    DEFAULT_ACCENT.to_string()
}

#[cfg(not(windows))]
fn detect_accent() -> String {
    DEFAULT_ACCENT.to_string()
}

#[cfg(windows)]
fn detect_wallpaper_path() -> Option<PathBuf> {
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    };

    // 1. SystemParametersInfoW(SPI_GETDESKWALLPAPER)
    let mut buf = vec![0u16; 1024];
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok();
    if ok {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..end]);
        if let Some(p) = validate_wallpaper_candidate(&s) {
            return Some(p);
        }
    }

    // 2. Registry fallback
    if let Some(s) = read_reg_string(r"Control Panel\Desktop", "WallPaper") {
        if let Some(p) = validate_wallpaper_candidate(&s) {
            return Some(p);
        }
    }

    // 3. Windows TranscodedWallpaper fallback (no file extension; magic-bytes checked on read)
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let transcoded = PathBuf::from(appdata)
            .join("Microsoft")
            .join("Windows")
            .join("Themes")
            .join("TranscodedWallpaper");
        if let Some(p) = validate_wallpaper_candidate(&transcoded.to_string_lossy()) {
            return Some(p);
        }
    }

    None
}

#[cfg(not(windows))]
fn detect_wallpaper_path() -> Option<PathBuf> {
    None
}

struct ThemeInner {
    mode: String,
    accent: String,
    wallpaper: Option<(Vec<u8>, String, String)>, // (bytes, mime, ver8)
    wallpaper_sig: Option<(PathBuf, u128, u64)>,
    fingerprint: Option<String>,
}

pub struct ThemeStore {
    inner: RwLock<ThemeInner>,
}

impl Default for ThemeStore {
    fn default() -> Self {
        Self::new()
    }
}

impl ThemeStore {
    pub fn new() -> Self {
        Self {
            inner: RwLock::new(ThemeInner {
                mode: "dark".to_string(),
                accent: DEFAULT_ACCENT.to_string(),
                wallpaper: None,
                wallpaper_sig: None,
                fingerprint: None,
            }),
        }
    }

    pub fn refresh(&self, force: bool) -> bool {
        let mode = detect_mode();
        let accent = detect_accent();
        let candidate_path = detect_wallpaper_path();
        let new_sig = candidate_path.as_deref().and_then(file_sig);

        let existing_sig = self.inner.read().unwrap().wallpaper_sig.clone();
        let need_reload_wp = force || new_sig != existing_sig;

        let new_wallpaper = if need_reload_wp {
            match new_sig.as_ref() {
                Some((path, _, _)) => std::fs::read(path).ok().and_then(|bytes| {
                    let mime = detect_safe_raster_mime(&bytes)?;
                    let ver = short_hash(&bytes);
                    Some((bytes, mime.to_string(), ver))
                }),
                None => None,
            }
        } else {
            None
        };

        let mut inner = self.inner.write().unwrap();
        if need_reload_wp {
            inner.wallpaper = new_wallpaper;
            inner.wallpaper_sig = new_sig;
        }
        inner.mode = mode;
        inner.accent = accent;

        let wp_ver = inner
            .wallpaper
            .as_ref()
            .map(|(_, _, v)| v.as_str())
            .unwrap_or("");
        let fp = short_hash(format!("{}|{}|{}", inner.mode, inner.accent, wp_ver).as_bytes());
        if !force && inner.fingerprint.as_deref() == Some(fp.as_str()) {
            return false;
        }
        inner.fingerprint = Some(fp);
        true
    }

    pub fn public_state(&self) -> ThemePublicState {
        let inner = self.inner.read().unwrap();
        let (has_wallpaper, wallpaper_url) = match &inner.wallpaper {
            Some((_, _, ver)) => (true, Some(format!("/api/theme/wallpaper?v={ver}"))),
            None => (false, None),
        };
        ThemePublicState {
            mode: inner.mode.clone(),
            accent: inner.accent.clone(),
            has_wallpaper,
            wallpaper_url,
        }
    }

    pub fn get_wallpaper(&self) -> Option<(Vec<u8>, String)> {
        let inner = self.inner.read().unwrap();
        inner
            .wallpaper
            .as_ref()
            .map(|(bytes, mime, _)| (bytes.clone(), mime.clone()))
    }
}
