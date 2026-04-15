use rand::distributions::Alphanumeric;
use rand::Rng;

/// Validate ntfy topic: [a-zA-Z0-9_-], 1–64 chars.
/// Empty string returns Ok (callers that want to clear the topic bypass validation).
pub fn validate_topic(topic: &str) -> Result<(), String> {
    if topic.is_empty() {
        return Ok(());
    } // empty = no topic configured (allowed)
    if topic.len() > 64 {
        return Err("Topic must be 64 characters or fewer".into());
    }
    if !topic
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err("Topic may only contain letters, numbers, hyphens, and underscores".into());
    }
    Ok(())
}

/// Generate clipshift-<16 alphanumeric chars>
pub fn generate_topic() -> String {
    let suffix: String = rand::thread_rng()
        .sample_iter(&Alphanumeric)
        .take(16)
        .map(char::from)
        .collect();
    format!("clipshift-{}", suffix)
}

use crate::{
    backend::ntfy::NtfyBackend,
    config::AppConfig,
    error::AppError,
    tray::TrayHandle,
    types::{InboundMessage, SyncStatus},
};
use std::sync::Arc;
use tauri::{AppHandle, State};
use tokio::sync::{mpsc, watch, Mutex, RwLock};
use tokio_util::sync::CancellationToken;

pub struct AppState {
    pub config: Arc<RwLock<AppConfig>>,
    pub sse_abort: Mutex<Option<tokio::task::AbortHandle>>,
    pub status_tx: watch::Sender<SyncStatus>,
    pub msg_tx: mpsc::Sender<InboundMessage>,
    pub shutdown: CancellationToken,
    /// Session-only pause flag — shared with SyncEngine.
    pub paused: Arc<Mutex<bool>>,
    /// TrayHandle for updating status from Tauri commands (e.g. toggle_pause).
    pub tray: Arc<TrayHandle>,
    /// Active backend — updated by save_backend to pick up new host/topic/token.
    pub backend: Arc<RwLock<Arc<dyn crate::backend::SyncBackend>>>,
    /// Last inbound message received (possibly encrypted). None until first message.
    pub last_received: Arc<Mutex<Option<InboundMessage>>>,
    /// Channel to send ClipEvents (including ForceSend) directly to SyncEngine.
    pub clip_tx: mpsc::Sender<crate::types::ClipEvent>,
    /// Last text written by inbound sync — shared with clipboard listener to suppress echo.
    pub last_written: Arc<Mutex<String>>,
    /// Hash of the last image written to clipboard by inbound sync (echo prevention).
    pub last_written_image_hash: Arc<Mutex<Option<u64>>>,
}

#[tauri::command]
pub async fn get_config(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<serde_json::Value, String> {
    log::debug!("Command: get_config");
    let cfg = state.config.read().await;
    let mut val = serde_json::to_value(&*cfg).map_err(|e| e.to_string())?;
    drop(cfg);

    use tauri_plugin_autostart::ManagerExt;
    use tauri_plugin_keyring::KeyringExt;
    val["launch_at_login"] = app.autolaunch().is_enabled().unwrap_or(false).into();
    val["has_ntfy_token"] = app
        .keyring()
        .get_password("clipshift", "clipshift.ntfy_token")
        .ok()
        .flatten()
        .is_some()
        .into();
    val["has_passphrase"] = app
        .keyring()
        .get_password("clipshift", "clipshift.passphrase")
        .ok()
        .flatten()
        .is_some()
        .into();

    Ok(val)
}

#[tauri::command]
pub async fn save_general(
    state: State<'_, AppState>,
    app: AppHandle,
    device_name: String,
    notifications_enabled: bool,
    launch_at_login: bool,
) -> Result<(), String> {
    log::debug!(
        "Command: save_general notifications_enabled={} launch_at_login={}",
        notifications_enabled,
        launch_at_login
    );
    // Apply autostart side effect first — if it fails, leave disk config unchanged.
    use tauri_plugin_autostart::ManagerExt;
    if launch_at_login {
        app.autolaunch().enable()
    } else {
        app.autolaunch().disable()
    }
    .map_err(|e| e.to_string())?;

    let mut cfg = state.config.write().await;
    cfg.device_name = device_name;
    cfg.notifications_enabled = notifications_enabled;
    save_config_to_disk(&cfg, &app)
}

/// Resolves a tri-state token update into (active_token, optional_keychain_op).
/// - None          → keep existing (no keychain change)
/// - Some(None)    → delete token
/// - Some(Some(t)) → set new token
///
/// Returns:
///   active_token: the token to pass to the backend (may come from `existing`)
///   keychain_op:  Some((key, None)) = delete, Some((key, Some(v))) = set, None = no-op
pub fn resolve_token(
    token: Option<Option<String>>,
    existing: Option<String>,
) -> (Option<String>, Option<(String, Option<String>)>) {
    match token {
        None => (existing, None),
        Some(None) => (None, Some(("clipshift.ntfy_token".into(), None))),
        Some(Some(t)) => (
            Some(t.clone()),
            Some(("clipshift.ntfy_token".into(), Some(t))),
        ),
    }
}

#[tauri::command]
pub async fn save_backend(
    state: State<'_, AppState>,
    app: AppHandle,
    host: String,
    topic: String,
    token: Option<Option<String>>,
    max_attachment_size_mb: u64,
) -> Result<(), String> {
    log::debug!(
        "Command: save_backend host={} topic={} max_attachment_size_mb={}",
        host,
        topic,
        max_attachment_size_mb
    );
    if max_attachment_size_mb == 0 {
        return Err("Max attachment size must be at least 1 MB".into());
    }
    validate_topic(&topic)?;

    // Apply keyring side effect first — if it fails, leave disk config unchanged.
    use tauri_plugin_keyring::KeyringExt;
    let existing = app
        .keyring()
        .get_password("clipshift", "clipshift.ntfy_token")
        .ok()
        .flatten();
    let (active_token, keychain_op) = resolve_token(token, existing);
    if let Some((key, value)) = keychain_op {
        match value {
            Some(v) => app
                .keyring()
                .set_password("clipshift", &key, &v)
                .map_err(|e| AppError::Keychain(e.to_string()).to_string())?,
            None => {
                let _ = app.keyring().delete_password("clipshift", &key);
            }
        }
    }

    {
        let mut cfg = state.config.write().await;
        cfg.backend.ntfy.host = host.clone();
        cfg.backend.ntfy.topic = topic.clone();
        cfg.backend.max_attachment_size_mb = max_attachment_size_mb;
        save_config_to_disk(&cfg, &app)?;
    }

    // Abort old SseTask and spawn a fresh one with the new backend config.
    let mut abort_guard = state.sse_abort.lock().await;
    if let Some(h) = abort_guard.take() {
        h.abort();
    }
    let new_backend: Arc<dyn crate::backend::SyncBackend> =
        Arc::new(NtfyBackend::new(host, topic, active_token));
    *state.backend.write().await = Arc::clone(&new_backend);
    let handle = crate::sse_task::spawn(
        new_backend,
        state.msg_tx.clone(),
        state.status_tx.clone(),
        state.shutdown.clone(),
    );
    *abort_guard = Some(handle);

    Ok(())
}

#[tauri::command]
pub async fn save_encryption(
    state: State<'_, AppState>,
    app: AppHandle,
    enabled: bool,
    passphrase: Option<String>,
    keep_passphrase: bool,
) -> Result<(), String> {
    log::debug!(
        "Command: save_encryption enabled={} keep_passphrase={}",
        enabled,
        keep_passphrase
    );
    use tauri_plugin_keyring::KeyringExt;
    if enabled {
        if !keep_passphrase {
            let p = passphrase.ok_or("Passphrase required when encryption is enabled")?;
            app.keyring()
                .set_password("clipshift", "clipshift.passphrase", &p)
                .map_err(|e| AppError::Keychain(e.to_string()).to_string())?;
        }
        // keep_passphrase=true: passphrase already in keychain, skip write
    } else {
        let _ = app
            .keyring()
            .delete_password("clipshift", "clipshift.passphrase");
    }
    let mut cfg = state.config.write().await;
    cfg.crypto.enabled = enabled;
    save_config_to_disk(&cfg, &app)?;
    Ok(())
}

#[tauri::command]
pub async fn cmd_generate_topic() -> String {
    log::debug!("Command: generate_topic");
    generate_topic()
}

#[tauri::command]
pub async fn test_connection(
    host: String,
    topic: String,
    token: Option<String>,
) -> Result<(), String> {
    log::debug!("Command: test_connection host={} topic={}", host, topic);
    let payload = serde_json::json!({"topic": topic, "title": "ClipSHIFT Test",
        "message": "Connection test", "tags": ["white_check_mark"], "priority": 3});
    let client = reqwest::Client::new();
    let mut req = client
        .post(format!("{}/", host.trim_end_matches('/')))
        .json(&payload);
    if let Some(t) = &token {
        req = req.header("Authorization", format!("Bearer {}", t));
    }
    let resp = req.send().await.map_err(|e| e.to_string())?;
    if resp.status().is_success() {
        Ok(())
    } else {
        Err(format!("ntfy returned {}", resp.status()))
    }
}

#[tauri::command]
pub async fn toggle_pause(state: State<'_, AppState>, app: AppHandle) -> Result<bool, String> {
    let mut paused = state.paused.lock().await;
    *paused = !*paused;
    let new_state = *paused;
    drop(paused);

    log::debug!("Command: toggle_pause new_state={}", new_state);

    // Persist to config
    {
        let mut cfg = state.config.write().await;
        cfg.paused = new_state;
        save_config_to_disk(&cfg, &app)?;
    }

    // Rebuild menu and update tooltip
    let last = state.last_received.lock().await;
    if let Err(e) = state.tray.rebuild_menu(new_state, last.as_ref()) {
        log::warn!("Failed to rebuild tray menu: {e}");
    }
    drop(last);

    state.tray.set_status(if new_state {
        SyncStatus::Paused
    } else {
        state.status_tx.borrow().clone()
    });

    Ok(new_state)
}

pub(crate) fn save_config_to_disk(cfg: &AppConfig, app: &AppHandle) -> Result<(), String> {
    use tauri::Manager;
    let path = app
        .path()
        .app_data_dir()
        .map_err(|e: tauri::Error| e.to_string())?
        .join("config.toml");
    cfg.save(&path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod token_tests {
    use super::*;

    #[test]
    fn resolve_token_none_keeps_existing() {
        let (active, op) = resolve_token(None, Some("old_token".into()));
        assert_eq!(active, Some("old_token".into()));
        assert!(op.is_none());
    }

    #[test]
    fn resolve_token_some_none_deletes() {
        let (active, op) = resolve_token(Some(None), Some("old_token".into()));
        assert!(active.is_none());
        let (key, val) = op.unwrap();
        assert_eq!(key, "clipshift.ntfy_token");
        assert!(val.is_none());
    }

    #[test]
    fn resolve_token_some_some_updates() {
        let (active, op) = resolve_token(Some(Some("new_token".into())), None);
        assert_eq!(active, Some("new_token".into()));
        let (key, val) = op.unwrap();
        assert_eq!(key, "clipshift.ntfy_token");
        assert_eq!(val, Some("new_token".into()));
    }

    #[test]
    fn resolve_token_none_with_no_existing() {
        let (active, op) = resolve_token(None, None);
        assert!(active.is_none());
        assert!(op.is_none());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_topics_pass() {
        assert!(validate_topic("clipshift-abc123").is_ok());
        assert!(validate_topic("my_topic").is_ok());
        assert!(validate_topic("a").is_ok());
        assert!(validate_topic(&"x".repeat(64)).is_ok());
    }

    #[test]
    fn empty_topic_passes() {
        assert!(validate_topic("").is_ok());
    }

    #[test]
    fn too_long_topic_fails() {
        assert!(validate_topic(&"x".repeat(65)).is_err());
    }

    #[test]
    fn invalid_chars_fail() {
        assert!(validate_topic("my topic").is_err());
        assert!(validate_topic("my/topic").is_err());
    }

    #[test]
    fn unicode_alphanumeric_fails() {
        assert!(validate_topic("café").is_err()); // é is alphanumeric but not ASCII
        assert!(validate_topic("主題").is_err()); // Unicode chars
    }

    #[test]
    fn generated_topic_valid_and_prefixed() {
        for _ in 0..10 {
            let t = generate_topic();
            assert!(validate_topic(&t).is_ok());
            assert!(t.starts_with("clipshift-"));
            assert_eq!(t.len(), 26);
        }
    }
}
