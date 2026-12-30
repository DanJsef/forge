#!/usr/bin/env bash
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"

CARGO_BIN=${CARGO:-"$HOME/.cargo/bin/cargo"}
STAMP=$(date -u +%Y%m%dT%H%M%SZ)
EVIDENCE_DIR=${FORGE_DURABILITY_EVIDENCE_DIR:-"$ROOT/target/durability-evidence/$STAMP"}
mkdir -p "$EVIDENCE_DIR"

{
  printf 'timestamp=%s\n' "$STAMP"
  printf 'commit=%s\n' "$(git rev-parse HEAD)"
  printf 'status=\n'
  git status --short
  printf 'uname=%s\n' "$(uname -a)"
  printf 'rustc=%s\n' "$("$HOME/.cargo/bin/rustc" --version)"
  printf 'node=%s\n' "$(node --version)"
  printf 'sqlite=%s\n' "$("$CARGO_BIN" run -q -p forge-cli -- schema | node -pe 'JSON.parse(require("fs").readFileSync(0,"utf8")).data.sqlite_engine')"
  printf 'safety=tests allocate isolated TempDir stores; no default Forge path, installed app, PATH command, or WAL file is modified\n'
} > "$EVIDENCE_DIR/environment.txt"

set +e
"$CARGO_BIN" test --workspace --locked \
  > "$EVIDENCE_DIR/workspace.log" 2>&1
WORKSPACE_STATUS=$?
npm test \
  > "$EVIDENCE_DIR/desktop.log" 2>&1
DESKTOP_STATUS=$?
set -e

{
  printf 'workspace_exit=%s\n' "$WORKSPACE_STATUS"
  printf 'desktop_exit=%s\n' "$DESKTOP_STATUS"
  shasum -a 256 "$ROOT/target/debug/forge" 2>/dev/null || true
} > "$EVIDENCE_DIR/result.txt"

printf 'Evidence: %s\n' "$EVIDENCE_DIR"
if (( WORKSPACE_STATUS != 0 || DESKTOP_STATUS != 0 )); then
  exit 1
fi
