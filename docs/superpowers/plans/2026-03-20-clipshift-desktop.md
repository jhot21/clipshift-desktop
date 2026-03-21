# ClipSHIFT Desktop Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build a cross-platform Tauri v2 desktop app that silently syncs clipboard text across devices via ntfy, with optional XChaCha20-Poly1305 encryption.

**Architecture:** Three tokio tasks (ClipboardTask, SseTask, SyncEngine) communicate via mpsc channels. SyncEngine owns all business logic. Tauri commands are thin wrappers. No shared mutable state outside `Arc<RwLock<AppConfig>>` and `Arc<tokio::sync::Mutex<bool>>` for pause state.

**Tech Stack:** Rust/Tauri v2, Svelte+Vite frontend, reqwest for HTTP/SSE, chacha20poly1305+argon2 for crypto, tokio for async runtime.

**Spec:** `docs/superpowers/specs/2026-03-20-clipshift-desktop-design.md`

---

## File Map

```
clipshift-desktop/
├── src-tauri/
│   ├── Cargo.toml
│   ├── build.rs
│   ├── src/
│   │   ├── main.rs                   # Tauri bootstrap (2 lines)
│   │   ├── lib.rs                    # run() — AppState init, plugin registration, startup sequence
│   │   ├── error.rs                  # AppError, CryptoError (thiserror)
│   │   ├── types.rs                  # ClipEvent, MsgEvent, SyncStatus, NtfyPublishPayload
│   │   ├── bounded_set.rs            # BoundedSet<T> — VecDeque+HashSet evicting set
│   │   ├── config/
│   │   │   └── mod.rs                # AppConfig, NtfyConfig, CryptoConfig — TOML load/save
│   │   ├── crypto/
│   │   │   └── mod.rs                # encrypt(&[u8], passphrase)->String, decrypt(str, passphrase)->Vec<u8>
│   │   ├── clipboard/
│   │   │   ├── mod.rs                # ClipboardTask::spawn() — listens for changes, sends ClipEvent
│   │   │   └── content.rs            # ClipboardContent enum
│   │   ├── backend/
│   │   │   ├── mod.rs                # SyncBackend trait
│   │   │   └── ntfy/
│   │   │       ├── mod.rs            # NtfyBackend — publish() + subscribe()
│   │   │       └── sse.rs            # SseParser — parses raw SSE line stream into MsgEvent
│   │   ├── sync/
│   │   │   ├── mod.rs                # SyncEngine struct + run() + handle_clip() + handle_msg()
│   │   │   ├── dedup.rs              # DedupGuard
│   │   │   └── notification.rs       # NotificationBatcher + BatcherState
│   │   ├── sse_task.rs               # SseTask::spawn() — reconnection loop around backend.subscribe()
│   │   ├── tray/
│   │   │   └── mod.rs                # TrayHandle — build menu, set_status(), show_notification()
│   │   └── commands/
│   │       └── mod.rs                # get_config, save_general, save_backend, save_encryption,
│   │                                 # test_connection, generate_topic, toggle_pause, AppState
│   └── icons/                        # App icons (provided by Tauri scaffold)
├── src/
│   ├── main.ts                       # Svelte entry point
│   ├── App.svelte                    # Root component — renders three settings sections
│   ├── app.css                       # Minimal global styles
│   └── components/
│       ├── GeneralSettings.svelte    # Device name, launch at login, notifications toggle
│       ├── BackendSettings.svelte    # ntfy host, topic+generate, token, status, test connection
│       └── EncryptionSettings.svelte # Enable toggle, passphrase+confirm, keychain note
├── index.html
├── vite.config.ts
├── package.json
└── tauri.conf.json
```

---

## Task 1: Project Scaffold

**Files:**
- Create: `src-tauri/Cargo.toml`
- Create: `src-tauri/build.rs`
- Create: `src-tauri/src/main.rs`
- Create: `src-tauri/src/lib.rs` (stub)
- Create: `tauri.conf.json`, `package.json`, `vite.config.ts`, `index.html`, `src/main.ts`, `src/App.svelte`

- [ ] **Step 1: Install prerequisites**

```bash
rustup update stable
cargo install tauri-cli --version "^2"
node --version   # need 18+
```

- [ ] **Step 2: Scaffold the Tauri v2 project in the existing directory**

```bash
cd /Users/jhot/projects/rust/clipshift-desktop
npm create tauri-app@latest . -- --template svelte-ts --manager npm --force
```

When prompted, accept defaults. Creates `src-tauri/`, `src/`, `package.json`, `vite.config.ts`, `index.html`, `tauri.conf.json`.

- [ ] **Step 3: Replace src-tauri/Cargo.toml with the spec dependencies**

`src-tauri/Cargo.toml`:
```toml
[package]
name = "clipshift-desktop"
version = "0.1.0"
edition = "2021"

[lib]
name = "clipshift_desktop_lib"
crate-type = ["staticlib", "cdylib", "rlib"]

[build-dependencies]
tauri-build = { version = "2", features = [] }

[dependencies]
tauri = { version = "2", features = ["tray-icon", "image-png"] }
tauri-plugin-clipboard-manager = "2"
tauri-plugin-keyring = "2"
tauri-plugin-autostart = "2"
tauri-plugin-notification = "2"

serde = { version = "1", features = ["derive"] }
serde_json = "1"
tokio = { version = "1", features = ["full"] }
tokio-util = "0.7"       # CancellationToken
reqwest = { version = "0.12", features = ["json", "stream"] }
uuid = { version = "1", features = ["v4"] }
chacha20poly1305 = "0.10"
argon2 = "0.5"
base64 = "0.22"
rand = "0.8"
unicode-normalization = "0.1"
toml = "0.8"
async-trait = "0.1"
thiserror = "1"
chrono = { version = "0.4", features = ["serde"] }
hostname = "0.3"
log = "0.4"

[dev-dependencies]
tempfile = "3"
```

- [ ] **Step 4: Write build.rs and stub main.rs / lib.rs**

`src-tauri/build.rs`:
```rust
fn main() {
    tauri_build::build()
}
```

`src-tauri/src/main.rs`:
```rust
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
fn main() {
    clipshift_desktop_lib::run();
}
```

`src-tauri/src/lib.rs`:
```rust
pub fn run() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
```

- [ ] **Step 5: Verify the scaffold compiles**

```bash
npm install
cargo build --manifest-path src-tauri/Cargo.toml
```

Expected: compiles (may take several minutes first time).

- [ ] **Step 6: Commit**

```bash
git add -A
git commit -m "feat: scaffold Tauri v2 project with Svelte frontend"
```

---

## Task 2: Error Types

**Files:**
- Create: `src-tauri/src/error.rs`

- [ ] **Step 1: Write error.rs**

`src-tauri/src/error.rs`:
```rust
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("config error: {0}")]
    Config(String),
    #[error("crypto error: {0}")]
    Crypto(#[from] CryptoError),
    #[error("backend error: {0}")]
    Backend(String),
    #[error("keychain error: {0}")]
    Keychain(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("unknown version byte: {0}")]
    UnknownVersion(u8),
    #[error("decryption failed")]
    DecryptionFailed,
    #[error("invalid base64: {0}")]
    Base64(#[from] base64::DecodeError),
    #[error("key derivation failed")]
    KdfFailed,
    #[error("ciphertext too short")]
    TooShort,
}

impl From<AppError> for String {
    fn from(e: AppError) -> Self { e.to_string() }
}
```

- [ ] **Step 2: Add to lib.rs and verify compile**

```rust
pub mod error;
```

```bash
cargo build --manifest-path src-tauri/Cargo.toml
```

- [ ] **Step 3: Commit**

```bash
git add src-tauri/src/error.rs src-tauri/src/lib.rs
git commit -m "feat: add error types (AppError, CryptoError)"
```

---

## Task 3: ClipboardContent

**Files:**
- Create: `src-tauri/src/clipboard/content.rs`
- Create: `src-tauri/src/clipboard/mod.rs` (stub — full implementation in Task 14)

- [ ] **Step 1: Create clipboard/content.rs with implementation and tests**

`src-tauri/src/clipboard/content.rs`:
```rust
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClipboardContent {
    Text { data: String },
    // Future: Image, Html, Files
}

impl ClipboardContent {
    pub fn byte_len(&self) -> usize {
        match self {
            Self::Text { data } => data.len(),
        }
    }

    pub fn ntfy_tag(&self) -> &'static str {
        match self {
            Self::Text { .. } => "text",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_byte_len_ascii() {
        let c = ClipboardContent::Text { data: "hello".into() };
        assert_eq!(c.byte_len(), 5);
    }

    #[test]
    fn text_byte_len_multibyte_unicode() {
        // "é" is 2 bytes in UTF-8 — byte_len counts bytes, not chars
        let c = ClipboardContent::Text { data: "é".into() };
        assert_eq!(c.byte_len(), 2);
    }

    #[test]
    fn text_ntfy_tag() {
        let c = ClipboardContent::Text { data: "x".into() };
        assert_eq!(c.ntfy_tag(), "text");
    }

    #[test]
    fn serde_round_trip() {
        let original = ClipboardContent::Text { data: "test".into() };
        let json = serde_json::to_string(&original).unwrap();
        let decoded: ClipboardContent = serde_json::from_str(&json).unwrap();
        assert!(matches!(decoded, ClipboardContent::Text { data } if data == "test"));
    }
}
```

- [ ] **Step 2: Create clipboard/mod.rs stub**

`src-tauri/src/clipboard/mod.rs`:
```rust
pub mod content;
// ClipboardTask::spawn() added in Task 14
```

- [ ] **Step 3: Declare module in lib.rs**

```rust
pub mod error;
pub mod clipboard;
```

- [ ] **Step 4: Run tests**

```bash
cargo test --manifest-path src-tauri/Cargo.toml clipboard::content
```

Expected: 4 tests pass.

- [ ] **Step 5: Commit**

```bash
git add src-tauri/src/clipboard/ src-tauri/src/lib.rs
git commit -m "feat: add ClipboardContent enum with serde and byte_len"
```

---

## Task 4: Core Types

**Files:**
- Create: `src-tauri/src/types.rs`

- [ ] **Step 1: Write types.rs with MessageEnvelope test**

`src-tauri/src/types.rs`:
```rust
use serde::{Deserialize, Serialize};
use crate::clipboard::content::ClipboardContent;

/// Internal: ClipboardTask → SyncEngine.
/// #[non_exhaustive] forces match arms to handle new variants at compile time.
#[non_exhaustive]
pub enum ClipEvent {
    Changed(ClipboardContent),
}

/// Wire format — the payload ClipSHIFT devices exchange.
/// Serialized to JSON and placed in the ntfy "message" field (optionally encrypted+base64).
#[derive(Serialize, Deserialize)]
pub struct MessageEnvelope {
    pub version: u8,
    pub device_id: String,
    pub device_name: String,
    pub content: ClipboardContent,
    pub timestamp: i64,
}

/// Internal: SseTask → SyncEngine.
/// SseTask passes raw_message through without deserializing.
/// Deserialization and decryption happen in SyncEngine::handle_msg.
pub struct MsgEvent {
    pub id: String,           // ntfy message ID (from SSE id: field)
    pub device_name: String,  // from ntfy title field — notifications only
    pub raw_message: String,  // raw ntfy "message" field — JSON or base64-encrypted blob
    pub encrypted: bool,      // true if "encrypted" tag present in SSE tags
}

/// Drives tray status line.
/// SseTask writes Connected/Disconnected via watch::Sender<SyncStatus> in AppState.
/// SyncEngine writes Error/Paused directly to TrayHandle (not via watch channel).
#[derive(Clone, PartialEq, Debug)]
pub enum SyncStatus {
    Connected,
    Disconnected,
    Error(String),
    Paused,
}

/// Passed to SyncBackend::publish — fully prepared, encryption already applied by caller.
#[derive(Serialize)]
pub struct NtfyPublishPayload {
    pub topic: String,
    pub title: String,
    pub message: String,
    pub tags: Vec<String>,
    pub priority: u8,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_serde_round_trip() {
        let env = MessageEnvelope {
            version: 1,
            device_id: "test-uuid".into(),
            device_name: "My Mac".into(),
            content: ClipboardContent::Text { data: "hello".into() },
            timestamp: 1234567890,
        };
        let json = serde_json::to_string(&env).unwrap();
        let decoded: MessageEnvelope = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.version, 1);
        assert_eq!(decoded.device_id, "test-uuid");
        assert!(matches!(decoded.content, ClipboardContent::Text { data } if data == "hello"));
    }
}
```

- [ ] **Step 2: Add to lib.rs and run test**

```rust
pub mod types;
```

```bash
cargo test --manifest-path src-tauri/Cargo.toml types
```

Expected: 1 test passes.

- [ ] **Step 3: Commit**

```bash
git add src-tauri/src/types.rs src-tauri/src/lib.rs
git commit -m "feat: add core types (MessageEnvelope, MsgEvent, SyncStatus, NtfyPublishPayload)"
```

---

## Task 5: BoundedSet

**Files:**
- Create: `src-tauri/src/bounded_set.rs`

- [ ] **Step 1: Write the failing tests first (stub impl)**

`src-tauri/src/bounded_set.rs`:
```rust
use std::collections::{HashSet, VecDeque};
use std::hash::Hash;

pub struct BoundedSet<T> {
    queue: VecDeque<T>,
    set: HashSet<T>,
    capacity: usize,
}

impl<T: Eq + Hash + Clone> BoundedSet<T> {
    pub fn new(capacity: usize) -> Self {
        Self {
            queue: VecDeque::with_capacity(capacity),
            set: HashSet::with_capacity(capacity),
            capacity,
        }
    }

    pub fn insert(&mut self, _value: T) {
        todo!("implement insert")
    }

    pub fn contains(&self, _value: &T) -> bool {
        todo!("implement contains")
    }

    pub fn len(&self) -> usize {
        self.queue.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_and_contains() {
        let mut s = BoundedSet::new(10);
        s.insert("a".to_string());
        assert!(s.contains(&"a".to_string()));
        assert!(!s.contains(&"b".to_string()));
    }

    #[test]
    fn duplicate_not_inserted_twice() {
        let mut s = BoundedSet::new(10);
        s.insert("a".to_string());
        s.insert("a".to_string());
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn evicts_oldest_when_full() {
        let mut s = BoundedSet::new(3);
        s.insert("a".to_string());
        s.insert("b".to_string());
        s.insert("c".to_string());
        s.insert("d".to_string()); // evicts "a"
        assert!(!s.contains(&"a".to_string()));
        assert!(s.contains(&"b".to_string()));
        assert!(s.contains(&"c".to_string()));
        assert!(s.contains(&"d".to_string()));
        assert_eq!(s.len(), 3);
    }

    #[test]
    fn capacity_one_evicts_on_every_insert() {
        let mut s = BoundedSet::new(1);
        s.insert("a".to_string());
        s.insert("b".to_string());
        assert!(!s.contains(&"a".to_string()));
        assert!(s.contains(&"b".to_string()));
    }
}
```

- [ ] **Step 2: Add to lib.rs**

```rust
pub mod bounded_set;
```

- [ ] **Step 3: Run tests — expect panic on todo!()**

```bash
cargo test --manifest-path src-tauri/Cargo.toml bounded_set 2>&1 | head -20
```

Expected: tests fail with `not yet implemented`.

- [ ] **Step 4: Implement insert and contains**

Replace the `todo!()` stubs:
```rust
pub fn insert(&mut self, value: T) {
    if self.set.contains(&value) { return; }
    if self.queue.len() == self.capacity {
        if let Some(oldest) = self.queue.pop_front() {
            self.set.remove(&oldest);
        }
    }
    self.queue.push_back(value.clone());
    self.set.insert(value);
}

pub fn contains(&self, value: &T) -> bool {
    self.set.contains(value)
}
```

- [ ] **Step 5: Run tests — expect pass**

```bash
cargo test --manifest-path src-tauri/Cargo.toml bounded_set
```

Expected: 4 tests pass.

- [ ] **Step 6: Commit**

```bash
git add src-tauri/src/bounded_set.rs src-tauri/src/lib.rs
git commit -m "feat: add BoundedSet<T> with eviction (VecDeque+HashSet)"
```

---

## Task 6: AppConfig

**Files:**
- Create: `src-tauri/src/config/mod.rs`

- [ ] **Step 1: Write failing test stubs**

`src-tauri/src/config/mod.rs`:
```rust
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
        todo!()
    }
    pub fn save(&self, path: &Path) -> Result<(), AppError> {
        todo!()
    }
    pub fn new_first_run(device_name: impl Into<String>) -> Self {
        todo!()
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
```

- [ ] **Step 2: Add to lib.rs**

```rust
pub mod config;
```

- [ ] **Step 3: Run tests — expect todo! panic**

```bash
cargo test --manifest-path src-tauri/Cargo.toml config 2>&1 | head -20
```

Expected: fail with `not yet implemented`.

- [ ] **Step 4: Implement the three methods**

Replace the `todo!()` stubs:
```rust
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
```

- [ ] **Step 5: Run tests — expect pass**

```bash
cargo test --manifest-path src-tauri/Cargo.toml config
```

Expected: 3 tests pass.

- [ ] **Step 6: Commit**

```bash
git add src-tauri/src/config/ src-tauri/src/lib.rs
git commit -m "feat: add AppConfig with TOML load/save"
```

---

## Task 7: Crypto

**Files:**
- Create: `src-tauri/src/crypto/mod.rs`

- [ ] **Step 1: Write failing tests with stub functions**

`src-tauri/src/crypto/mod.rs`:
```rust
use argon2::{Argon2, Params, Version, Algorithm};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use chacha20poly1305::{XChaCha20Poly1305, XNonce, Key, aead::{Aead, KeyInit}};
use rand::RngCore;
use unicode_normalization::UnicodeNormalization;
use crate::error::CryptoError;

const VERSION: u8 = 1;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const HEADER_LEN: usize = 1 + SALT_LEN + NONCE_LEN; // 41

/// Encrypt pre-serialized JSON bytes. Returns base64-encoded blob.
pub fn encrypt(plaintext: &[u8], passphrase: &str) -> Result<String, CryptoError> {
    todo!()
}

/// Decrypt base64-encoded blob. Returns plaintext bytes.
pub fn decrypt(encoded: &str, passphrase: &str) -> Result<Vec<u8>, CryptoError> {
    todo!()
}

fn nfkc_utf8(s: &str) -> Vec<u8> {
    s.nfkc().collect::<String>().into_bytes()
}

fn derive_key(pass_bytes: &[u8], salt: &[u8]) -> Result<Key, CryptoError> {
    let params = Params::new(65536, 3, 1, Some(32)).map_err(|_| CryptoError::KdfFailed)?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key_bytes = [0u8; 32];
    argon2.hash_password_into(pass_bytes, salt, &mut key_bytes).map_err(|_| CryptoError::KdfFailed)?;
    Ok(Key::from(key_bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let plaintext = b"hello clipboard";
        let pass = "correct horse battery staple";
        let enc = encrypt(plaintext, pass).unwrap();
        let dec = decrypt(&enc, pass).unwrap();
        assert_eq!(dec, plaintext);
    }

    #[test]
    fn wrong_passphrase_fails() {
        let enc = encrypt(b"secret", "right").unwrap();
        assert!(matches!(decrypt(&enc, "wrong"), Err(CryptoError::DecryptionFailed)));
    }

    #[test]
    fn unknown_version_returns_error() {
        let enc = encrypt(b"data", "pass").unwrap();
        let mut raw = BASE64.decode(&enc).unwrap();
        raw[0] = 99;
        let bad = BASE64.encode(&raw);
        assert!(matches!(decrypt(&bad, "pass"), Err(CryptoError::UnknownVersion(99))));
    }

    #[test]
    fn nfkc_normalization_cross_platform() {
        let composed = "caf\u{00e9}";   // é as single codepoint
        let decomposed = "cafe\u{0301}"; // e + combining accent
        let enc = encrypt(b"test", composed).unwrap();
        let dec = decrypt(&enc, decomposed).unwrap();
        assert_eq!(dec, b"test");
    }

    #[test]
    fn each_encrypt_unique_ciphertext() {
        let e1 = encrypt(b"same", "pass").unwrap();
        let e2 = encrypt(b"same", "pass").unwrap();
        assert_ne!(e1, e2);
    }
}
```

- [ ] **Step 2: Add to lib.rs**

```rust
pub mod crypto;
```

- [ ] **Step 3: Run tests — expect todo! panic**

```bash
cargo test --manifest-path src-tauri/Cargo.toml crypto 2>&1 | head -10
```

- [ ] **Step 4: Implement encrypt and decrypt**

Replace `todo!()` stubs:
```rust
pub fn encrypt(plaintext: &[u8], passphrase: &str) -> Result<String, CryptoError> {
    let pass_bytes = nfkc_utf8(passphrase);
    let mut salt = [0u8; SALT_LEN];
    let mut nonce_bytes = [0u8; NONCE_LEN];
    rand::thread_rng().fill_bytes(&mut salt);
    rand::thread_rng().fill_bytes(&mut nonce_bytes);
    let key = derive_key(&pass_bytes, &salt)?;
    let cipher = XChaCha20Poly1305::new(&key);
    let nonce = XNonce::from_slice(&nonce_bytes);
    let ciphertext = cipher.encrypt(nonce, plaintext).map_err(|_| CryptoError::DecryptionFailed)?;
    let mut out = Vec::with_capacity(HEADER_LEN + ciphertext.len());
    out.push(VERSION);
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ciphertext);
    Ok(BASE64.encode(&out))
}

pub fn decrypt(encoded: &str, passphrase: &str) -> Result<Vec<u8>, CryptoError> {
    let raw = BASE64.decode(encoded)?;
    if raw.len() < HEADER_LEN + 1 { return Err(CryptoError::TooShort); }
    let version = raw[0];
    if version != VERSION { return Err(CryptoError::UnknownVersion(version)); }
    let salt = &raw[1..17];
    let nonce_bytes = &raw[17..41];
    let ciphertext = &raw[41..];
    let pass_bytes = nfkc_utf8(passphrase);
    let key = derive_key(&pass_bytes, salt)?;
    let cipher = XChaCha20Poly1305::new(&key);
    let nonce = XNonce::from_slice(nonce_bytes);
    cipher.decrypt(nonce, ciphertext).map_err(|_| CryptoError::DecryptionFailed)
}
```

- [ ] **Step 5: Run tests — expect pass (slow: ~1s each due to Argon2id)**

```bash
cargo test --manifest-path src-tauri/Cargo.toml crypto
```

Expected: 5 tests pass.

- [ ] **Step 6: Commit**

```bash
git add src-tauri/src/crypto/ src-tauri/src/lib.rs
git commit -m "feat: add XChaCha20-Poly1305 + Argon2id crypto with NFKC normalization"
```

---

## Task 8: DedupGuard

**Files:**
- Create: `src-tauri/src/sync/dedup.rs`
- Create: `src-tauri/src/sync/mod.rs` (stub)

- [ ] **Step 1: Write failing tests with stub**

`src-tauri/src/sync/dedup.rs`:
```rust
use crate::bounded_set::BoundedSet;

pub struct DedupGuard {
    sent_ids: BoundedSet<String>,
}

impl DedupGuard {
    pub fn new() -> Self {
        Self { sent_ids: BoundedSet::new(64) }
    }

    /// True if this message originated from our own device (skip it).
    /// Primary: ntfy message ID is in our sent set.
    /// Fallback: envelope device_id matches ours (handles SSE echo arriving before POST response).
    /// The fallback is load-bearing — do not remove it.
    pub fn is_own_message(&self, ntfy_id: &str, envelope_device_id: &str, our_device_id: &str) -> bool {
        todo!()
    }

    pub fn record_sent(&mut self, id: String) {
        todo!()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_message_is_not_own() {
        let guard = DedupGuard::new();
        assert!(!guard.is_own_message("id-123", "other-uuid", "my-uuid"));
    }

    #[test]
    fn primary_check_matches_sent_id() {
        let mut guard = DedupGuard::new();
        guard.record_sent("id-123".to_string());
        assert!(guard.is_own_message("id-123", "other-uuid", "my-uuid"));
    }

    #[test]
    fn fallback_check_matches_device_id() {
        let guard = DedupGuard::new();
        assert!(guard.is_own_message("id-unknown", "my-uuid", "my-uuid"));
    }

    #[test]
    fn different_device_different_id_not_own() {
        let mut guard = DedupGuard::new();
        guard.record_sent("id-mine".to_string());
        assert!(!guard.is_own_message("id-theirs", "their-uuid", "my-uuid"));
    }
}
```

`src-tauri/src/sync/mod.rs`:
```rust
pub mod dedup;
// SyncEngine added in Task 13
```

- [ ] **Step 2: Add to lib.rs**

```rust
pub mod sync;
```

- [ ] **Step 3: Run tests — expect todo! panic**

```bash
cargo test --manifest-path src-tauri/Cargo.toml sync::dedup 2>&1 | head -10
```

- [ ] **Step 4: Implement**

```rust
pub fn is_own_message(&self, ntfy_id: &str, envelope_device_id: &str, our_device_id: &str) -> bool {
    self.sent_ids.contains(&ntfy_id.to_string())
        || envelope_device_id == our_device_id
}

pub fn record_sent(&mut self, id: String) {
    self.sent_ids.insert(id);
}
```

- [ ] **Step 5: Run tests — expect pass**

```bash
cargo test --manifest-path src-tauri/Cargo.toml sync::dedup
```

Expected: 4 tests pass.

- [ ] **Step 6: Commit**

```bash
git add src-tauri/src/sync/ src-tauri/src/lib.rs
git commit -m "feat: add DedupGuard with primary+fallback dedup logic"
```

---

## Task 9: Backend Trait + SSE Parser + NtfyBackend

**Files:**
- Create: `src-tauri/src/backend/mod.rs`
- Create: `src-tauri/src/backend/ntfy/sse.rs`
- Create: `src-tauri/src/backend/ntfy/mod.rs`

Do sse.rs first (it's pure logic, easily tested), then NtfyBackend which uses it.

- [ ] **Step 1: Write backend/mod.rs (trait)**

`src-tauri/src/backend/mod.rs`:
```rust
use async_trait::async_trait;
use tokio::sync::mpsc;
use crate::error::AppError;
use crate::types::{MsgEvent, NtfyPublishPayload};

/// `subscribe()` makes a SINGLE connection attempt and streams events until disconnected.
/// It returns the number of events successfully delivered.
/// Reconnection logic lives in SseTask, not here.
///
/// NOTE: The spec defines `subscribe` as returning `Result<()>`. This plan deliberately
/// changes the return type to `Result<usize, AppError>` (event count) to enable SseTask
/// to distinguish healthy disconnects (reset backoff) from immediate failures (keep backoff).
#[async_trait]
pub trait SyncBackend: Send + Sync {
    async fn publish(&self, payload: &NtfyPublishPayload) -> Result<String, AppError>;
    async fn subscribe(&self, tx: mpsc::Sender<MsgEvent>) -> Result<usize, AppError>;
    fn name(&self) -> &'static str;
}

pub mod ntfy;
```

- [ ] **Step 2: Write SseParser stub and tests**

`src-tauri/src/backend/ntfy/sse.rs`:
```rust
use crate::types::MsgEvent;

pub struct SseParser {
    pending_id: Option<String>,
    pending_data: Option<String>,
}

impl SseParser {
    pub fn new() -> Self { todo!() }
    pub fn push(&mut self, _chunk: &[u8]) -> Option<MsgEvent> { todo!() }
    fn process_line(&mut self, _line: &str) -> Option<MsgEvent> { todo!() }
    fn flush(&mut self) -> Option<MsgEvent> { todo!() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sse_chunk(id: &str, title: &str, message: &str, encrypted: bool) -> Vec<u8> {
        let tags = if encrypted { vec!["text", "encrypted"] } else { vec!["text"] };
        let data = serde_json::json!({"title": title, "message": message, "tags": tags});
        format!("event: message\nid: {}\ndata: {}\n\n", id, data).into_bytes()
    }

    #[test]
    fn parses_plain_message() {
        let mut p = SseParser::new();
        let event = p.push(&sse_chunk("abc", "MacBook", r#"{"version":1}"#, false)).unwrap();
        assert_eq!(event.id, "abc");
        assert_eq!(event.device_name, "MacBook");
        assert_eq!(event.raw_message, r#"{"version":1}"#);
        assert!(!event.encrypted);
    }

    #[test]
    fn parses_encrypted_message() {
        let mut p = SseParser::new();
        let event = p.push(&sse_chunk("xyz", "PC", "base64==", true)).unwrap();
        assert!(event.encrypted);
        assert_eq!(event.raw_message, "base64==");
    }

    #[test]
    fn keepalive_returns_none() {
        let mut p = SseParser::new();
        assert!(p.push(b": keepalive\n\n").is_none());
    }

    #[test]
    fn incomplete_event_returns_none_until_blank_line() {
        let mut p = SseParser::new();
        assert!(p.push(b"id: 1\n").is_none());
        assert!(p.push(b"data: {}\n").is_none());
    }
}
```

- [ ] **Step 3: Run tests to verify they fail**

```bash
cargo test --manifest-path src-tauri/Cargo.toml backend::ntfy::sse 2>&1 | tail -5
```

Expected: tests panic with "not yet implemented".

- [ ] **Step 4: Implement SseParser**

Replace the stub body of `sse.rs` with the full implementation:
```rust
use crate::types::MsgEvent;

/// Parses a raw SSE byte stream into MsgEvent values.
/// Accumulates lines between blank-line event boundaries.
pub struct SseParser {
    pending_id: Option<String>,
    pending_data: Option<String>,
}

impl SseParser {
    pub fn new() -> Self { Self { pending_id: None, pending_data: None } }

    pub fn push(&mut self, chunk: &[u8]) -> Option<MsgEvent> {
        let text = std::str::from_utf8(chunk).ok()?;
        for line in text.lines() {
            if let Some(event) = self.process_line(line.trim_end_matches('\r')) {
                return Some(event);
            }
        }
        None
    }

    fn process_line(&mut self, line: &str) -> Option<MsgEvent> {
        if line.is_empty() { return self.flush(); }
        if let Some(id) = line.strip_prefix("id:") {
            self.pending_id = Some(id.trim().to_string());
        } else if let Some(data) = line.strip_prefix("data:") {
            self.pending_data = Some(data.trim().to_string());
        }
        None
    }

    fn flush(&mut self) -> Option<MsgEvent> {
        let id = self.pending_id.take()?;
        let data = self.pending_data.take()?;
        let json: serde_json::Value = serde_json::from_str(&data).ok()?;
        let title = json["title"].as_str()?.to_string();
        let raw_message = json["message"].as_str()?.to_string();
        let tags: Vec<String> = json["tags"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
            .unwrap_or_default();
        let encrypted = tags.iter().any(|t| t == "encrypted");
        Some(MsgEvent { id, device_name: title, raw_message, encrypted })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sse_chunk(id: &str, title: &str, message: &str, encrypted: bool) -> Vec<u8> {
        let tags = if encrypted { vec!["text", "encrypted"] } else { vec!["text"] };
        let data = serde_json::json!({"title": title, "message": message, "tags": tags});
        format!("event: message\nid: {}\ndata: {}\n\n", id, data).into_bytes()
    }

    #[test]
    fn parses_plain_message() {
        let mut p = SseParser::new();
        let event = p.push(&sse_chunk("abc", "MacBook", r#"{"version":1}"#, false)).unwrap();
        assert_eq!(event.id, "abc");
        assert_eq!(event.device_name, "MacBook");
        assert_eq!(event.raw_message, r#"{"version":1}"#);
        assert!(!event.encrypted);
    }

    #[test]
    fn parses_encrypted_message() {
        let mut p = SseParser::new();
        let event = p.push(&sse_chunk("xyz", "PC", "base64==", true)).unwrap();
        assert!(event.encrypted);
        assert_eq!(event.raw_message, "base64==");
    }

    #[test]
    fn keepalive_returns_none() {
        let mut p = SseParser::new();
        assert!(p.push(b": keepalive\n\n").is_none());
    }

    #[test]
    fn incomplete_event_returns_none_until_blank_line() {
        let mut p = SseParser::new();
        assert!(p.push(b"id: 1\n").is_none());
        assert!(p.push(b"data: {}\n").is_none());
    }
}
```

- [ ] **Step 5: Run SSE parser tests to verify they pass**

```bash
cargo test --manifest-path src-tauri/Cargo.toml backend::ntfy::sse
```

Expected: 4 tests pass.

- [ ] **Step 6: Write backend/ntfy/mod.rs**

`src-tauri/src/backend/ntfy/mod.rs`:
```rust
pub mod sse;

use async_trait::async_trait;
use tokio::sync::mpsc;
use reqwest::Client;
use crate::backend::SyncBackend;
use crate::error::AppError;
use crate::types::{MsgEvent, NtfyPublishPayload};
use self::sse::SseParser;

pub struct NtfyBackend {
    pub host: String,
    pub topic: String,
    pub auth_token: Option<String>,
    client: Client,
}

impl NtfyBackend {
    pub fn new(host: String, topic: String, auth_token: Option<String>) -> Self {
        Self { host, topic, auth_token, client: Client::new() }
    }

    fn apply_auth(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.auth_token {
            Some(t) => req.header("Authorization", format!("Bearer {}", t)),
            None => req,
        }
    }
}

#[async_trait]
impl SyncBackend for NtfyBackend {
    async fn publish(&self, payload: &NtfyPublishPayload) -> Result<String, AppError> {
        let url = format!("{}/", self.host.trim_end_matches('/'));
        let req = self.apply_auth(self.client.post(&url).json(payload));
        let resp = req.send().await.map_err(|e| AppError::Backend(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(AppError::Backend(format!("ntfy returned {}", resp.status())));
        }
        let body: serde_json::Value = resp.json().await.map_err(|e| AppError::Backend(e.to_string()))?;
        body["id"].as_str().map(String::from)
            .ok_or_else(|| AppError::Backend("missing id in ntfy response".into()))
    }

    /// Makes one SSE connection and streams events to `tx`.
    /// Returns the number of events successfully sent.
    /// Does NOT reconnect — SseTask owns the retry loop.
    async fn subscribe(&self, tx: mpsc::Sender<MsgEvent>) -> Result<usize, AppError> {
        if self.topic.is_empty() {
            return Ok(0); // no topic configured — exit immediately
        }
        let url = format!("{}/{}/sse", self.host.trim_end_matches('/'), self.topic);
        let req = self.apply_auth(self.client.get(&url));
        let mut resp = req.send().await.map_err(|e| AppError::Backend(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(AppError::Backend(format!("ntfy SSE returned {}", resp.status())));
        }
        let mut parser = SseParser::new();
        let mut count = 0usize;
        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    if let Some(event) = parser.push(&chunk) {
                        if tx.send(event).await.is_err() { break; }
                        count += 1;
                    }
                }
                Ok(None) => break,
                Err(e) => return Err(AppError::Backend(e.to_string())),
            }
        }
        Ok(count)
    }

    fn name(&self) -> &'static str { "ntfy" }
}
```

- [ ] **Step 7: Add to lib.rs and verify compile**

```rust
pub mod backend;
```

```bash
cargo build --manifest-path src-tauri/Cargo.toml 2>&1 | grep "^error" | head -10
```

Expected: compiles.

- [ ] **Step 8: Commit**

```bash
git add src-tauri/src/backend/ src-tauri/src/lib.rs
git commit -m "feat: add SyncBackend trait, SseParser, and NtfyBackend"
```

---

## Task 10: NotificationBatcher

**Files:**
- Create: `src-tauri/src/sync/notification.rs`

- [ ] **Step 1: Write stub and tests**

`src-tauri/src/sync/notification.rs`:
```rust
use std::sync::Arc;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;
use tokio::time::{sleep, Duration};

struct BatcherState {
    count: usize,
    last_sender: Option<String>,
    timer: Option<JoinHandle<()>>,
}

pub struct NotificationBatcher {
    state: Arc<Mutex<BatcherState>>,
    window: Duration,
    emit_fn: Arc<dyn Fn(String) + Send + Sync>,
}

impl NotificationBatcher {
    pub fn new(window: Duration, emit_fn: impl Fn(String) + Send + Sync + 'static) -> Self {
        todo!()
    }

    pub async fn feed(&self, _sender_name: String) {
        todo!()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;

    #[tokio::test]
    async fn single_arrival_emits_sender_name() {
        let msgs: Arc<StdMutex<Vec<String>>> = Arc::new(StdMutex::new(vec![]));
        let m = Arc::clone(&msgs);
        let b = NotificationBatcher::new(Duration::from_millis(50), move |msg| m.lock().unwrap().push(msg));
        b.feed("MacBook".into()).await;
        sleep(Duration::from_millis(100)).await;
        let msgs = msgs.lock().unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0], "Clipboard received from MacBook");
    }

    #[tokio::test]
    async fn multiple_arrivals_collapse() {
        let msgs: Arc<StdMutex<Vec<String>>> = Arc::new(StdMutex::new(vec![]));
        let m = Arc::clone(&msgs);
        let b = NotificationBatcher::new(Duration::from_millis(100), move |msg| m.lock().unwrap().push(msg));
        b.feed("Mac".into()).await;
        b.feed("Win".into()).await;
        b.feed("Lin".into()).await;
        sleep(Duration::from_millis(200)).await;
        let msgs = msgs.lock().unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0], "3 clipboard items received");
    }

    #[tokio::test]
    async fn debounce_resets_on_each_arrival() {
        let msgs: Arc<StdMutex<Vec<String>>> = Arc::new(StdMutex::new(vec![]));
        let m = Arc::clone(&msgs);
        let b = NotificationBatcher::new(Duration::from_millis(100), move |msg| m.lock().unwrap().push(msg));
        b.feed("A".into()).await;
        sleep(Duration::from_millis(80)).await;
        b.feed("B".into()).await; // resets timer
        sleep(Duration::from_millis(80)).await;
        assert_eq!(msgs.lock().unwrap().len(), 0, "timer should not have fired yet");
    }
}
```

- [ ] **Step 2: Add to sync/mod.rs**

```rust
pub mod dedup;
pub mod notification;
```

- [ ] **Step 3: Run tests to verify they fail**

```bash
cargo test --manifest-path src-tauri/Cargo.toml sync::notification 2>&1 | tail -5
```

Expected: tests panic with "not yet implemented".

- [ ] **Step 4: Implement NotificationBatcher**

Replace stub body in `notification.rs` with full implementation:

```rust
impl NotificationBatcher {
    pub fn new(window: Duration, emit_fn: impl Fn(String) + Send + Sync + 'static) -> Self {
        Self {
            state: Arc::new(Mutex::new(BatcherState { count: 0, last_sender: None, timer: None })),
            window,
            emit_fn: Arc::new(emit_fn),
        }
    }

    pub async fn feed(&self, sender_name: String) {
        let mut state = self.state.lock().await;
        state.count += 1;
        state.last_sender = Some(sender_name);
        if let Some(h) = state.timer.take() { h.abort(); }

        let state_clone = Arc::clone(&self.state);
        let emit = Arc::clone(&self.emit_fn);
        let window = self.window;
        let handle = tokio::spawn(async move {
            sleep(window).await;
            let mut s = state_clone.lock().await;
            let msg = if s.count == 1 {
                format!("Clipboard received from {}", s.last_sender.as_deref().unwrap_or("unknown"))
            } else {
                format!("{} clipboard items received", s.count)
            };
            s.count = 0;
            s.last_sender = None;
            s.timer = None;
            drop(s);
            emit(msg);
        });
        state.timer = Some(handle);
    }
}
```

- [ ] **Step 5: Run tests to verify they pass**

```bash
cargo test --manifest-path src-tauri/Cargo.toml sync::notification
```

Expected: 3 tests pass.

- [ ] **Step 6: Commit**

```bash
git add src-tauri/src/sync/notification.rs src-tauri/src/sync/mod.rs
git commit -m "feat: add NotificationBatcher with configurable debounce collapse"
```

---

## Task 11: Topic Validation + Generation

**Files:**
- Create: `src-tauri/src/commands/mod.rs` (validation logic only — Tauri commands added in Task 16)

- [ ] **Step 1: Write pure functions with tests**

`src-tauri/src/commands/mod.rs`:
```rust
use rand::distributions::Alphanumeric;
use rand::Rng;

/// Validate ntfy topic: [a-zA-Z0-9_-], 1–64 chars.
/// Empty string returns Ok (callers that want to clear the topic bypass validation).
pub fn validate_topic(topic: &str) -> Result<(), String> {
    if topic.is_empty() { return Ok(()); } // empty = no topic configured (allowed)
    if topic.len() > 64 { return Err("Topic must be 64 characters or fewer".into()); }
    if !topic.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-') {
        return Err("Topic may only contain letters, numbers, hyphens, and underscores".into());
    }
    Ok(())
}

/// Generate clipshift-<16 alphanumeric chars>
pub fn generate_topic() -> String {
    let suffix: String = rand::thread_rng().sample_iter(&Alphanumeric).take(16).map(char::from).collect();
    format!("clipshift-{}", suffix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_topics_pass() {
        assert!(validate_topic("clipshift-abc123").is_ok());
        assert!(validate_topic("my_topic").is_ok());
        assert!(validate_topic("a").is_ok());
        assert!(validate_topic(&"x".repeat(64)).is_ok());
    }

    #[test]
    fn empty_topic_passes() {
        // Empty = "no topic configured" — valid to save
        assert!(validate_topic("").is_ok());
    }

    #[test]
    fn too_long_topic_fails() {
        assert!(validate_topic(&"x".repeat(65)).is_err());
    }

    #[test]
    fn invalid_chars_fail() {
        assert!(validate_topic("my topic").is_err()); // space
        assert!(validate_topic("my/topic").is_err()); // slash
    }

    #[test]
    fn generated_topic_valid_and_prefixed() {
        for _ in 0..10 {
            let t = generate_topic();
            assert!(validate_topic(&t).is_ok());
            assert!(t.starts_with("clipshift-"));
            assert_eq!(t.len(), 26); // 10 + 16
        }
    }
}
```

- [ ] **Step 2: Add to lib.rs**

```rust
pub mod commands;
```

- [ ] **Step 3: Run tests**

```bash
cargo test --manifest-path src-tauri/Cargo.toml commands
```

Expected: 5 tests pass.

- [ ] **Step 4: Commit**

```bash
git add src-tauri/src/commands/ src-tauri/src/lib.rs
git commit -m "feat: add topic validation (empty allowed) and generation"
```

---

## Task 12: TrayHandle

**Files:**
- Create: `src-tauri/src/tray/mod.rs`

- [ ] **Step 1: Write TrayHandle**

`src-tauri/src/tray/mod.rs`:
```rust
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
            .title(title).body(body).show();
    }

    pub fn open_settings(&self) {
        if let Some(w) = self.app.get_webview_window("settings") {
            let _ = w.show();
            let _ = w.set_focus();
        } else {
            let _ = tauri::WebviewWindowBuilder::new(
                &self.app, "settings", tauri::WebviewUrl::App("index.html".into()),
            )
            .title("ClipSHIFT Settings").inner_size(480.0, 620.0).resizable(false).build();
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
```

- [ ] **Step 2: Add to lib.rs and verify compile**

```rust
pub mod tray;
```

```bash
cargo build --manifest-path src-tauri/Cargo.toml 2>&1 | grep "^error" | head -10
```

- [ ] **Step 3: Commit**

```bash
git add src-tauri/src/tray/ src-tauri/src/lib.rs
git commit -m "feat: add TrayHandle with menu and status tooltip"
```

---

## Task 13: SyncEngine

**Files:**
- Modify: `src-tauri/src/sync/mod.rs`

SyncEngine receives a `passphrase_fn` closure for keyring access (injected at construction, not a global stub) and an `AppHandle` for clipboard writes.

**NOTE:** The spec defines `SyncEngine.paused` as `bool`. This plan deliberately changes it to `Arc<Mutex<bool>>` shared with `AppState` so that `toggle_pause` can flip it without a channel round-trip. This avoids a potential ordering issue where the pause command completes before SyncEngine processes the flip message.

- [ ] **Step 1: Write SyncEngine**

Replace `src-tauri/src/sync/mod.rs` with:
```rust
pub mod dedup;
pub mod notification;

use std::sync::Arc;
use tauri::AppHandle;
use tokio::sync::{mpsc, watch, RwLock, Mutex};
use tokio_util::sync::CancellationToken;
use crate::{
    backend::SyncBackend,
    clipboard::content::ClipboardContent,
    config::AppConfig,
    crypto,
    sync::dedup::DedupGuard,
    sync::notification::NotificationBatcher,
    tray::TrayHandle,
    types::{ClipEvent, MessageEnvelope, MsgEvent, NtfyPublishPayload, SyncStatus},
};

pub struct SyncEngine {
    pub clip_rx: mpsc::Receiver<ClipEvent>,
    pub msg_rx: mpsc::Receiver<MsgEvent>,
    pub status_rx: watch::Receiver<SyncStatus>,
    pub shutdown: CancellationToken,
    pub dedup: DedupGuard,
    pub config: Arc<RwLock<AppConfig>>,
    pub backend: Arc<dyn SyncBackend>,
    pub tray: Arc<TrayHandle>,
    pub notification_batcher: NotificationBatcher,
    /// Session-only pause flag, shared with AppState so toggle_pause can flip it.
    pub paused: Arc<Mutex<bool>>,
    /// Injected at construction — loads passphrase from OS keychain.
    pub passphrase_fn: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    /// Used to write received clipboard content.
    pub app: AppHandle,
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
        let ClipEvent::Changed(content) = event else { return; };

        if *self.paused.lock().await { return; }
        if content.byte_len() > 4096 { return; }

        let cfg = self.config.read().await;
        if cfg.backend.ntfy.topic.is_empty() { return; }

        let envelope = MessageEnvelope {
            version: 1,
            device_id: cfg.device_id.clone(),
            device_name: cfg.device_name.clone(),
            content,
            timestamp: chrono::Utc::now().timestamp_millis(),
        };
        let raw_json = match serde_json::to_string(&envelope) {
            Ok(s) => s,
            Err(e) => { log::error!("Serialize envelope: {}", e); return; }
        };
        let crypto_enabled = cfg.crypto.enabled;
        let topic = cfg.backend.ntfy.topic.clone();
        let device_name = cfg.device_name.clone();
        drop(cfg);

        let (message, tags) = if crypto_enabled {
            match (self.passphrase_fn)() {
                Some(p) => match crypto::encrypt(raw_json.as_bytes(), &p) {
                    Ok(enc) => (enc, vec!["text".into(), "encrypted".into()]),
                    Err(e) => {
                        log::error!("Encrypt: {}", e);
                        self.tray.set_status(SyncStatus::Error("Encryption failed".into()));
                        return;
                    }
                },
                None => {
                    self.tray.set_status(SyncStatus::Error("No passphrase configured".into()));
                    return;
                }
            }
        } else {
            (raw_json, vec!["text".into()])
        };

        let payload = NtfyPublishPayload { topic, title: device_name, message, tags, priority: 3 };
        match self.backend.publish(&payload).await {
            Ok(id) => {
                self.dedup.record_sent(id);
                // Only update to Connected if not paused — avoids overwriting Paused status
                // when a publish completes concurrently with a pause toggle.
                if !*self.paused.lock().await {
                    self.tray.set_status(SyncStatus::Connected);
                }
            }
            Err(e) => { log::error!("Publish: {}", e); self.tray.set_status(SyncStatus::Error(e.to_string())); }
        }
    }

    async fn handle_msg(&mut self, msg: MsgEvent) {
        let our_device_id = {
            let cfg = self.config.read().await;
            cfg.device_id.clone()
            // Note: decryption is gated on msg.encrypted (the SSE tag), not on cfg.crypto.enabled.
            // The passphrase_fn handles the case where no passphrase is configured.
        };

        // Decrypt/deserialize before dedup check.
        // Note: a wrong-passphrase message from own device shows a notification instead of
        // being silently dropped — this is acceptable per spec.
        let envelope: MessageEnvelope = if msg.encrypted {
            match (self.passphrase_fn)() {
                None => {
                    self.tray.show_notification("ClipSHIFT", "Clipboard sync failed — check your passphrase");
                    return;
                }
                Some(p) => match crypto::decrypt(&msg.raw_message, &p)
                    .and_then(|b| serde_json::from_slice(&b).map_err(|_| crate::error::CryptoError::DecryptionFailed.into()))
                {
                    Ok(env) => env,
                    Err(e) => {
                        log::error!("Decrypt/parse: {}", e);
                        self.tray.show_notification("ClipSHIFT", "Clipboard sync failed — check your passphrase");
                        return;
                    }
                },
            }
        } else {
            match serde_json::from_str(&msg.raw_message) {
                Ok(env) => env,
                Err(e) => { log::error!("Parse envelope: {}", e); return; }
            }
        };

        if self.dedup.is_own_message(&msg.id, &envelope.device_id, &our_device_id) { return; }

        // Write to clipboard
        use tauri_plugin_clipboard_manager::ClipboardExt;
        if let ClipboardContent::Text { data } = &envelope.content {
            let _ = self.app.clipboard().write_text(data.clone());
        }

        // Notify
        self.notification_batcher.feed(msg.device_name).await;
    }
}
```

- [ ] **Step 2: Verify compile**

```bash
cargo build --manifest-path src-tauri/Cargo.toml 2>&1 | grep "^error" | head -20
```

Fix any import errors.

- [ ] **Step 3: Commit**

```bash
git add src-tauri/src/sync/mod.rs
git commit -m "feat: add SyncEngine with passphrase injection and clipboard write"
```

---

## Task 14: ClipboardTask

**Files:**
- Modify: `src-tauri/src/clipboard/mod.rs`

- [ ] **Step 1: Implement ClipboardTask::spawn**

Replace `src-tauri/src/clipboard/mod.rs`:
```rust
pub mod content;

use tokio::sync::mpsc;
use tauri::AppHandle;
use crate::types::ClipEvent;
use crate::clipboard::content::ClipboardContent;

/// Listens for clipboard change events and forwards them to SyncEngine.
/// tauri-plugin-clipboard-manager emits a "clipboard-change" app event on each change.
pub fn spawn(app: AppHandle, clip_tx: mpsc::Sender<ClipEvent>) {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    let app_clone = app.clone();
    app.listen("clipboard-change", move |_event| {
        if let Ok(text) = app_clone.clipboard().read_text() {
            let content = ClipboardContent::Text { data: text };
            let _ = clip_tx.try_send(ClipEvent::Changed(content));
        }
    });
}
```

- [ ] **Step 2: Commit**

```bash
git add src-tauri/src/clipboard/mod.rs
git commit -m "feat: add ClipboardTask — forwards clipboard changes to SyncEngine"
```

---

## Task 15: SseTask

**Files:**
- Create: `src-tauri/src/sse_task.rs`

SseTask resets backoff to minimum when `subscribe()` returns with at least one event delivered (meaning the connection was healthy before it dropped).

- [ ] **Step 1: Write SseTask**

`src-tauri/src/sse_task.rs`:
```rust
use std::sync::Arc;
use tokio::sync::{mpsc, watch};
use tokio::time::{sleep, Duration};
use tokio_util::sync::CancellationToken;
use crate::{backend::SyncBackend, types::{MsgEvent, SyncStatus}};

const MIN_BACKOFF: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(60);

pub async fn run(
    backend: Arc<dyn SyncBackend>,
    msg_tx: mpsc::Sender<MsgEvent>,
    status_tx: watch::Sender<SyncStatus>,
    shutdown: CancellationToken,
) {
    let mut backoff = MIN_BACKOFF;
    loop {
        // Optimistically signal Connected before each subscribe attempt.
        // If subscribe() returns Err immediately, Disconnected is sent right after.
        let _ = status_tx.send(SyncStatus::Connected);
        tokio::select! {
            _ = shutdown.cancelled() => break,
            result = backend.subscribe(msg_tx.clone()) => {
                match result {
                    Ok(events_received) => {
                        log::info!("SSE stream ended ({} events), reconnecting in {:?}", events_received, backoff);
                        // If we received at least one event, the connection was healthy — reset backoff
                        if events_received > 0 { backoff = MIN_BACKOFF; }
                    }
                    Err(e) => {
                        log::warn!("SSE error: {}, reconnecting in {:?}", e, backoff);
                    }
                }
                let _ = status_tx.send(SyncStatus::Disconnected);
                tokio::select! {
                    _ = shutdown.cancelled() => break,
                    _ = sleep(backoff) => {}
                }
                backoff = (backoff * 2).min(MAX_BACKOFF);
            }
        }
    }
}

/// Spawn SseTask and return its AbortHandle for forced reconnect.
pub fn spawn(
    backend: Arc<dyn SyncBackend>,
    msg_tx: mpsc::Sender<MsgEvent>,
    status_tx: watch::Sender<SyncStatus>,
    shutdown: CancellationToken,
) -> tokio::task::AbortHandle {
    tokio::spawn(run(backend, msg_tx, status_tx, shutdown)).abort_handle()
}
```

- [ ] **Step 2: Add to lib.rs and verify compile**

```rust
pub mod sse_task;
```

```bash
cargo build --manifest-path src-tauri/Cargo.toml 2>&1 | grep "^error" | head -10
```

- [ ] **Step 3: Commit**

```bash
git add src-tauri/src/sse_task.rs src-tauri/src/lib.rs
git commit -m "feat: add SseTask with exponential backoff, resets on successful events"
```

---

## Task 16: AppState + Tauri Commands

**Files:**
- Modify: `src-tauri/src/commands/mod.rs`

`AppState` holds the `msg_tx` and `shutdown` token so `save_backend` can directly respawn SseTask without an event bus round-trip (avoids race condition). Pause state is a shared `Arc<Mutex<bool>>` between AppState and SyncEngine.

- [ ] **Step 1: Add AppState and Tauri commands**

Append to `src-tauri/src/commands/mod.rs`:
```rust
use std::sync::Arc;
use tauri::{AppHandle, State};
use tokio::sync::{mpsc, watch, Mutex, RwLock};
use tokio_util::sync::CancellationToken;
use crate::{
    backend::ntfy::NtfyBackend,
    config::AppConfig,
    error::AppError,
    tray::TrayHandle,
    types::{MsgEvent, SyncStatus},
};

pub struct AppState {
    pub config: Arc<RwLock<AppConfig>>,
    pub sse_abort: Mutex<Option<tokio::task::AbortHandle>>,
    pub status_tx: watch::Sender<SyncStatus>,
    pub msg_tx: mpsc::Sender<MsgEvent>,
    pub shutdown: CancellationToken,
    /// Session-only pause flag — shared with SyncEngine.
    pub paused: Arc<Mutex<bool>>,
    /// TrayHandle for updating status from Tauri commands (e.g. toggle_pause).
    pub tray: Arc<TrayHandle>,
}

#[tauri::command]
pub async fn get_config(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let cfg = state.config.read().await;
    serde_json::to_value(&*cfg).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn save_general(
    state: State<'_, AppState>,
    app: AppHandle,
    device_name: String,
    notifications_enabled: bool,
    launch_at_login: bool,
) -> Result<(), String> {
    let mut cfg = state.config.write().await;
    cfg.device_name = device_name;
    cfg.notifications_enabled = notifications_enabled;
    save_config_to_disk(&cfg, &app)?;
    drop(cfg);
    use tauri_plugin_autostart::ManagerExt;
    if launch_at_login { app.autolaunch().enable() } else { app.autolaunch().disable() }
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn save_backend(
    state: State<'_, AppState>,
    app: AppHandle,
    host: String,
    topic: String,
    token: Option<String>,
) -> Result<(), String> {
    validate_topic(&topic)?;

    {
        let mut cfg = state.config.write().await;
        cfg.backend.ntfy.host = host.clone();
        cfg.backend.ntfy.topic = topic.clone();
        save_config_to_disk(&cfg, &app)?;
    }

    use tauri_plugin_keyring::KeyringExt;
    if let Some(t) = &token {
        app.keyring().set_password("clipshift", "clipshift.ntfy_token", t)
            .map_err(|e| AppError::Keychain(e.to_string()).to_string())?;
    } else {
        let _ = app.keyring().delete_password("clipshift", "clipshift.ntfy_token");
    }

    // Abort old SseTask and spawn a fresh one with the new backend config.
    // Holding the lock across abort+spawn prevents double-spawn races.
    let mut abort_guard = state.sse_abort.lock().await;
    if let Some(h) = abort_guard.take() { h.abort(); }
    let backend = Arc::new(NtfyBackend::new(host, topic, token));
    let handle = crate::sse_task::spawn(
        backend,
        state.msg_tx.clone(),
        state.status_tx.clone(),
        state.shutdown.clone(),
    );
    *abort_guard = Some(handle);

    Ok(())
}

#[tauri::command]
pub async fn save_encryption(
    state: State<'_, AppState>,
    app: AppHandle,
    enabled: bool,
    passphrase: Option<String>,
) -> Result<(), String> {
    use tauri_plugin_keyring::KeyringExt;
    if enabled {
        let p = passphrase.ok_or("Passphrase required when encryption is enabled")?;
        app.keyring().set_password("clipshift", "clipshift.passphrase", &p)
            .map_err(|e| AppError::Keychain(e.to_string()).to_string())?;
    } else {
        let _ = app.keyring().delete_password("clipshift", "clipshift.passphrase");
    }
    let mut cfg = state.config.write().await;
    cfg.crypto.enabled = enabled;
    save_config_to_disk(&cfg, &app)?;
    Ok(())
}

#[tauri::command]
pub async fn cmd_generate_topic() -> String { generate_topic() }

#[tauri::command]
pub async fn test_connection(host: String, topic: String, token: Option<String>) -> Result<(), String> {
    let payload = serde_json::json!({"topic": topic, "title": "ClipSHIFT Test",
        "message": "Connection test", "tags": ["white_check_mark"], "priority": 3});
    let client = reqwest::Client::new();
    let mut req = client.post(format!("{}/", host.trim_end_matches('/'))).json(&payload);
    if let Some(t) = &token { req = req.header("Authorization", format!("Bearer {}", t)); }
    let resp = req.send().await.map_err(|e| e.to_string())?;
    if resp.status().is_success() { Ok(()) } else { Err(format!("ntfy returned {}", resp.status())) }
}

#[tauri::command]
pub async fn toggle_pause(state: State<'_, AppState>) -> Result<bool, String> {
    let mut paused = state.paused.lock().await;
    *paused = !*paused;
    let new_state = *paused;
    drop(paused);
    state.tray.set_status(if new_state { SyncStatus::Paused } else { SyncStatus::Connected });
    Ok(new_state)
}

fn save_config_to_disk(cfg: &AppConfig, app: &AppHandle) -> Result<(), String> {
    let path = app.path().app_data_dir().map_err(|e| e.to_string())?.join("config.toml");
    cfg.save(&path).map_err(|e| e.to_string())
}
```

- [ ] **Step 2: Run existing topic tests**

```bash
cargo test --manifest-path src-tauri/Cargo.toml commands
```

Expected: 5 tests pass.

- [ ] **Step 3: Commit**

```bash
git add src-tauri/src/commands/mod.rs
git commit -m "feat: add AppState and Tauri commands for settings CRUD"
```

---

## Task 17: App Wiring (lib.rs)

**Files:**
- Modify: `src-tauri/src/lib.rs`

- [ ] **Step 1: Write full lib.rs**

`src-tauri/src/lib.rs`:
```rust
pub mod backend;
pub mod bounded_set;
pub mod clipboard;
pub mod commands;
pub mod config;
pub mod crypto;
pub mod error;
pub mod sse_task;
pub mod sync;
pub mod tray;
pub mod types;

use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{mpsc, watch, Mutex, RwLock};
use tokio_util::sync::CancellationToken;

use crate::{
    backend::ntfy::NtfyBackend,
    clipboard::content::ClipboardContent,
    commands::AppState,
    config::AppConfig,
    sync::{dedup::DedupGuard, notification::NotificationBatcher, SyncEngine},
    tray::TrayHandle,
    types::{ClipEvent, MsgEvent, SyncStatus},
};

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_keyring::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, None))
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = setup(handle).await {
                    log::error!("Setup failed: {}", e);
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_config,
            commands::save_general,
            commands::save_backend,
            commands::save_encryption,
            commands::cmd_generate_topic,
            commands::test_connection,
            commands::toggle_pause,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

async fn setup(app: AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let config_path = app.path().app_data_dir()?.join("config.toml");

    let (config, is_first_run) = match AppConfig::load(&config_path)? {
        Some(cfg) => (cfg, false),
        None => {
            let name = hostname::get()
                .map(|h| h.to_string_lossy().to_string())
                .unwrap_or_else(|_| "My Device".into());
            let cfg = AppConfig::new_first_run(name);
            cfg.save(&config_path)?;
            (cfg, true)
        }
    };

    let config = Arc::new(RwLock::new(config));
    let shutdown = CancellationToken::new();
    let paused = Arc::new(Mutex::new(false));
    let (clip_tx, clip_rx) = mpsc::channel::<ClipEvent>(64);
    let (msg_tx, msg_rx) = mpsc::channel::<MsgEvent>(64);
    let (status_tx, status_rx) = watch::channel(SyncStatus::Disconnected);

    let tray = Arc::new(TrayHandle::build(&app)?);

    // Build backend from current config
    let backend: Arc<NtfyBackend> = {
        let cfg = config.read().await;
        let token = load_secret(&app, "clipshift.ntfy_token");
        Arc::new(NtfyBackend::new(cfg.backend.ntfy.host.clone(), cfg.backend.ntfy.topic.clone(), token))
    };

    // Passphrase injection closure for SyncEngine
    let app_for_pass = app.clone();
    let passphrase_fn: Arc<dyn Fn() -> Option<String> + Send + Sync> =
        Arc::new(move || load_secret(&app_for_pass, "clipshift.passphrase"));

    // Notification batcher
    let tray_for_notif = Arc::clone(&tray);
    let batcher = NotificationBatcher::new(
        tokio::time::Duration::from_secs(3),
        move |msg| tray_for_notif.show_notification("ClipSHIFT", &msg),
    );

    // Build SyncEngine
    let engine = SyncEngine {
        clip_rx,
        msg_rx,
        status_rx,
        shutdown: shutdown.clone(),
        dedup: DedupGuard::new(),
        config: Arc::clone(&config),
        backend: Arc::clone(&backend) as Arc<dyn crate::backend::SyncBackend>,
        tray: Arc::clone(&tray),
        notification_batcher: batcher,
        paused: Arc::clone(&paused),
        passphrase_fn,
        app: app.clone(),
    };

    // Spawn tasks
    clipboard::spawn(app.clone(), clip_tx);
    let sse_abort = sse_task::spawn(
        Arc::clone(&backend) as Arc<dyn crate::backend::SyncBackend>,
        msg_tx.clone(),
        status_tx.clone(),
        shutdown.clone(),
    );

    // Register AppState
    app.manage(AppState {
        config: Arc::clone(&config),
        sse_abort: Mutex::new(Some(sse_abort)),
        status_tx: status_tx.clone(),
        msg_tx: msg_tx.clone(),
        shutdown: shutdown.clone(),
        paused: Arc::clone(&paused),
        tray: Arc::clone(&tray),
    });

    // Spawn engine
    tauri::async_runtime::spawn(engine.run());

    // Tray menu event handler
    app.on_menu_event(|app, event| tray::handle_menu_event(app, event.id().as_ref()));

    // tray-open-settings event
    let tray_clone = Arc::clone(&tray);
    app.listen("tray-open-settings", move |_| tray_clone.open_settings());
    // Note: "pause" menu events are handled directly in tray::handle_menu_event via AppState —
    // no separate listener needed, eliminating the event round-trip and race condition.

    if is_first_run { tray.open_settings(); }

    Ok(())
}

fn load_secret(app: &AppHandle, key: &str) -> Option<String> {
    use tauri_plugin_keyring::KeyringExt;
    app.keyring().get_password("clipshift", key).ok()
}
```

- [ ] **Step 2: Verify compile (fix any remaining import errors)**

```bash
cargo build --manifest-path src-tauri/Cargo.toml 2>&1 | grep "^error" | head -30
```

- [ ] **Step 3: Commit**

```bash
git add src-tauri/src/lib.rs
git commit -m "feat: wire app startup — tasks, engine, tray, keyring injection"
```

---

## Task 18: Svelte Settings UI

**Files:**
- Modify: `src/App.svelte`
- Create: `src/components/GeneralSettings.svelte`
- Create: `src/components/BackendSettings.svelte`
- Create: `src/components/EncryptionSettings.svelte`

- [ ] **Step 1: Write App.svelte**

`src/App.svelte`:
```svelte
<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import GeneralSettings from './components/GeneralSettings.svelte';
  import BackendSettings from './components/BackendSettings.svelte';
  import EncryptionSettings from './components/EncryptionSettings.svelte';

  let config: any = null;
  let bannerDismissed = false;
  $: isFirstRun = config && !config?.backend?.ntfy?.topic;

  onMount(async () => { config = await invoke('get_config'); });
</script>

<main>
  {#if isFirstRun && !bannerDismissed}
    <div class="banner">
      Welcome to ClipSHIFT — set your topic to get started.
      <button on:click={() => bannerDismissed = true}>✕</button>
    </div>
  {/if}
  {#if config}
    <GeneralSettings {config} />
    <BackendSettings {config} />
    <EncryptionSettings {config} />
  {:else}
    <p>Loading…</p>
  {/if}
</main>

<style>
  main { padding: 1rem; font-family: system-ui, sans-serif; max-width: 440px; }
  .banner { background: #e8f4fd; border: 1px solid #bee3f8; border-radius: 6px;
    padding: .75rem 1rem; margin-bottom: 1rem; display: flex; justify-content: space-between; }
  .banner button { background: none; border: none; cursor: pointer; }
</style>
```

- [ ] **Step 2: Write GeneralSettings.svelte**

`src/components/GeneralSettings.svelte`:
```svelte
<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  export let config: any;
  let deviceName = config.device_name;
  let notificationsEnabled = config.notifications_enabled;
  let launchAtLogin = false;
  let error = ''; let saved = false;

  async function save() {
    error = '';
    try {
      await invoke('save_general', { deviceName, notificationsEnabled, launchAtLogin });
      saved = true; setTimeout(() => saved = false, 2000);
    } catch (e: any) { error = e; }
  }
</script>

<section>
  <h2>General</h2>
  <label>Device name<input type="text" bind:value={deviceName} /></label>
  <label><input type="checkbox" bind:checked={launchAtLogin} /> Launch at login</label>
  <label><input type="checkbox" bind:checked={notificationsEnabled} /> Show notifications</label>
  {#if error}<p class="error">{error}</p>{/if}
  <button on:click={save}>Save</button>
  {#if saved}<span class="ok">Saved</span>{/if}
</section>

<style>
  section { margin-bottom:1.5rem; padding:1rem; border:1px solid #e2e8f0; border-radius:8px; }
  h2 { margin:0 0 1rem; font-size:1rem; font-weight:600; }
  label { display:block; margin-bottom:.5rem; }
  input[type="text"] { display:block; width:100%; margin-top:.25rem; padding:.4rem; border:1px solid #cbd5e0; border-radius:4px; box-sizing:border-box; }
  button { margin-top:.75rem; padding:.4rem 1rem; background:#3182ce; color:#fff; border:none; border-radius:4px; cursor:pointer; }
  .error { color:#e53e3e; font-size:.875rem; }
  .ok { color:#38a169; margin-left:.5rem; font-size:.875rem; }
</style>
```

- [ ] **Step 3: Write BackendSettings.svelte**

`src/components/BackendSettings.svelte`:
```svelte
<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  export let config: any;
  let host = config.backend.ntfy.host;
  let topic = config.backend.ntfy.topic;
  let token = '';
  let error = ''; let saved = false; let testing = false; let testResult = '';

  async function save() {
    error = '';
    try {
      await invoke('save_backend', { host, topic, token: token || null });
      saved = true; setTimeout(() => saved = false, 2000);
    } catch (e: any) { error = e; }
  }
  async function generate() { topic = await invoke('cmd_generate_topic'); }
  async function testConn() {
    testing = true; testResult = '';
    try { await invoke('test_connection', { host, topic, token: token || null }); testResult = '✓ Connected'; }
    catch (e: any) { testResult = `✗ ${e}`; }
    testing = false;
  }
</script>

<section>
  <h2>Backend</h2>
  <label>ntfy host<input type="text" bind:value={host} placeholder="https://ntfy.sh" /></label>
  <label>Topic
    <div class="row">
      <input type="text" bind:value={topic} placeholder="clipshift-..." />
      <button class="sec" on:click={generate}>Generate</button>
    </div>
  </label>
  <label>Bearer token (optional)<input type="password" bind:value={token} /></label>
  {#if error}<p class="error">{error}</p>{/if}
  <div class="actions">
    <button on:click={save}>Save</button>
    {#if saved}<span class="ok">Saved</span>{/if}
    <button class="sec" on:click={testConn} disabled={testing}>{testing ? 'Testing…' : 'Test Connection'}</button>
    {#if testResult}<span class:ok={testResult.startsWith('✓')} class:error={!testResult.startsWith('✓')}>{testResult}</span>{/if}
  </div>
</section>

<style>
  section { margin-bottom:1.5rem; padding:1rem; border:1px solid #e2e8f0; border-radius:8px; }
  h2 { margin:0 0 1rem; font-size:1rem; font-weight:600; }
  label { display:block; margin-bottom:.5rem; }
  input[type="text"],input[type="password"] { display:block; width:100%; margin-top:.25rem; padding:.4rem; border:1px solid #cbd5e0; border-radius:4px; box-sizing:border-box; }
  .row { display:flex; gap:.5rem; } .row input { flex:1; }
  .actions { display:flex; gap:.75rem; align-items:center; margin-top:.75rem; flex-wrap:wrap; }
  button { padding:.4rem 1rem; background:#3182ce; color:#fff; border:none; border-radius:4px; cursor:pointer; }
  button.sec { background:#e2e8f0; color:#2d3748; }
  button:disabled { opacity:.5; cursor:default; }
  .ok { color:#38a169; font-size:.875rem; }
  .error { color:#e53e3e; font-size:.875rem; }
</style>
```

- [ ] **Step 4: Write EncryptionSettings.svelte**

`src/components/EncryptionSettings.svelte`:
```svelte
<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  export let config: any;
  let enabled = config.crypto.enabled;
  let passphrase = ''; let confirm = '';
  let error = ''; let saved = false;

  async function save() {
    error = '';
    if (enabled) {
      if (!passphrase) { error = 'Passphrase is required'; return; }
      if (passphrase !== confirm) { error = 'Passphrases do not match'; return; }
    }
    try {
      await invoke('save_encryption', { enabled, passphrase: enabled ? passphrase : null });
      saved = true; passphrase = ''; confirm = '';
      setTimeout(() => saved = false, 2000);
    } catch (e: any) { error = e; }
  }
</script>

<section>
  <h2>Encryption</h2>
  <label><input type="checkbox" bind:checked={enabled} /> Enable end-to-end encryption</label>
  {#if enabled}
    <label>Passphrase<input type="password" bind:value={passphrase} autocomplete="new-password" /></label>
    <label>Confirm passphrase<input type="password" bind:value={confirm} autocomplete="new-password" /></label>
    <p class="note">Your passphrase is stored in your system keychain and never written to disk.</p>
  {/if}
  {#if error}<p class="error">{error}</p>{/if}
  <button on:click={save}>Save</button>
  {#if saved}<span class="ok">Saved</span>{/if}
</section>

<style>
  section { margin-bottom:1.5rem; padding:1rem; border:1px solid #e2e8f0; border-radius:8px; }
  h2 { margin:0 0 1rem; font-size:1rem; font-weight:600; }
  label { display:block; margin-bottom:.5rem; }
  input[type="password"] { display:block; width:100%; margin-top:.25rem; padding:.4rem; border:1px solid #cbd5e0; border-radius:4px; box-sizing:border-box; }
  .note { font-size:.8rem; color:#718096; margin:.25rem 0 0; }
  button { margin-top:.75rem; padding:.4rem 1rem; background:#3182ce; color:#fff; border:none; border-radius:4px; cursor:pointer; }
  .error { color:#e53e3e; font-size:.875rem; }
  .ok { color:#38a169; margin-left:.5rem; font-size:.875rem; }
</style>
```

- [ ] **Step 5: Build frontend**

```bash
npm run build
```

Expected: no errors.

- [ ] **Step 6: Commit**

```bash
git add src/
git commit -m "feat: add Svelte settings UI (General, Backend, Encryption)"
```

---

## Task 19: Integration Test — NtfyBackend

**Files:**
- Create: `src-tauri/tests/ntfy_integration.rs`

- [ ] **Step 1: Start ntfy test server**

```bash
docker run -d -p 8080:80 --name ntfy-test binwiederhier/ntfy serve --base-url=http://localhost:8080
```

- [ ] **Step 2: Write integration test**

`src-tauri/tests/ntfy_integration.rs`:
```rust
//! Run with: cargo test --manifest-path src-tauri/Cargo.toml --test ntfy_integration -- --ignored
//! Requires: docker run -d -p 8080:80 binwiederhier/ntfy serve --base-url=http://localhost:8080

use clipshift_desktop_lib::{
    backend::{ntfy::NtfyBackend, SyncBackend},
    types::NtfyPublishPayload,
};
use tokio::sync::mpsc;
use tokio::time::{sleep, Duration};

const HOST: &str = "http://localhost:8080";

fn unique_topic() -> String {
    format!("clipshift-test-{}", &uuid::Uuid::new_v4().to_string().replace('-', "")[..8])
}

fn test_payload(topic: &str, message: &str) -> NtfyPublishPayload {
    NtfyPublishPayload {
        topic: topic.to_string(),
        title: "Test Device".into(),
        message: message.into(),
        tags: vec!["text".into()],
        priority: 3,
    }
}

#[tokio::test]
#[ignore]
async fn publish_returns_nonempty_message_id() {
    let topic = unique_topic();
    let backend = NtfyBackend::new(HOST.into(), topic.clone(), None);
    let id = backend.publish(&test_payload(&topic, r#"{"version":1}"#)).await.unwrap();
    assert!(!id.is_empty());
}

#[tokio::test]
#[ignore]
async fn subscribe_receives_published_message() {
    let topic = unique_topic(); // single topic for both publish and subscribe
    let subscriber = NtfyBackend::new(HOST.into(), topic.clone(), None);
    let publisher = NtfyBackend::new(HOST.into(), topic.clone(), None);

    let (msg_tx, mut msg_rx) = mpsc::channel(10);
    tokio::spawn(async move { let _ = subscriber.subscribe(msg_tx).await; });
    sleep(Duration::from_millis(500)).await; // wait for SSE connection

    publisher.publish(&test_payload(&topic, "hello-from-test")).await.unwrap();

    let event = tokio::time::timeout(Duration::from_secs(5), msg_rx.recv())
        .await.expect("timed out").expect("channel closed");
    assert_eq!(event.device_name, "Test Device");
    assert_eq!(event.raw_message, "hello-from-test");
    assert!(!event.encrypted);
}
```

- [ ] **Step 3: Run integration tests**

```bash
cargo test --manifest-path src-tauri/Cargo.toml --test ntfy_integration -- --ignored
docker stop ntfy-test && docker rm ntfy-test
```

Expected: 2 tests pass.

- [ ] **Step 4: Commit**

```bash
git add src-tauri/tests/
git commit -m "test: add NtfyBackend integration tests against local ntfy"
```

---

## Task 20: End-to-End Smoke Test

- [ ] **Step 1: Build and run**

```bash
cargo tauri dev
```

Expected: app launches, tray icon appears. First run → Settings window opens with welcome banner.

- [ ] **Step 2: Verify first-run flow**

1. Welcome banner visible
2. Backend section → click Generate → topic populated with `clipshift-*`
3. Save → no error

- [ ] **Step 3: Verify sync**

1. Open `https://ntfy.sh/<your-topic>` in browser
2. Copy text on desktop → verify it appears in ntfy topic as JSON
3. Publish test message from browser → verify clipboard changes on desktop

- [ ] **Step 4: Verify encryption**

1. Enable encryption, set passphrase, Save
2. Copy text → verify ntfy message is base64 (not plain JSON) and has `encrypted` tag
3. Disable → plain JSON again

- [ ] **Step 5: Final commit**

```bash
git add -A
git commit -m "chore: complete MVP implementation"
```

---

## Full Unit Test Suite

```bash
cargo test --manifest-path src-tauri/Cargo.toml
```

Expected test count: **32 tests pass**

```
test bounded_set::tests::insert_and_contains ... ok
test bounded_set::tests::duplicate_not_inserted_twice ... ok
test bounded_set::tests::evicts_oldest_when_full ... ok
test bounded_set::tests::capacity_one_evicts_on_every_insert ... ok
test clipboard::content::tests::text_byte_len_ascii ... ok
test clipboard::content::tests::text_byte_len_multibyte_unicode ... ok
test clipboard::content::tests::text_ntfy_tag ... ok
test clipboard::content::tests::serde_round_trip ... ok
test commands::tests::valid_topics_pass ... ok
test commands::tests::empty_topic_passes ... ok
test commands::tests::too_long_topic_fails ... ok
test commands::tests::invalid_chars_fail ... ok
test commands::tests::generated_topic_valid_and_prefixed ... ok
test config::tests::load_returns_none_when_absent ... ok
test config::tests::save_and_load_round_trip ... ok
test config::tests::new_first_run_generates_unique_device_ids ... ok
test crypto::tests::round_trip ... ok
test crypto::tests::wrong_passphrase_fails ... ok
test crypto::tests::unknown_version_returns_error ... ok
test crypto::tests::nfkc_normalization_cross_platform ... ok
test crypto::tests::each_encrypt_unique_ciphertext ... ok
test sync::dedup::tests::unknown_message_is_not_own ... ok
test sync::dedup::tests::primary_check_matches_sent_id ... ok
test sync::dedup::tests::fallback_check_matches_device_id ... ok
test sync::dedup::tests::different_device_different_id_not_own ... ok
test sync::notification::tests::single_arrival_emits_sender_name ... ok
test sync::notification::tests::multiple_arrivals_collapse ... ok
test sync::notification::tests::debounce_resets_on_each_arrival ... ok
test backend::ntfy::sse::tests::parses_plain_message ... ok
test backend::ntfy::sse::tests::parses_encrypted_message ... ok
test backend::ntfy::sse::tests::keepalive_returns_none ... ok
test backend::ntfy::sse::tests::incomplete_event_returns_none_until_blank_line ... ok
test types::tests::envelope_serde_round_trip ... ok

test result: ok. 33 passed; 0 failed
```
