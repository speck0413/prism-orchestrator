# PRISM — Build & Run Guide

Concise commands for building and running the PRISM Rust CLI (`prism`) and Tauri v2 Desktop Shell (`prism-desktop`).

## Prerequisites

- Rust toolchain (`cargo`, `rustc` 1.75+)
- Node.js 20+ and `npm`
- Linux desktop deps for Tauri v2 (`libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`)

## 1. CLI (`prism`)

```bash
# Build debug CLI binary
cargo build --bin prism

# Build optimized release CLI binary
cargo build --release --bin prism

# Common CLI commands
cargo run --bin prism -- init
cargo run --bin prism -- dag validate .prism/tickets-dag.json
cargo run --bin prism -- status
cargo run --bin prism -- models list --refresh
cargo run --bin prism -- models check fast
cargo run --bin prism -- run --max-parallel 2
```

## 2. Desktop Shell — Development Mode (`desktop:dev`)

Runs Vite (`http://127.0.0.1:1420`) with live HMR and launches `prism-desktop` with `--no-default-features` so Tauri loads `devUrl`:

```bash
npm install
npm run desktop:dev
```

## 3. Desktop Shell — Release / Standalone Build (`desktop:build`)

Builds the Vite frontend into `dist/` (embedded by `src-tauri/Cargo.toml`'s default `custom-protocol` feature from `frontendDist = "../dist"`) and compiles the release `prism-desktop` binary:

```bash
npm run desktop:build
# Or build and run immediately:
npm run build && cargo run --release --bin prism-desktop
```

### Linux WebKitGTK Rendering Note

`prism-desktop` automatically sets `WEBKIT_DISABLE_DMABUF_RENDERER=1` and `GIO_USE_VFS=local` on Linux when unset to prevent blank/white WebKitGTK windows and GVFS D-Bus startup stalls. You can explicitly override either at launch if needed:

```bash
WEBKIT_DISABLE_DMABUF_RENDERER=0 cargo run --release --bin prism-desktop
```

## Releases

Release binaries for Linux, Windows and macOS (Apple silicon) are built by GitHub Actions; see [RELEASING.md](RELEASING.md). The desktop bundler needs the icons in `src-tauri/icons/` (`.ico` for Windows, `.icns` for macOS); regenerate them from a 1024px PNG with `cargo tauri icon`.

## 4. Verification & Test Suite

```bash
cargo test
cargo clippy --all-targets -- -D warnings
npm run build
npx playwright test
```

### Real-app responsiveness check (Linux)

Drives the release `prism-desktop` through `tauri-driver` on Xvfb + `dbus-run-session` (with
`WEBKIT_DISABLE_DMABUF_RENDERER=1`), creates a project and starts a run on a stub harness while a
slow git hook and a slow prerequisite check make both take seconds, and fails if the window stops
answering for more than 250 ms:

```bash
npm run build && cargo build --release --bin prism-desktop --bin prism
python3 scripts/uat/responsiveness_smoke.py            # --limit-ms, --hook-secs, --keep
```

