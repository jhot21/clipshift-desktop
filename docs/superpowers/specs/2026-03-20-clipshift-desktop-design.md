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
┌──────────────────────────────────────────────────────────────┐
│  Tauri Runtime                                               │
│                                                              │
│  ┌──────────────┐   ClipEvent   ┌───────────────────────┐   │
│  │ ClipboardTask│──────────────►│                       │   │
│  └──────────────┘               │      SyncEngine       │   │
│                                 │                       │   │
│  ┌──────────────┐   MsgEvent    │  - DedupGuard         │   │
│  │   SseTask    │──────────────►│  - AppConfig (shared) │   │
│  │              │               │  - TrayHandle         │   │
│  │  status_tx ──┼───────────────┼──► watch<SyncStatus>  │   │
│  └──────────────┘               └───────────────────────┘   │
│                                          │                   │
│  ┌───────────────┐◄────AppState──────────┘                   │
│  │ Tauri Commands│                                           │
│  └───────────────┘                                           │
└──────────────────────────────────────────────────────────────┘
```

- **ClipboardTask** — listens to clipboard change events, sends `ClipEvent` to SyncEngine
- **SseTask** — maintains SSE connection to ntfy, sends `MsgEvent` to SyncEngine; owns its own reconnection loop; signals status via `watch::Sender<SyncStatus>`
- **SyncEngine** — single `select!` loop processing both channels; owns `DedupGuard` exclusively; watches `SyncStatus` from SseTask
- **Tauri commands** — read/write `AppConfig` via `Arc<RwLock<AppConfig>>`; thin wrappers over logic in testable pure functions
- **AppState** — holds `Arc<RwLock<AppConfig>>`, `Mutex<Option<AbortHandle>>` for SseTask, and the `watch::Sender<SyncStatus>`

---

## Startup Sequence

1. Load `AppConfig` from disk; if absent → first run
2. First run: generate `device_id` (UUIDv4), write config with defaults, open Settings window with welcome banner; otherwise tray-only
3. Create a `CancellationToken` for clean shutdown
4. Spawn `ClipboardTask`, `SseTask`, and `SyncEngine::run()` as tokio tasks, all sharing the cancellation token
5. If no topic is configured, `SseTask` skips the SSE connection and waits until a forced reconnect (triggered by settings save with a valid topic)

---

## Core Data Types

### ClipEvent

Internal message from `ClipboardTask` to `SyncEngine`. Defined as an enum for forward compatibility — adding a variant here is the only change required in `ClipboardTask`. Marked `#[non_exhaustive]` so that match arms in `SyncEngine` will fail to compile when a new variant is added, forcing the implementor to handle it:

```rust
#[non_exhaustive]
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

Internal message from `SseTask` to `SyncEngine`. `SseTask` does **not** deserialize or decrypt the envelope — it passes the raw ntfy `"message"` string through. Deserialization and decryption happen in `SyncEngine::handle_msg`, which has access to the passphrase via the keyring:

```rust
struct MsgEvent {
    id: String,              // ntfy message ID (from SSE id: field)
    device_name: String,     // sender's device_name (from ntfy title field, for notifications only)
    raw_message: String,     // raw ntfy "message" field — JSON envelope or base64-encrypted blob
    encrypted: bool,         // true if "encrypted" tag is present in the SSE event tags
}
```

### MessageEnvelope

The Rust struct representing the structured payload ClipSHIFT devices exchange:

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

**Wire format:** The entire `MessageEnvelope` is serialized to JSON, then placed as a string in the ntfy publish body's `"message"` field. When encryption is enabled, the serialized JSON is encrypted and base64-encoded before being placed in that field. The ntfy `title` field carries `device_name` separately for dedup fallback without requiring envelope deserialization.

### BoundedSet

A set with a fixed capacity that evicts the oldest entry when full. Not in `std` — implement as a `VecDeque<T>` + `HashSet<T>` pair:

```rust
struct BoundedSet<T> {
    queue: VecDeque<T>,   // ordered for eviction
    set: HashSet<T>,      // O(1) lookup
    capacity: usize,
}

impl<T: Eq + Hash + Clone> BoundedSet<T> {
    fn insert(&mut self, value: T) {
        if self.set.contains(&value) { return; }
        if self.queue.len() == self.capacity {
            if let Some(oldest) = self.queue.pop_front() {
                self.set.remove(&oldest);
            }
        }
        self.queue.push_back(value.clone());
        self.set.insert(value);
    }

    fn contains(&self, value: &T) -> bool {
        self.set.contains(value)
    }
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
        self.sent_ids.contains(&ntfy_id.to_string())    // primary: ntfy message ID
        || envelope_device_id == our_device_id          // fallback: device UUID
    }

    pub fn record_sent(&mut self, id: String) {
        self.sent_ids.insert(id);
    }
}
```

**Dedup race note:** ntfy may echo a published message back via SSE before the `POST` response has been received (i.e., before `record_sent` is called). In that case the primary check (ntfy message ID) misses, but the device UUID fallback catches it. The fallback is therefore load-bearing on every publish and must not be removed.

### SyncStatus

Drives tray status line. `SseTask` writes `Connected`/`Disconnected` via a `watch::Sender<SyncStatus>` in `AppState`. `SyncEngine` updates the tray directly via `TrayHandle` for `Error` and `Paused` — these do not travel through the watch channel. `PartialEq` is required by `watch::Sender` for change detection on the `Connected`/`Disconnected` variants; `Error` and `Paused` never enter the watch channel but derive it for completeness:

```rust
#[derive(Clone, PartialEq, Debug)]
enum SyncStatus {
    Connected,
    Disconnected,  // SSE lost, retrying — written by SseTask via watch::Sender
    Error(String), // publish failed — written by SyncEngine directly to TrayHandle
    Paused,        // session-only — written by SyncEngine directly to TrayHandle
}
```

---

## SyncEngine

```rust
struct SyncEngine {
    clip_rx: mpsc::Receiver<ClipEvent>,
    msg_rx: mpsc::Receiver<MsgEvent>,
    status_rx: watch::Receiver<SyncStatus>,   // from SseTask
    shutdown: CancellationToken,
    dedup: DedupGuard,
    config: Arc<RwLock<AppConfig>>,
    backend: Arc<dyn SyncBackend>,
    tray: TrayHandle,
    notification_batcher: NotificationBatcher,
    paused: bool,
}

impl SyncEngine {
    async fn run(mut self) {
        loop {
            select! {
                _ = self.shutdown.cancelled() => break,
                Some(event) = self.clip_rx.recv() => self.handle_clip(event).await,
                Some(event) = self.msg_rx.recv() => self.handle_msg(event).await,
                Ok(()) = self.status_rx.changed() => {
                    self.tray.set_status(self.status_rx.borrow().clone());
                }
            }
        }
    }
}
```

When `clip_rx` or `msg_rx` returns `None` (sender dropped), the `select!` arm is disabled. Shutdown is driven by `CancellationToken` cancellation, not channel closure.

### Publish Path (`handle_clip`)

1. If `self.paused` → drop event
2. Size-check via `content.byte_len()` → if >4096 bytes, drop silently, tray stays `Connected`
3. Read config (shared read lock)
4. Build `MessageEnvelope`
5. Serialize `MessageEnvelope` to a JSON string (`raw_message`)
6. If encryption enabled: encrypt `raw_message` bytes → base64-encode → use as the `"message"` field in the ntfy payload, add `"encrypted"` tag. Otherwise place `raw_message` directly in the `"message"` field.
7. Call `backend.publish(ntfy_payload)` — the backend receives an already-serialized (and optionally encrypted) string payload, not a `MessageEnvelope`. See Backend Trait for the updated signature.
   - Error → update tray to `Error`, log, return
   - Success → `dedup.record_sent(returned_id)`, update tray to `Connected`

### Subscribe Path (`handle_msg`)

1. If `msg.encrypted`: base64-decode and decrypt `msg.raw_message` using passphrase from keyring → deserialize `MessageEnvelope`. If not encrypted: deserialize `msg.raw_message` as JSON `MessageEnvelope` directly.
   - Decrypt/deserialize failure → log, skip, show notification: "Clipboard sync failed — check your passphrase". Note: this early return happens before the dedup check, so a wrong-passphrase message from the local device will produce this notification rather than being silently dropped — this is acceptable behavior.
2. Call `dedup.is_own_message(&msg.id, &envelope.device_id, &our_device_id)` → skip if true
3. Write `envelope.content` to local clipboard
4. Feed `NotificationBatcher` with `msg.device_name`

---

## Notification Batcher

Collapses rapid arrivals to avoid notification spam. Concrete algorithm:

1. On first arrival, record the sender name and start a 3-second timer (spawned `JoinHandle`)
2. If additional arrivals occur before the timer fires: increment a counter, restart the timer (cancel old `JoinHandle`, spawn new one)
3. When the timer fires:
   - Count == 1 → emit "Clipboard received from \<device_name\>"
   - Count > 1 → emit "\<N\> clipboard items received"
4. Reset counter and `JoinHandle` to `None`

The batcher holds `tokio::sync::Mutex<BatcherState>` (not `std::sync::Mutex`) because the timer callback runs in a spawned tokio task and must not block the async runtime.

---

## SSE Task

`SseTask` runs independently and owns all reconnection logic. `SyncEngine` is not involved in reconnection.

**`SyncBackend::subscribe`** makes a single connection attempt and streams events until disconnected or an error occurs. It does not reconnect internally — `SseTask` calls it in a retry loop:

```rust
// Pseudocode for SseTask::run()
loop {
    select! {
        _ = shutdown.cancelled() => break,
        result = backend.subscribe(msg_tx.clone()) => {
            // subscribe() returned — connection lost
            status_tx.send(SyncStatus::Disconnected).ok();
            backoff.wait().await;  // exponential: 1s → 2s → … → 60s
        }
    }
}
```

On each successful SSE event received inside `subscribe()`, the backoff duration resets and `status_tx.send(SyncStatus::Connected)` is sent.

**Bearer token on subscribe:** The same `Authorization: Bearer <token>` header used for publish is applied to the `GET /{topic}/sse` request.

**Forced reconnect:** `AppState` holds `Mutex<Option<AbortHandle>>` for the `SseTask` tokio task. When settings are saved with changed backend config, the Tauri command aborts the old task and spawns a new `SseTask` that reads fresh config from `Arc<RwLock<AppConfig>>`. The new task shares the same `msg_tx` sender, so `SyncEngine` is unaffected.

**No topic configured:** On startup (or after forced reconnect) with an empty topic, `SseTask` sends `SyncStatus::Disconnected` and exits immediately without attempting a connection. A new `SseTask` is spawned when the user saves a valid topic.

---

## Backend Trait

Encryption and serialization of the envelope are done by `SyncEngine` before calling `publish`. The backend receives a fully-prepared payload string and metadata — it is not responsible for serialization or encryption:

```rust
struct NtfyPublishPayload {
    topic: String,
    title: String,          // device_name
    message: String,        // pre-serialized JSON envelope, or base64-encrypted blob
    tags: Vec<String>,      // e.g. ["text"] or ["text", "encrypted"]
    priority: u8,
}

#[async_trait]
pub trait SyncBackend: Send + Sync {
    /// Make one publish attempt. Returns the ntfy message ID on success.
    async fn publish(&self, payload: &NtfyPublishPayload) -> Result<String>;

    /// Open one SSE connection and stream events to `tx` until disconnected.
    /// Returns when the connection is lost or an unrecoverable error occurs.
    /// Does NOT reconnect — the caller (SseTask) owns the retry loop.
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
  "message": "<JSON-serialized MessageEnvelope, or base64-encrypted blob>",
  "tags": ["text"],
  "priority": 3
}
```

- Tags: `["text"]` normally, `["text", "encrypted"]` when encryption enabled
- Auth: `Authorization: Bearer <token>` if token set (loaded from keychain)
- Response JSON `id` field → passed back to caller, stored in `DedupGuard`

### ntfy Subscribe

`GET https://{host}/{topic}/sse` with `Authorization: Bearer <token>` if token set.

Persistent streaming response. Parse SSE lines:
```
event: message
id: abc123
data: {"title":"MacBook","message":"{...}","tags":["text"]}
```

Extract `id:` line → `MsgEvent.id`. Parse `data:` JSON → `title` field → `MsgEvent.device_name`, `message` field → `MsgEvent.raw_message` (passed through as-is, no deserialization), `tags` array → set `MsgEvent.encrypted = tags.contains("encrypted")`. Send to `msg_tx`. Deserialization and decryption happen in `SyncEngine`.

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

**Key derivation:** Fresh 16-byte salt per encrypt call. Argon2id params: `m=65536` (64 MiB), `t=3`, `p=1` (OWASP interactive profile, ~200ms on modern hardware).

**Passphrase encoding:** The passphrase string is NFKC-normalized and then encoded as UTF-8 bytes before being passed to Argon2id. This ensures consistent key derivation across operating systems regardless of how the OS input method encodes non-ASCII characters. Normalization is performed at the point of use (encrypt/decrypt), not at storage time.

**Encrypt path** (input: pre-serialized JSON bytes from `handle_clip` step 5):
1. NFKC-normalize passphrase → UTF-8 bytes
2. Generate random salt (16 bytes) and nonce (24 bytes)
3. Derive 32-byte key: `Argon2id(passphrase_bytes, salt, m=65536, t=3, p=1)`
4. Encrypt the JSON bytes with XChaCha20-Poly1305
5. Prepend `version(1) || salt || nonce` → base64-encode → return as the `"message"` string

`encrypt()` takes `&[u8]` (pre-serialized JSON) and returns a `String`. Serialization of `MessageEnvelope` is the caller's responsibility (done in `handle_clip` step 5, before calling encrypt).

**Decrypt path:**
1. base64-decode the `"message"` field
2. Extract: version = `bytes[0]`, salt = `bytes[1..17]` (16 bytes), nonce = `bytes[17..41]` (24 bytes), ciphertext = `bytes[41..]`
3. NFKC-normalize passphrase → UTF-8 bytes
4. Re-derive key from passphrase bytes + extracted salt
5. Decrypt → deserialize `MessageEnvelope` JSON
6. Unknown version byte → return typed `CryptoError::UnknownVersion`, not panic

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

Stored as TOML in `AppHandle::path().app_data_dir()`. No config schema version field in MVP — unknown keys are ignored on load (serde `deny_unknown_fields` is not used). Schema versioning is deferred to a future release.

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
- **Pause Sync:** session-only; `SyncEngine.paused` bool; always `false` on next launch
- **Notifications:** via `NotificationBatcher` (collapsed, 3s debounce window)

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
| SSE disconnect | Tray → Disconnected (via status_rx), exponential backoff retry in SseTask |
| Decrypt fails | Log, skip clipboard write, notification: "Clipboard sync failed — check your passphrase" |
| Config write fails | Settings window stays open, inline error; closeable via X or Cancel |
| Keychain unavailable | Inline error in Settings UI, disable affected feature |
| Content >4096 bytes | Drop silently, tray stays Connected |
| Paused | ClipEvent dropped in SyncEngine, no tray change |

---

## Testing Strategy

- **Unit tests:** `DedupGuard`, `BoundedSet`, `NotificationBatcher`, crypto round-trip (including cross-platform passphrase normalization), topic validation, `MessageEnvelope` serde. Pure Rust, no Tauri runtime.
- **Integration tests:** `NtfyBackend` publish + subscribe against a local ntfy instance (Docker). Verifies full SSE parse path and auth header on both publish and subscribe.
- **Tauri commands:** thin wrappers only; logic lives in testable pure functions.

---

## MVP Scope

**In:**
- Text clipboard sync only
- ntfy backend (public ntfy.sh + self-hosted)
- Optional XChaCha20-Poly1305 encryption
- 4096-byte content size limit
- System tray, no default window
- First-run onboarding Settings window
- Collapsed tray notifications on receive
- Launch at login
- macOS + Windows + Linux

**Out (future):**
- Image, HTML, file clipboard types
- Additional backends (MQTT, WebSocket relay)
- Content >4096 bytes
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
tokio-util = "0.7"          # CancellationToken for clean shutdown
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
```
