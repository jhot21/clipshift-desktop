use crate::error::AppError;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub device_id: String,
    pub device_name: String,
    #[serde(default = "default_true")]
    pub notifications_enabled: bool,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub backend: BackendConfig,
    #[serde(default)]
    pub crypto: CryptoConfig,
    #[serde(default = "default_log_level_str")]
    pub log_level: String,
}

fn default_true() -> bool {
    true
}
fn default_log_level_str() -> String {
    "info".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackendConfig {
    pub ntfy: NtfyConfig,
    /// Maximum attachment size in MB. Attachments (images, large text) exceeding this
    /// are silently skipped. Default 15 matches public ntfy.sh server limit.
    #[serde(default = "default_max_attachment_size_mb")]
    pub max_attachment_size_mb: u64,
}

fn default_max_attachment_size_mb() -> u64 {
    15
}

impl Default for BackendConfig {
    fn default() -> Self {
        Self {
            ntfy: NtfyConfig::default(),
            max_attachment_size_mb: default_max_attachment_size_mb(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NtfyConfig {
    #[serde(default = "default_ntfy_host")]
    pub host: String,
    #[serde(default)]
    pub topic: String,
}

fn default_ntfy_host() -> String {
    "https://ntfy.sh".into()
}

impl Default for NtfyConfig {
    fn default() -> Self {
        Self {
            host: default_ntfy_host(),
            topic: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CryptoConfig {
    #[serde(default)]
    pub enabled: bool,
}

impl AppConfig {
    pub fn load(path: &Path) -> Result<Option<Self>, AppError> {
        if !path.exists() {
            return Ok(None);
        }
        let text = std::fs::read_to_string(path)?;
        let config = toml::from_str(&text).map_err(|e| AppError::Config(e.to_string()))?;
        log::debug!("Config loaded from {:?}", path);
        Ok(Some(config))
    }
    pub fn save(&self, path: &Path) -> Result<(), AppError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = toml::to_string_pretty(self).map_err(|e| AppError::Config(e.to_string()))?;
        let log_comment = concat!(
            "# Log level: off, error, warn, info, debug, trace (default: info)\n",
            "# To troubleshoot issues: set to \"debug\", restart the app, reproduce the issue,\n",
            "# then share the log file with support. Changing this requires a restart.\n",
            "#\n",
            "# Log files are written to:\n",
            "#   macOS:   ~/Library/Logs/me.jhot.clipshift/\n",
            "#   Windows: %LOCALAPPDATA%\\me.jhot.clipshift\\logs\\\n",
            "#   Linux:   ~/.local/share/me.jhot.clipshift/logs/\n",
        );
        let text = text.replace("log_level = ", &format!("{}log_level = ", log_comment));
        std::fs::write(path, text)?;
        log::debug!("Config saved to {:?}", path);
        Ok(())
    }
    pub fn new_first_run(device_name: impl Into<String>) -> Self {
        Self {
            device_id: uuid::Uuid::new_v4().to_string(),
            device_name: device_name.into(),
            notifications_enabled: true,
            paused: false,
            backend: BackendConfig::default(),
            crypto: CryptoConfig::default(),
            log_level: default_log_level_str(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn load_returns_none_when_absent() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.toml");
        assert!(AppConfig::load(&path).unwrap().is_none());
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let config = AppConfig::new_first_run("Test Device");
        config.save(&path).unwrap();
        let loaded = AppConfig::load(&path).unwrap().unwrap();
        assert_eq!(loaded.device_name, "Test Device");
        assert!(loaded.notifications_enabled);
        assert_eq!(loaded.backend.ntfy.host, "https://ntfy.sh");
        assert!(!loaded.crypto.enabled);
    }

    #[test]
    fn new_first_run_generates_unique_device_ids() {
        let c1 = AppConfig::new_first_run("Dev");
        let c2 = AppConfig::new_first_run("Dev");
        assert_ne!(c1.device_id, c2.device_id);
        assert_eq!(c1.device_id.len(), 36); // UUID v4 format
    }

    #[test]
    fn log_level_defaults_to_info_on_round_trip() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let config = AppConfig::new_first_run("Test Device");
        assert_eq!(config.log_level, "info");
        config.save(&path).unwrap();
        let loaded = AppConfig::load(&path).unwrap().unwrap();
        assert_eq!(loaded.log_level, "info");
    }

    #[test]
    fn log_level_custom_value_round_trips() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut config = AppConfig::new_first_run("Test Device");
        config.log_level = "debug".into();
        config.save(&path).unwrap();
        let loaded = AppConfig::load(&path).unwrap().unwrap();
        assert_eq!(loaded.log_level, "debug");
    }

    #[test]
    fn save_includes_log_level_comment() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let config = AppConfig::new_first_run("Test Device");
        config.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# Log level:"));
        assert!(text.contains("me.jhot.clipshift"));
    }

    #[test]
    fn paused_defaults_to_false_when_absent() {
        // TOML without a paused key — simulates existing installs
        let toml = r#"
            device_id = "abc"
            device_name = "Test"
            notifications_enabled = true
            log_level = "info"
            [backend.ntfy]
            host = "https://ntfy.sh"
            topic = ""
        "#;
        let cfg: AppConfig = toml::from_str(toml).unwrap();
        assert!(!cfg.paused);
    }

    #[test]
    fn paused_round_trips() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut config = AppConfig::new_first_run("Test Device");
        config.paused = true;
        config.save(&path).unwrap();
        let loaded = AppConfig::load(&path).unwrap().unwrap();
        assert!(loaded.paused);
    }

    #[test]
    fn max_attachment_size_defaults_to_15_when_absent() {
        let toml = r#"
            device_id = "abc"
            device_name = "Test"
            notifications_enabled = true
            log_level = "info"
            [backend.ntfy]
            host = "https://ntfy.sh"
            topic = ""
        "#;
        let cfg: AppConfig = toml::from_str(toml).unwrap();
        assert_eq!(cfg.backend.max_attachment_size_mb, 15);
    }

    #[test]
    fn max_attachment_size_round_trips() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut config = AppConfig::new_first_run("Test Device");
        config.backend.max_attachment_size_mb = 50;
        config.save(&path).unwrap();
        let loaded = AppConfig::load(&path).unwrap().unwrap();
        assert_eq!(loaded.backend.max_attachment_size_mb, 50);
    }

    #[test]
    fn new_first_run_has_15mb_default() {
        let config = AppConfig::new_first_run("Test Device");
        assert_eq!(config.backend.max_attachment_size_mb, 15);
    }
}
