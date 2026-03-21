pub mod dedup;
pub mod notification;

use std::sync::Arc;
use tauri::AppHandle;
use tokio::sync::{mpsc, watch, RwLock, Mutex};
use tokio_util::sync::CancellationToken;
use crate::{
    backend::SyncBackend,
    clipboard::content::ClipboardContent,
    config::AppConfig,
    crypto,
    error::AppError,
    sync::dedup::DedupGuard,
    sync::notification::NotificationBatcher,
    tray::TrayHandle,
    types::{ClipEvent, MessageEnvelope, MsgEvent, NtfyPublishPayload, SyncStatus},
};

pub struct SyncEngine {
    pub(crate) clip_rx: mpsc::Receiver<ClipEvent>,
    pub(crate) msg_rx: mpsc::Receiver<MsgEvent>,
    pub(crate) status_rx: watch::Receiver<SyncStatus>,
    pub(crate) shutdown: CancellationToken,
    pub(crate) dedup: DedupGuard,
    pub(crate) config: Arc<RwLock<AppConfig>>,
    pub(crate) backend: Arc<RwLock<Arc<dyn SyncBackend>>>,
    pub(crate) tray: Arc<TrayHandle>,
    pub(crate) notification_batcher: NotificationBatcher,
    /// Session-only pause flag, shared with AppState so toggle_pause can flip it.
    pub(crate) paused: Arc<Mutex<bool>>,
    /// Injected at construction — loads passphrase from OS keychain.
    pub(crate) passphrase_fn: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    /// Used to write received clipboard content.
    pub(crate) app: AppHandle,
}

impl SyncEngine {
    pub async fn run(mut self) {
        loop {
            tokio::select! {
                _ = self.shutdown.cancelled() => break,
                Some(event) = self.clip_rx.recv() => self.handle_clip(event).await,
                Some(event) = self.msg_rx.recv() => self.handle_msg(event).await,
                Ok(()) = self.status_rx.changed() => {
                    let status = self.status_rx.borrow().clone();
                    self.tray.set_status(status);
                }
            }
        }
    }

    async fn handle_clip(&mut self, event: ClipEvent) {
        let ClipEvent::Changed(content) = event else { return; };
        log::debug!("Clip event received: {} bytes", content.byte_len());

        if *self.paused.lock().await { return; }
        if content.byte_len() > 4096 { return; }

        let cfg = self.config.read().await;
        if cfg.backend.ntfy.topic.is_empty() { return; }

        let envelope = MessageEnvelope {
            version: 1,
            device_id: cfg.device_id.clone(),
            device_name: cfg.device_name.clone(),
            content,
            timestamp: chrono::Utc::now().timestamp_millis(),
        };
        let raw_json = match serde_json::to_string(&envelope) {
            Ok(s) => s,
            Err(e) => { log::error!("Serialize envelope: {}", e); return; }
        };
        let crypto_enabled = cfg.crypto.enabled;
        let topic = cfg.backend.ntfy.topic.clone();
        let device_name = cfg.device_name.clone();
        drop(cfg);
        log::debug!("Publishing envelope (encrypted={})", crypto_enabled);

        let (message, tags) = if crypto_enabled {
            match (self.passphrase_fn)() {
                Some(p) => match crypto::encrypt(raw_json.as_bytes(), &p) {
                    Ok(enc) => (enc, vec!["text".into(), "encrypted".into()]),
                    Err(e) => {
                        log::error!("Encrypt: {}", e);
                        self.tray.set_status(SyncStatus::Error("Encryption failed".into()));
                        return;
                    }
                },
                None => {
                    self.tray.set_status(SyncStatus::Error("No passphrase configured".into()));
                    return;
                }
            }
        } else {
            (raw_json, vec!["text".into()])
        };

        let payload = NtfyPublishPayload { topic, title: device_name, message, tags, priority: 3 };
        let backend = self.backend.read().await;
        match backend.publish(&payload).await {
            Ok(id) => {
                log::info!("Published successfully (ntfy_id={})", id);
                self.dedup.record_sent(id);
                // Only update to Connected if not paused — avoids overwriting Paused status
                // when a publish completes concurrently with a pause toggle.
                if !*self.paused.lock().await {
                    self.tray.set_status(SyncStatus::Connected);
                }
            }
            Err(e) => { log::error!("Publish: {}", e); self.tray.set_status(SyncStatus::Error(e.to_string())); }
        }
    }

    async fn handle_msg(&mut self, msg: MsgEvent) {
        log::debug!("Msg event received: id={} encrypted={} data_len={}", msg.id, msg.encrypted, msg.raw_message.len());
        let our_device_id = {
            let cfg = self.config.read().await;
            cfg.device_id.clone()
            // Note: decryption is gated on msg.encrypted (the SSE tag), not on cfg.crypto.enabled.
            // The passphrase_fn handles the case where no passphrase is configured.
        };

        // Decrypt/deserialize before dedup check.
        // Note: a wrong-passphrase message from own device shows a notification instead of
        // being silently dropped — this is acceptable per spec.
        let envelope: MessageEnvelope = if msg.encrypted {
            match (self.passphrase_fn)() {
                None => {
                    self.tray.show_notification("ClipSHIFT", "Clipboard sync failed — check your passphrase");
                    return;
                }
                Some(p) => {
                    let decrypt_result = crypto::decrypt(&msg.raw_message, &p)
                        .map_err(AppError::from)
                        .and_then(|b| {
                            serde_json::from_slice(&b)
                                .map_err(|_| AppError::Crypto(crate::error::CryptoError::DecryptionFailed))
                        });
                    match decrypt_result {
                        Ok(env) => env,
                        Err(e) => {
                            log::error!("Decrypt/parse: {}", e);
                            self.tray.show_notification("ClipSHIFT", "Clipboard sync failed — check your passphrase");
                            return;
                        }
                    }
                }
            }
        } else {
            match serde_json::from_str(&msg.raw_message) {
                Ok(env) => env,
                Err(e) => { log::error!("Parse envelope: {}", e); return; }
            }
        };

        if self.dedup.is_own_message(&msg.id, &envelope.device_id, &our_device_id) {
            log::debug!("Inbound dedup hit — skipping own message (id={})", msg.id);
            return;
        }

        // Write to clipboard
        use tauri_plugin_clipboard_manager::ClipboardExt;
        if let ClipboardContent::Text { data } = &envelope.content {
            log::debug!("Writing {} chars to clipboard (incoming sync)", data.chars().count());
            log::info!("Inbound sync applied ({} chars)", data.chars().count());
            let _ = self.app.clipboard().write_text(data.clone());
        }

        // Notify
        self.notification_batcher.feed(msg.device_name).await;
    }
}
