#!/bin/bash
set -euo pipefail

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
[[ "$#" -ge 1 ]] || { echo 'usage: run-release-stress-workload.sh /exact/path/to/Forge.app [forge-stress options]' >&2; exit 2; }
[[ "$(uname -s)" == Darwin ]] || { echo 'release stress acceptance requires macOS' >&2; exit 1; }
[[ "${FORGE_RELEASE_TEST_ACCOUNT:-}" == 1 ]] || {
  echo 'Run from an isolated disposable macOS test account and set FORGE_RELEASE_TEST_ACCOUNT=1.' >&2
  exit 1
}

APP=$(cd "$(dirname "$1")" && pwd -P)/$(basename "$1")
shift
CLI="$APP/Contents/MacOS/forge"
DESKTOP="$APP/Contents/MacOS/forge-desktop"
[[ -x "$CLI" && -x "$DESKTOP" ]] || { echo "packaged Forge executables not found: $APP" >&2; exit 1; }
if pgrep -f -x -- "$DESKTOP" >/dev/null; then
  echo 'The supplied Forge desktop is already running; refusing to interfere with it.' >&2
  exit 1
fi
export PATH="$HOME/.cargo/bin:$PATH"
command -v cargo >/dev/null || { echo 'Rust/Cargo is required; no toolchain was installed.' >&2; exit 1; }
cargo build --locked --release -p forge-stress
exec "$ROOT/target/release/forge-stress" \
  --forge-binary "$CLI" \
  --desktop-binary "$DESKTOP" \
  --evidence-root "$ROOT/target/release-stress-evidence" \
  "$@"
