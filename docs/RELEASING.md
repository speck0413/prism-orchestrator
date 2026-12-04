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

The desktop app has no bundled resource files; it launches the `prism` CLI found next to its own executable (else on `PATH`). Release builds therefore bundle the CLI as a Tauri external binary (`externalBin` in `src-tauri/tauri.release.conf.json` and `tauri.release-allusers.conf.json`, used only by the release workflow; the workflow stages the CLI as `src-tauri/binaries/prism-<host triple>`). Tauri installs it as `prism` next to the app in the Windows installers (`prism.exe`), the `.deb` (`/usr/bin/prism`), the AppImage and the macOS `.app` (`Contents/MacOS/prism`). The portable archives ship it beside the app too.

## Bundled tools (ripgrep and universal-ctags)

Every artifact carries ripgrep and universal-ctags for `prism nav`, so nothing is installed on the user's computer. `tools/manifest.toml` pins one official build per platform (URL and SHA-256): ripgrep 16.0.0 (BurntSushi/ripgrep releases; MIT or Unlicense) and universal-ctags (Linux and macOS: universal-ctags/ctags-nightly-build 2026.12.03; Windows: universal-ctags/ctags-win32 v6.2.1; GPL-2.0-or-later, shipped as a separate program). The same file is embedded in `prism`, where Settings uses it for the "Download into PRISM's tools folder" action.

- `scripts/fetch-tools.sh <platform> <outdir> [--check]` downloads, verifies the hash (a mismatch fails the build), extracts the programs and runs them once with `--check`. The workflow calls it into `build-tools/`; CI runs it for `linux-x86_64`.
- CLI archives: `prism[.exe]`, `tools/rg`, `tools/ctags`, `tools/TOOLS.txt`, `THIRD_PARTY_LICENSES`, `LICENSE`. Portable desktop archives: the same `tools/` folder next to `prism-desktop` and `prism`.
- Desktop installers (NSIS per-user and all-users, `.deb`, AppImage, `.app`/`.dmg`): Tauri `externalBin` sidecars `prism-rg` and `prism-ctags` (staged as `src-tauri/binaries/prism-rg-<triple>`) installed next to the app and `prism`, plus `THIRD_PARTY_LICENSES` as a resource. `prism nav` looks for `<exe dir>/tools/<name>` and then `<exe dir>/prism-<name>`.
- AppImage: linuxdeploy (run by Tauri) writes `RUNPATH=$ORIGIN/../lib` into every program in `usr/bin` and does not recognise static-pie binaries as static; the patched `prism`, `prism-rg` and `prism-ctags` crash with SIGSEGV at start. `.github/scripts/appimage-restore-static.sh` (a release step right after the Tauri build) copies the staged static sidecars back into the AppDir, runs each once, and packages the AppDir again with the `linuxdeploy-plugin-appimage` Tauri used (`bundle/appimage/tools/`, else Tauri's cache); if neither exists it downloads the pinned release `1-alpha-20250213-1` and checks its SHA-256 (pinned in the script).
- GPL source: `tools/manifest.toml` pins the matching universal-ctags source archive of every bundled build (`[[tool.source]]`: GitHub archive of the nightly's commit, the official v6.2.1 tarball). The Linux job runs `scripts/fetch-tools.sh --sources out --check`, so each release carries `universal-ctags-<version>-source.tar.gz` assets next to the binaries and in `SHA256SUMS`. Rust refuses a manifest where a GPL build has no source pinned.
- Smoke tests run `rg --version` and `ctags --version` from the installed location and ask the installed `prism nav` for symbols and references in a tiny repository (it must report universal-ctags and ripgrep).
- To change a version: edit `version`, `url`, `sha256` and `member` of that build in `tools/manifest.toml` (and the licence notice in `THIRD_PARTY_LICENSES`), run `scripts/fetch-tools.sh <platform> /tmp/x --check` for each platform you can.

Every runner builds natively (no GUI cross-compilation). The `release` job (the only job with `contents: write`) downloads all artifacts, writes `SHA256SUMS` over them with `sha256sum`, portable archives are built by `.github/scripts/package-portable.sh`. `SHA256SUMS` covers every file in the release. The notes (`.github/scripts/release-notes.sh`) list each artifact and also append the unsigned-build caveats and the checksums) and creates the release with `gh release create`.

Toolchain: Rust `1.100.0` (installed with the runners' rustup), Node 22, `@tauri-apps/cli` 2.13.0, `tauri-apps/tauri-action` v0.6.2 (used to build; it does not upload). All third-party actions are pinned to full version tags; pinning to commit SHAs is stronger and is a worthwhile follow-up.

## Install smoke tests

Each OS job builds and then tests on the same machine, after packaging and before upload. The step uses only the files in `out/` (what users download), never the build tree, writes a PASS/FAIL table to the job summary and fails the job on any failure. Scripts: `.github/scripts/smoke-linux.sh`, `smoke-macos.sh`, `smoke-windows.ps1` (shared helpers in `smoke-lib.sh`).

- **Linux** (`ubuntu-22.04`): CLI tarball (`--help`, `init` in a fresh repo must fail cleanly, `scaffold list`, static link); portable tarball and AppImage (`--appimage-extract-and-run`) launched under `xvfb-run` + `dbus-run-session` with `WEBKIT_DISABLE_DMABUF_RENDERER=1`, pass if the app is still running after 10 s with no panic on stderr; `.deb` installed with apt (binary, `prism` CLI and `.desktop` entry present), launched, then removed and checked.
- **Windows** (`windows-2022`): CLI zip; portable zip (`prism.exe --help`, launch); per-user setup (`/S`: `%LOCALAPPDATA%`, `HKCU` uninstall key `local.prism.desktop`, Start-menu shortcut, installed `prism.exe`, launch, silent uninstall, removal checks); all-users setup (same under `Program Files` and `HKLM`).
- **macOS** (`macos-15`): CLI tarball; `.dmg` (attach, copy to a temp Applications folder, strip quarantine, launch the executable inside the `.app`, detach); `.app.zip` (`ditto -x -k`, launch).

Not proven: the Windows UAC prompt (runners are elevated), the macOS Gatekeeper first-launch dialog (quarantine is stripped, as a user does after Right-click > Open), SmartScreen, and real GPU rendering (Linux runs software-rendered under Xvfb; a launch that stays alive shows the process and webview start, not that the UI looks right). The Linux job also has the `-dev` packages installed, so a missing runtime dependency of the portable tarball or AppImage would not show; the `.deb` resolves its own dependencies through apt.

To run the Linux script by hand against a directory of artifacts: `VERSION=x ARCH=x86_64 OUT_DIR=/path/to/out SMOKE_SKIP=appimage,deb .github/scripts/smoke-linux.sh`.

## Test the pipeline without publishing

Run the **Release** workflow from the Actions tab or the CLI (`workflow_dispatch`) on any branch:

```bash
gh workflow run release.yml --ref <branch> -f draft=true -f version=0.0.0-dev
```

Inputs: `draft` (default `true`) and `version` (default `0.0.0-dev`, used for file names and the tag `v<version>`). A manual run creates a **draft** release (visible only to people with write access; the tag is not created until the draft is published) unless `draft` is explicitly `false`, and a non-draft manual run is refused unless `version` equals the Cargo version. Tag pushes always create a normal release. Download the files, check them, then delete the draft (use a new `version`, or delete the old draft, before re-running with the same one). The workflow artifacts are also kept for 7 days.

## Checksums

`SHA256SUMS` lists the SHA-256 of each uploaded file (`sha256sum` on Linux). Users verify with `sha256sum -c SHA256SUMS`, `shasum -a 256 -c SHA256SUMS` or `Get-FileHash`. Checksums protect against corrupt downloads, and against tampering only if obtained from a trusted channel; they are not signatures.

## Unsigned binaries

Nothing is code-signed or notarized.

- **macOS**: the app is ad-hoc signed (`signingIdentity: "-"`) so it runs on Apple silicon, but Gatekeeper blocks the first launch. Right-click the app and choose Open (a plain double-click shows "cannot be opened because the developer cannot be verified"; on macOS 15 also allow it in System Settings > Privacy & Security > Open Anyway), or run `xattr -dr com.apple.quarantine /Applications/PRISM.app`. Same for the downloaded `prism` binary (`xattr -d com.apple.quarantine prism`). The smoke test strips quarantine itself, so this dialog is untested.
- **Windows**: SmartScreen warns ("Windows protected your PC"); More info, then Run anyway.
- **Linux**: no warning; make AppImages and the CLI executable.

Signing later needs secrets (Apple Developer ID and notarization credentials, a Windows code-signing certificate) stored as repository secrets and passed to the build step; none are used today.

## Windows and macOS behaviour

- Windows has no process groups here, so child-agent cleanup on Ctrl-C, timeout and shutdown is **best-effort**: PRISM kills each child's process tree with `taskkill /T /F`; there are no job objects. Ctrl-C/Ctrl-Break/console close are handled with `SetConsoleCtrlHandler` (declared directly, no extra crate). `prism stop` from another process is a forced `taskkill`; the stale run lock it leaves is recovered on the next start (liveness is checked with `tasklist`). File locking on Windows is create-exclusive rather than `flock`.
- macOS uses the Unix code paths unchanged.
- The Linux-only WebKitGTK environment workarounds in `src-tauri/src/main.rs` are `cfg(target_os = "linux")`.
