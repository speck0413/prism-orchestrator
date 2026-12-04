#!/usr/bin/env bash
# Install and smoke-test the Linux release artifacts in out/ exactly as a user would (never the
# build tree). Env: VERSION OS ARCH. Optional: OUT_DIR, SMOKE_SECONDS (default 10),
# SMOKE_SKIP=cli,portable,appimage,deb (local runs), SMOKE_EXPECT_STATIC=1.
# Needs: xvfb-run, dbus-run-session, the WebKitGTK 4.1 runtime; sudo for the .deb.
set -euo pipefail
: "${VERSION:?}" "${ARCH:?}"
OS="${OS:-linux}"
OUT_DIR="${OUT_DIR:-$PWD/out}"
. "$(dirname "$0")/smoke-lib.sh"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
SUDO=""; [ "$(id -u)" -eq 0 ] || SUDO="sudo"

# launch_smoke <command...>: run the desktop app headless; pass if it is still alive after
# SMOKE_SECONDS and wrote no panic to stderr. Killed by process group afterwards.
launch_smoke() {
  local home log pid alive
  home="$(mktemp -d -p "$WORK")"; log="$home/stderr.log"
  HOME="$home" WEBKIT_DISABLE_DMABUF_RENDERER=1 \
    setsid xvfb-run -a -s "-screen 0 1280x1024x24" dbus-run-session -- "$@" \
    >"$home/stdout.log" 2>"$log" &
  pid=$!
  sleep "$SMOKE_SECONDS"
  if ! kill -0 "$pid" 2>/dev/null; then
    echo "app exited before ${SMOKE_SECONDS}s"; cat "$home/stdout.log" "$log"; return 1
  fi
  # The wrapper chain being alive is not enough: require the app process itself.
  alive="$(ps -e -o pgid=,comm= | awk -v g="$pid" '$1==g && $2=="prism-desktop"' | wc -l)"
  kill -TERM -- "-$pid" 2>/dev/null || true
  sleep 1
  kill -KILL -- "-$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  cat "$log"
  [ "$alive" -ge 1 ] || { echo "no prism-desktop process in the launch group"; return 1; }
  if grep -qi "panicked" "$log"; then echo "panic in app stderr"; return 1; fi
  echo "app still running after ${SMOKE_SECONDS}s, no panic"
}

artifact() { # artifact <name>: absolute path of an out/ file, must exist
  local f="$OUT_DIR/$1"
  [ -f "$f" ] || { echo "missing artifact $f"; ls -l "$OUT_DIR"; return 1; }
  echo "$f"
}

check_cli() {
  local d="$WORK/cli"; mkdir -p "$d"
  tar -xzf "$(artifact "prism-${VERSION}-${OS}-${ARCH}.tar.gz")" -C "$d"
  [ -x "$d/prism" ]
  if [ "${SMOKE_EXPECT_STATIC:-}" = 1 ]; then
    ldd "$d/prism" 2>&1 | grep -q "not a dynamic executable\|statically linked"
  fi
  smoke_cli_checks "$d/prism"
  [ -f "$d/THIRD_PARTY_LICENSES" ]
  smoke_tools_checks "$d/prism" "$d/tools/rg" "$d/tools/ctags"
}

check_portable() {
  local d="$WORK/portable"; mkdir -p "$d"
  tar -xzf "$(artifact "prism-desktop-${VERSION}-${OS}-${ARCH}.tar.gz")" -C "$d"
  local dir; dir="$(echo "$d"/prism-desktop-*)"
  [ -x "$dir/prism-desktop" ] && [ -x "$dir/prism" ] && [ -f "$dir/README.txt" ]
  "$dir/prism" --help | grep -q PRISM
  [ -f "$dir/THIRD_PARTY_LICENSES" ]
  smoke_tools_checks "$dir/prism" "$dir/tools/rg" "$dir/tools/ctags"
  launch_smoke "$dir/prism-desktop"
}

check_appimage() {
  local img="$WORK/PRISM.AppImage"
  cp "$(artifact "prism-desktop-${VERSION}-${OS}-${ARCH}.AppImage")" "$img"
  chmod +x "$img"
  # The bundled tools sit next to the app inside the image: unpack it and run them from there.
  (cd "$WORK" && "$img" --appimage-extract >"$WORK/extract.log" 2>&1) || { echo "--appimage-extract failed"; tail -n 20 "$WORK/extract.log"; return 1; }
  local root="$WORK/squashfs-root" ai_prism ai_rg ai_ctags
  # -print -quit, not `| head -n1`: with pipefail, find dies of SIGPIPE when a name matches twice.
  ai_prism="$(find "$root" -type f -name prism -print -quit)"
  ai_rg="$(find "$root" -type f -name prism-rg -print -quit)"
  ai_ctags="$(find "$root" -type f -name prism-ctags -print -quit)"
  echo "in the image: ${ai_prism:-no prism} ${ai_rg:-no prism-rg} ${ai_ctags:-no prism-ctags}"
  [ -n "$ai_prism" ] && [ -n "$ai_rg" ] && [ -n "$ai_ctags" ] || { echo "a bundled binary is missing from the AppImage"; return 1; }
  smoke_tools_checks "$ai_prism" "$ai_rg" "$ai_ctags"
  # No FUSE on the runner: --appimage-extract-and-run is what users without FUSE do.
  launch_smoke "$img" --appimage-extract-and-run
}

check_deb() {
  local deb pkg files bin cli desktop
  deb="$(artifact "prism-desktop-${VERSION}-${OS}-${ARCH}.deb")"
  pkg="$(dpkg-deb -f "$deb" Package)"
  echo "package: $pkg"
  $SUDO apt-get install -y "$deb"
  trap '$SUDO apt-get remove -y "$pkg" >/dev/null 2>&1 || true' EXIT
  dpkg -s "$pkg" | grep -q "Status: install ok installed"
  files="$(dpkg -L "$pkg")"
  bin="$(grep -E '^/usr/bin/prism-desktop$' <<<"$files")"; [ -x "$bin" ]
  cli="$(grep -E '^/usr/bin/prism$' <<<"$files" || true)"
  if [ -z "$cli" ]; then echo "the .deb does not install the prism CLI next to the app"; return 1; fi
  "$cli" --help | grep -q PRISM
  grep -qE '^/usr/bin/prism-rg$' <<<"$files" || { echo "the .deb does not install prism-rg"; return 1; }
  grep -qE '^/usr/bin/prism-ctags$' <<<"$files" || { echo "the .deb does not install prism-ctags"; return 1; }
  smoke_tools_checks "$cli" /usr/bin/prism-rg /usr/bin/prism-ctags
  desktop="$(grep -E '\.desktop$' <<<"$files" | head -n1)"; [ -f "$desktop" ]
  grep -q '^Exec=' "$desktop"
  command -v "$(sed -n 's/^Exec=\([^ ]*\).*/\1/p' "$desktop" | head -n1)" >/dev/null
  launch_smoke "$bin"
  $SUDO apt-get remove -y "$pkg"
  trap - EXIT
  ! dpkg -s "$pkg" 2>/dev/null | grep -q "Status: install ok installed"
  [ ! -e "$bin" ] && [ ! -e "$desktop" ]
}

smoke_header "Linux ${ARCH}: install and smoke test"
smoke_skipped cli      || smoke_case "CLI tar.gz: extract, --help, init, scaffold list" check_cli
smoke_skipped portable || smoke_case "Desktop portable tar.gz: extract, launch ${SMOKE_SECONDS}s" check_portable
smoke_skipped appimage || smoke_case "AppImage: extract-and-run ${SMOKE_SECONDS}s" check_appimage
smoke_skipped deb      || smoke_case ".deb: install, files, launch, remove" check_deb
smoke_finish
