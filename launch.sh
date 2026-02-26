#!/usr/bin/env bash
# Launch Seshat Swarm GUI with the debug control socket enabled.
# Uses the same build-then-exec pattern as the E2E tests.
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
exec "$BINARY" ui -- "$@"
