use crate::types::SyncStatus;
use tauri::{
    image::Image,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{TrayIcon, TrayIconBuilder},
    AppHandle, Manager,
};

pub struct TrayHandle {
    tray: TrayIcon,
    app: AppHandle,
    icon_dark: Image<'static>,
    icon_light: Image<'static>,
}

impl TrayHandle {
    pub fn build(app: &AppHandle) -> tauri::Result<Self> {
        // Load icons at startup — include_bytes! embeds them in the binary.
        // Image::from_bytes decodes the PNG and returns Image<'static> (owned pixels).
        // Note: dark icon = black on transparent (for light taskbars)
        //       light icon = white on transparent (for dark taskbars)
        let icon_dark = Image::from_bytes(include_bytes!("../../icons/tray-dark.png"))?;
        let icon_light = Image::from_bytes(include_bytes!("../../icons/tray-light.png"))?;

        // Detect system theme to set the initial icon.
        // Mode::Unspecified (indeterminate, some Linux configs) falls back to dark icon.
        let mode = dark_light::detect().unwrap_or(dark_light::Mode::Unspecified);
        let initial_icon = match mode {
            dark_light::Mode::Dark => icon_light.clone(),
            _ => icon_dark.clone(),
        };

        let open = MenuItem::with_id(app, "open", "Open Settings", true, None::<&str>)?;
        let pause = MenuItem::with_id(app, "pause", "Pause Sync", true, None::<&str>)?;
        let sep = PredefinedMenuItem::separator(app)?;
        let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
        let menu = Menu::with_items(app, &[&open, &pause, &sep, &quit])?;
        let tray = TrayIconBuilder::with_id("main")
            .icon(initial_icon)
            .menu(&menu)
            .tooltip("ClipSHIFT — Disconnected")
            .build(app)?;
        Ok(Self {
            tray,
            app: app.clone(),
            icon_dark,
            icon_light,
        })
    }

    /// Swap tray icon to match the current system theme.
    /// Call this whenever the system appearance changes.
    /// Mode::Unspecified falls back to the dark (black) icon.
    pub fn set_theme(&self, mode: dark_light::Mode) {
        let icon = match mode {
            dark_light::Mode::Dark => self.icon_light.clone(),
            _ => self.icon_dark.clone(),
        };
        let _ = self.tray.set_icon(Some(icon));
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
        if let Err(e) = self
            .app
            .set_activation_policy(tauri::ActivationPolicy::Regular)
        {
            log::warn!("Failed to set activation policy: {e}");
        }

        if let Some(w) = self.app.get_webview_window(crate::SETTINGS_WINDOW_LABEL) {
            let _ = w.show();
            let _ = w.set_focus();
        } else {
            if let Ok(w) = tauri::WebviewWindowBuilder::new(
                &self.app,
                crate::SETTINGS_WINDOW_LABEL,
                tauri::WebviewUrl::App("index.html".into()),
            )
            .title("ClipSHIFT Settings")
            .inner_size(480.0, 620.0)
            .resizable(false)
            .build()
            {
                let _ = w.set_focus();
                // On Linux, WebKitGTK's GPU process fails to initialize EGL in some
                // configurations (e.g. Bazzite/KDE), leaving the window blank. Disabling
                // hardware acceleration forces Cairo/pixman software rendering instead.
                #[cfg(target_os = "linux")]
                let _ = w.with_webview(|webview| {
                    use webkit2gtk::{SettingsExt, WebViewExt};
                    if let Some(settings) = webview.inner().settings() {
                        settings.set_hardware_acceleration_policy(
                            webkit2gtk::HardwareAccelerationPolicy::Never,
                        );
                    }
                });
            }
        }
    }
}

pub fn handle_menu_event(app: &AppHandle, event_id: &str) {
    use tauri::Emitter;
    use tauri::Manager;
    match event_id {
        "open" => {
            let _ = app.emit("tray-open-settings", ());
        }
        "pause" => {
            let app = app.clone();
            // Route through AppState to ensure tray status is updated in sync with the pause flip.
            // Using the same path as the toggle_pause Tauri command avoids duplicate logic.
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
        "quit" => {
            app.exit(0);
        }
        _ => {}
    }
}
