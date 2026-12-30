#!/bin/sh
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
[[ "$#" -le 1 ]] || { echo 'usage: test-setup-forge-cli.sh [/exact/path/to/setup-forge-cli]' >&2; exit 2; }
SETUP=${1:-"$ROOT/scripts/setup-forge-cli"}
[[ -x "$SETUP" ]] || { echo "setup tool is not executable: $SETUP" >&2; exit 1; }
TEST_ROOT=$(mktemp -d "${TMPDIR:-/tmp}/forge-setup-test.XXXXXX")
trap 'rm -rf "$TEST_ROOT"' EXIT HUP INT TERM

fail() {
  printf 'FAIL: %s\n' "$1" >&2
  exit 1
}

assert_file_unchanged() {
  current=$(shasum -a 256 "$1" | awk '{print $1}')
  [ "$current" = "$2" ] || fail "$1 was modified"
}

snapshot_bin() {
  find "$1/.local/bin" -maxdepth 1 -mindepth 1 -print -exec ls -ld {} \;
}

make_home() {
  home=$1
  mkdir -p "$home/Applications/Forge.app/Contents/MacOS"
  printf '#!/bin/sh\nexit 0\n' > "$home/Applications/Forge.app/Contents/MacOS/forge"
  chmod +x "$home/Applications/Forge.app/Contents/MacOS/forge"
  mkdir -p "$home/Library/Application Support/Forge"
  printf 'seeded datastore\n' > "$home/Library/Application Support/Forge/forge.sqlite3"
}

home="$TEST_ROOT/happy"
make_home "$home"
seed="$home/Library/Application Support/Forge/forge.sqlite3"
seed_hash=$(shasum -a 256 "$seed" | awk '{print $1}')
HOME="$home" "$SETUP"
[ "$(readlink "$home/.local/bin/forge")" = "$home/Applications/Forge.app/Contents/MacOS/forge" ] || fail 'setup did not create the canonical link'
HOME="$home" "$SETUP"
assert_file_unchanged "$seed" "$seed_hash"

mv "$home/Applications/Forge.app" "$home/Applications/Forge moved.app"
[ ! -e "$home/.local/bin/forge" ] || fail 'moving the app did not break command resolution'
mv "$home/Applications/Forge moved.app" "$home/Applications/Forge.app"
[ -x "$home/.local/bin/forge" ] || fail 'returning the app did not repair command resolution'

for kind in file other-link broken-link directory; do
  home="$TEST_ROOT/$kind"
  make_home "$home"
  mkdir -p "$home/.local/bin"
  destination="$home/.local/bin/forge"
  case "$kind" in
    file) printf 'occupied\n' > "$destination" ;;
    other-link) ln -s "$home/Applications/Forge.app/Contents/MacOS/other" "$destination" ;;
    broken-link) ln -s "$home/missing" "$destination" ;;
    directory) mkdir "$destination" ;;
  esac
  before=$(snapshot_bin "$home")
  if HOME="$home" "$SETUP" >"$TEST_ROOT/$kind.out" 2>"$TEST_ROOT/$kind.err"; then
    fail "setup accepted occupied destination: $kind"
  fi
  after=$(snapshot_bin "$home")
  [ "$before" = "$after" ] || fail "setup changed occupied destination: $kind"
  grep -q 'refusing to replace' "$TEST_ROOT/$kind.err" || fail "setup did not clearly refuse: $kind"
done

printf 'setup-forge-cli checks passed\n'
