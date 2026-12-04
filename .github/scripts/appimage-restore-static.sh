#!/usr/bin/env bash
# Repair the Linux AppImage after `tauri build`: put the static sidecars (prism, prism-rg,
# prism-ctags) back as they were staged, then package the AppDir again.
#
# Why: Tauri runs linuxdeploy on the AppDir, and linuxdeploy writes RUNPATH=$ORIGIN/../lib into
# every ELF file in usr/bin. It skips classic static binaries but not static-pie ones (musl builds
# of prism, ripgrep and universal-ctags are static-pie). patchelf moves their .dynamic section, the
# self-relocation at startup then crashes, and the program dies with SIGSEGV before printing a
# word. The sidecars need nothing from the AppDir, so the untouched copies are the right ones.
#
# Usage: appimage-restore-static.sh [bundle dir] [sidecar dir]
#   bundle dir   default target/release/bundle/appimage (holds <name>.AppDir and <name>.AppImage)
#   sidecar dir  default src-tauri/binaries (holds <name>-<host triple>, as Tauri's externalBin)
# Needs: readelf, rustc, sha256sum, and linuxdeploy-plugin-appimage: the copy Tauri used, else a
# pinned release downloaded and hash-checked into a temporary folder.
set -euo pipefail
BUNDLE="${1:-target/release/bundle/appimage}"
SIDECARS="${2:-src-tauri/binaries}"
TRIPLE="$(rustc -vV | sed -n 's/^host: //p')"
[ -n "$TRIPLE" ] || { echo "cannot tell the host triple from rustc -vV"; exit 1; }
ARCH="${TRIPLE%%-*}"

# Pinned fallback (linuxdeploy/linuxdeploy-plugin-appimage release 1-alpha-20250213-1).
PLUGIN_RELEASE="1-alpha-20250213-1"
plugin_sha256() {
  case "$1" in
    x86_64) echo 992d502a248e14ab185448ddf6f6e7d25558cb84d4623c354c3af350c25fccb3 ;;
    aarch64) echo 83c292149274965a865dcd44c135cfca8ba28c6b7de3eb628d4b8b5f248af17c ;;
    *) return 1 ;;
  esac
}

# find_plugin: the linuxdeploy-plugin-appimage Tauri used for this build. Tauri copies it into
# <bundle>/tools/ (tauri-bundler 2.x) and caches it in <cache>/tauri/, either directly (older
# bundlers) or in linuxdeploy-plugin-appimage-<arch>/ (newer ones).
find_plugin() {
  local cache="${XDG_CACHE_HOME:-$HOME/.cache}/tauri" c
  for c in \
    "$BUNDLE/tools/linuxdeploy-plugin-appimage.AppImage" \
    "$cache/linuxdeploy-plugin-appimage-$ARCH/linuxdeploy-plugin-appimage.AppImage" \
    "$cache/linuxdeploy-plugin-appimage.AppImage" \
    "$cache/linuxdeploy-plugin-appimage-$ARCH.AppImage"; do
    if [ -f "$c" ]; then echo "$c"; return 0; fi
  done
  return 1
}

PLUGIN_TMP=""
trap '[ -z "$PLUGIN_TMP" ] || rm -rf "$PLUGIN_TMP"' EXIT
if PLUGIN="$(find_plugin)"; then
  echo "linuxdeploy-plugin-appimage: using the copy Tauri used, $PLUGIN"
else
  want="$(plugin_sha256 "$ARCH")" || { echo "no pinned linuxdeploy-plugin-appimage for $ARCH"; exit 1; }
  url="https://github.com/linuxdeploy/linuxdeploy-plugin-appimage/releases/download/$PLUGIN_RELEASE/linuxdeploy-plugin-appimage-$ARCH.AppImage"
  echo "linuxdeploy-plugin-appimage: not found in $BUNDLE/tools or ${XDG_CACHE_HOME:-$HOME/.cache}/tauri; downloading $url"
  PLUGIN_TMP="$(mktemp -d)"
  PLUGIN="$PLUGIN_TMP/linuxdeploy-plugin-appimage.AppImage"
  curl -fsSL --retry 3 -o "$PLUGIN" "$url" || { echo "download failed: $url"; exit 1; }
  got="$(sha256sum "$PLUGIN" | cut -d' ' -f1)"
  [ "$got" = "$want" ] || { echo "sha256 mismatch for $url: got $got, want $want"; exit 1; }
  echo "linuxdeploy-plugin-appimage: downloaded $PLUGIN_RELEASE, sha256 verified"
fi
chmod +x "$PLUGIN"

shopt -s nullglob
appdirs=("$BUNDLE"/*.AppDir)
[ "${#appdirs[@]}" -eq 1 ] || { echo "expected one AppDir in $BUNDLE, found ${#appdirs[@]}"; ls -la "$BUNDLE"; exit 1; }
appdir="$(cd "${appdirs[0]}" && pwd)"
images=("$BUNDLE"/*.AppImage)
[ "${#images[@]}" -eq 1 ] || { echo "expected one AppImage in $BUNDLE, found ${#images[@]}"; ls -la "$BUNDLE"; exit 1; }
image="$(cd "$(dirname "${images[0]}")" && pwd)/$(basename "${images[0]}")"

static() { ! readelf -lW "$1" | grep -q 'INTERP'; } # no program interpreter: needs no loader

restored=0
for src in "$SIDECARS"/*-"$TRIPLE"; do
  name="$(basename "$src")"; name="${name%-"$TRIPLE"}"
  dst="$appdir/usr/bin/$name"
  [ -f "$dst" ] || { echo "sidecar $name is not in $appdir/usr/bin"; exit 1; }
  static "$src" || { echo "$name: dynamically linked, left as linuxdeploy deployed it"; continue; }
  if cmp -s "$src" "$dst"; then echo "$name: unchanged"; continue; fi
  cp "$src" "$dst"; chmod 755 "$dst"
  echo "$name: restored the staged static binary (linuxdeploy had patched it)"
  restored=$((restored + 1))
done

# Every sidecar must run from inside the AppDir.
for src in "$SIDECARS"/*-"$TRIPLE"; do
  name="$(basename "$src")"; name="${name%-"$TRIPLE"}"
  case "$name" in prism) flag=--help ;; *) flag=--version ;; esac
  set +e
  out="$("$appdir/usr/bin/$name" "$flag" 2>&1)"; rc=$?
  set -e
  [ "$rc" -eq 0 ] || { echo "$appdir/usr/bin/$name $flag exited $rc:"; echo "$out"; exit 1; }
  echo "$name $flag: ok ($(sed -n 1p <<<"$out"))"
done

[ "$restored" -gt 0 ] || { echo "nothing restored, $image kept"; exit 0; }
rm -f "$image"
# The same packaging step linuxdeploy ran (`--output appimage`), now over the repaired AppDir.
ARCH="$ARCH" OUTPUT="$image" APPIMAGE_EXTRACT_AND_RUN=1 "$PLUGIN" --appdir "$appdir"
[ -f "$image" ] || { echo "the AppImage plugin did not write $image"; exit 1; }
chmod +x "$image"
ls -l "$image"
