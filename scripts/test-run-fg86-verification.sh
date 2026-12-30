#!/bin/bash
set -euo pipefail

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
VERIFY="$ROOT/scripts/run-fg86-verification.sh"
TEST_ROOT=$(mktemp -d "${TMPDIR:-/tmp}/forge-fg86-test.XXXXXX")
trap 'rm -rf "$TEST_ROOT"' EXIT HUP INT TERM

fail() {
  printf 'FAIL: %s\n' "$1" >&2
  exit 1
}

expect_failure() {
  local name=$1 expected=$2
  shift 2
  set +e
  "$@" >"$TEST_ROOT/$name.stdout" 2>"$TEST_ROOT/$name.stderr"
  local status=$?
  set -e
  [[ "$status" -eq "$expected" ]] || fail "$name exited $status instead of $expected"
}

expect_failure usage 2 "$VERIFY"
grep -Fq 'usage: run-fg86-verification.sh /exact/path/to/Forge.dmg' "$TEST_ROOT/usage.stderr" \
  || fail 'usage does not identify the required release DMG'

printf 'not a dmg\n' > "$TEST_ROOT/Forge.dmg"
expect_failure confirmation 1 env HOME="$TEST_ROOT/home" "$VERIFY" "$TEST_ROOT/Forge.dmg"
grep -Fq 'FORGE_RELEASE_TEST_ACCOUNT=1' "$TEST_ROOT/confirmation.stderr" \
  || fail 'isolated-account confirmation was not required before host mutation'

host_version=$(sw_vers -productVersion 2>/dev/null || true)
if [[ ( "$host_version" != 27.0 && "$host_version" != 27.0.* ) || "$(uname -m)" != arm64 ]]; then
  expect_failure baseline 1 env FORGE_RELEASE_TEST_ACCOUNT=1 HOME="$TEST_ROOT/home" "$VERIFY" "$TEST_ROOT/Forge.dmg"
  grep -Fq 'exactly macOS 27.0 on arm64' "$TEST_ROOT/baseline.stderr" \
    || fail 'the exact release baseline was not enforced'
fi

printf 'FG-86 verifier preflight checks passed\n'
