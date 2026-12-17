# Egg Basket

[![Release](https://img.shields.io/github/v/release/EggmanStudios5/Egg-basket?style=flat-square)](https://github.com/EggmanStudios5/Egg-basket/releases)
[![License: AGPL v3](https://img.shields.io/badge/License-AGPL_v3-blue.svg?style=flat-square)](LICENSE)
[![Tauri v2](https://img.shields.io/badge/Tauri-v2-24C8DB?style=flat-square)](https://v2.tauri.app/)
[![Rust](https://img.shields.io/badge/Rust-2021-orange?style=flat-square)](https://www.rust-lang.org/)
[![TypeScript](https://img.shields.io/badge/TypeScript-5.7-3178C6?style=flat-square)](https://www.typescriptlang.org/)
[![Platforms](https://img.shields.io/badge/Platforms-Linux%20%7C%20macOS%20%7C%20Windows-lightgrey?style=flat-square)](#installation)

**Egg Basket** by **Eggman Studios** is a fast, local-first, cross-platform desktop clipboard manager built with **Tauri v2** (modular Rust backend) and a lightweight **vanilla TypeScript + CSS** spotlight UI.

## Features

- **Desktop App & Quiet Background Mode**: Runs as a resizable native desktop window with a taskbar/dock icon and system tray menu (`Open`, `Pause Capture`, `Settings`, `Quit`). Closing or pasting minimizes Egg Basket to the taskbar while keeping clipboard capture active quietly in the background, with optional **Launch on System Startup** (`tauri-plugin-autostart`) and a customizable global shortcut (`Ctrl+Shift+V` on Linux/Windows, `Cmd+Shift+V` on macOS).
- **Fuzzy Search & Instant Filters**: Auto-focuses the fuzzy search bar on open and supports instant filtering (`All`, `Pinned`, `Text`, `HTML`, `Image`, `Secrets`).
- **Local SQLite History (`rusqlite`)**: Watches OS clipboard changes for plain text, rich HTML, and PNG/bitmap images, deduplicating consecutive entries and storing up to a configurable retention limit (default `200` unpinned items) in your OS app data directory (`egg_basket.db`).
- **Pinning & One-Keystroke Transforms**:
  - Pin important snippets (`Ctrl+P` / `Cmd+P`) so they never expire or get evicted by retention limits.
  - Press `Enter` to paste stripped plain text and dismiss the overlay, or `Shift+Enter` to paste raw HTML formatting when available.
- **Local Image OCR**: Preview image thumbnails inline and extract text locally with `tesseract` (`Ctrl+O` / `Cmd+O` to OCR & paste, `Ctrl+Shift+O` / `Cmd+Shift+O` to OCR & copy).
- **Regex Secret Guardrails**: Automatically detects AWS keys, JWTs, GitHub tokens, private keys, API tokens, and `.env` `KEY=VALUE` lines, masks them by default with a per-row reveal toggle, and auto-purges unpinned flagged items on a configurable timer (default `10` minutes).
- **Settings & JSON Portability**: Built-in settings modal for hotkey recording, retention limits, OCR toggle, secret auto-purge timer, **Export/Import Backup (JSON)**, and **Clear History**.

## Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+Shift+V` / `Cmd+Shift+V` | Restore or minimize Egg Basket globally (configurable in Settings) |
| `Up` / `Down` | Navigate clipboard entries |
| `Enter` | Paste selected item as stripped plain text and minimize to taskbar |
| `Shift+Enter` | Paste selected item with raw HTML formatting (when available) |
| `Ctrl+P` / `Cmd+P` | Pin or unpin the selected entry |
| `Ctrl+O` / `Cmd+O` | Run local OCR on selected image, copy text, and paste |
| `Ctrl+Shift+O` / `Cmd+Shift+O` | Run local OCR on selected image and copy text |
| `Ctrl+,` / `Cmd+,` | Open Settings modal |
| `Delete` / `Ctrl+Backspace` | Delete selected entry |
| `Esc` | Clear search query, or minimize to taskbar if search is empty |
| `Ctrl+Q` / `Cmd+Q` | Quit Egg Basket completely |

## Installation

Download the latest installer for your operating system from the [GitHub Releases](https://github.com/EggmanStudios5/Egg-basket/releases) page.

### Linux

- **Debian / Ubuntu (`.deb`)**:
  ```bash
  sudo dpkg -i egg-basket_*.deb
  sudo apt-get install -f
  ```
- **Universal (`.AppImage`)**:
  ```bash
  chmod +x Egg\ Basket_*.AppImage
  ./Egg\ Basket_*.AppImage
  ```
- **Optional OCR support**:
  ```bash
  sudo apt install tesseract-ocr
  ```

### macOS

1. Open the `.dmg` installer matching your Mac (`aarch64` for Apple Silicon, `x86_64` for Intel) and drag **Egg Basket** into **Applications**.
2. Grant **Accessibility** permission in **System Settings → Privacy & Security → Accessibility** so simulated paste (`Cmd+V`) works across apps.
3. **Optional OCR support**:
   ```bash
   brew install tesseract
   ```

### Windows

1. Run the `.msi` installer and follow the setup wizard.
2. **Optional OCR support**: Install Tesseract OCR (for example `winget install UB-Mannheim.TesseractOCR`) and ensure `tesseract.exe` is in your system `PATH`.

## Building from Source

### Prerequisites

- Rust stable toolchain (`rustup`)
- Node.js 20+ and `npm`
- Tauri v2 OS dependencies (WebKitGTK 4.1 + `libappindicator3` + `libxdo`/`libxkbcommon` on Linux, Xcode CLT on macOS, WebView2 + MSVC on Windows)

### Local Commands

```bash
git clone https://github.com/EggmanStudios5/Egg-basket.git
cd Egg-basket
npm install
npm run dev
```

To build a release installer locally (on Arch Linux or newer rolling distributions, pass `NO_STRIP=true` when bundling `.AppImage`):

```bash
npm run build
NO_STRIP=true npm run tauri build -- --bundles appimage
```

To publish automated `.AppImage`, `.deb`, `.dmg`, and `.msi` installers on GitHub Releases, push a `v*` tag:

```bash
git tag v0.1.0
git push origin v0.1.0
```

To run checks and tests:

```bash
npm run typecheck
npm run build:web
cargo test --manifest-path src-tauri/Cargo.toml
```

## Architecture

- `src-tauri/src/lib.rs` — Application setup, system tray menu, autostart integration, global shortcut binding, and window focus rules
- `src-tauri/src/db.rs` — SQLite persistence, fuzzy ranking, pinning, retention limits, secret TTL expiration, and JSON backup import/export
- `src-tauri/src/clipboard.rs` — Clipboard polling (`arboard`), HTML stripping, PNG encoding, pause state, and paste simulation (`enigo`)
- `src-tauri/src/secrets.rs` — Regex secret detection and UI masking helpers
- `src-tauri/src/ocr.rs` — `tesseract` CLI subprocess bridge for local image OCR
- `src-tauri/src/commands.rs` — Tauri IPC commands and native file dialogs
- `src/` — Vanilla TypeScript frontend (`main.ts`, `render.ts`, `api.ts`, `types.ts`, `styles.css`)

## License

Licensed under the [GNU Affero General Public License v3.0 (AGPL-3.0-only)](LICENSE).
