#!/usr/bin/env bash
# Fetch the pinned ripgrep and universal-ctags builds for one platform into a folder, verifying the
# SHA-256 of every archive against tools/manifest.toml. Used by the release workflow (it puts the
# folder into every artifact) and runnable by hand. Installs nothing: it only writes into <outdir>
# and a download cache.
#
#   scripts/fetch-tools.sh <platform> <outdir> [--check]
#   scripts/fetch-tools.sh --sources <outdir> [--check]
#
#   platform  windows-x86_64 | macos-arm64 | linux-x86_64
#   outdir    receives rg[.exe], ctags[.exe], THIRD_PARTY_LICENSES and TOOLS.txt
#   --check   also run `rg --version` and `ctags --version` from <outdir> (host must match platform);
#             with --sources: also check that each archive is a readable tarball
#   --sources fetch the source archives of the GPL programs (universal-ctags) pinned in the manifest,
#             verify their SHA-256 and save them as universal-ctags-<version>-source.tar.gz; the
#             release attaches them next to the binaries
#
# Env: PRISM_TOOLS_CACHE (download cache, default: a folder under the system temp dir).
# Needs: bash, curl, awk, tar, sha256sum or shasum, and unzip or 7z for the Windows zips.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/.." && pwd)"
manifest="$repo/tools/manifest.toml"

sources=0; check=0
if [ "${1:-}" = "--sources" ]; then
  sources=1; platform=""; outdir="${2:-}"
  [ "${3:-}" = "--check" ] && check=1
else
  platform="${1:-}"; outdir="${2:-}"
  [ "${3:-}" = "--check" ] && check=1
  case "$platform" in
    windows-x86_64|macos-arm64|linux-x86_64) ;;
    *) echo "usage: $0 <windows-x86_64|macos-arm64|linux-x86_64> <outdir> [--check] | --sources <outdir> [--check]" >&2; exit 2 ;;
  esac
fi
[ -n "$outdir" ] || { echo "missing <outdir>" >&2; exit 2; }
[ -f "$manifest" ] || { echo "missing $manifest" >&2; exit 1; }

exe=""; [ "$platform" = windows-x86_64 ] && exe=".exe"
cache="${PRISM_TOOLS_CACHE:-${TMPDIR:-/tmp}/prism-tools-cache}"
mkdir -p "$outdir" "$cache"

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | awk '{print $1}'
  else shasum -a 256 "$1" | awk '{print $1}'; fi
}

fetch_verified() { # <url> <sha256> -> prints the cached, verified archive path
  local url="$1" sha="$2" archive actual
  archive="$cache/${sha}-$(basename "${url%%\?*}")"
  if [ ! -f "$archive" ] || [ "$(sha256_of "$archive")" != "$sha" ]; then
    echo "downloading $url" >&2
    curl --fail --silent --show-error --location --retry 3 --retry-delay 2 -o "$archive.part" "$url"
    mv "$archive.part" "$archive"
  fi
  actual="$(sha256_of "$archive")"
  if [ "$actual" != "$sha" ]; then
    echo "::error::SHA-256 mismatch for $url: expected $sha, got $actual" >&2
    rm -f "$archive"
    return 1
  fi
  echo "$archive"
}

if [ "$sources" = 1 ]; then
  # One line per source archive: asset|url|sha256 (every `[[tool.source]]` of the manifest).
  srows="$(awk '
    function val(line) { sub(/^[^=]*= *"/, "", line); sub(/" *$/, "", line); return line }
    function flush() { if (ins) print asset "|" url "|" sha; ins = 0 }
    /^\[\[/ { flush(); if ($0 ~ /^\[\[tool\.source\]\]/) { ins = 1; asset = url = sha = "" } ; next }
    ins && /^asset *=/  { asset = val($0) }
    ins && /^url *=/    { url = val($0) }
    ins && /^sha256 *=/ { sha = val($0) }
    END { flush() }
  ' "$manifest")"
  [ -n "$srows" ] || { echo "no source archives in $manifest" >&2; exit 1; }
  while IFS='|' read -r asset url sha; do
    archive="$(fetch_verified "$url" "$sha")"
    cp "$archive" "$outdir/$asset"
    if [ "$check" = 1 ]; then tar -tzf "$outdir/$asset" >/dev/null; fi
    echo "ok: $outdir/$asset (sha256 verified)"
  done <<< "$srows"
  exit 0
fi

# The manifest has one `key = "value"` per line. Emit one line per build of this platform:
#   id|version|url|sha256|format|member
rows="$(awk -v want="$platform" '
  function val(line) { sub(/^[^=]*= *"/, "", line); sub(/" *$/, "", line); return line }
  function flush() { if (inb && plat == want) print id "|" ver "|" url "|" sha "|" fmt "|" mem; inb = 0 }
  /^\[\[tool\]\]/        { flush(); next }
  /^\[\[tool\.source\]\]/ { flush(); next }
  /^\[\[tool\.build\]\]/ { flush(); inb = 1; plat = ver = url = sha = fmt = mem = ""; next }
  /^id *=/ && !inb       { id = val($0); next }
  inb && /^platform *=/  { plat = val($0) }
  inb && /^version *=/   { ver = val($0) }
  inb && /^url *=/       { url = val($0) }
  inb && /^sha256 *=/    { sha = val($0) }
  inb && /^format *=/    { fmt = val($0) }
  inb && /^member *=/    { mem = val($0) }
  END { flush() }
' "$manifest")"
[ -n "$rows" ] || { echo "no builds for $platform in $manifest" >&2; exit 1; }

unpack_member() { # <archive> <format> <member> <destfile>
  local archive="$1" format="$2" member="$3" dest="$4" tmp
  tmp="$(mktemp -d)"
  case "$format" in
    tar.gz) tar -xzf "$archive" -C "$tmp" "$member" ;;
    zip)
      if command -v unzip >/dev/null 2>&1; then unzip -q "$archive" "$member" -d "$tmp"
      else 7z x -y -o"$tmp" "$archive" "$member" >/dev/null; fi ;;
    *) echo "unknown format $format" >&2; rm -rf "$tmp"; return 1 ;;
  esac
  [ -s "$tmp/$member" ] || { echo "$member is missing or empty in $archive" >&2; rm -rf "$tmp"; return 1; }
  cp "$tmp/$member" "$dest"
  chmod 755 "$dest"
  rm -rf "$tmp"
}

: > "$outdir/TOOLS.txt"
while IFS='|' read -r id version url sha format member; do
  archive="$cache/${sha}-$(basename "${url%%\?*}")"
  if [ ! -f "$archive" ] || [ "$(sha256_of "$archive")" != "$sha" ]; then
    echo "downloading $id $version for $platform"
    curl --fail --silent --show-error --location --retry 3 --retry-delay 2 -o "$archive.part" "$url"
    mv "$archive.part" "$archive"
  fi
  actual="$(sha256_of "$archive")"
  if [ "$actual" != "$sha" ]; then
    echo "::error::SHA-256 mismatch for $url: expected $sha, got $actual" >&2
    rm -f "$archive"
    exit 1
  fi
  unpack_member "$archive" "$format" "$member" "$outdir/$id$exe"
  echo "$id $version  $url  sha256:$sha" >> "$outdir/TOOLS.txt"
  echo "ok: $outdir/$id$exe ($version, sha256 verified)"
done <<< "$rows"

cp "$repo/THIRD_PARTY_LICENSES" "$outdir/THIRD_PARTY_LICENSES"

if [ "$check" = 1 ]; then
  "$outdir/rg$exe" --version | head -n1
  "$outdir/ctags$exe" --version | head -n1
fi
