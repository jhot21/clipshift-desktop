pub mod content;

use crate::clipboard::content::ClipboardContent;
use crate::types::ClipEvent;
use std::sync::Arc;
use tauri::AppHandle;
use tokio::sync::{mpsc, Mutex};

/// Polls the clipboard every 500ms and forwards changes to SyncEngine.
/// tauri-plugin-clipboard-manager 2.x is read/write-only with no event emission,
/// so polling is the only way to detect clipboard changes.
/// Note: do not call read_text() on the main thread on Linux (arboard mutex caveat);
/// this runs on the tokio thread pool via async_runtime::spawn, which is safe.
pub fn spawn(
    app: AppHandle,
    clip_tx: mpsc::Sender<ClipEvent>,
    last_written: Arc<Mutex<String>>,
    shutdown: tokio_util::sync::CancellationToken,
) {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    tauri::async_runtime::spawn(async move {
        // Seed with current clipboard content to avoid a false-positive publish
        // on the first poll (clipboard may already contain text before app launched).
        let mut last = app.clipboard().read_text().unwrap_or_default();
        loop {
            tokio::select! {
                _ = shutdown.cancelled() => break,
                _ = tokio::time::sleep(tokio::time::Duration::from_millis(500)) => {}
            }
            if let Ok(text) = app.clipboard().read_text() {
                // Skip if this text was written by us (inbound sync) to avoid echo.
                let written = last_written.lock().await.clone();
                if text == written {
                    last = text;
                    continue;
                }
                if text != last {
                    last = text.clone();
                    log::debug!("Clipboard change detected: {} chars", text.chars().count());
                    let content = ClipboardContent::Text { data: text };
                    let _ = clip_tx.try_send(ClipEvent::Changed(content));
                }
            }
        }
    });
}
