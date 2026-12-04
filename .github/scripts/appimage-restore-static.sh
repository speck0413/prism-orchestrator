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
# Needs: readelf, rustc, and the linuxdeploy-plugin-appimage that Tauri downloaded into its cache.
set -euo pipefail
BUNDLE="${1:-target/release/bundle/appimage}"
SIDECARS="${2:-src-tauri/binaries}"
TRIPLE="$(rustc -vV | sed -n 's/^host: //p')"
[ -n "$TRIPLE" ] || { echo "cannot tell the host triple from rustc -vV"; exit 1; }
PLUGIN="${XDG_CACHE_HOME:-$HOME/.cache}/tauri/linuxdeploy-plugin-appimage.AppImage"
[ -x "$PLUGIN" ] || { echo "missing $PLUGIN (Tauri downloads it while bundling the AppImage)"; exit 1; }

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
ARCH="${TRIPLE%%-*}" OUTPUT="$image" APPIMAGE_EXTRACT_AND_RUN=1 "$PLUGIN" --appdir "$appdir"
[ -f "$image" ] || { echo "the AppImage plugin did not write $image"; exit 1; }
chmod +x "$image"
ls -l "$image"
