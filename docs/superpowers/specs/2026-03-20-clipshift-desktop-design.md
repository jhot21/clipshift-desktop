# ClipSHIFT Desktop — Design Spec

**Date:** 2026-03-20
**Status:** Approved for implementation

---

## Overview

ClipSHIFT Desktop is a cross-platform clipboard syncing application. It runs silently in the system tray, monitors the clipboard, and syncs text content across devices via ntfy (public or self-hosted). The MVP targets macOS, Windows, and Linux.

---

## Tech Stack

| Layer | Choice | Reason |
|---|---|---|
| Language | Rust | Performance, safety, cross-platform |
| Framework | Tauri V2 | Native tray, small binary, Rust-first |
| Frontend | Svelte + Vite | Zero runtime, smallest bundle, settings UI only |
| Clipboard | tauri-plugin-clipboard-manager | Cross-platform clipboard R/W + change events |
| Keyring | tauri-plugin-keyring | OS keychain for secrets |
| Autostart | tauri-plugin-autostart | Launch at login toggle |
| Notifications | tauri-plugin-notification | Tray notifications on receive |

---

## Architecture

Three long-lived tokio tasks run for the lifetime of the app, coordinated by a `SyncEngine`:

```
┌─────────────────────────────────────────────────────┐
│  Tauri Runtime                                      │
│                                                     │
│  ┌──────────────┐   ClipEvent   ┌───────────────┐  │
│  │ ClipboardTask│──────────────►│               │  │
│  └──────────────┘               │  SyncEngine   │  │
│                                 │               │  │
│  ┌──────────────┐   MsgEvent    │  - DedupGuard │  │
│  │   SseTask    │──────────────►│  - AppConfig  │  │
│  └──────────────┘               │  - TrayHandle │  │
│                                 └───────────────┘  │
│  ┌───────────────┐                     │           │
│  │ Tauri Commands│◄────AppState────────┘           │
│  └───────────────┘                                 │
└─────────────────────────────────────────────────────┘
```

- **ClipboardTask** — listens to clipboard change events, sends `ClipEvent` to SyncEngine
- **SseTask** — maintains SSE connection to ntfy, sends `MsgEvent` to SyncEngine; handles reconnection with exponential backoff internally
- **SyncEngine** — single `select!` loop processing both channels; owns `DedupGuard` exclusively
- **Tauri commands** — read/write `AppConfig` via `Arc<RwLock<AppConfig>>`; thin wrappers over logic in testable pure functions
- **AppState** — holds `Arc<RwLock<AppConfig>>` and `Mutex<Option<AbortHandle>>` for `SseTask`

---

## Startup Sequence

1. Load `AppConfig` from disk; if absent → first run
2. First run: generate `device_id` (UUIDv4), write config with defaults, open Settings window with welcome banner; otherwise tray-only
3. Spawn `ClipboardTask`, `SseTask`, `SyncEngine::run()` as tokio tasks
4. `SseTask` watches a `watch::Receiver<Option<String>>` and begins subscribing only once a topic is configured

---

## Core Data Types

### ClipEvent

Internal message from `ClipboardTask` to `SyncEngine`:

```rust
enum ClipEvent {
    Changed(ClipboardContent),
}
```

### ClipboardContent

Extensible enum; MVP supports text only:

```rust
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
```

### MsgEvent

Internal message from `SseTask` to `SyncEngine`:

```rust
struct MsgEvent {
    id: String,              // ntfy message ID (from SSE id: field)
    device_name: String,     // sender's device_name (from ntfy title field, for notifications)
    envelope: MessageEnvelope,
}
```

### MessageEnvelope

Wire format, serialized as JSON (or base64 when encrypted):

```rust
#[derive(Serialize, Deserialize)]
pub struct MessageEnvelope {
    pub version: u8,          // protocol version, currently 1
    pub device_id: String,    // UUIDv4, generated at first run, never changes
    pub device_name: String,  // human-readable, configurable
    pub content: ClipboardContent,
    pub timestamp: i64,       // Unix milliseconds
}
```

### DedupGuard

Prevents feedback loops. Owned exclusively by `SyncEngine`:

```rust
pub struct DedupGuard {
    sent_ids: BoundedSet<String>,  // max 64, evicts oldest
}

impl DedupGuard {
    pub fn is_own_message(&self, ntfy_id: &str, envelope_device_id: &str, our_device_id: &str) -> bool {
        self.sent_ids.contains(ntfy_id)         // primary: ntfy message ID
        || envelope_device_id == our_device_id  // fallback: device UUID
    }

    pub fn record_sent(&mut self, id: String) {
        self.sent_ids.insert(id);
    }
}
```

### SyncStatus

Drives tray status line:

```rust
enum SyncStatus {
    Connected,
    Disconnected,  // SSE lost, retrying
    Error(String), // publish failed or config invalid
    Paused,        // session-only, resets to Connected on restart
}
```

---

## SyncEngine

```rust
struct SyncEngine {
    clip_rx: mpsc::Receiver<ClipEvent>,
    msg_rx: mpsc::Receiver<MsgEvent>,
    dedup: DedupGuard,
    config: Arc<RwLock<AppConfig>>,
    backend: Arc<dyn SyncBackend>,
    tray: TrayHandle,
    notification_batcher: NotificationBatcher,
}

impl SyncEngine {
    async fn run(mut self) {
        loop {
            select! {
                Some(event) = self.clip_rx.recv() => self.handle_clip(event).await,
                Some(event) = self.msg_rx.recv() => self.handle_msg(event).await,
            }
        }
    }
}
```

### Publish Path (`handle_clip`)

1. If `SyncStatus::Paused` → drop event
2. Size-check via `content.byte_len()` → if >4096 bytes, drop silently, tray stays `Connected`
3. Read config (shared read lock)
4. Build `MessageEnvelope`
5. Encrypt content if enabled
6. Call `backend.publish()`:
   - Error → set tray to `Error`, log, return
   - Success → `dedup.record_sent(returned_id)`, set tray to `Connected`

### Subscribe Path (`handle_msg`)

1. Call `dedup.is_own_message(ntfy_id, envelope.device_id, our_device_id)` → skip if true
2. Decrypt if needed:
   - Failure → log, skip clipboard write, show notification: "Clipboard sync failed — check your passphrase"
3. Write `ClipboardContent` to local clipboard
4. Feed `NotificationBatcher` with `msg.device_name`

---

## Notification Batcher

Collapses rapid arrivals to avoid notification spam:

- Single arrival → fires immediately: "Clipboard received from \<device_name\>"
- Multiple within 3s window → debounced flush: "N clipboard items received"
- Implementation: holds a `JoinHandle` for a delayed flush task; each new arrival cancels and respawns the timer

---

## SSE Task

`SseTask` runs independently and handles all reconnection logic:

- Persistent `GET /{topic}/sse` via `reqwest` streaming
- Parses ntfy SSE event fields: `id:`, `data:` (JSON with `title` and `message` fields)
- On disconnect or parse error: exponential backoff (1s → 2s → 4s → … → 60s cap), resets on successful event
- Signals tray: `Disconnected` while retrying, `Connected` on successful event
- Forced reconnect: `AppState` holds `Mutex<Option<AbortHandle>>`; settings save aborts old task and spawns fresh one reading updated config

---

## Backend Trait

```rust
#[async_trait]
pub trait SyncBackend: Send + Sync {
    async fn publish(&self, envelope: &MessageEnvelope) -> Result<String>; // returns ntfy message ID
    async fn subscribe(&self, tx: mpsc::Sender<MsgEvent>) -> Result<()>;
    fn name(&self) -> &'static str;
}
```

### ntfy Publish

`POST https://{host}/` with JSON body:

```json
{
  "topic": "<topic>",
  "title": "<device_name>",
  "message": "<serialized MessageEnvelope, base64 if encrypted>",
  "tags": ["text"],
  "priority": 3
}
```

- Tags: `["text"]` normally, `["text", "encrypted"]` when encryption enabled
- Auth: `Authorization: Bearer <token>` if token set
- Response `id` field stored in `DedupGuard`

### ntfy Subscribe

`GET https://{host}/{topic}/sse` — persistent streaming response. Parses:
```
event: message
id: abc123
data: {"title":"MacBook","message":"{...}","tags":["text"]}
```

### Test Connection

Sends a minimal POST to configured host/topic/token, checks for 2xx. Does not go through `SyncEngine`.

### Topic Validation

Validated on save: `[a-zA-Z0-9_-]`, 1–64 characters. Inline error in UI blocks saving if invalid.

### Topic Generation

`clipshift-` + 16 random alphanumeric characters (e.g. `clipshift-k9xQr2mNpL4wZt8v`). Generated client-side.

---

## Encryption

**Algorithm:** XChaCha20-Poly1305 (AEAD) + Argon2id KDF

**Why:** 192-bit nonce eliminates nonce-reuse risk. Argon2id is memory-hard, resistant to GPU attacks.

**Wire format** (binary, then base64-encoded):
```
version(1 byte) || salt(16 bytes) || nonce(24 bytes) || ciphertext
```

**Key derivation:** Fresh 16-byte salt per encrypt call. Argon2id params: `m=65536` (64 MiB), `t=3`, `p=1` (OWASP interactive profile, ~200ms).

**Encrypt path:**
1. Generate random salt (16 bytes) and nonce (24 bytes)
2. Derive 32-byte key: `Argon2id(passphrase, salt, params)`
3. Encrypt serialized `ClipboardContent`
4. Prepend version + salt + nonce → base64-encode → `MessageEnvelope.message`

**Decrypt path:**
1. base64-decode, extract version, salt, nonce, ciphertext
2. Re-derive key from passphrase + extracted salt
3. Decrypt → deserialize `ClipboardContent`
4. Unknown version byte → typed error, not panic

**Passphrase change:** new passphrase + confirm → validated equal → written to keyring. Past messages are unaffected (each is self-contained with its own salt).

---

## Secrets Storage

Both secrets stored exclusively in the OS keychain via `tauri-plugin-keyring`. Never written to disk.

| Key | Value |
|---|---|
| `clipshift.passphrase` | Encryption passphrase (set only when crypto enabled) |
| `clipshift.ntfy_token` | ntfy bearer token (set only when auth configured) |

The TOML config file contains no secrets and is safe to inspect or back up.

---

## Configuration

Stored as TOML in `AppHandle::path().app_data_dir()`:

```toml
device_id = "550e8400-e29b-41d4-a716-446655440000"  # generated once, never changes
device_name = "My MacBook"
notifications_enabled = true

[backend.ntfy]
host = "https://ntfy.sh"
topic = ""   # empty until user generates or enters one
# auth_token lives in OS keychain

[crypto]
enabled = false
# passphrase lives in OS keychain
```

`AppConfig` loaded at startup into `Arc<RwLock<AppConfig>>`. Tauri commands read (shared) and write (exclusive) on settings save.

---

## Tray

- **Status line:** Connected / Disconnected / Error / Paused
- **Menu items:** Open Settings | Pause Sync (toggle) | — | Quit
- **Pause Sync:** session-only; always resumes on next launch
- **Notifications:** via `NotificationBatcher` (collapsed, 3s window)

---

## Settings UI

Single Svelte page, three sections. One "Save" button per section.

| Component | Fields |
|---|---|
| `GeneralSettings.svelte` | Device name, Launch at login toggle, Show notifications toggle |
| `BackendSettings.svelte` | ntfy host, Topic + Generate button, Bearer token (password input), Connection status indicator, Test Connection button |
| `EncryptionSettings.svelte` | Enable toggle, Passphrase + Confirm (shown when enabled), keychain note |

**First-run onboarding:** Settings window opens automatically. Dismissible banner: "Welcome to ClipSHIFT — set your topic to get started." No separate wizard.

**Save behaviour:**
- Writes config to disk, updates `Arc<RwLock<AppConfig>>`, writes secrets to keychain
- Aborts + respawns `SseTask` if backend settings changed
- On config write failure: Settings window stays open, inline error shown; closeable via X or Cancel

---

## Error Handling

All errors use `thiserror`-derived types. No `unwrap()` or `expect()` in production paths. Tauri command boundary uses `Result<T, String>`.

| Scenario | Behaviour |
|---|---|
| Publish fails | Tray → Error, log internally, drop event |
| SSE disconnect | Tray → Disconnected, exponential backoff retry |
| Decrypt fails | Log, skip clipboard write, notification: "Clipboard sync failed — check your passphrase" |
| Config write fails | Settings window stays open, inline error; closeable via X or Cancel |
| Keychain unavailable | Inline error in Settings UI, disable affected feature |
| Content >4KB | Drop silently, tray stays Connected |

---

## Testing Strategy

- **Unit tests:** `DedupGuard`, `BoundedSet`, `NotificationBatcher`, crypto round-trip, topic validation, `MessageEnvelope` serde. Pure Rust, no Tauri runtime.
- **Integration tests:** `NtfyBackend` publish + subscribe against a local ntfy instance (Docker). Verifies full SSE parse path.
- **Tauri commands:** thin wrappers only; logic lives in testable pure functions.

---

## MVP Scope

**In:**
- Text clipboard sync only
- ntfy backend (public ntfy.sh + self-hosted)
- Optional XChaCha20-Poly1305 encryption
- 4KB content size limit
- System tray, no default window
- First-run onboarding Settings window
- Collapsed tray notifications on receive
- Launch at login
- macOS + Windows + Linux

**Out (future):**
- Image, HTML, file clipboard types
- Additional backends (MQTT, WebSocket relay)
- Content >4KB
- iOS/Android companion apps
- Public-key crypto (X25519 key exchange)
- Clipboard history UI
- AppIndicator fallback for older Linux GNOME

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
tokio-util = "0.7"
reqwest = { version = "0", features = ["json", "stream"] }
uuid = { version = "1", features = ["v4"] }
chacha20poly1305 = "0.10"
argon2 = "0.5"
base64 = "0.22"
rand = "0.8"
toml = "0.8"
async-trait = "0.1"
thiserror = "1"
```
