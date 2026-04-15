# ClipSHIFT Desktop

Cross-device clipboard sync via [ntfy.sh](https://ntfy.sh), with optional end-to-end encryption. Runs silently in the system tray.

## Features

- **Automatic clipboard sync** — copies on one device appear on all others within seconds
- **End-to-end encryption** — XChaCha20-Poly1305 + Argon2id; passphrase stored in OS keychain
- **Self-hostable backend** — works with any ntfy-compatible server, not just ntfy.sh
- **Bearer token auth** — for private ntfy topics
- **Sync loop prevention** — deduplicates messages so your own copies don't bounce back
- **Tray notifications** — notifies when clipboard arrives from another device (with batching)
- **Launch at login** — optional autostart via LaunchAgent (macOS), systemd (Linux), registry (Windows)
- **Adaptive tray icon** — follows system light/dark theme

## Requirements

- macOS, Linux, or Windows
- An [ntfy.sh](https://ntfy.sh) account (free) or a self-hosted ntfy server
- [mise](https://mise.jdx.dev) (recommended for managing tool versions)

## Installation

Download the latest release for your platform from the [Releases](../../releases) page.

**macOS:** Open the `.dmg`, drag ClipSHIFT to Applications.
**Linux:** Install the `.deb` or `.AppImage`.
**Windows:** Run the `.msi` installer.

## Setup

1. Launch ClipSHIFT. A tray icon appears — no Dock/taskbar window opens.
2. Click the tray icon → **Settings**.
3. Under **Backend**, enter your ntfy host (default: `https://ntfy.sh`) and a topic name.
   - Use **Generate Topic** for a random UUID-based topic.
   - Optionally add a bearer token for private topics.
4. (Optional) Under **Encryption**, enable E2E encryption and set a passphrase. Use the same passphrase on all devices.
5. Click **Save** in each section.
6. Repeat on your other devices using the **same topic** (and passphrase if encrypting).

## Development

### Prerequisites

### System dependencies

`libheif` is required for HEIC/HEIF image support:

| Platform | Command |
|----------|---------|
| macOS | `brew install libheif` |
| Ubuntu/Debian | `sudo apt-get install libheif-dev` |
| Arch Linux | `sudo pacman -S libheif` |
| Windows | `vcpkg install libheif:x64-windows` |

`mise install` and `task install` do **not** install system libraries — run the above before `task dev` or `task build`.

Install [mise](https://mise.jdx.dev), then from the repo root:

```sh
mise install        # installs Rust, Node.js, Tauri CLI, Vite
task install        # installs npm dependencies
```

### Running

```sh
task dev            # Tauri dev server with live reload
```

### Testing & CI

```sh
task test           # Rust unit tests
task ci             # fmt check + Clippy + Svelte typecheck + tests
```

### Building

```sh
task build          # production binary + installer
```

## Project Structure

```
src-tauri/src/      # Rust backend
  lib.rs            # App init, task spawning
  commands/         # Tauri IPC commands
  config/           # TOML config persistence
  sync/             # SyncEngine: orchestrates publish/subscribe
  backend/ntfy/     # ntfy HTTP publish + SSE subscribe
  crypto/           # XChaCha20-Poly1305 + Argon2id
  clipboard/        # 500ms clipboard polling
  tray/             # Tray icon & settings window
  sse_task.rs       # SSE reconnect with exponential backoff

src/                # SvelteKit frontend (settings UI only)
  routes/           # +page.svelte (settings page)
  lib/components/   # GeneralSettings, BackendSettings, EncryptionSettings
```

## Configuration

Runtime config is stored at:

| Platform | Path |
|----------|------|
| macOS | `~/Library/Application Support/me.jhot.clipshift/config.toml` |
| Linux | `~/.local/share/me.jhot.clipshift/config.toml` |
| Windows | `%APPDATA%\me.jhot.clipshift\config.toml` |

Logs are written to:

| Platform | Path |
|----------|------|
| macOS | `~/Library/Logs/me.jhot.clipshift/clipshift-desktop.log` |
| Linux | `~/.local/share/me.jhot.clipshift/logs/` |
| Windows | `%APPDATA%\me.jhot.clipshift\logs\` |

## Tech Stack

- **[Tauri 2](https://tauri.app)** — desktop shell
- **Rust** — backend logic, async via Tokio
- **SvelteKit 5 + Vite 6** — settings UI
- **[ntfy.sh](https://ntfy.sh)** — pub/sub backend (SSE)
- **XChaCha20-Poly1305 + Argon2id** — optional E2E encryption

## License

MIT
