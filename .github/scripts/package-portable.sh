#!/usr/bin/env bash
# Build the portable desktop archives into out/. Env: VERSION OS ARCH CLI_TARGET.
# The desktop app has no bundled resources; it finds the `prism` CLI next to its own executable,
# so the CLI is shipped alongside it, with LICENSE.
set -euo pipefail
: "${VERSION:?}" "${OS:?}" "${ARCH:?}" "${CLI_TARGET:?}"
out="$PWD/out"
name="prism-desktop-${VERSION}-${OS}-${ARCH}"
stage="$(mktemp -d)"
cli="target/$CLI_TARGET/release"

case "$OS" in
  linux)
    d="$stage/prism-desktop-${VERSION}-linux-${ARCH}"
    mkdir -p "$d"
    cp target/release/prism-desktop "$cli/prism" LICENSE "$d/"
    cat > "$d/README.txt" <<'R'
PRISM desktop (portable)

Run ./prism-desktop from this folder; keep `prism` next to it. Extract anywhere (your home
directory needs no root). Requires WebKitGTK 4.1 and GTK 3 from your distribution, for example
libwebkit2gtk-4.1-0 on Debian/Ubuntu or webkit2gtk4.1 on Fedora. The .AppImage release file is
the self-contained alternative; the .deb installs system-wide.
R
    tar -czf "$out/${name}.tar.gz" -C "$stage" "$(basename "$d")"
    ;;
  windows)
    d="$stage/prism-desktop-${VERSION}-windows-${ARCH}-portable"
    mkdir -p "$d"
    cp target/release/prism-desktop.exe "$cli/prism.exe" LICENSE "$d/"
    cat > "$d/README.txt" <<'R'
PRISM desktop (portable)

Extract this folder anywhere (no installation, no administrator rights) and run
prism-desktop.exe. Keep prism.exe next to it. Requires the Microsoft Edge WebView2 runtime,
which Windows 10 and 11 include; if missing, install it from Microsoft. The build is unsigned,
so SmartScreen may warn: More info, then Run anyway. To remove it, delete the folder.
R
    (cd "$stage" && 7z a -tzip "$out/${name}-portable.zip" "$(basename "$d")")
    ;;
  macos)
    app="$(ls -d target/release/bundle/macos/*.app | head -n1)"
    ditto -c -k --keepParent "$app" "$out/${name}.app.zip"
    ;;
esac
rm -rf "$stage"
ls -l "$out"
