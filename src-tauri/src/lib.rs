pub mod backend;
pub mod bounded_set;
pub mod clipboard;
pub mod commands;
pub mod config;
pub mod crypto;
pub mod error;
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
    types::{ClipEvent, MsgEvent, SyncStatus},
};

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_keyring::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, None))
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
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

    let (config, is_first_run) = match AppConfig::load(&config_path)? {
        Some(cfg) => (cfg, false),
        None => {
            let name = hostname::get()
                .map(|h| h.to_string_lossy().to_string())
                .unwrap_or_else(|_| "My Device".into());
            let cfg = AppConfig::new_first_run(name);
            cfg.save(&config_path)?;
            (cfg, true)
        }
    };

    let config = Arc::new(RwLock::new(config));
    let shutdown = CancellationToken::new();
    let paused = Arc::new(Mutex::new(false));
    let (clip_tx, clip_rx) = mpsc::channel::<ClipEvent>(64);
    let (msg_tx, msg_rx) = mpsc::channel::<MsgEvent>(64);
    let (status_tx, status_rx) = watch::channel(SyncStatus::Disconnected);

    let tray = Arc::new(TrayHandle::build(&app)?);

    // Build backend from current config
    let backend: Arc<NtfyBackend> = {
        let cfg = config.read().await;
        let token = load_secret(&app, "clipshift.ntfy_token");
        Arc::new(NtfyBackend::new(cfg.backend.ntfy.host.clone(), cfg.backend.ntfy.topic.clone(), token))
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
    let batcher = NotificationBatcher::new(
        tokio::time::Duration::from_secs(3),
        move |msg| tray_for_notif.show_notification("ClipSHIFT", &msg),
    );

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
    };

    // Spawn tasks
    clipboard::spawn(app.clone(), clip_tx);
    let sse_abort = sse_task::spawn(
        Arc::clone(&backend) as Arc<dyn crate::backend::SyncBackend>,
        msg_tx.clone(),
        status_tx.clone(),
        shutdown.clone(),
    );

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
    });

    // Spawn engine
    tauri::async_runtime::spawn(engine.run());

    // Tray menu event handler
    app.on_menu_event(|app, event| tray::handle_menu_event(app, event.id().as_ref()));

    // tray-open-settings event
    let tray_clone = Arc::clone(&tray);
    app.listen("tray-open-settings", move |_| tray_clone.open_settings());

    if is_first_run { tray.open_settings(); }

    Ok(())
}

fn load_secret(app: &AppHandle, key: &str) -> Option<String> {
    use tauri_plugin_keyring::KeyringExt;
    app.keyring().get_password("clipshift", key).ok().flatten()
}
