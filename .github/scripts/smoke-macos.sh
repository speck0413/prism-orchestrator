#!/usr/bin/env bash
# Install and smoke-test the macOS release artifacts in out/ exactly as a user would (never the
# build tree). Env: VERSION OS ARCH. Optional: OUT_DIR, SMOKE_SECONDS (default 10).
# The app is unsigned (ad-hoc): quarantine is stripped, as a user does via right-click > Open or
# `xattr -dr com.apple.quarantine`. The Gatekeeper first-launch dialog itself cannot be tested.
set -euo pipefail
: "${VERSION:?}" "${ARCH:?}"
OS="${OS:-macos}"
OUT_DIR="${OUT_DIR:-$PWD/out}"
. "$(dirname "$0")/smoke-lib.sh"
WORK="$(mktemp -d)"
MNT=""
cleanup() {
  if [ -n "$MNT" ]; then hdiutil detach "$MNT" -force >/dev/null 2>&1 || true; fi
  rm -rf "$WORK"
}
trap cleanup EXIT

artifact() {
  local f="$OUT_DIR/$1"
  [ -f "$f" ] || { echo "missing artifact $f"; ls -l "$OUT_DIR"; return 1; }
  echo "$f"
}

# launch_app <path to .app>: run the app's own executable for SMOKE_SECONDS.
launch_app() {
  local app="$1" exe log pid
  [ -d "$app" ]
  exe="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$app/Contents/Info.plist")"
  [ -x "$app/Contents/MacOS/$exe" ]
  # The app finds the CLI as a sibling of its executable.
  if [ ! -x "$app/Contents/MacOS/prism" ]; then
    echo "the app bundle does not contain the prism CLI next to the app executable"; return 1
  fi
  "$app/Contents/MacOS/prism" --help | grep -q PRISM
  # The bundled ripgrep and universal-ctags sit beside it and must run from the installed app.
  smoke_tools_checks "$app/Contents/MacOS/prism" "$app/Contents/MacOS/prism-rg" "$app/Contents/MacOS/prism-ctags"
  codesign --verify --deep --strict "$app" || echo "::warning::codesign --verify failed (ad-hoc signature)"
  log="$(mktemp -p "$WORK")"
  HOME="$(mktemp -d -p "$WORK")" "$app/Contents/MacOS/$exe" >"$log.out" 2>"$log" &
  pid=$!
  sleep "$SMOKE_SECONDS"
  if ! kill -0 "$pid" 2>/dev/null; then
    echo "app exited before ${SMOKE_SECONDS}s"; cat "$log.out" "$log"; return 1
  fi
  kill -TERM "$pid" 2>/dev/null || true
  sleep 1
  kill -KILL "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  cat "$log"
  if grep -qi "panicked" "$log"; then echo "panic in app stderr"; return 1; fi
  echo "app still running after ${SMOKE_SECONDS}s, no panic"
}

check_cli() {
  local d="$WORK/cli"; mkdir -p "$d"
  tar -xzf "$(artifact "prism-${VERSION}-${OS}-${ARCH}.tar.gz")" -C "$d"
  xattr -dr com.apple.quarantine "$d" 2>/dev/null || true
  [ -x "$d/prism" ]
  smoke_cli_checks "$d/prism"
  [ -f "$d/THIRD_PARTY_LICENSES" ]
  smoke_tools_checks "$d/prism" "$d/tools/rg" "$d/tools/ctags"
}

check_dmg() {
  local dmg apps src
  dmg="$(artifact "prism-desktop-${VERSION}-${OS}-${ARCH}.dmg")"
  MNT="$WORK/mnt"; mkdir -p "$MNT"
  hdiutil attach "$dmg" -nobrowse -readonly -mountpoint "$MNT"
  src="$(ls -d "$MNT"/*.app | head -n1)"
  apps="$WORK/Applications"; mkdir -p "$apps"
  ditto "$src" "$apps/$(basename "$src")"
  hdiutil detach "$MNT"; MNT=""
  xattr -dr com.apple.quarantine "$apps"
  launch_app "$apps/$(basename "$src")"
}

check_appzip() {
  local d="$WORK/appzip"; mkdir -p "$d"
  ditto -x -k "$(artifact "prism-desktop-${VERSION}-${OS}-${ARCH}.app.zip")" "$d"
  xattr -dr com.apple.quarantine "$d"
  launch_app "$(ls -d "$d"/*.app | head -n1)"
}

smoke_header "macOS ${ARCH}: install and smoke test"
smoke_case "CLI tar.gz: extract, --help, init, scaffold list" check_cli
smoke_case ".dmg: mount, copy to Applications, launch ${SMOKE_SECONDS}s, detach" check_dmg
smoke_case ".app.zip: ditto extract, launch ${SMOKE_SECONDS}s" check_appzip
smoke_finish
