use tauri::{AppHandle, Manager, menu::{Menu, MenuItem, PredefinedMenuItem}, tray::{TrayIcon, TrayIconBuilder}};
use crate::types::SyncStatus;

pub struct TrayHandle {
    tray: TrayIcon,
    app: AppHandle,
}

impl TrayHandle {
    pub fn build(app: &AppHandle) -> tauri::Result<Self> {
        let open = MenuItem::with_id(app, "open", "Open Settings", true, None::<&str>)?;
        let pause = MenuItem::with_id(app, "pause", "Pause Sync", true, None::<&str>)?;
        let sep = PredefinedMenuItem::separator(app)?;
        let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
        let menu = Menu::with_items(app, &[&open, &pause, &sep, &quit])?;
        let tray = TrayIconBuilder::with_id("main")
            .menu(&menu)
            .tooltip("ClipSHIFT — Disconnected")
            .build(app)?;
        Ok(Self { tray, app: app.clone() })
    }

    pub fn set_status(&self, status: SyncStatus) {
        let label = match &status {
            SyncStatus::Connected => "ClipSHIFT — Connected",
            SyncStatus::Disconnected => "ClipSHIFT — Disconnected",
            SyncStatus::Error(_) => "ClipSHIFT — Error",
            SyncStatus::Paused => "ClipSHIFT — Paused",
        };
        let _ = self.tray.set_tooltip(Some(label));
    }

    pub fn show_notification(&self, title: &str, body: &str) {
        let _ = tauri_plugin_notification::NotificationExt::notification(&self.app)
            .builder()
            .title(title)
            .body(body)
            .show();
    }

    pub fn open_settings(&self) {
        // Promote to Regular so the Dock icon appears before the window is visible.
        // The close handler in lib.rs restores Accessory when the window is dismissed.
        #[cfg(target_os = "macos")]
        if let Err(e) = self.app.set_activation_policy(tauri::ActivationPolicy::Regular) {
            log::warn!("Failed to set activation policy: {e}");
        }

        if let Some(w) = self.app.get_webview_window(crate::SETTINGS_WINDOW_LABEL) {
            let _ = w.show();
            let _ = w.set_focus();
        } else {
            if let Ok(w) = tauri::WebviewWindowBuilder::new(
                &self.app, crate::SETTINGS_WINDOW_LABEL, tauri::WebviewUrl::App("index.html".into()),
            )
            .title("ClipSHIFT Settings").inner_size(480.0, 620.0).resizable(false).build()
            {
                let _ = w.set_focus();
            }
        }
    }
}

pub fn handle_menu_event(app: &AppHandle, event_id: &str) {
    use tauri::Emitter;
    use tauri::Manager;
    match event_id {
        "open" => { let _ = app.emit("tray-open-settings", ()); }
        "pause" => {
            // Route through AppState to ensure tray status is updated in sync with the pause flip.
            // Using the same path as the toggle_pause Tauri command avoids duplicate logic.
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                use crate::commands::AppState;
                let state = app.state::<AppState>();
                let mut paused = state.paused.lock().await;
                *paused = !*paused;
                let new_state = *paused;
                drop(paused);
                state.tray.set_status(if new_state {
                    crate::types::SyncStatus::Paused
                } else {
                    crate::types::SyncStatus::Connected
                });
            });
        }
        "quit" => { app.exit(0); }
        _ => {}
    }
}
