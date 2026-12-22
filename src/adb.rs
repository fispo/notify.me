use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config::AppConfig;

fn find_adb(root: &Path) -> Option<PathBuf> {
    let rel = Path::new("tools").join("platform-tools").join("adb.exe");
    let c1 = root.join(&rel);
    if c1.is_file() {
        return Some(c1);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let c2 = dir.join(&rel);
            if c2.is_file() {
                return Some(c2);
            }
        }
    }
    None
}

/// Connects a USB-attached Android phone via `adb reverse` and opens Companion if needed.
/// Returns a concise Portuguese status message suitable for CLI output or tray notifications.
pub fn connect_device(root: &Path, port: u16) -> Result<String, String> {
    let Some(adb) = find_adb(root) else {
        return Err("adb.exe nao encontrado em tools\\platform-tools. Reinstale pelo CompanionSetup.exe.".to_string());
    };

    let _ = Command::new(&adb).arg("start-server").output();

    let state = Command::new(&adb)
        .arg("get-state")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_ascii_lowercase())
        .unwrap_or_default();

    if state != "device" {
        return Err(
            "Nenhum celular autorizado. Ative a Depuracao USB, conecte o cabo e aceite a permissao no aparelho."
                .to_string(),
        );
    }

    let tcp_spec = format!("tcp:{port}");
    let rev_ok = Command::new(&adb)
        .args(["reverse", &tcp_spec, &tcp_spec])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    if !rev_ok {
        return Err("Falha ao encaminhar a porta via USB. Desconecte e reconecte o cabo.".to_string());
    }

    let scope_needle = format!("webapp_scope=http://localhost:{port}/").to_ascii_lowercase();
    let installed = Command::new(&adb)
        .args(["shell", "dumpsys", "shortcut"])
        .output()
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .to_ascii_lowercase()
                .contains(&scope_needle)
        })
        .unwrap_or(false);

    if installed {
        return Ok(format!(
            "Celular conectado (porta {port}). Abra o icone Companion na tela inicial."
        ));
    }

    let url = format!("http://localhost:{port}");
    let chrome_ok = Command::new(&adb)
        .args([
            "shell",
            "am",
            "start",
            "-a",
            "android.intent.action.VIEW",
            "-d",
            &url,
            "com.android.chrome",
        ])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    if !chrome_ok {
        let _ = Command::new(&adb)
            .args([
                "shell",
                "am",
                "start",
                "-a",
                "android.intent.action.VIEW",
                "-d",
                &url,
            ])
            .status();
    }

    Ok(format!(
        "Celular conectado! Aberto no Chrome em localhost:{port} — toque em \"Instalar app\"."
    ))
}

pub fn run_connect(root: &Path, cfg: &AppConfig) -> i32 {
    let port = cfg.effective_port();
    println!();
    println!(" Companion no celular");
    println!(" --------------------");
    println!();

    match connect_device(root, port) {
        Ok(msg) => {
            println!(" {msg}");
            println!();
            0
        }
        Err(err) => {
            eprintln!(" {err}");
            eprintln!();
            1
        }
    }
}
