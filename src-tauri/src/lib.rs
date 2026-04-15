pub mod backend;
pub mod bounded_set;
pub mod clipboard;
pub mod commands;
pub mod compression;
pub mod config;
pub mod crypto;
pub mod error;
pub mod image;
pub mod sse_task;
pub mod sync;
pub mod tray;
pub mod types;

use std::sync::Arc;
use tauri::{AppHandle, Listener, Manager};
use tokio::sync::{mpsc, watch, Mutex, RwLock};
use tokio_util::sync::CancellationToken;

use crate::{
    backend::{ntfy::NtfyBackend, SyncBackend},
    commands::AppState,
    config::AppConfig,
    sync::{dedup::DedupGuard, notification::NotificationBatcher, SyncEngine},
    tray::TrayHandle,
    types::{ClipEvent, InboundMessage, SyncStatus},
};

pub(crate) const SETTINGS_WINDOW_LABEL: &str = "settings";

fn parse_log_level_from_str(s: &str) -> log::LevelFilter {
    s.parse().unwrap_or(log::LevelFilter::Info)
}

fn config_path_from_env() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var("HOME").ok()?;
        return Some(
            std::path::PathBuf::from(home)
                .join("Library/Application Support/me.jhot.clipshift/config.toml"),
        );
    }
    #[cfg(target_os = "linux")]
    {
        let base = std::env::var("XDG_DATA_HOME")
            .ok()
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var("HOME")
                    .ok()
                    .map(|h| std::path::PathBuf::from(h).join(".local/share"))
            })?;
        return Some(base.join("me.jhot.clipshift/config.toml"));
    }
    #[cfg(target_os = "windows")]
    {
        // config.toml lives in %APPDATA% (roaming); log files live in %LOCALAPPDATA% (local).
        // These are distinct locations on Windows.
        let appdata = std::env::var("APPDATA").ok()?;
        return Some(std::path::PathBuf::from(appdata).join("me.jhot.clipshift\\config.toml"));
    }
    #[allow(unreachable_code)]
    None
}

fn read_log_level_from_config() -> log::LevelFilter {
    let path = match config_path_from_env() {
        Some(p) => p,
        None => return log::LevelFilter::Info,
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) => return log::LevelFilter::Info,
    };
    let value: toml::Value = match toml::from_str(&text) {
        Ok(v) => v,
        Err(_) => return log::LevelFilter::Info,
    };
    let level_str = value
        .get("log_level")
        .and_then(|v| v.as_str())
        .unwrap_or("info");
    parse_log_level_from_str(level_str)
}

pub fn run() {
    let log_level = read_log_level_from_config();

    #[cfg(debug_assertions)]
    let log_builder = tauri_plugin_log::Builder::new()
        .target(tauri_plugin_log::Target::new(
            tauri_plugin_log::TargetKind::LogDir {
                file_name: Some("clipshift-desktop".into()),
            },
        ))
        .max_file_size(5_000_000)
        .rotation_strategy(tauri_plugin_log::RotationStrategy::KeepOne)
        .level(log_level)
        .target(tauri_plugin_log::Target::new(
            tauri_plugin_log::TargetKind::Stdout,
        ));

    #[cfg(not(debug_assertions))]
    let log_builder = tauri_plugin_log::Builder::new()
        .target(tauri_plugin_log::Target::new(
            tauri_plugin_log::TargetKind::LogDir {
                file_name: Some("clipshift-desktop".into()),
            },
        ))
        .max_file_size(5_000_000)
        .rotation_strategy(tauri_plugin_log::RotationStrategy::KeepOne)
        .level(log_level);

    tauri::Builder::default()
        .plugin(log_builder.build())
        .plugin(tauri_plugin_clipboard::init())
        .plugin(tauri_plugin_keyring::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_notification::init())
        .on_window_event(|window, event| {
            if window.label() == SETTINGS_WINDOW_LABEL {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    if let Err(e) = window.hide() {
                        log::warn!("Failed to hide settings window: {e}");
                    }
                    // Restore Accessory policy so the Dock icon disappears;
                    // open_settings() promotes to Regular when the window is shown.
                    #[cfg(target_os = "macos")]
                    if let Err(e) = window
                        .app_handle()
                        .set_activation_policy(tauri::ActivationPolicy::Accessory)
                    {
                        log::warn!("Failed to set activation policy: {e}");
                    }
                }
            }
        })
        .setup(|app| {
            #[cfg(target_os = "macos")]
            {
                use tauri::ActivationPolicy;
                app.set_activation_policy(ActivationPolicy::Accessory);
            }

            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = setup(handle).await {
                    log::error!("Setup failed: {}", e);
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_config,
            commands::save_general,
            commands::save_backend,
            commands::save_encryption,
            commands::cmd_generate_topic,
            commands::test_connection,
            commands::toggle_pause,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

async fn setup(app: AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let config_path = app.path().app_data_dir()?.join("config.toml");
    log::debug!("App data dir: {:?}", app.path().app_data_dir()?);

    let (config, is_first_run) = match AppConfig::load(&config_path)? {
        Some(cfg) => {
            log::info!(
                "ClipSHIFT v{} starting — config loaded from {:?} (log_level={})",
                env!("CARGO_PKG_VERSION"),
                config_path,
                cfg.log_level
            );
            (cfg, false)
        }
        None => {
            log::info!(
                "ClipSHIFT v{} starting — first run, creating config at {:?}",
                env!("CARGO_PKG_VERSION"),
                config_path
            );
            let name = hostname::get()
                .map(|h| h.to_string_lossy().to_string())
                .unwrap_or_else(|_| "My Device".into());
            let cfg = AppConfig::new_first_run(name);
            cfg.save(&config_path)?;
            (cfg, true)
        }
    };

    log::debug!(
        "Backend config: host={}, topic={}",
        config.backend.ntfy.host,
        config.backend.ntfy.topic
    );

    let config = Arc::new(RwLock::new(config));
    let shutdown = CancellationToken::new();
    let initial_paused = config.read().await.paused;
    let paused = Arc::new(Mutex::new(initial_paused));
    let last_written: Arc<tokio::sync::Mutex<String>> =
        Arc::new(tokio::sync::Mutex::new(String::new()));
    let last_written_image_hash: Arc<Mutex<Option<u64>>> = Arc::new(Mutex::new(None));
    let last_received: Arc<tokio::sync::Mutex<Option<InboundMessage>>> =
        Arc::new(tokio::sync::Mutex::new(None));
    let (clip_tx, clip_rx) = mpsc::channel::<ClipEvent>(64);
    let (msg_tx, msg_rx) = mpsc::channel::<InboundMessage>(64);
    let (status_tx, status_rx) = watch::channel(SyncStatus::Disconnected);

    let tray = Arc::new(TrayHandle::build(&app)?);

    // Build backend from current config
    let backend: Arc<NtfyBackend> = {
        let cfg = config.read().await;
        let token = load_secret(&app, "clipshift.ntfy_token");
        Arc::new(NtfyBackend::new(
            cfg.backend.ntfy.host.clone(),
            cfg.backend.ntfy.topic.clone(),
            token,
        ))
    };
    // Shared backend wrapper — updated by save_backend so SyncEngine always publishes
    // to the current backend without restarting the engine.
    let backend_shared: Arc<RwLock<Arc<dyn SyncBackend>>> =
        Arc::new(RwLock::new(Arc::clone(&backend) as Arc<dyn SyncBackend>));

    // Passphrase injection closure for SyncEngine
    let app_for_pass = app.clone();
    let passphrase_fn: Arc<dyn Fn() -> Option<String> + Send + Sync> =
        Arc::new(move || load_secret(&app_for_pass, "clipshift.passphrase"));

    // Notification batcher
    let tray_for_notif = Arc::clone(&tray);
    let batcher = NotificationBatcher::new(tokio::time::Duration::from_secs(3), move |msg| {
        tray_for_notif.show_notification("ClipSHIFT", &msg)
    });

    // Build SyncEngine
    let engine = SyncEngine {
        clip_rx,
        msg_rx,
        status_rx,
        shutdown: shutdown.clone(),
        dedup: DedupGuard::new(),
        config: Arc::clone(&config),
        backend: Arc::clone(&backend_shared),
        tray: Arc::clone(&tray),
        notification_batcher: batcher,
        paused: Arc::clone(&paused),
        passphrase_fn,
        app: app.clone(),
        last_written: Arc::clone(&last_written),
        last_written_image_hash: Arc::clone(&last_written_image_hash),
        last_received: Arc::clone(&last_received),
    };

    // Register event-driven clipboard listeners
    clipboard::register_listeners(
        app.clone(),
        clip_tx.clone(),
        Arc::clone(&last_written),
        Arc::clone(&last_written_image_hash),
    );
    log::info!("Clipboard listeners registered");
    let sse_abort = sse_task::spawn(
        Arc::clone(&backend) as Arc<dyn crate::backend::SyncBackend>,
        msg_tx.clone(),
        status_tx.clone(),
        shutdown.clone(),
    );
    log::info!("SseTask spawned");

    // Register AppState
    app.manage(AppState {
        config: Arc::clone(&config),
        sse_abort: Mutex::new(Some(sse_abort)),
        status_tx: status_tx.clone(),
        msg_tx: msg_tx.clone(),
        shutdown: shutdown.clone(),
        paused: Arc::clone(&paused),
        tray: Arc::clone(&tray),
        backend: Arc::clone(&backend_shared),
        last_received: Arc::clone(&last_received),
        clip_tx: clip_tx.clone(),
        last_written: Arc::clone(&last_written),
        last_written_image_hash: Arc::clone(&last_written_image_hash),
    });

    if initial_paused {
        tray.set_status(crate::types::SyncStatus::Paused);
        if let Err(e) = tray.rebuild_menu(true, None) {
            log::warn!("Failed to initialize paused tray menu: {e}");
        }
    }

    // Spawn engine
    tauri::async_runtime::spawn(engine.run());
    log::info!("SyncEngine spawned");

    // Tray menu event handler
    app.on_menu_event(|app, event| tray::handle_menu_event(app, event.id().as_ref()));

    // tray-open-settings event
    let tray_clone = Arc::clone(&tray);
    app.listen("tray-open-settings", move |_| tray_clone.open_settings());

    // Poll system theme every 2 seconds and swap tray icon on change.
    // dark-light v2 has no subscription API, so polling is used.
    // Note: dark_light::detect() on Linux may block up to 25ms per call (D-Bus timeout);
    // the 2-second interval makes this negligible.
    let tray_for_theme = Arc::clone(&tray);
    let shutdown_for_theme = shutdown.clone();
    std::thread::spawn(move || {
        let mut previous_mode = dark_light::detect().unwrap_or(dark_light::Mode::Unspecified);
        loop {
            if shutdown_for_theme.is_cancelled() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_secs(2));
            let mode = dark_light::detect().unwrap_or(dark_light::Mode::Unspecified);
            if mode != previous_mode {
                tray_for_theme.set_theme(mode);
                previous_mode = mode;
            }
        }
    });

    if is_first_run {
        tray.open_settings();
    }

    Ok(())
}

fn load_secret(app: &AppHandle, key: &str) -> Option<String> {
    use tauri_plugin_keyring::KeyringExt;
    app.keyring().get_password("clipshift", key).ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_log_level_known_values() {
        assert_eq!(parse_log_level_from_str("debug"), log::LevelFilter::Debug);
        assert_eq!(parse_log_level_from_str("info"), log::LevelFilter::Info);
        assert_eq!(parse_log_level_from_str("warn"), log::LevelFilter::Warn);
        assert_eq!(parse_log_level_from_str("error"), log::LevelFilter::Error);
        assert_eq!(parse_log_level_from_str("off"), log::LevelFilter::Off);
        assert_eq!(parse_log_level_from_str("trace"), log::LevelFilter::Trace);
    }

    #[test]
    fn parse_log_level_unknown_falls_back_to_info() {
        assert_eq!(parse_log_level_from_str("verbose"), log::LevelFilter::Info);
        assert_eq!(parse_log_level_from_str(""), log::LevelFilter::Info);
    }
}
