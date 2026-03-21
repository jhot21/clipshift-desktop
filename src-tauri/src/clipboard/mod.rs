pub mod content;

use tokio::sync::mpsc;
use tauri::AppHandle;
use crate::types::ClipEvent;
use crate::clipboard::content::ClipboardContent;

/// Listens for clipboard change events and forwards them to SyncEngine.
/// tauri-plugin-clipboard-manager emits a "clipboard-change" app event on each change.
pub fn spawn(app: AppHandle, clip_tx: mpsc::Sender<ClipEvent>) {
    use tauri::Listener;
    use tauri_plugin_clipboard_manager::ClipboardExt;
    let app_clone = app.clone();
    app.listen("clipboard-change", move |_event| {
        if let Ok(text) = app_clone.clipboard().read_text() {
            log::debug!("Clipboard change detected: {} chars", text.chars().count());
            let content = ClipboardContent::Text { data: text };
            let _ = clip_tx.try_send(ClipEvent::Changed(content));
        }
    });
}
