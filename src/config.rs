use std::env;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

pub const DEFAULT_PORT: u16 = 8100;
pub const DEFAULT_POLL_SECONDS: f64 = 1.0;
pub const DEFAULT_MAX_ITEMS: usize = 60;
pub const DEFAULT_TITLE: &str = "Companion";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomProgramConfig {
    pub id: Option<String>,
    pub name: String,
    pub target: String,
    #[serde(default)]
    pub args: Vec<String>,
    pub category: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default = "default_poll_seconds")]
    pub poll_seconds: f64,
    #[serde(default = "default_max_items")]
    pub max_items: usize,
    #[serde(default = "default_title")]
    pub title: String,
    #[serde(default)]
    pub pinned_apps: Option<Vec<String>>,
    #[serde(default)]
    pub programs: Option<Vec<CustomProgramConfig>>,
}

fn default_port() -> u16 {
    DEFAULT_PORT
}

fn default_poll_seconds() -> f64 {
    DEFAULT_POLL_SECONDS
}

fn default_max_items() -> usize {
    DEFAULT_MAX_ITEMS
}

fn default_title() -> String {
    DEFAULT_TITLE.to_string()
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            poll_seconds: DEFAULT_POLL_SECONDS,
            max_items: DEFAULT_MAX_ITEMS,
            title: DEFAULT_TITLE.to_string(),
            pinned_apps: None,
            programs: None,
        }
    }
}

impl AppConfig {
    pub fn effective_port(&self) -> u16 {
        if let Ok(raw) = env::var("COMPANION_PORT") {
            if let Ok(port) = raw.trim().parse::<u16>() {
                if port >= 1 {
                    return port;
                }
            }
        }
        if self.port >= 1 {
            self.port
        } else {
            DEFAULT_PORT
        }
    }

    pub fn effective_poll_seconds(&self) -> f64 {
        let p = self.poll_seconds;
        if p.is_finite() {
            p.max(0.3)
        } else {
            DEFAULT_POLL_SECONDS
        }
    }

    pub fn effective_media_poll_seconds(&self) -> f64 {
        self.effective_poll_seconds().max(1.0)
    }

    pub fn effective_max_items(&self) -> usize {
        self.max_items.max(1)
    }
}

pub fn resolve_config_path(root: &Path) -> PathBuf {
    let local_cfg = root.join("config.json");
    if root.join("Cargo.toml").is_file() || local_cfg.is_file() {
        if let Ok(meta) = std::fs::metadata(root) {
            if !meta.permissions().readonly() {
                return local_cfg;
            }
        }
    }
    if let Some(appdata) = env::var_os("APPDATA") {
        let dir = PathBuf::from(appdata).join("Companion");
        let _ = std::fs::create_dir_all(&dir);
        return dir.join("config.json");
    }
    local_cfg
}

pub fn load_config(path: &Path) -> AppConfig {
    let mut cfg = AppConfig::default();
    if let Ok(text) = std::fs::read_to_string(path) {
        if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(obj) = parsed.as_object() {
                if let Some(port) = obj.get("port").and_then(|v| v.as_u64()) {
                    if (1..=65535).contains(&port) {
                        cfg.port = port as u16;
                    }
                }
                if let Some(poll) = obj.get("poll_seconds").and_then(|v| v.as_f64()) {
                    if poll.is_finite() && poll > 0.0 {
                        cfg.poll_seconds = poll.max(0.3);
                    }
                }
                if let Some(max_items) = obj.get("max_items").and_then(|v| v.as_u64()) {
                    if max_items >= 1 {
                        cfg.max_items = max_items as usize;
                    }
                }
                if let Some(title) = obj.get("title").and_then(|v| v.as_str()) {
                    let trimmed = title.trim();
                    if !trimmed.is_empty() {
                        cfg.title = trimmed.to_string();
                    }
                }
                if let Some(pins) = obj.get("pinned_apps").and_then(|v| v.as_array()) {
                    cfg.pinned_apps = Some(
                        pins.iter()
                            .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
                            .filter(|s| !s.is_empty())
                            .collect(),
                    );
                }
                if let Some(progs) = obj.get("programs") {
                    if let Ok(list) = serde_json::from_value::<Vec<CustomProgramConfig>>(progs.clone())
                    {
                        cfg.programs = Some(list);
                    }
                }
            }
        }
    }
    cfg
}

pub fn read_raw_json_object(path: &Path) -> serde_json::Map<String, serde_json::Value> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| match v {
            serde_json::Value::Object(map) => Some(map),
            _ => None,
        })
        .unwrap_or_default()
}

pub fn atomic_write_json(path: &Path, value: &serde_json::Value) -> std::io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;

    let mut tmp = NamedTempFile::new_in(parent)?;
    let mut bytes = serde_json::to_vec_pretty(value)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    bytes.push(b'\n');
    tmp.write_all(&bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}
