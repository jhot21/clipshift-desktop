# ClipSHIFT Desktop — Claude Instructions

## Project Overview

ClipSHIFT Desktop is a Tauri 2 app (Rust backend + SvelteKit frontend) that syncs clipboard content across devices via ntfy.sh with optional XChaCha20-Poly1305 end-to-end encryption. It runs as a tray-only app (no Dock icon on macOS).

## Commands

All commands use [Taskfile](https://taskfile.dev). Run `task <name>` from the repo root.

| Command | Description |
|---------|-------------|
| `task install` | Install npm dependencies |
| `task dev` | Start Tauri dev server (Vite on :1420 + Rust hot-reload) |
| `task build` | Production build |
| `task test` | Run Rust unit tests (`cargo test` in src-tauri/) |
| `task test:integration` | Run all tests including `#[ignore]` |
| `task lint` | Clippy with `-D warnings` |
| `task fmt` | Auto-format Rust code |
| `task fmt:check` | Check formatting without modifying |
| `task check` | Svelte/TypeScript type check |
| `task ci` | Full CI: fmt:check → lint → check → test |
| `task clean` | Remove Rust build artifacts |

**CI must pass before merging.** Always run `task ci` after making changes.

## Architecture

```
src-tauri/src/
├── lib.rs              # App init, plugin setup, spawns clipboard/SSE tasks, theme polling
├── main.rs             # Tauri entry (minimal)
├── commands/mod.rs     # Tauri IPC commands (get_config, save_*, test_connection, toggle_pause)
├── config/mod.rs       # AppConfig TOML persistence (~/.config/me.jhot.clipshift/config.toml)
├── types.rs            # ClipEvent, InboundMessage, OutboundMessage, SyncStatus
├── error.rs            # AppError, CryptoError
├── clipboard/          # 500ms polling loop via tauri-plugin-clipboard-manager
├── sync/               # SyncEngine: central orchestrator (tokio::select! loop + dedup + notifications)
├── backend/ntfy/       # NtfyBackend: HTTP publish + SSE subscribe, JSON stream parsing
├── crypto/mod.rs       # XChaCha20-Poly1305 + Argon2id KDF (passphrase stored in OS keychain)
├── tray/mod.rs         # Tray icon, menu, dark/light theme detection, settings window
└── sse_task.rs         # Reconnection loop with exponential backoff (1s–60s)

src/
├── routes/+page.svelte # Settings page (loads config, renders 3 sections)
└── lib/components/     # GeneralSettings, BackendSettings, EncryptionSettings
```

**Data flow:**
- **Publish**: clipboard change → `SyncEngine` → encrypt (optional) → `NtfyBackend::publish`
- **Subscribe**: SSE stream → `SseTask` → `SyncEngine` → dedup check → decrypt (optional) → write clipboard

## Key Design Decisions

- **Clipboard polling at 500ms**: `tauri-plugin-clipboard-manager` lacks an event API.
- **Deduplication**: `DedupGuard` (BoundedSet) tracks sent ntfy message IDs to prevent sync loops.
- **Single settings window**: hidden (not closed) on dismiss; reopened on tray menu click.
- **macOS activation policy**: `Accessory` (no Dock icon) by default; switches to `Regular` when settings open.
- **Tray icon**: dark/light theme polling every 2s via `dark-light` crate (D-Bus on Linux can block ~25ms).
- **Notifications**: 3-second debounce batching to avoid spam.

## Code Style

- Rust: follow existing patterns, no `unwrap()` in non-test code, use `AppError` for error propagation.
- Svelte: TypeScript strict mode, no SSR (`ssr = false` in layout).
- No `#[allow(clippy::...)]` suppressions without a comment explaining why.
- Keep async tasks in `tokio::spawn`; communicate via channels (`tokio::sync::mpsc`/`watch`).

## File Exclusions

- Do **not** commit `docs/superpowers/specs/` or `docs/superpowers/plans/`.
- Do **not** commit `src-tauri/target/` (already in .gitignore).

## Tool Versions (managed by mise)

- Rust: stable 1.x
- Node.js: LTS
- Tauri CLI: latest (`@tauri-apps/cli`)
- Vite: latest
