#!/usr/bin/env bash
# Print release notes for a version to stdout.
# Usage: release-notes.sh <version> <tag> [checksums-file]
# Source of the notes, first match wins:
#   1. the "## [<version>]" / "## <version>" section of CHANGELOG.md (if the file exists)
#   2. the message of the annotated tag <tag> (if it is an annotated tag)
#   3. a one-line fallback
set -euo pipefail
version="${1:?version}"
tag="${2:?tag}"
sums="${3:-}"

body=""
if [ -f CHANGELOG.md ]; then
  body="$(awk -v v="$version" '
    /^##[[:space:]]/ {
      if (on) exit
      h = $0; gsub(/[\[\]v]/, "", h)
      if (index(h, v) > 0) { on = 1; next }
    }
    on { print }
  ' CHANGELOG.md)"
fi
if [ -z "${body//[[:space:]]/}" ] && [ "$(git cat-file -t "refs/tags/$tag" 2>/dev/null || true)" = "tag" ]; then
  body="$(git tag -l --format='%(contents)' "$tag")"
fi
if [ -z "${body//[[:space:]]/}" ]; then
  body="PRISM $version."
fi

printf '%s\n\n' "$body"
cat <<'NOTES'
## Downloads

Command-line tool `prism` (portable single binary, no installer; put it anywhere, per-user or system-wide):

- `prism-<version>-linux-x86_64.tar.gz`: fully static musl binary.
- `prism-<version>-windows-x86_64.zip`: `prism.exe`.
- `prism-<version>-macos-arm64.tar.gz`: `prism` for Apple silicon.

Desktop app `prism-desktop`:

| File | Kind | Scope |
| --- | --- | --- |
| `prism-desktop-<version>-windows-x86_64-user-setup.exe` | Installer (just me) | Installs for the current user under `%LOCALAPPDATA%`; never asks for administrator rights. |
| `prism-desktop-<version>-windows-x86_64-allusers-setup.exe` | Installer (all users) | Installs for everyone under `Program Files`; asks for administrator rights. |
| `prism-desktop-<version>-windows-x86_64-portable.zip` | Portable | Extract anywhere and run `prism-desktop.exe`; no install, no admin. Needs the WebView2 runtime (included in Windows 10/11). |
| `prism-desktop-<version>-macos-arm64.dmg` | Disk image | Drag PRISM to `/Applications` (all users) or `~/Applications` (just you). |
| `prism-desktop-<version>-macos-arm64.app.zip` | Portable | The `.app` itself; unzip and run from anywhere. |
| `prism-desktop-<version>-linux-x86_64.AppImage` | Portable | Self-contained; `chmod +x` and run from anywhere, no root. |
| `prism-desktop-<version>-linux-x86_64.tar.gz` | Portable | Binary plus the `prism` CLI and a README; needs WebKitGTK 4.1 and GTK 3 from your distro. Extract anywhere, no root. |
| `prism-desktop-<version>-linux-x86_64.deb` | Installer | System-wide install (needs root). |

Source code of the bundled universal-ctags (GPL-2.0), attached to every release:

- `universal-ctags-<version>-source.tar.gz` (one per bundled ctags build; the versions are listed in `THIRD_PARTY_LICENSES`).

- `SHA256SUMS`: SHA-256 of every file above. Verify with `sha256sum -c SHA256SUMS` (Linux), `shasum -a 256 -c SHA256SUMS` (macOS) or `Get-FileHash` (Windows).

## Unsigned builds

These binaries are not code-signed or notarized.

- **macOS**: the app is ad-hoc signed only. Gatekeeper will block the first launch: right-click the app and choose Open, or run `xattr -dr com.apple.quarantine /Applications/PRISM.app`. The same applies to the `prism` binary after download.
- **Windows**: SmartScreen will show "Windows protected your PC". Choose "More info" and then "Run anyway".
- **Linux**: no signing step is needed; `chmod +x` the AppImage or the `prism` binary.
NOTES
if [ -n "$sums" ] && [ -f "$sums" ]; then
  printf '\n## SHA256SUMS\n\n```\n'
  cat "$sums"
  printf '```\n'
fi
