use serde::{Deserialize, Serialize};
use std::path::Path;
use crate::error::AppError;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub device_id: String,
    pub device_name: String,
    #[serde(default = "default_true")]
    pub notifications_enabled: bool,
    #[serde(default)]
    pub backend: BackendConfig,
    #[serde(default)]
    pub crypto: CryptoConfig,
}

fn default_true() -> bool { true }

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BackendConfig {
    pub ntfy: NtfyConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NtfyConfig {
    #[serde(default = "default_ntfy_host")]
    pub host: String,
    #[serde(default)]
    pub topic: String,
}

fn default_ntfy_host() -> String { "https://ntfy.sh".into() }

impl Default for NtfyConfig {
    fn default() -> Self { Self { host: default_ntfy_host(), topic: String::new() } }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CryptoConfig {
    #[serde(default)]
    pub enabled: bool,
}

impl AppConfig {
    pub fn load(path: &Path) -> Result<Option<Self>, AppError> {
        if !path.exists() { return Ok(None); }
        let text = std::fs::read_to_string(path)?;
        let config = toml::from_str(&text).map_err(|e| AppError::Config(e.to_string()))?;
        Ok(Some(config))
    }
    pub fn save(&self, path: &Path) -> Result<(), AppError> {
        if let Some(parent) = path.parent() { std::fs::create_dir_all(parent)?; }
        let text = toml::to_string_pretty(self).map_err(|e| AppError::Config(e.to_string()))?;
        std::fs::write(path, text)?;
        Ok(())
    }
    pub fn new_first_run(device_name: impl Into<String>) -> Self {
        Self {
            device_id: uuid::Uuid::new_v4().to_string(),
            device_name: device_name.into(),
            notifications_enabled: true,
            backend: BackendConfig::default(),
            crypto: CryptoConfig::default(),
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
}
