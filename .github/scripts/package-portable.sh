#!/usr/bin/env bash
# Build the portable desktop archives into out/. Env: VERSION OS ARCH CLI_TARGET.
# The desktop app has no bundled resources; it finds the `prism` CLI next to its own executable,
# so the CLI is shipped alongside it, with the bundled ripgrep and universal-ctags in tools/
# (TOOLS_DIR, default build-tools: the output of scripts/fetch-tools.sh) and THIRD_PARTY_LICENSES.
set -euo pipefail
: "${VERSION:?}" "${OS:?}" "${ARCH:?}" "${CLI_TARGET:?}"
tools="${TOOLS_DIR:-$PWD/build-tools}"
[ -d "$tools" ] || { echo "::error::no bundled tools at $tools (run scripts/fetch-tools.sh)"; exit 1; }
add_tools() { # add_tools <portable folder>
  mkdir -p "$1/tools"
  for f in rg rg.exe ctags ctags.exe TOOLS.txt; do
    [ -f "$tools/$f" ] && cp "$tools/$f" "$1/tools/"
  done
  cp "$PWD/THIRD_PARTY_LICENSES" "$1/"
  cp "$PWD/LICENSE" "$1/LICENSE"
  return 0
}
out="$PWD/out"
name="prism-desktop-${VERSION}-${OS}-${ARCH}"
stage="$(mktemp -d)"
cli="target/$CLI_TARGET/release"

case "$OS" in
  linux)
    d="$stage/prism-desktop-${VERSION}-linux-${ARCH}"
    mkdir -p "$d"
    cp target/release/prism-desktop "$cli/prism" "$d/"
    add_tools "$d"
    cat > "$d/README.txt" <<'R'
PRISM desktop (portable)

Run ./prism-desktop from this folder; keep `prism` and the tools/ folder (ripgrep and
universal-ctags, used for code navigation; licences in THIRD_PARTY_LICENSES) next to it. Extract anywhere (your home
directory needs no root). Requires WebKitGTK 4.1 and GTK 3 from your distribution, for example
libwebkit2gtk-4.1-0 on Debian/Ubuntu or webkit2gtk4.1 on Fedora. The .AppImage release file is
the self-contained alternative; the .deb installs system-wide.
R
    tar -czf "$out/${name}.tar.gz" -C "$stage" "$(basename "$d")"
    ;;
  windows)
    d="$stage/prism-desktop-${VERSION}-windows-${ARCH}-portable"
    mkdir -p "$d"
    cp target/release/prism-desktop.exe "$cli/prism.exe" "$d/"
    add_tools "$d"
    cat > "$d/README.txt" <<'R'
PRISM desktop (portable)

Extract this folder anywhere (no installation, no administrator rights) and run
prism-desktop.exe. Keep prism.exe and the tools folder (ripgrep and universal-ctags, used for code
navigation; licences in THIRD_PARTY_LICENSES) next to it. Requires the Microsoft Edge WebView2 runtime,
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
