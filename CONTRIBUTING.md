# Contributing to Egg Basket

Thank you for helping improve **Egg Basket** by **Eggman Studios**.

## Prerequisites

- **Rust** (stable toolchain via `rustup`)
- **Node.js** 20+ and `npm`
- **Tauri v2 system dependencies** for your OS:
  - **Linux (Debian/Ubuntu)**: `libwebkit2gtk-4.1-dev`, `libappindicator3-dev`, `librsvg2-dev`, `patchelf`, `libxkbcommon-dev`, `libx11-dev`
  - **macOS**: Xcode Command Line Tools
  - **Windows**: WebView2 Runtime and MSVC Build Tools
- **Optional OCR runtime**: `tesseract` CLI binary in `PATH`

## Development Workflow

```bash
npm install
npm run tauri dev
```

## Architecture

- **Frontend (`src/`, `index.html`)**: Lightweight vanilla TypeScript + CSS spotlight overlay using native `<dialog>` and Tauri IPC (`@tauri-apps/api`).
- **Backend (`src-tauri/src/`)**:
  - `lib.rs` — App bootstrap, system tray menu, autostart plugin, global shortcut registration, and window lifecycle.
  - `clipboard.rs` — Background clipboard watcher (`arboard`), HTML-to-plain stripping, PNG encoding, and OS paste simulation (`enigo`).
  - `db.rs` — Local SQLite persistence (`rusqlite`), fuzzy ranking, pinning, configurable retention, secret TTL purging, and JSON backup import/export.
  - `secrets.rs` — Regex guardrails for AWS keys, JWTs, GitHub tokens, private keys, API tokens, and `.env` lines.
  - `ocr.rs` — Local `tesseract` CLI bridge for image-to-text extraction.
  - `commands.rs` — Tauri IPC commands and runtime state synchronization.

## Code Style & Checks

- Keep modules focused and avoid inline comments inside source files.
- Keep TypeScript strict (`npm run typecheck` must pass with zero errors).
- Run all verification checks before opening a pull request:

```bash
npm run typecheck
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets
```

## Pull Request Process

1. Fork the repository and create a branch from `main`.
2. Make focused changes with unit tests for any new Rust logic in `db.rs`, `secrets.rs`, `clipboard.rs`, or `ocr.rs`.
3. Ensure all checks pass locally.
4. Open a pull request describing the change and platforms tested.
