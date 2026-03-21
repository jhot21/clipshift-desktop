# ClipSHIFT Desktop — Project Plan

## Overview

ClipSHIFT is a cross-platform clipboard syncing application. This repository houses the desktop application. It runs silently in the system tray, monitors the clipboard, and syncs content across devices via a configurable backend (ntfy.sh for MVP).

---

## Tech Stack

| Layer | Choice | Reason |
|---|---|---|
| Language | Rust | Performance, safety, cross-platform |
| Framework | Tauri V2 | Native tray, small binary, Rust-first |
| Frontend | Svelte + Vite | Zero runtime, smallest bundle, settings UI only |
| Clipboard | tauri-plugin-clipboard-manager | Cross-platform clipboard R/W + change events |
| Keyring | tauri-plugin-keyring | OS keychain for passphrase storage |
| Autostart | tauri-plugin-autostart | Launch at login toggle |
| Notifications | tauri-plugin-notification | Tray notifications on receive |

---

## Application Behavior

### Startup
- No window shown by default
- First run: open Settings window (onboarding)
- Subsequent runs: tray icon only
- Register clipboard change listener
- Connect to backend and start SSE subscription

### On Clipboard Change (publish path)
1. Read clipboard contents
2. Hash content and check dedup guard — skip if this content was just written by an incoming sync
3. Check content size — reject if >4KB (MVP limit)
4. Build `MessageEnvelope`
5. Encrypt content if enabled
6. Publish to active backend
7. Store returned ntfy message ID in dedup guard

### On Message Received (subscribe path)
1. Parse SSE event, extract ntfy message ID
2. Check dedup guard — skip if ID is in sent set (our own message reflected back)
3. Decrypt content if needed
4. Write to local clipboard (this write must not re-trigger the publish path — handled by dedup guard)
5. Show tray notification if enabled in config

---

## Module Structure

```
clipshift-desktop/
├── src-tauri/
│   ├── src/
│   │   ├── main.rs              # Tauri bootstrap, tray setup
│   │   ├── lib.rs               # App state, plugin registration
│   │   ├── clipboard/
│   │   │   ├── mod.rs           # ClipboardManager, change detection loop
│   │   │   └── content.rs       # ClipboardContent enum
│   │   ├── sync/
│   │   │   ├── mod.rs           # SyncEngine — orchestrates pub/sub
│   │   │   ├── envelope.rs      # MessageEnvelope (serde)
│   │   │   └── dedup.rs         # BoundedSet dedup guard (N=64)
│   │   ├── backend/
│   │   │   ├── mod.rs           # SyncBackend trait
│   │   │   └── ntfy/
│   │   │       ├── mod.rs       # NtfyBackend — publish + SSE subscribe
│   │   │       └── types.rs     # ntfy JSON request/response structs
│   │   ├── crypto/
│   │   │   └── mod.rs           # encrypt/decrypt (XChaCha20-Poly1305 + Argon2id)
│   │   ├── config/
│   │   │   └── mod.rs           # AppConfig, TOML persistence
│   │   ├── tray/
│   │   │   └── mod.rs           # Tray icon, menu, notifications
│   │   └── commands/
│   │       └── mod.rs           # Tauri commands exposed to frontend
│   └── Cargo.toml
├── src/
│   ├── main.ts
│   ├── App.svelte
│   └── components/
│       ├── GeneralSettings.svelte    # device name, notifications, autostart
│       ├── BackendSettings.svelte    # ntfy host, topic (+ Generate button), token
│       └── EncryptionSettings.svelte # enable toggle, passphrase entry
├── package.json
└── tauri.conf.json
```

---

## Data Structures

### ClipboardContent — extensible enum

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClipboardContent {
    Text { data: String },
    // Future:
    // Image { data: Vec<u8>, mime: String },
    // Html { data: String },
    // Files { paths: Vec<String> },
}

impl ClipboardContent {
    pub fn ntfy_tag(&self) -> &'static str {
        match self {
            Self::Text { .. } => "text",
        }
    }
}
```

### MessageEnvelope — wire format

```rust
#[derive(Serialize, Deserialize)]
pub struct MessageEnvelope {
    pub version: u8,         // protocol version, currently 1
    pub device_id: String,   // UUIDv4, generated at first run, never changes
    pub device_name: String, // human-readable, configurable
    pub content: ClipboardContent,
    pub timestamp: i64,      // Unix milliseconds
}
```

When encryption is enabled, `content` is replaced by an `EncryptedPayload` variant and the whole thing is base64-encoded before being placed in the ntfy `message` field.

---

## Backend: ntfy

### Publish

`POST https://{host}/` with JSON body:

```json
{
  "topic": "<user-configured topic>",
  "title": "<device_name>",
  "message": "<serialized MessageEnvelope, base64 if encrypted>",
  "tags": ["text"],
  "priority": 3
}
```

- Tags: `["text"]` normally, `["text", "encrypted"]` when encryption is on
- Auth: optional `Authorization: Bearer <token>` header
- Size guard: content >4KB is rejected before publish (MVP)
- Response includes `id` field — store this in dedup guard

### Subscribe

`GET https://{host}/{topic}/sse`

- Persistent HTTP connection, server-sent events
- Each event has an `id:` field (ntfy message ID)
- Reconnect automatically on disconnect (exponential backoff)
- Run as a background tokio task

### Backend Trait (for future extensibility)

```rust
#[async_trait]
pub trait SyncBackend: Send + Sync {
    async fn publish(&self, envelope: &MessageEnvelope) -> Result<String>; // returns message ID
    async fn subscribe(&self, tx: mpsc::Sender<(String, MessageEnvelope)>) -> Result<()>; // (id, envelope)
    fn name(&self) -> &'static str;
}
```

Future backends (MQTT, custom WebSocket relay, etc.) implement this trait. Config holds an enum of backend variants.

---

## Dedup Guard (feedback loop prevention)

```rust
pub struct DedupGuard {
    sent_ids: Arc<Mutex<BoundedSet<String>>>,  // max N=64, evicts oldest
}
```

**Flow:**
1. Publish succeeds → insert returned ntfy message ID into `sent_ids`
2. SSE event received → check if its ID is in `sent_ids`
   - Found: our own message reflected back → skip, remove from set
   - Not found: from another device → process normally

In-memory only. No persistence needed — SSE delivery is near-instant and any in-flight messages on restart have already been delivered.

---

## Encryption

**Algorithm:** XChaCha20-Poly1305 (AEAD) with Argon2id KDF

**Why:** 192-bit nonce eliminates nonce-reuse risk vs AES-256-GCM. Argon2id is the current best practice for passphrase-based key derivation (memory-hard, resistant to GPU attacks).

**Ciphertext wire format:**

```
version(1 byte) || salt(16 bytes) || nonce(24 bytes) || ciphertext
```

Base64-encoded, placed as the `message` field in ntfy publish.

**Key derivation:** Argon2id(passphrase, salt, recommended params) → 32-byte key

**Passphrase UX:**
- User enters once in settings
- Stored permanently in OS keychain via `tauri-plugin-keyring`
- Never written to config file or disk

**Crates:** `chacha20poly1305`, `argon2`, `base64`, `rand`

---

## Configuration

Stored as TOML in Tauri's app data directory (`AppHandle::path().app_data_dir()`).

```toml
device_id = "550e8400-e29b-41d4-a716-446655440000"  # generated once, never changes
device_name = "My MacBook"
notifications_enabled = true

[backend.ntfy]
host = "https://ntfy.sh"
topic = ""          # empty until user generates or enters one
auth_token = ""     # optional, for self-hosted instances

[crypto]
enabled = false
# passphrase NOT stored here — lives in OS keyring
```

---

## Topic Generation

- Topic field is empty by default
- "Generate" button in BackendSettings creates `clipshift-<random alphanumeric string>`
- Random string should be long enough to be unguessable (suggest 12+ chars)
- User can also type their own topic

---

## Tray

- **Icon:** visible in system tray at all times
- **Menu:**
  - Status line: "Connected" / "Disconnected" / "Paused"
  - "Open Settings"
  - "Pause Sync" (toggle)
  - Separator
  - "Quit"
- **Notifications:** system notification "Clipboard received from \<device_name\>" when content is synced in (if `notifications_enabled = true`)
- **Autostart:** managed by `tauri-plugin-autostart`, toggled from General Settings

---

## Settings UI (Svelte)

Three sections:

**General**
- Device name (text input)
- Launch at login (toggle) — via tauri-plugin-autostart
- Show notifications (toggle)

**Backend**
- ntfy host URL (text input, default: `https://ntfy.sh`)
- Topic (text input + "Generate" button)
- Bearer token (password input, optional)
- Connection status indicator
- "Test Connection" button

**Encryption**
- Enable encryption (toggle)
- Passphrase (password input, only shown when enabled, stored to keyring on save)
- Confirm passphrase field
- Note: "Your passphrase is stored in your system keychain"

---

## Cargo.toml Dependencies

```toml
[dependencies]
tauri = { version = "2", features = ["tray-icon", "image-png"] }
tauri-plugin-clipboard-manager = "2"
tauri-plugin-keyring = "2"
tauri-plugin-autostart = "2"
tauri-plugin-notification = "2"

serde = { version = "1", features = ["derive"] }
serde_json = "1"
tokio = { version = "1", features = ["full"] }
reqwest = { version = "0", features = ["json", "stream"] }
uuid = { version = "1", features = ["v4"] }
chacha20poly1305 = "0.10"
argon2 = "0.5"
base64 = "0.22"
rand = "0.8"
sha2 = "0.10"
toml = "0.8"
async-trait = "0.1"
thiserror = "1"
```

---

## MVP Scope

**In:**
- Text clipboard sync only
- ntfy backend (public ntfy.sh + self-hosted)
- Optional XChaCha20-Poly1305 encryption
- 4KB content size limit
- System tray with no default window
- First-run onboarding settings window
- Tray notifications on receive
- Launch at login

**Out (future):**
- Image, HTML, file clipboard types
- Additional backends (MQTT, WebSocket relay)
- Content >4KB (chunking or presigned URL upload)
- iOS/Android companion apps
- Public-key crypto (X25519 key exchange, no shared passphrase)
- Clipboard history UI
- AppIndicator fallback for older Linux GNOME setups

---

## Open Questions / Future Decisions

- Should the topic be validated against ntfy's allowed character set before saving?
- Should "Pause Sync" state persist across restarts or always resume on launch?
- Should there be a max notification rate to avoid spam when many devices are active?
