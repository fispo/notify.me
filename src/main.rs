#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use tokio::net::TcpListener;
use tokio::sync::watch;
use tracing::{error, info};

use companion::adb;
use companion::config::{load_config, resolve_config_path};
use companion::launcher::{open_with_shell, ProgramLauncher};
use companion::media::MediaStore;
use companion::notifications::{default_wpn_dir, NotificationStore};
use companion::server::{build_router, poll_loop, AppState};
use companion::theme::ThemeStore;
use companion::tray;

fn detect_project_root() -> PathBuf {
    if let Ok(cwd) = std::env::current_dir() {
        if cwd.join("static").is_dir() || cwd.join("Cargo.toml").is_file() {
            return cwd;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut dir = exe.parent();
        for _ in 0..4 {
            if let Some(d) = dir {
                if d.join("static").is_dir() || d.join("Cargo.toml").is_file() {
                    return d.to_path_buf();
                }
                dir = d.parent();
            }
        }
        if let Some(d) = exe.parent() {
            return d.to_path_buf();
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let subcmd = args
        .get(1)
        .filter(|a| !a.starts_with("--"))
        .map(String::as_str)
        .unwrap_or("serve");
    let open_flag = args.iter().any(|a| a == "--open");
    let autostart_flag = args.iter().any(|a| a == "--autostart");
    let no_tray = args.iter().any(|a| a == "--no-tray");
    let has_env_port = std::env::var_os("COMPANION_PORT").is_some();

    let root = detect_project_root();
    let config_path = resolve_config_path(&root);
    let cfg = load_config(&config_path);
    let port = cfg.effective_port();

    if subcmd == "connect" {
        let code = adb::run_connect(&root, &cfg);
        std::process::exit(code);
    }

    if subcmd != "serve" {
        eprintln!("Uso: companion [serve [--open] [--autostart] [--no-tray] | connect]");
        std::process::exit(2);
    }

    // Single-instance check (skipped for --no-tray / explicit COMPANION_PORT smoke tests)
    let _instance_guard = if !no_tray && !has_env_port {
        match tray::acquire_single_instance() {
            Some(g) => Some(g),
            None => {
                if !autostart_flag {
                    let url = format!("http://localhost:{port}");
                    let _ = open_with_shell(&url);
                }
                std::process::exit(0);
            }
        }
    } else {
        None
    };

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .without_time()
        .init();

    let static_dir = root.join("static");
    let notif_store = Arc::new(NotificationStore::new(
        cfg.effective_max_items(),
        default_wpn_dir(),
    ));
    let media_store = Arc::new(MediaStore::new());
    let theme_store = Arc::new(ThemeStore::new());
    let launcher = Arc::new(ProgramLauncher::new(config_path));

    let use_tray = cfg!(windows) && !no_tray;
    let should_open = open_flag || (use_tray && !autostart_flag);

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let root_for_server = root.clone();

    let run_server = move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("Falha ao iniciar runtime Tokio");

        rt.block_on(async move {
            let ns_init = notif_store.clone();
            let ms_init = media_store.clone();
            let ts_init = theme_store.clone();
            let ln_init = launcher.clone();

            let (_, _, _, p_count) = tokio::join!(
                tokio::task::spawn_blocking(move || ns_init.refresh(true)),
                ms_init.refresh(true),
                tokio::task::spawn_blocking(move || ts_init.refresh(true)),
                tokio::task::spawn_blocking(move || ln_init.refresh_catalog()),
            );
            let p_count = p_count.unwrap_or(0);
            let n_count = notif_store.public_state().count;
            let m_count = media_store.public_state().count;
            let t_state = theme_store.public_state();

            info!(
                "Monitorando {} ({} notificacoes, {} midias, {} programas, tema={}, wallpaper={})",
                notif_store.db_path().display(),
                n_count,
                m_count,
                p_count,
                t_state.mode,
                t_state.has_wallpaper
            );

            let state = AppState::with_theme(
                cfg,
                notif_store,
                media_store,
                theme_store,
                launcher,
                root_for_server,
                static_dir,
            );
            let app = build_router(state.clone());

            let addr = SocketAddr::from(([127, 0, 0, 1], port));
            let listener = match TcpListener::bind(addr).await {
                Ok(l) => l,
                Err(e) => {
                    error!("Nao consegui iniciar em http://127.0.0.1:{port}: {e}");
                    std::process::exit(1);
                }
            };

            info!("Companion em http://localhost:{port}");

            if should_open {
                let url = format!("http://localhost:{port}");
                let _ = open_with_shell(&url);
            }

            let mut rx_shutdown = shutdown_rx.clone();
            let poller = tokio::spawn(poll_loop(state, shutdown_rx));

            let server_res = axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    if use_tray {
                        while !*rx_shutdown.borrow() {
                            if rx_shutdown.changed().await.is_err() {
                                break;
                            }
                        }
                    } else {
                        tokio::select! {
                            _ = tokio::signal::ctrl_c() => {
                                info!("Encerrando Companion...");
                            }
                            _ = async {
                                while !*rx_shutdown.borrow() {
                                    if rx_shutdown.changed().await.is_err() {
                                        break;
                                    }
                                }
                            } => {}
                        }
                    }
                })
                .await;

            let _ = poller.await;
            if let Err(e) = server_res {
                error!("Erro no servidor HTTP: {e}");
            }
        });
    };

    if use_tray {
        let server_thread = std::thread::spawn(run_server);
        tray::run_tray_loop(port, root, shutdown_tx.clone());
        let _ = shutdown_tx.send(true);
        let _ = server_thread.join();
    } else {
        run_server();
    }
}
