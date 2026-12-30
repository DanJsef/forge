#!/bin/bash
set -euo pipefail

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
[[ "$(uname -s)" == Darwin ]] || { echo 'FG-81 desktop-open acceptance requires macOS' >&2; exit 1; }

if pgrep -f "$ROOT/target/debug/forge-desktop" >/dev/null; then
  echo 'The Forge development desktop is already running. Refusing to interfere with it.' >&2
  exit 1
fi

export PATH="$HOME/.cargo/bin:$PATH"
command -v cargo >/dev/null || { echo 'Rust/Cargo is required; no toolchain was installed.' >&2; exit 1; }

cargo build --locked -p forge-cli -p forge-desktop -p forge-stress
exec "$ROOT/target/debug/forge-stress" \
  --forge-binary "$ROOT/target/debug/forge" \
  --desktop-binary "$ROOT/target/debug/forge-desktop" \
  --evidence-root "$ROOT/target/stress-evidence" \
  "$@"
