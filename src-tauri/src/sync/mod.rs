pub mod dedup;
pub mod notification;

use crate::{
    backend::SyncBackend,
    clipboard::content::ClipboardContent,
    compression,
    config::AppConfig,
    crypto,
    sync::dedup::DedupGuard,
    sync::notification::NotificationBatcher,
    tray::TrayHandle,
    types::{ClipEvent, Compression, InboundContent, InboundMessage, OutboundMessage, SyncStatus},
};
use std::sync::Arc;
use tauri::AppHandle;
use tokio::sync::{mpsc, watch, Mutex, RwLock};
use tokio_util::sync::CancellationToken;

pub struct SyncEngine {
    pub(crate) clip_rx: mpsc::Receiver<ClipEvent>,
    pub(crate) msg_rx: mpsc::Receiver<InboundMessage>,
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
    /// Tracks the last value written by inbound sync so the clipboard poller can skip it.
    pub(crate) last_written: Arc<Mutex<String>>,
    /// Last inbound message (possibly encrypted). Updated even when paused.
    pub(crate) last_received: Arc<Mutex<Option<InboundMessage>>>,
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
        let (content, force) = match event {
            ClipEvent::Changed(c) => (c, false),
            ClipEvent::ForceSend(c) => (c, true),
        };

        log::debug!(
            "Clip event received: {} bytes (force={})",
            content.byte_len(),
            force
        );

        if !force && *self.paused.lock().await {
            return;
        }
        if content.byte_len() > 4096 {
            return;
        }

        let cfg = self.config.read().await;
        if cfg.backend.ntfy.topic.is_empty() {
            return;
        }

        let ClipboardContent::Text { data: text } = &content;

        let crypto_enabled = cfg.crypto.enabled;
        let device_id = cfg.device_id.clone();
        let device_name = cfg.device_name.clone();
        drop(cfg);

        let (message_content, encrypted) = if crypto_enabled {
            match (self.passphrase_fn)() {
                Some(p) => match crypto::encrypt(text.as_bytes(), &p) {
                    Ok(enc) => (enc, true),
                    Err(e) => {
                        log::error!("Encrypt: {}", e);
                        self.tray
                            .set_status(SyncStatus::Error("Encryption failed".into()));
                        return;
                    }
                },
                None => {
                    self.tray
                        .set_status(SyncStatus::Error("No passphrase configured".into()));
                    return;
                }
            }
        } else {
            (text.clone(), false)
        };

        let outbound = OutboundMessage {
            device_name,
            device_id,
            content_type: "text".into(),
            content: message_content,
            encrypted,
            timestamp: chrono::Utc::now().timestamp_millis(),
            version: 1,
        };

        log::debug!(
            "Publishing outbound (encrypted={} force={})",
            outbound.encrypted,
            force
        );
        let backend = self.backend.read().await;
        match backend.publish(&outbound).await {
            Ok(id) => {
                log::info!("Published successfully (ntfy_id={})", id);
                self.dedup.record_sent(id);
                if !*self.paused.lock().await {
                    self.tray.set_status(SyncStatus::Connected);
                }
            }
            Err(e) => {
                log::error!("Publish: {}", e);
                self.tray.set_status(SyncStatus::Error(e.to_string()));
            }
        }
    }

    async fn handle_msg(&mut self, msg: InboundMessage) {
        log::debug!(
            "Msg event received: id={} encrypted={} compressed={:?}",
            msg.id,
            msg.encrypted,
            msg.compressed
        );

        // 1. Version check
        if let Some(v) = msg.version {
            if v > 1 {
                log::warn!("Skipping message id={} — unsupported version {}", msg.id, v);
                return;
            }
        }

        // 2. Dedup check (before decryption to avoid wasted crypto work)
        let (our_device_id, our_device_name) = {
            let cfg = self.config.read().await;
            (cfg.device_id.clone(), cfg.device_name.clone())
        };
        if self.dedup.is_own_message(
            &msg.id,
            msg.device_id.as_deref(),
            &msg.device_name,
            &our_device_id,
            &our_device_name,
        ) {
            log::debug!("Inbound dedup hit — skipping own message (id={})", msg.id);
            return;
        }

        // Store as last received (before paused check — always updated regardless of pause state)
        *self.last_received.lock().await = Some(msg.clone());

        // Check paused: update menu label but don't decrypt, write clipboard, or notify.
        let is_paused = *self.paused.lock().await;
        if is_paused {
            let last = self.last_received.lock().await;
            if let Err(e) = self.tray.rebuild_menu(true, last.as_ref()) {
                log::warn!("Failed to rebuild tray menu after inbound message: {e}");
            }
            return;
        }

        // Extract fields needed after the partial move of msg.content and msg.encrypted.
        let msg_id = msg.id.clone();
        let msg_compressed = msg.compressed.clone();
        let msg_content_type = msg.content_type.clone();
        let msg_device_name = msg.device_name.clone();

        // 3. Decrypt (or pass through)
        // Resolve passphrase once upfront to avoid duplicate keychain lookups and duplicate
        // notification calls across the two encrypted match arms.
        let passphrase_opt: Option<String> = if msg.encrypted {
            (self.passphrase_fn)()
        } else {
            None
        };

        let plaintext_bytes: Vec<u8> = match (msg.content, msg.encrypted) {
            (InboundContent::Body(s), true) => match passphrase_opt {
                None => {
                    self.tray.show_notification(
                        "ClipSHIFT",
                        "Clipboard sync failed — check your passphrase",
                    );
                    return;
                }
                Some(p) => match crypto::decrypt(&s, &p) {
                    Ok(bytes) => bytes,
                    Err(e) => {
                        log::error!("Decrypt body: {}", e);
                        self.tray.show_notification(
                            "ClipSHIFT",
                            "Clipboard sync failed — check your passphrase",
                        );
                        return;
                    }
                },
            },
            (InboundContent::Body(s), false) => s.into_bytes(),
            (InboundContent::Attachment(b), true) => match passphrase_opt {
                None => {
                    self.tray.show_notification(
                        "ClipSHIFT",
                        "Clipboard sync failed — check your passphrase",
                    );
                    return;
                }
                Some(p) => match crypto::decrypt_raw(&b, &p) {
                    Ok(bytes) => bytes,
                    Err(e) => {
                        log::error!("Decrypt attachment: {}", e);
                        self.tray.show_notification(
                            "ClipSHIFT",
                            "Clipboard sync failed — check your passphrase",
                        );
                        return;
                    }
                },
            },
            (InboundContent::Attachment(b), false) => b,
        };

        // 4. Decompress (if applicable)
        let final_bytes = match msg_compressed {
            Some(Compression::Zstd) => match compression::decompress(&plaintext_bytes) {
                Ok(b) => b,
                Err(e) => {
                    log::error!("Decompress: {}", e);
                    return;
                }
            },
            None => plaintext_bytes,
        };

        // 5. Dispatch on content type — extension point for future content types
        match msg_content_type.as_deref() {
            // None: treat as "text" for backward compatibility with senders that omit the type tag.
            None | Some("text") => {
                let text = match String::from_utf8(final_bytes) {
                    Ok(s) => s,
                    Err(e) => {
                        log::error!("Decrypted/decompressed bytes not valid UTF-8: {}", e);
                        return;
                    }
                };
                use tauri_plugin_clipboard_manager::ClipboardExt;
                log::info!("Inbound sync applied ({} chars)", text.chars().count());
                let _ = self.app.clipboard().write_text(text.clone());
                *self.last_written.lock().await = text;
            }
            // future: Some("image") => { /* decode PNG bytes, write image to clipboard */ }
            // future: Some("files") => { /* unzip, write files to clipboard */ }
            Some(t) => {
                log::debug!(
                    "Skipping message id={} — unsupported content type '{}'",
                    msg_id,
                    t
                );
                return;
            }
        }

        // 6. Notify
        self.notification_batcher.feed(msg_device_name).await;
    }
}
