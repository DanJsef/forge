#!/bin/bash
set -euo pipefail

[[ "$#" -eq 2 ]] || { echo 'usage: verify-release.sh /path/to/Forge.app /path/to/Forge.dmg' >&2; exit 2; }
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
# shellcheck disable=SC1091
source "$ROOT/release.env"
# shellcheck disable=SC1091
source "$ROOT/scripts/release-runtime.sh"
# shellcheck disable=SC1091
source "$ROOT/scripts/release-signing.sh"

# macOS's bash 3.2 does not stop on a failed `[[ ... ]]`, so each one has to say so itself.
refuse() {
  printf 'release verification failed: %s\n' "$(sed -n "$1p" "$ROOT/scripts/verify-release.sh")" >&2
  exit 1
}

APP=$1
DMG=$2
CLI="$APP/Contents/MacOS/forge"
DESKTOP="$APP/Contents/MacOS/forge-desktop"
PLIST="$APP/Contents/Info.plist"
EXPECTED_RELEASE=$(awk -F'"' '/^version = / { print $2; exit }' "$ROOT/Cargo.toml")

[[ "$(uname -s)" == Darwin ]] || { echo 'release verification requires macOS' >&2; exit 1; }
[[ -d "$APP" && -f "$DMG" && -x "$CLI" && -x "$DESKTOP" ]] || refuse "$LINENO"
[[ "$(plutil -extract CFBundleName raw "$PLIST")" == Forge ]] || refuse "$LINENO"
[[ "$(plutil -extract CFBundleDisplayName raw "$PLIST")" == Forge ]] || refuse "$LINENO"
[[ "$(plutil -extract CFBundleIdentifier raw "$PLIST")" == dev.danieljosef.forge ]] || refuse "$LINENO"
[[ "$(plutil -extract CFBundleShortVersionString raw "$PLIST")" == "$EXPECTED_RELEASE" ]] || refuse "$LINENO"
[[ "$(plutil -extract CFBundleVersion raw "$PLIST")" == "$BUILD_ID" ]] || refuse "$LINENO"
[[ "$(plutil -extract LSMinimumSystemVersion raw "$PLIST")" == "$MINIMUM_MACOS_VERSION" ]] || refuse "$LINENO"
[[ "$(lipo -archs "$CLI")" == arm64 ]] || refuse "$LINENO"
[[ "$(lipo -archs "$DESKTOP")" == arm64 ]] || refuse "$LINENO"
if pgrep -f -x -- "$DESKTOP" >/dev/null; then
  echo 'refusing to verify while this packaged desktop is already running' >&2
  exit 1
fi

forge_verify_signer "$CLI"
forge_verify_signer "$DESKTOP"
codesign --verify --deep --strict --verbose=2 "$APP"
forge_verify_signer "$APP"
hdiutil verify "$DMG"

DATA_DIR=$(mktemp -d "${TMPDIR:-/tmp}/forge-release-data.XXXXXX")
EMPTY_DIR=$(mktemp -d "${TMPDIR:-/tmp}/forge-release-empty.XXXXXX")
MOUNT_DIR=$(mktemp -d "${TMPDIR:-/tmp}/forge-release-mount.XXXXXX")
SMOKE_HOME="$DATA_DIR/home"
PROFILE="$DATA_DIR/offline.sb"
desktop_pid=
mkdir -p "$SMOKE_HOME"
cleanup() {
  forge_stop_packaged_desktop "$DESKTOP" "$desktop_pid"
  hdiutil detach "$MOUNT_DIR" >/dev/null 2>&1 || true # Usually detached already.
  rm -rf "$DATA_DIR" "$EMPTY_DIR" "$MOUNT_DIR"
}
trap cleanup EXIT HUP INT TERM

hdiutil attach -readonly -nobrowse -mountpoint "$MOUNT_DIR" "$DMG" >/dev/null
[[ -x "$MOUNT_DIR/Forge.app/Contents/MacOS/forge" ]] || refuse "$LINENO"
forge_verify_signer "$MOUNT_DIR/Forge.app/Contents/MacOS/forge"
forge_verify_signer "$MOUNT_DIR/Forge.app"
cmp "$ROOT/LICENSE" "$MOUNT_DIR/Forge.app/Contents/Resources/LICENSE"
cmp "$ROOT/target/third-party-notices.txt" "$MOUNT_DIR/Forge.app/Contents/Resources/third-party-notices.txt"
MOUNTED_VERSION=$(FORGE_ENV=test FORGE_DATA_DIR="$EMPTY_DIR" "$MOUNT_DIR/Forge.app/Contents/MacOS/forge" version)
hdiutil detach "$MOUNT_DIR" >/dev/null

VERSION=$(FORGE_ENV=test FORGE_DATA_DIR="$EMPTY_DIR" "$CLI" version)
SCHEMA=$(FORGE_ENV=test FORGE_DATA_DIR="$EMPTY_DIR" "$CLI" schema)
[[ ! -e "$EMPTY_DIR/forge.sqlite3" ]] || refuse "$LINENO"
[[ "$MOUNTED_VERSION" == "$VERSION" ]] || refuse "$LINENO"
grep -Fq "\"release\":\"$EXPECTED_RELEASE\"" <<<"$VERSION"
grep -Fq "\"build\":\"$BUILD_ID\"" <<<"$VERSION"
grep -Fq '"kind":"release"' <<<"$VERSION"
grep -Fq "\"sqlite_engine\":\"$SQLITE_VERSION\"" <<<"$SCHEMA"
printf 'CLI identity: %s\nCLI schema: %s\n' "$VERSION" "$SCHEMA"

DEPENDENCIES=$(otool -L "$CLI" "$DESKTOP" | awk '/^\t/ { print $1 }')
printf 'Dynamic dependencies:\n%s\n' "$DEPENDENCIES"
UNBUNDLED=$(grep -Ev '^(/usr/lib/|/System/Library/)' <<<"$DEPENDENCIES" || true)
if [[ -n "$UNBUNDLED" ]]; then
  printf 'release contains non-system, non-bundled dynamic dependencies:\n%s\n' "$UNBUNDLED" >&2
  exit 1
fi

forge_write_offline_profile "$PROFILE"

# Without overrides, the app creates the release's own data folder and its CLI reads it,
# leaving the developer build's data beside it alone.
FRESH_HOME="$DATA_DIR/fresh-home"
SUPPORT="$FRESH_HOME/Library/Application Support"
mkdir -p "$SUPPORT/Forge"
printf 'developer data\n' > "$SUPPORT/Forge/forge.sqlite3"
fresh_release() {
  env -i HOME="$FRESH_HOME" PATH=/usr/bin:/bin TMPDIR="${TMPDIR:-/tmp}" /usr/bin/sandbox-exec -f "$PROFILE" "$@"
}
fresh_release "$DESKTOP" >"$DATA_DIR/fresh.stdout" 2>"$DATA_DIR/fresh.stderr" &
desktop_pid=$!
sleep 3
forge_stop_packaged_desktop "$DESKTOP" "$desktop_pid"
desktop_pid=
if [[ ! -f "$SUPPORT/dev.danieljosef.forge/forge.sqlite3" ]]; then
  echo 'release did not open its own data folder' >&2
  cat "$DATA_DIR/fresh.stderr" >&2
  exit 1
fi
PROJECTS=$(fresh_release "$CLI" project list)
grep -Fq '"data":[]' <<<"$PROJECTS"
[[ "$(find "$SUPPORT/Forge" -mindepth 1)" == "$SUPPORT/Forge/forge.sqlite3" ]] || refuse "$LINENO"
[[ "$(cat "$SUPPORT/Forge/forge.sqlite3")" == 'developer data' ]] || refuse "$LINENO"
printf 'Release data folder: %s\n' "$SUPPORT/dev.danieljosef.forge"

# Seed through the shared core's public API. Every packaged runtime command below
# runs with no Node/Rust/build-tool PATH and with network access denied.
forge_seed_release_smoke "$ROOT" "$DATA_DIR"

forge_restricted "$PROFILE" "$SMOKE_HOME" "$DATA_DIR" "$DESKTOP" >"$DATA_DIR/desktop.stdout" 2>"$DATA_DIR/desktop.stderr" &
desktop_pid=$!
sleep 3
if ! kill -0 "$desktop_pid" 2>/dev/null; then
  wait "$desktop_pid" || true
  echo 'packaged desktop did not stay running during offline launch smoke test' >&2
  cat "$DATA_DIR/desktop.stderr" >&2
  exit 1
fi
forge_stop_packaged_desktop "$DESKTOP" "$desktop_pid"
desktop_pid=

printf '{"title":"Packaged ticket","stage":"to-do"}\n' > "$DATA_DIR/ticket.json"
CREATE=$(forge_restricted "$PROFILE" "$SMOKE_HOME" "$DATA_DIR" "$CLI" ticket create --project SMOKE --input "$DATA_DIR/ticket.json" --request-key release-smoke-ticket)
READ=$(forge_restricted "$PROFILE" "$SMOKE_HOME" "$DATA_DIR" "$CLI" ticket get SMOKE-1)
grep -Fq '"title":"Packaged ticket"' <<<"$CREATE"
grep -Fq '"title":"Packaged ticket"' <<<"$READ"
printf 'Packaged create: %s\nPackaged read: %s\n' "$CREATE" "$READ"

printf 'Verified Forge release\napp=%s\ndmg=%s\nversion=%s\n' "$APP" "$DMG" "$VERSION"
