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

- `prism-<version>-<os>-<arch>.tar.gz` / `.zip`: the `prism` command-line tool (Linux build is a fully static musl binary).
- `prism-desktop-<version>-<os>-<arch>.<ext>`: the desktop app (Linux AppImage and .deb, Windows NSIS installer, macOS .dmg).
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
