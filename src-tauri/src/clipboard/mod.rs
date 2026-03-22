pub mod content;

use tokio::sync::mpsc;
use tauri::AppHandle;
use crate::types::ClipEvent;
use crate::clipboard::content::ClipboardContent;

/// Polls the clipboard every 500ms and forwards changes to SyncEngine.
/// tauri-plugin-clipboard-manager 2.x is read/write-only with no event emission,
/// so polling is the only way to detect clipboard changes.
/// Note: do not call read_text() on the main thread on Linux (arboard mutex caveat);
/// this runs on the tokio thread pool via async_runtime::spawn, which is safe.
pub fn spawn(app: AppHandle, clip_tx: mpsc::Sender<ClipEvent>) {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    tauri::async_runtime::spawn(async move {
        // Seed with current clipboard content to avoid a false-positive publish
        // on the first poll (clipboard may already contain text before app launched).
        let mut last = app.clipboard().read_text().unwrap_or_default();
        loop {
            tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;
            if let Ok(text) = app.clipboard().read_text() {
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
