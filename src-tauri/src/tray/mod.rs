use crate::types::{InboundMessage, SyncStatus};
use tauri::{
    image::Image,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{TrayIcon, TrayIconBuilder},
    AppHandle, Manager,
};

fn format_last_received_label(msg: &InboundMessage) -> String {
    if let Some(ts) = msg.timestamp {
        use chrono::{Local, TimeZone};
        if let chrono::LocalResult::Single(dt) = Local.timestamp_millis_opt(ts) {
            let time_str = dt.format("%-I:%M %p").to_string();
            return format!("From {} · {}", msg.device_name, time_str);
        }
    }
    format!("From {}", msg.device_name)
}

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
            SyncStatus::Connecting => "ClipSHIFT — Connecting",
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

    /// Rebuilds and sets the tray menu to reflect current pause state and last received message.
    /// Call this whenever pause state or last_received changes.
    pub fn rebuild_menu(&self, paused: bool, last: Option<&InboundMessage>) -> tauri::Result<()> {
        let open = MenuItem::with_id(&self.app, "open", "Open Settings", true, None::<&str>)?;
        let pause_label = if paused { "Resume Sync" } else { "Pause Sync" };
        let toggle = MenuItem::with_id(&self.app, "pause", pause_label, true, None::<&str>)?;
        let sep1 = PredefinedMenuItem::separator(&self.app)?;
        let quit = MenuItem::with_id(&self.app, "quit", "Quit", true, None::<&str>)?;

        if !paused {
            let menu = Menu::with_items(&self.app, &[&open, &toggle, &sep1, &quit])?;
            self.tray.set_menu(Some(menu))?;
            return Ok(());
        }

        // Paused menu
        let send = MenuItem::with_id(
            &self.app,
            "send_clipboard",
            "Send Clipboard",
            true,
            None::<&str>,
        )?;
        let set = MenuItem::with_id(
            &self.app,
            "set_clipboard",
            "Set Clipboard",
            last.is_some(),
            None::<&str>,
        )?;
        let sep2 = PredefinedMenuItem::separator(&self.app)?;

        if let Some(msg) = last {
            let label = format_last_received_label(msg);
            let info =
                MenuItem::with_id(&self.app, "last_received_info", &label, false, None::<&str>)?;
            let menu = Menu::with_items(
                &self.app,
                &[&open, &toggle, &sep1, &send, &set, &info, &sep2, &quit],
            )?;
            self.tray.set_menu(Some(menu))?;
        } else {
            let menu = Menu::with_items(
                &self.app,
                &[&open, &toggle, &sep1, &send, &set, &sep2, &quit],
            )?;
            self.tray.set_menu(Some(menu))?;
        }

        Ok(())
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
        } else if let Ok(w) = tauri::WebviewWindowBuilder::new(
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

pub fn handle_menu_event(app: &AppHandle, event_id: &str) {
    use tauri::Emitter;
    use tauri::Manager;
    match event_id {
        "open" => {
            let _ = app.emit("tray-open-settings", ());
        }
        "pause" => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                use crate::commands::AppState;
                let state = app.state::<AppState>();
                let mut paused = state.paused.lock().await;
                *paused = !*paused;
                let new_state = *paused;
                drop(paused);

                // Persist to config
                {
                    let mut cfg = state.config.write().await;
                    cfg.paused = new_state;
                    if let Err(e) = crate::commands::save_config_to_disk(&cfg, &app) {
                        log::warn!("Failed to save paused state: {e}");
                    }
                }

                // Rebuild menu and update tooltip
                let last = state.last_received.lock().await;
                if let Err(e) = state.tray.rebuild_menu(new_state, last.as_ref()) {
                    log::warn!("Failed to rebuild tray menu: {e}");
                }
                drop(last);

                state.tray.set_status(if new_state {
                    crate::types::SyncStatus::Paused
                } else {
                    state.status_tx.borrow().clone()
                });
            });
        }
        "quit" => {
            app.exit(0);
        }
        "send_clipboard" => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                use crate::clipboard::content::ClipboardContent;
                use crate::commands::AppState;
                use crate::types::ClipEvent;
                use tauri::Manager;

                let clipboard = app.state::<tauri_plugin_clipboard::Clipboard>();

                // Try text first (more common, cheaper), then fall back to image.
                let content = if clipboard.has_text().unwrap_or(false) {
                    match clipboard.read_text() {
                        Ok(t) if !t.is_empty() => ClipboardContent::Text { data: t },
                        _ => {
                            log::debug!("Send Clipboard: text empty or unreadable, skipping");
                            return;
                        }
                    }
                } else if clipboard.has_image().unwrap_or(false) {
                    let png_bytes = match clipboard.read_image_binary() {
                        Ok(b) => b,
                        Err(e) => {
                            log::debug!("Send Clipboard: image unreadable: {e}");
                            return;
                        }
                    };
                    let (width, height, rgba) = match crate::image::decode_png(&png_bytes) {
                        Ok(r) => r,
                        Err(e) => {
                            log::warn!("Send Clipboard: failed to decode PNG: {e}");
                            return;
                        }
                    };
                    ClipboardContent::Image {
                        width,
                        height,
                        rgba,
                    }
                } else {
                    log::debug!("Send Clipboard: clipboard empty or unsupported format, skipping");
                    return;
                };

                let state = app.state::<AppState>();
                if let Err(e) = state.clip_tx.send(ClipEvent::ForceSend(content)).await {
                    log::warn!("Send Clipboard: failed to send ForceSend event: {e}");
                }
            });
        }
        "set_clipboard" => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                use crate::commands::AppState;
                use crate::crypto;
                use crate::sync::apply_inbound_content;
                use crate::types::{Compression, InboundContent};
                use tauri::Manager;

                let state = app.state::<AppState>();
                let last = state.last_received.lock().await;
                let msg = match last.as_ref() {
                    Some(m) => m.clone(),
                    None => return, // disabled item — shouldn't be reachable
                };
                drop(last);

                // Resolve passphrase once if needed
                let passphrase_opt: Option<String> = if msg.encrypted {
                    use tauri_plugin_keyring::KeyringExt;
                    app.keyring()
                        .get_password("clipshift", "clipshift.passphrase")
                        .ok()
                        .flatten()
                } else {
                    None
                };

                // Decrypt
                let plaintext_bytes: Vec<u8> = match (msg.content, msg.encrypted) {
                    (InboundContent::Body(s), true) => match passphrase_opt {
                        None => {
                            state.tray.show_notification(
                                "ClipSHIFT",
                                "Clipboard sync failed — check your passphrase",
                            );
                            return;
                        }
                        Some(p) => match crypto::decrypt(&s, &p) {
                            Ok(bytes) => bytes,
                            Err(e) => {
                                log::error!("Set Clipboard decrypt: {e}");
                                state.tray.show_notification(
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
                            state.tray.show_notification(
                                "ClipSHIFT",
                                "Clipboard sync failed — check your passphrase",
                            );
                            return;
                        }
                        Some(p) => match crypto::decrypt_raw(&b, &p) {
                            Ok(bytes) => bytes,
                            Err(e) => {
                                log::error!("Set Clipboard decrypt attachment: {e}");
                                state.tray.show_notification(
                                    "ClipSHIFT",
                                    "Clipboard sync failed — check your passphrase",
                                );
                                return;
                            }
                        },
                    },
                    (InboundContent::Attachment(b), false) => b,
                };

                // Decompress / transcode
                let final_bytes = match msg.compressed {
                    Some(Compression::Gzip) => {
                        match crate::compression::decompress(&plaintext_bytes) {
                            Ok(b) => b,
                            Err(e) => {
                                log::error!("Set Clipboard decompress: {e}");
                                return;
                            }
                        }
                    }
                    Some(Compression::Png) | None => plaintext_bytes,
                    Some(Compression::Jpeg) | Some(Compression::WebP) => {
                        match crate::image::transcode_to_png(&plaintext_bytes) {
                            Ok(b) => b,
                            Err(e) => {
                                log::error!("Transcode to PNG: {e}");
                                return;
                            }
                        }
                    }
                    Some(Compression::Heic) => {
                        match crate::image::decode_heic_to_png(&plaintext_bytes) {
                            Ok(b) => b,
                            Err(e) => {
                                log::error!("HEIC decode: {e}");
                                return;
                            }
                        }
                    }
                };

                // Apply to clipboard using shared helper (handles both text and image)
                let clipboard = app.state::<tauri_plugin_clipboard::Clipboard>();
                if let Err(e) = apply_inbound_content(
                    msg.content_type.as_deref(),
                    final_bytes,
                    &clipboard,
                    &state.last_written,
                    &state.last_written_image_hash,
                )
                .await
                {
                    log::error!("Set Clipboard apply: {e}");
                    state.tray.show_notification(
                        "ClipSHIFT",
                        "Clipboard sync failed — could not write to clipboard",
                    );
                    return;
                }
                log::debug!("Set Clipboard: applied last received message");
            });
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_msg(device_name: &str, timestamp: Option<i64>) -> InboundMessage {
        use crate::types::InboundContent;
        InboundMessage {
            id: "test".into(),
            device_name: device_name.into(),
            device_id: None,
            timestamp,
            version: Some(1),
            content_type: Some("text".into()),
            content: InboundContent::Body("hello".into()),
            compressed: None,
            encrypted: false,
        }
    }

    #[test]
    fn label_without_timestamp_shows_device_name_only() {
        let msg = make_msg("MacBook", None);
        let label = format_last_received_label(&msg);
        assert_eq!(label, "From MacBook");
    }

    #[test]
    fn label_with_timestamp_includes_time() {
        let msg = make_msg("MacBook", Some(1711065600000)); // 2024-03-22 00:00:00 UTC
        let label = format_last_received_label(&msg);
        assert!(label.starts_with("From MacBook · "), "label was: {label}");
        // Time portion varies by local timezone — just check format presence
        assert!(label.contains(':'), "label was: {label}");
    }
}
