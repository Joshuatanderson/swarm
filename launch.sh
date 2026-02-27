#!/usr/bin/env bash
# Launch Seshat Swarm GUI with the debug control socket enabled.
# Uses the same build-then-exec pattern as the E2E tests.
#
# On macOS, wraps the binary in a minimal .app bundle so the Dock shows
# the Ptolemaic eagle icon instead of a black square.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
CARGO="${CARGO:-$HOME/.cargo/bin/cargo}"
SOCKET="/tmp/seshat-debug-$$.sock"

cleanup() {
    rm -f "$SOCKET"
}
trap cleanup EXIT

# Build — same command as GuiProcess::spawn() in tests/e2e_gui.rs.
"$CARGO" build --features gui --manifest-path "$SCRIPT_DIR/Cargo.toml"

BINARY="${CARGO_TARGET_DIR:-$SCRIPT_DIR/target}/debug/seshat-swarm"

export SESHAT_TEST_SOCKET="$SOCKET"

# On macOS, wrap in a .app bundle for the Dock icon.
if [[ "$(uname)" == "Darwin" ]]; then
    APP_DIR="${CARGO_TARGET_DIR:-$SCRIPT_DIR/target}/debug/Seshat Swarm.app"
    MACOS_DIR="$APP_DIR/Contents/MacOS"
    RES_DIR="$APP_DIR/Contents/Resources"
    mkdir -p "$MACOS_DIR" "$RES_DIR"

    # Symlink binary into bundle (always fresh, follows rebuilds).
    ln -sf "$BINARY" "$MACOS_DIR/seshat-swarm"

    # Copy icon + write Info.plist (only if missing or stale).
    ICNS="$SCRIPT_DIR/assets/icon.icns"
    [[ -f "$ICNS" ]] && cp -f "$ICNS" "$RES_DIR/icon.icns"

    cat > "$APP_DIR/Contents/Info.plist" << 'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN"
  "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Seshat Swarm</string>
  <key>CFBundleExecutable</key><string>seshat-swarm</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundleIdentifier</key><string>com.seshat.swarm</string>
  <key>CFBundleVersion</key><string>0.1</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST

    exec "$MACOS_DIR/seshat-swarm" ui -- "$@"
else
    exec "$BINARY" ui -- "$@"
fi
