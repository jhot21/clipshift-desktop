pub mod content;

use crate::clipboard::content::ClipboardContent;
use crate::types::ClipEvent;
use std::sync::Arc;
use tauri::{AppHandle, Listener, Manager};
use tokio::sync::{mpsc, Mutex};

/// Register clipboard change event listeners using the CrossCopy tauri-plugin-clipboard.
///
/// Replaces the old 500ms polling loop. The CrossCopy plugin fires a unified
/// `"plugin:clipboard://clipboard-monitor/update"` event whenever the OS clipboard
/// content changes (for any format: text, image, files, etc.).
///
/// On each event we check which format is currently on the clipboard:
/// - If text is present: emit `ClipEvent::Changed(Text)` (with echo guard via `last_written`).
/// - If image is present: emit `ClipEvent::Changed(Image)` (with echo guard via
///   `last_written_image_hash` — hashed from the raw PNG bytes).
///
/// Echo prevention:
/// - Text: skip if clipboard text matches `last_written` (what we last wrote for inbound sync).
/// - Image: skip if hash of PNG bytes matches `last_written_image_hash`.
///
/// `start_monitor()` must be called before any events fire; it starts the OS-level
/// clipboard watcher in a dedicated background thread.
pub fn register_listeners(
    app: AppHandle,
    clip_tx: mpsc::Sender<ClipEvent>,
    last_written: Arc<Mutex<String>>,
    last_written_image_hash: Arc<Mutex<Option<u64>>>,
) {
    // Start the OS clipboard monitor (required before any events fire).
    {
        let clipboard = app.state::<tauri_plugin_clipboard::Clipboard>();
        if let Err(e) = clipboard.start_monitor(app.clone()) {
            log::error!("Failed to start clipboard monitor: {e}");
            return;
        }
    }
    log::info!("Clipboard monitor started");

    // The CrossCopy plugin emits a single unified event for all clipboard changes.
    // We inspect the clipboard state on each event to determine what changed.
    {
        let app_clone = app.clone();
        let clip_tx_clone = clip_tx.clone();
        let last_written_clone = Arc::clone(&last_written);
        let last_hash_clone = Arc::clone(&last_written_image_hash);

        app.listen(
            "plugin:clipboard://clipboard-monitor/update",
            move |_event| {
                let clipboard = app_clone.state::<tauri_plugin_clipboard::Clipboard>();

                // Prefer text over image (text is more common and cheaper to read).
                let has_text = clipboard.has_text().unwrap_or(false);

                if has_text {
                    let text = match clipboard.read_text() {
                        Ok(t) => t,
                        Err(e) => {
                            log::warn!("clipboard update: failed to read text: {e}");
                            return;
                        }
                    };

                    let clip_tx = clip_tx_clone.clone();
                    let last_written = Arc::clone(&last_written_clone);
                    let text_clone = text.clone();

                    tauri::async_runtime::spawn(async move {
                        // Echo guard: skip text we wrote ourselves for inbound sync.
                        if text_clone == *last_written.lock().await {
                            return;
                        }
                        log::debug!(
                            "Clipboard text change detected: {} chars",
                            text_clone.chars().count()
                        );
                        if clip_tx
                            .try_send(ClipEvent::Changed(ClipboardContent::Text {
                                data: text_clone,
                            }))
                            .is_err()
                        {
                            log::warn!("clipboard: event channel full, dropping text change event");
                        }
                    });
                } else if clipboard.has_image().unwrap_or(false) {
                    let png_bytes = match clipboard.read_image_binary() {
                        Ok(b) => b,
                        Err(e) => {
                            log::warn!("clipboard update: failed to read image: {e}");
                            return;
                        }
                    };

                    let clip_tx = clip_tx_clone.clone();
                    let last_hash = Arc::clone(&last_hash_clone);

                    tauri::async_runtime::spawn(async move {
                        // Echo guard: skip if this PNG matches the one we wrote for inbound sync.
                        let current_hash = hash_png(&png_bytes);
                        if *last_hash.lock().await == Some(current_hash) {
                            return;
                        }

                        // Decode PNG to RGBA for the ClipboardContent::Image variant.
                        let (width, height, rgba) = match crate::image::decode_png(&png_bytes) {
                            Ok(result) => result,
                            Err(e) => {
                                log::warn!("clipboard update: failed to decode PNG: {e}");
                                return;
                            }
                        };

                        log::debug!(
                            "Clipboard image change detected: {}x{} px ({} bytes PNG)",
                            width,
                            height,
                            png_bytes.len()
                        );
                        let content = ClipboardContent::Image {
                            width,
                            height,
                            rgba,
                        };
                        if clip_tx.try_send(ClipEvent::Changed(content)).is_err() {
                            log::warn!(
                                "clipboard: event channel full, dropping image change event"
                            );
                        }
                    });
                }
            },
        );
    }

    log::info!("Clipboard listener registered (plugin:clipboard://clipboard-monitor/update)");
}

/// Compute a fast, non-cryptographic u64 hash of PNG bytes for echo prevention.
/// Uses the same approach as `image::hash_bytes` — stable within a process session only.
fn hash_png(png_bytes: &[u8]) -> u64 {
    crate::image::hash_bytes(png_bytes)
}
