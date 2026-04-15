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
    types::{
        ClipEvent, Compression, InboundContent, InboundMessage, OutboundMessage, OutboundPayload,
        SyncStatus,
    },
};
use std::sync::Arc;
use tauri::{AppHandle, Manager};
use tokio::sync::{mpsc, watch, Mutex, RwLock};
use tokio_util::sync::CancellationToken;

/// Text at or below this byte length is sent in the ntfy message body (no compression).
/// Chosen so that even after base64-encoding of ciphertext (≈ 33% overhead),
/// the result stays under ntfy's 4,096-byte message body limit.
const COMPRESS_THRESHOLD: usize = 3072;

/// Prepare the outbound payload and encrypted flag for a text clipboard event.
/// Extracted for unit testability — does not require AppHandle or tokio.
///
/// Extension point: when image/file types are added, add sibling functions
/// (e.g. `image_to_payload`, `files_to_payload`) following the same pattern.
pub(crate) fn text_to_payload(
    data: &str,
    crypto_enabled: bool,
    passphrase: Option<&str>,
) -> Result<(OutboundPayload, bool), crate::error::AppError> {
    if data.len() <= COMPRESS_THRESHOLD {
        // Small text: optionally encrypt as base64 string, send in message body.
        if crypto_enabled {
            let p = passphrase.ok_or_else(|| {
                crate::error::AppError::Backend("No passphrase configured".into())
            })?;
            let enc =
                crypto::encrypt(data.as_bytes(), p).map_err(crate::error::AppError::Crypto)?;
            Ok((OutboundPayload::Body(enc), true))
        } else {
            Ok((OutboundPayload::Body(data.to_owned()), false))
        }
    } else {
        // Large text: compress first, then optionally encrypt to raw bytes, attach as file.
        let compressed = compression::compress(data.as_bytes())?;
        if crypto_enabled {
            let p = passphrase.ok_or_else(|| {
                crate::error::AppError::Backend("No passphrase configured".into())
            })?;
            let encrypted_bytes =
                crypto::encrypt_raw(&compressed, p).map_err(crate::error::AppError::Crypto)?;
            Ok((
                OutboundPayload::Attachment {
                    bytes: encrypted_bytes,
                    filename: "clipshift.txt".into(),
                    compression: Some(Compression::Gzip),
                },
                true,
            ))
        } else {
            Ok((
                OutboundPayload::Attachment {
                    bytes: compressed,
                    filename: "clipshift.txt".into(),
                    compression: Some(Compression::Gzip),
                },
                false,
            ))
        }
    }
}

/// Prepare the outbound payload and encrypted flag for an image clipboard event.
/// Returns `Ok(None)` when the encoded PNG exceeds `max_attachment_bytes` (silent skip).
/// Returns `Ok(Some((payload, encrypted)))` on success.
///
/// Order: encode PNG first, then encrypt. PNG is already compressed; no gzip step.
pub(crate) fn image_to_payload(
    width: u32,
    height: u32,
    rgba: &[u8],
    max_attachment_bytes: usize,
    crypto_enabled: bool,
    passphrase: Option<&str>,
) -> Result<Option<(OutboundPayload, bool)>, crate::error::AppError> {
    let png_bytes = crate::image::encode_png(width, height, rgba)?;

    if png_bytes.len() > max_attachment_bytes {
        log::debug!(
            "Image PNG too large ({} bytes > {} byte limit), skipping",
            png_bytes.len(),
            max_attachment_bytes
        );
        return Ok(None);
    }

    if crypto_enabled {
        let p = passphrase
            .ok_or_else(|| crate::error::AppError::Backend("No passphrase configured".into()))?;
        let encrypted_bytes =
            crypto::encrypt_raw(&png_bytes, p).map_err(crate::error::AppError::Crypto)?;
        Ok(Some((
            OutboundPayload::Attachment {
                bytes: encrypted_bytes,
                filename: "clipshift.png".into(),
                compression: Some(Compression::Png),
            },
            true,
        )))
    } else {
        Ok(Some((
            OutboundPayload::Attachment {
                bytes: png_bytes,
                filename: "clipshift.png".into(),
                compression: Some(Compression::Png),
            },
            false,
        )))
    }
}

/// Apply decrypted and decompressed inbound bytes to the clipboard.
///
/// Dispatches on `content_type`:
/// - `None` or `"text"`: interpret bytes as UTF-8, write as text.
/// - `"image"`: write bytes as PNG directly to clipboard.
/// - Any other type: log and return Ok (silent skip).
///
/// On success, updates the echo-prevention guard (`last_written` or `last_written_image_hash`)
/// so the clipboard listener does not re-send the content we just wrote.
pub(crate) async fn apply_inbound_content(
    content_type: Option<&str>,
    bytes: Vec<u8>,
    clipboard: &tauri_plugin_clipboard::Clipboard,
    last_written: &tokio::sync::Mutex<String>,
    last_written_image_hash: &tokio::sync::Mutex<Option<u64>>,
) -> Result<(), crate::error::AppError> {
    match content_type {
        None | Some("text") => {
            let text = String::from_utf8(bytes).map_err(|e| {
                crate::error::AppError::Backend(format!("inbound bytes are not valid UTF-8: {}", e))
            })?;
            clipboard.write_text(text.clone()).map_err(|e| {
                crate::error::AppError::Backend(format!("clipboard write failed: {}", e))
            })?;
            *last_written.lock().await = text;
            Ok(())
        }
        Some("image") => {
            let hash = crate::image::hash_bytes(&bytes);
            clipboard.write_image_binary(bytes).map_err(|e| {
                crate::error::AppError::Backend(format!("clipboard image write failed: {}", e))
            })?;
            *last_written_image_hash.lock().await = Some(hash);
            Ok(())
        }
        Some(t) => {
            log::debug!(
                "apply_inbound_content: unsupported content type '{}', skipping",
                t
            );
            Ok(())
        }
    }
}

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
    /// Tracks the last value written by inbound sync so the clipboard listener can skip it.
    pub(crate) last_written: Arc<Mutex<String>>,
    /// Hash of the last PNG image written to clipboard by inbound sync (echo prevention).
    /// Matches the hash computed by `hash_png` in clipboard/mod.rs (DefaultHasher over PNG bytes).
    pub(crate) last_written_image_hash: Arc<Mutex<Option<u64>>>,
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

        let cfg = self.config.read().await;
        if cfg.backend.ntfy.topic.is_empty() {
            return;
        }

        let crypto_enabled = cfg.crypto.enabled;
        let device_id = cfg.device_id.clone();
        let device_name = cfg.device_name.clone();
        let max_attachment_bytes = (cfg.backend.max_attachment_size_mb as usize) * 1024 * 1024;
        drop(cfg);

        let passphrase: Option<String> = if crypto_enabled {
            match (self.passphrase_fn)() {
                Some(p) => Some(p),
                None => {
                    self.tray
                        .set_status(SyncStatus::Error("No passphrase configured".into()));
                    return;
                }
            }
        } else {
            None
        };

        let (payload, encrypted, content_type) = match &content {
            ClipboardContent::Text { data } => {
                match text_to_payload(data, crypto_enabled, passphrase.as_deref()) {
                    Ok((payload, encrypted)) => (payload, encrypted, "text"),
                    Err(e) => {
                        log::error!("Outbound preparation failed: {}", e);
                        self.tray.set_status(SyncStatus::Error(e.to_string()));
                        return;
                    }
                }
            }
            ClipboardContent::Image {
                width,
                height,
                rgba,
            } => {
                match image_to_payload(
                    *width,
                    *height,
                    rgba,
                    max_attachment_bytes,
                    crypto_enabled,
                    passphrase.as_deref(),
                ) {
                    Ok(None) => return, // silent skip — PNG too large
                    Ok(Some((payload, encrypted))) => (payload, encrypted, "image"),
                    Err(e) => {
                        log::error!("Image outbound preparation failed: {}", e);
                        self.tray.set_status(SyncStatus::Error(e.to_string()));
                        return;
                    }
                }
            }
        };

        let outbound = OutboundMessage {
            device_name,
            device_id,
            content_type: content_type.into(),
            payload,
            encrypted,
            timestamp: chrono::Utc::now().timestamp_millis(),
            version: 1,
        };

        log::debug!(
            "Publishing outbound (type={} encrypted={} force={})",
            content_type,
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

        // 4. Decompress / transcode (if applicable)
        let final_bytes = match msg_compressed {
            Some(Compression::Gzip) => match compression::decompress(&plaintext_bytes) {
                Ok(b) => b,
                Err(e) => {
                    log::error!("Decompress: {}", e);
                    return;
                }
            },
            Some(Compression::Png) => plaintext_bytes,
            Some(Compression::Jpeg) | Some(Compression::WebP) => {
                match crate::image::transcode_to_png(&plaintext_bytes) {
                    Ok(b) => b,
                    Err(e) => {
                        log::error!("Transcode to PNG: {}", e);
                        return;
                    }
                }
            }
            Some(Compression::Heic) => match crate::image::decode_heic_to_png(&plaintext_bytes) {
                Ok(b) => b,
                Err(e) => {
                    log::error!("HEIC decode: {}", e);
                    return;
                }
            },
            None => plaintext_bytes,
        };

        // 5. Dispatch on content type via shared helper
        let clipboard = self.app.state::<tauri_plugin_clipboard::Clipboard>();
        if let Err(e) = apply_inbound_content(
            msg_content_type.as_deref(),
            final_bytes,
            &clipboard,
            &self.last_written,
            &self.last_written_image_hash,
        )
        .await
        {
            log::error!("apply_inbound_content (id={}): {}", msg_id, e);
            self.tray
                .set_status(SyncStatus::Error(format!("Clipboard write failed: {}", e)));
            return;
        }
        log::info!(
            "Inbound sync applied (id={} type={:?})",
            msg_id,
            msg_content_type
        );

        // 6. Notify (only if notifications are enabled in config)
        let notifications_enabled = self.config.read().await.notifications_enabled;
        if notifications_enabled {
            self.notification_batcher.feed(msg_device_name).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::types::{Compression, OutboundPayload};

    // Helper: extracted from SyncEngine so it can be tested without AppHandle.
    // If this import fails, run step 3 first.
    use super::{image_to_payload, text_to_payload};

    #[test]
    fn small_text_produces_body() {
        let (payload, encrypted) = text_to_payload("hello", false, None).unwrap();
        assert!(
            matches!(&payload, OutboundPayload::Body(s) if s == "hello"),
            "expected Body"
        );
        assert!(!encrypted);
    }

    #[test]
    fn large_text_produces_attachment_with_gzip() {
        let data = "x".repeat(3073);
        let (payload, encrypted) = text_to_payload(&data, false, None).unwrap();
        assert!(
            matches!(
                &payload,
                OutboundPayload::Attachment {
                    filename,
                    compression: Some(Compression::Gzip),
                    ..
                } if filename == "clipshift.txt"
            ),
            "expected Attachment with gzip"
        );
        assert!(!encrypted);
    }

    #[test]
    fn text_at_threshold_produces_body() {
        // 3072 bytes is at the threshold — should use Body, not Attachment
        let data = "a".repeat(3072);
        let (payload, _) = text_to_payload(&data, false, None).unwrap();
        assert!(matches!(payload, OutboundPayload::Body(_)));
    }

    #[test]
    fn multibyte_text_at_threshold_produces_body() {
        // "\u{00e9}" (é) is 2 UTF-8 bytes. 1536 copies = 3072 bytes = at threshold → Body.
        let data = "\u{00e9}".repeat(1536);
        assert_eq!(data.len(), 3072); // verify byte length, not char count
        let (payload, _) = text_to_payload(&data, false, None).unwrap();
        assert!(matches!(payload, OutboundPayload::Body(_)));
    }

    #[test]
    fn multibyte_text_over_threshold_produces_attachment() {
        // 1537 copies = 3074 bytes > threshold → Attachment.
        let data = "\u{00e9}".repeat(1537);
        assert!(data.len() > 3072);
        let (payload, _) = text_to_payload(&data, false, None).unwrap();
        assert!(matches!(payload, OutboundPayload::Attachment { .. }));
    }

    #[test]
    fn encrypted_attachment_produces_raw_bytes_decryptable() {
        let data = "y".repeat(3073);
        let (payload, encrypted) = text_to_payload(&data, true, Some("test-pass")).unwrap();
        assert!(encrypted);
        if let OutboundPayload::Attachment { bytes, .. } = payload {
            // decrypt_raw then decompress should give back the original data
            let plain = crate::crypto::decrypt_raw(&bytes, "test-pass").unwrap();
            let decompressed = crate::compression::decompress(&plain).unwrap();
            assert_eq!(decompressed, data.as_bytes());
        } else {
            panic!("expected Attachment variant");
        }
    }

    #[test]
    fn small_encrypted_text_produces_body_with_base64() {
        let data = "short";
        let (payload, encrypted) = text_to_payload(data, true, Some("pass")).unwrap();
        assert!(encrypted);
        if let OutboundPayload::Body(s) = payload {
            // base64-encoded ciphertext should be valid base64
            use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
            let decoded = BASE64.decode(&s).unwrap();
            // first byte of decoded is the crypto version byte (1)
            assert_eq!(decoded[0], 1);
        } else {
            panic!("expected Body variant");
        }
    }

    #[test]
    fn image_payload_unencrypted_produces_png_attachment() {
        // 2x2 red RGBA image
        let rgba = vec![
            255u8, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255,
        ];
        let result = image_to_payload(2, 2, &rgba, 15 * 1024 * 1024, false, None).unwrap();
        let (payload, encrypted) = result.expect("should not be None — image fits in limit");
        assert!(!encrypted);
        assert!(
            matches!(
                &payload,
                OutboundPayload::Attachment { filename, compression: Some(Compression::Png), .. }
                if filename == "clipshift.png"
            ),
            "expected Attachment with filename='clipshift.png' and Compression::Png"
        );
    }

    #[test]
    fn image_payload_exceeds_limit_returns_none() {
        let rgba = vec![
            255u8, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255,
        ];
        // Limit of 1 byte — any PNG will be larger
        let result = image_to_payload(2, 2, &rgba, 1, false, None).unwrap();
        assert!(result.is_none(), "expected None (image too large)");
    }

    #[test]
    fn image_payload_encrypted_decrypts_to_original_png() {
        let rgba = vec![
            255u8, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255,
        ];
        let result = image_to_payload(2, 2, &rgba, 15 * 1024 * 1024, true, Some("secret")).unwrap();
        let (payload, encrypted) = result.expect("should fit in limit");
        assert!(encrypted);
        if let OutboundPayload::Attachment {
            bytes,
            compression: Some(Compression::Png),
            filename,
        } = payload
        {
            assert_eq!(filename, "clipshift.png");
            let png_bytes = crate::crypto::decrypt_raw(&bytes, "secret").unwrap();
            let (w, h, decoded_rgba) = crate::image::decode_png(&png_bytes).unwrap();
            assert_eq!(w, 2);
            assert_eq!(h, 2);
            assert_eq!(decoded_rgba, rgba);
        } else {
            panic!("expected Attachment with Compression::Png");
        }
    }
}
