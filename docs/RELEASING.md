# Releasing PRISM

Releases are built by GitHub Actions (`.github/workflows/release.yml`) when a version tag is pushed. CI for every push and pull request to `main` lives in `.github/workflows/ci.yml`.

## Cut a release

1. Bump the version in `Cargo.toml` (`[package] version`) and `src-tauri/tauri.conf.json` (`version`; also `src-tauri/Cargo.toml` and `package.json` to keep them aligned). The release job fails if the tag does not equal the first two.
2. Optionally add a `## [X.Y.Z]` section to `CHANGELOG.md`; it is used as the release notes if present.
3. Commit, then create an **annotated** tag and push it:

   ```bash
   git tag -a vX.Y.Z -m "PRISM X.Y.Z: one-paragraph summary of the release"
   git push origin vX.Y.Z
   ```

   Release notes come from the `CHANGELOG.md` section for that version, else the tag annotation, else a one-line fallback. A version containing `-` (for example `1.0.0-rc.1`) is marked as a pre-release.

## What gets built

| Runner | CLI (`prism`, portable single binary) | Desktop (`prism-desktop`) |
| --- | --- | --- |
| `ubuntu-22.04` (x86_64) | `prism-<v>-linux-x86_64.tar.gz`, fully static `x86_64-unknown-linux-musl` | `.AppImage` (portable), `-linux-x86_64.tar.gz` (portable: `prism-desktop` + `prism` + README), `.deb` (system install) |
| `windows-2022` (x86_64) | `prism-<v>-windows-x86_64.zip` (`prism.exe`) | `prism-desktop-<v>-windows-x86_64-user-setup.exe` / `prism-desktop-<v>-windows-x86_64-allusers-setup.exe` (NSIS installer, per-user or all-users), `prism-desktop-<v>-windows-x86_64-portable.zip` (`prism-desktop.exe`, `prism.exe`, `README.txt`) |
| `macos-15` (arm64) | `prism-<v>-macos-arm64.tar.gz` | `prism-desktop-<v>-macos-arm64.dmg`, `prism-desktop-<v>-macos-arm64.app.zip` (portable `.app`, made with `ditto -c -k --keepParent`) |

## Per-user vs system-wide

- **Windows installers**: two NSIS installers are built from the same binaries. `…-user-setup.exe` installs for the current user under `%LOCALAPPDATA%` and never asks for administrator rights (`installMode: "currentUser"`, the value in `src-tauri/tauri.conf.json`). `…-allusers-setup.exe` installs for everyone under `Program Files` and always asks for administrator rights (the release job re-bundles with `installMode: "perMachine"`). Two files instead of one installer with a choice page, because Tauri's template for `"both"` requests admin rights at start on Administrator accounts even when "just me" is picked.
- **Windows portable**: extract the zip anywhere; needs the WebView2 runtime (in Windows 10/11).
- **macOS**: drag PRISM from the `.dmg` to `/Applications` (all users) or `~/Applications` (just you); or unzip the `.app.zip` anywhere.
- **Linux**: the AppImage and the `.tar.gz` are per-user/portable (no root; the tarball needs WebKitGTK 4.1 and GTK 3 from the distro); the `.deb` is the system install.
- **CLI**: a single binary; place it in `~/bin` or `/usr/local/bin`.

The desktop app has no bundled resource files; it launches the `prism` CLI found next to its own executable (else on `PATH`), which is why the Linux and Windows portable archives include it. The macOS `.app` does not embed it, so `prism` must be on `PATH`.

Every runner builds natively (no GUI cross-compilation). The `release` job (the only job with `contents: write`) downloads all artifacts, writes `SHA256SUMS` over them with `sha256sum`, portable archives are built by `.github/scripts/package-portable.sh`. `SHA256SUMS` covers every file in the release. The notes (`.github/scripts/release-notes.sh`) list each artifact and also append the unsigned-build caveats and the checksums) and creates the release with `gh release create`.

Toolchain: Rust `1.93.1` (installed with the runners' rustup), Node 22, `@tauri-apps/cli` 2.13.0, `tauri-apps/tauri-action` v0.6.2 (used to build; it does not upload). All third-party actions are pinned to full version tags; pinning to commit SHAs is stronger and is a worthwhile follow-up.

## Test the pipeline without publishing

Run the **Release** workflow from the Actions tab (`workflow_dispatch`) on any branch. It builds everything and creates a **draft** release tagged `v<Cargo version>-dev.<run number>` (a draft is visible only to people with write access, and the tag is not created until a draft is published). Download the files, check them, then delete the draft. The workflow artifacts are also kept for 7 days.

## Checksums

`SHA256SUMS` lists the SHA-256 of each uploaded file (`sha256sum` on Linux). Users verify with `sha256sum -c SHA256SUMS`, `shasum -a 256 -c SHA256SUMS` or `Get-FileHash`. Checksums protect against corrupt downloads, and against tampering only if obtained from a trusted channel; they are not signatures.

## Unsigned binaries

Nothing is code-signed or notarized.

- **macOS**: the app is ad-hoc signed (`signingIdentity: "-"`) so it runs on Apple silicon, but Gatekeeper blocks the first launch. Right-click and Open, or `xattr -dr com.apple.quarantine /Applications/PRISM.app`. Same for the downloaded `prism` binary.
- **Windows**: SmartScreen warns ("Windows protected your PC"); More info, then Run anyway.
- **Linux**: no warning; make AppImages and the CLI executable.

Signing later needs secrets (Apple Developer ID and notarization credentials, a Windows code-signing certificate) stored as repository secrets and passed to the build step; none are used today.

## Windows and macOS behaviour

- Windows has no process groups here, so child-agent cleanup on Ctrl-C, timeout and shutdown is **best-effort**: PRISM kills each child's process tree with `taskkill /T /F`; there are no job objects. Ctrl-C/Ctrl-Break/console close are handled with `SetConsoleCtrlHandler` (declared directly, no extra crate). `prism stop` from another process is a forced `taskkill`; the stale run lock it leaves is recovered on the next start (liveness is checked with `tasklist`). File locking on Windows is create-exclusive rather than `flock`.
- macOS uses the Unix code paths unchanged.
- The Linux-only WebKitGTK environment workarounds in `src-tauri/src/main.rs` are `cfg(target_os = "linux")`.
