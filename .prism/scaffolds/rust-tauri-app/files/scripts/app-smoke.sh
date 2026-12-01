#!/bin/sh
# Launch the REAL built app in a virtual display and save a screenshot of it.
# Usage: sh scripts/app-smoke.sh <screenshot.png>   (PRISM runs this at every milestone and then
# checks that the picture is not blank; it never starts the app any other way.)
# Needs: xvfb-run, and ffmpeg (x11grab) or ImageMagick's `import`.
set -eu
out="$1"
mkdir -p "$(dirname "$out")"
rm -f "$out"

if [ "$(uname -s)" != Linux ]; then
  echo "app-smoke: only implemented for Linux (Xvfb); run the app by hand on this system" >&2
  exit 1
fi
command -v xvfb-run >/dev/null || { echo "app-smoke: xvfb-run is not installed (sudo apt install xvfb)" >&2; exit 1; }
if ! command -v ffmpeg >/dev/null && ! command -v import >/dev/null; then
  echo "app-smoke: neither ffmpeg nor ImageMagick's import is installed (sudo apt install ffmpeg)" >&2
  exit 1
fi

# The embedded UI (not the dev server) is what the binary shows with this feature.
cargo build -p {{project_slug}}-app --features tauri/custom-protocol
bin="${CARGO_TARGET_DIR:-target}/debug/{{project_slug}}-app"

# The app needs a D-Bus session of its own: on a desktop that runs a session bus the window is never
# created when it talks to that one (only a 10x10 stub appears and the screenshot is black). The
# end-to-end script does the same.
bus=""
if command -v dbus-run-session >/dev/null; then bus="dbus-run-session --"; fi

# shellcheck disable=SC2086
OUT="$out" BIN="$bin" xvfb-run -a -s "-screen 0 1280x800x24" $bus sh -c '
  set -eu
  # The app also sets this itself; exporting it keeps the smoke independent of that.
  export WEBKIT_DISABLE_DMABUF_RENDERER="${WEBKIT_DISABLE_DMABUF_RENDERER:-1}"
  "$BIN" &
  pid=$!
  trap "kill $pid 2>/dev/null || true" EXIT
  sleep "${APP_SMOKE_WAIT_SECS:-10}"
  kill -0 "$pid" 2>/dev/null || { echo "app-smoke: the app exited before the screenshot" >&2; exit 1; }
  if command -v ffmpeg >/dev/null; then
    ffmpeg -loglevel error -y -f x11grab -video_size 1280x800 -i "$DISPLAY" -frames:v 1 "$OUT"
  else
    import -window root "$OUT"
  fi
'
test -s "$out"
