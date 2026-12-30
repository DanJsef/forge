#!/bin/bash
set -euo pipefail

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
source "$ROOT/scripts/release-runtime.sh"
[[ "$#" -eq 1 ]] || { echo 'usage: run-fg86-verification.sh /exact/path/to/Forge.dmg' >&2; exit 2; }
[[ "${FORGE_RELEASE_TEST_ACCOUNT:-}" == 1 ]] || {
  echo 'Set FORGE_RELEASE_TEST_ACCOUNT=1 only in a disposable isolated account; this verifier installs at canonical user paths.' >&2
  exit 1
}

HOST_VERSION=$(sw_vers -productVersion 2>/dev/null || true)
HOST_ARCH=$(uname -m)
[[ ( "$HOST_VERSION" == 27.0 || "$HOST_VERSION" == 27.0.* ) && "$HOST_ARCH" == arm64 ]] || {
  echo 'FG-86 acceptance requires exactly macOS 27.0 on arm64.' >&2
  exit 1
}

DMG=$(cd "$(dirname "$1")" && pwd -P)/$(basename "$1")
APP="$HOME/Applications/Forge.app"
LINK="$HOME/.local/bin/forge"
DATA_DIR="$HOME/Library/Application Support/dev.danieljosef.forge"
DATA="$DATA_DIR/forge.sqlite3"
PREFERENCES_DIR="$HOME/Library/WebKit/dev.danieljosef.forge"
[[ ! -e "$APP" && ! -L "$APP" && ! -e "$LINK" && ! -L "$LINK" && ! -e "$DATA_DIR" && ! -e "$PREFERENCES_DIR" ]] || {
  echo 'FG-86 must start without an existing canonical Forge installation, PATH link, datastore, or WebKit preferences.' >&2
  exit 1
}
[[ -f "$DMG" ]] || { echo "Release DMG not found: $DMG" >&2; exit 1; }
for tool in cargo codesign ditto hdiutil lipo node plutil shasum sqlite3; do
  command -v "$tool" >/dev/null || { echo "$tool is required; no toolchain will be installed." >&2; exit 1; }
done
[[ -x /usr/bin/sandbox-exec ]] || { echo 'sandbox-exec is required for offline runtime checks.' >&2; exit 1; }
pgrep -x forge-desktop >/dev/null && { echo 'A Forge desktop process is already running.' >&2; exit 1; }

STAMP=$(date -u +%Y%m%dT%H%M%SZ)
EVIDENCE="$ROOT/target/fg86-evidence/$STAMP"
MOUNT="$EVIDENCE/mount"
INPUTS="$EVIDENCE/inputs"
mkdir -p "$MOUNT" "$INPUTS"
MOUNTED=0
PREVIOUS_APP=
STAGED_APP="$HOME/Applications/.Forge.app.installing-$STAMP"
cleanup() {
  if [[ "$MOUNTED" == 1 ]]; then hdiutil detach "$MOUNT" >/dev/null 2>&1 || true; fi
  if pgrep -f -x -- "$APP/Contents/MacOS/forge-desktop" >/dev/null; then
    pkill -f -x -- "$APP/Contents/MacOS/forge-desktop" || true
  fi
  rm -rf "$STAGED_APP"
  if [[ -n "$PREVIOUS_APP" && -d "$PREVIOUS_APP" ]]; then
    rm -rf "$APP"
    mv "$PREVIOUS_APP" "$APP"
  fi
}
trap cleanup EXIT HUP INT TERM

record_tree() {
  local path=$1 output=$2
  if [[ ! -e "$path" ]]; then printf '<absent>\n' > "$output"; return; fi
  find "$path" -type f -print0 | sort -z | while IFS= read -r -d '' file; do
    printf '%s  %s\n' "$(shasum -a 256 "$file" | awk '{print $1}')" "${file#"$path"/}"
  done > "$output"
}

field() {
  node -e '
    const fs = require("fs");
    let value = JSON.parse(fs.readFileSync(process.argv[1], "utf8"));
    for (const key of process.argv.slice(2)) value = value[key];
    process.stdout.write(String(value));
  ' "$@"
}

install_from_mounted_dmg() {
  local source="$MOUNT/Forge.app"
  [[ -d "$source" ]] || { echo 'DMG does not contain Forge.app at its root.' >&2; exit 1; }
  mkdir -p "$HOME/Applications"
  [[ ! -e "$APP" && ! -e "$STAGED_APP" ]] || { echo 'Install destination or staging path is occupied.' >&2; exit 1; }
  ditto "$source" "$STAGED_APP"
  mv "$STAGED_APP" "$APP"
}

run_cli() {
  local name=$1
  shift
  "$APP/Contents/MacOS/forge" "$@" | tee "$EVIDENCE/$name.json"
}

record_tree "$DATA_DIR" "$EVIDENCE/data-before-install.txt"
{
  echo "timestamp=$STAMP"
  echo "commit=$(git -C "$ROOT" rev-parse HEAD)"
  echo "source_status="
  git -C "$ROOT" status --short
  echo "host=$HOST_VERSION $HOST_ARCH"
  echo "account=$(id -un)"
  echo "dmg=$DMG"
  echo "dmg_sha256=$(shasum -a 256 "$DMG" | awk '{print $1}')"
  echo 'safety=explicit isolated account; canonical app, PATH link, datastore, and preferences are test-owned'
} > "$EVIDENCE/manifest.txt"

hdiutil verify "$DMG" > "$EVIDENCE/dmg-verify.txt"
hdiutil attach -readonly -nobrowse -mountpoint "$MOUNT" "$DMG" > "$EVIDENCE/dmg-attach.txt"
MOUNTED=1
install_from_mounted_dmg
record_tree "$DATA_DIR" "$EVIDENCE/data-after-install.txt"
cmp -s "$EVIDENCE/data-before-install.txt" "$EVIDENCE/data-after-install.txt"

SETUP="$APP/Contents/Resources/setup-forge-cli"
"$SETUP" | tee "$EVIDENCE/setup-first.txt"
"$SETUP" | tee "$EVIDENCE/setup-repeat.txt"
[[ "$(readlink "$LINK")" == "$APP/Contents/MacOS/forge" ]]
record_tree "$DATA_DIR" "$EVIDENCE/data-after-setup.txt"
cmp -s "$EVIDENCE/data-before-install.txt" "$EVIDENCE/data-after-setup.txt"

# The shipped setup tool is also exercised against every occupied destination in
# disposable HOME directories; this never swaps the canonical test link.
"$ROOT/scripts/test-setup-forge-cli.sh" "$SETUP" | tee "$EVIDENCE/setup-conflicts.txt"

CLI="$APP/Contents/MacOS/forge"
DESKTOP="$APP/Contents/MacOS/forge-desktop"
COMMAND_PATH=$(PATH="$HOME/.local/bin:/usr/bin:/bin" command -v forge)
SHELL_PATH=$(env PATH="$HOME/.local/bin:/usr/bin:/bin" /bin/sh -c 'command -v forge')
AGENT_PATH=$(env -i HOME="$HOME" PATH="$HOME/.local/bin:/usr/bin:/bin" /bin/sh -c 'command -v forge')
[[ "$COMMAND_PATH" == "$LINK" && "$SHELL_PATH" == "$LINK" && "$AGENT_PATH" == "$LINK" ]]
[[ "$(readlink "$LINK")" == "$CLI" && -x "$CLI" ]]
{
  echo "link=$(readlink "$LINK")"
  echo "command=$COMMAND_PATH"
  echo "shell=$SHELL_PATH"
  echo "agent_launcher=$AGENT_PATH"
  echo "absolute=$CLI"
} > "$EVIDENCE/path-resolution.txt"

mv "$APP" "$HOME/Applications/Forge moved.app"
[[ ! -e "$LINK" ]]
mv "$HOME/Applications/Forge moved.app" "$APP"
[[ -x "$LINK" ]]

APP_RELEASE=$(plutil -extract CFBundleShortVersionString raw "$APP/Contents/Info.plist")
APP_BUILD=$(plutil -extract CFBundleVersion raw "$APP/Contents/Info.plist")
CLI_HASH=$(shasum -a 256 "$CLI" | awk '{print $1}')
DESKTOP_HASH=$(shasum -a 256 "$DESKTOP" | awk '{print $1}')
record_tree "$APP" "$EVIDENCE/app-before-replacement.txt"
"$CLI" version > "$EVIDENCE/installed-version.json"
[[ "$(field "$EVIDENCE/installed-version.json" data release)" == "$APP_RELEASE" ]]
[[ "$(field "$EVIDENCE/installed-version.json" data build)" == "$APP_BUILD" ]]
[[ "$(lipo -archs "$CLI")" == arm64 && "$(lipo -archs "$DESKTOP")" == arm64 ]]
codesign --verify --deep --strict --verbose=2 "$APP" 2> "$EVIDENCE/codesign-verify.txt"
{
  echo "app_release=$APP_RELEASE"
  echo "app_build=$APP_BUILD"
  echo "cli_architecture=$(lipo -archs "$CLI")"
  echo "desktop_architecture=$(lipo -archs "$DESKTOP")"
  echo "cli_sha256=$CLI_HASH"
  echo "desktop_sha256=$DESKTOP_HASH"
  for executable in "$APP" "$CLI" "$DESKTOP"; do
    details=$(codesign -dv --verbose=4 "$executable" 2>&1)
    printf '%s\n' "$details"
    grep -qx 'Signature=adhoc' <<<"$details"
    grep -qx 'TeamIdentifier=not set' <<<"$details"
  done
} > "$EVIDENCE/installed-identity.txt"

# Version/schema are storage-neutral and run with no build tools or network.
cat > "$EVIDENCE/offline.sb" <<'EOF'
(version 1)
(allow default)
(deny network*)
EOF
env -i HOME="$HOME" PATH=/usr/bin:/bin /usr/bin/sandbox-exec -f "$EVIDENCE/offline.sb" "$CLI" version > "$EVIDENCE/offline-version.json"
env -i HOME="$HOME" PATH=/usr/bin:/bin /usr/bin/sandbox-exec -f "$EVIDENCE/offline.sb" "$CLI" schema > "$EVIDENCE/offline-schema.json"
set +e
env -i HOME="$HOME" PATH=/usr/bin:/bin /usr/bin/sandbox-exec -f "$EVIDENCE/offline.sb" \
  "$CLI" --schema-version 2 version > "$EVIDENCE/offline-unsupported-schema.json"
UNSUPPORTED_SCHEMA_STATUS=$?
set -e
[[ "$UNSUPPORTED_SCHEMA_STATUS" -eq 2 ]]
[[ "$(field "$EVIDENCE/offline-unsupported-schema.json" error code)" == invalid_input ]]
[[ ! -e "$DATA_DIR" ]]

# FG-96: project seed uses shared core; packaged CLI exercises retained data.
# Native rendering/preferences are unverified; the CLI has no project-create command.
forge_seed_release_smoke "$ROOT" "$DATA_DIR"
printf '%s\n' '{"title":"Retained ticket","stage":"to-do"}' > "$INPUTS/ticket.json"
run_cli ticket-create ticket create --project SMOKE --input "$INPUTS/ticket.json" --request-key fg86-ticket
[[ -f "$DATA" ]]

printf '%s\n' '{"name":"Retained label"}' > "$INPUTS/label.json"
run_cli label-create label create --project SMOKE --input "$INPUTS/label.json" --request-key fg86-label
LABEL_ID=$(field "$EVIDENCE/label-create.json" data label id)
printf '{"title":"Retained child","stage":"in-progress","parent_ref":"SMOKE-1","label_ids":["%s"]}\n' "$LABEL_ID" > "$INPUTS/child.json"
run_cli child-create ticket create --project SMOKE --input "$INPUTS/child.json" --request-key fg86-child
CHILD_REV=$(field "$EVIDENCE/child-create.json" data ticket revision)
printf '%s\n' '{"title":"Retained blocker","stage":"to-do"}' > "$INPUTS/blocker.json"
run_cli blocker-create ticket create --project SMOKE --input "$INPUTS/blocker.json" --request-key fg86-blocker
BLOCKER_REV=$(field "$EVIDENCE/blocker-create.json" data ticket revision)
run_cli dependency-add dependency add SMOKE-3 SMOKE-2 --expect "SMOKE-3=$BLOCKER_REV" --expect "SMOKE-2=$CHILD_REV" --request-key fg86-dependency
printf '%s\n' '{"title":"Retained trash"}' > "$INPUTS/trash.json"
run_cli trash-create ticket create --project SMOKE --input "$INPUTS/trash.json" --request-key fg86-trash-create
TRASH_REV=$(field "$EVIDENCE/trash-create.json" data ticket revision)
run_cli trash ticket trash SMOKE-4 --if-revision "$TRASH_REV" --request-key fg86-trash
printf '%s\n' '{"title":"Replay survives replacement","stage":"done"}' > "$INPUTS/replay.json"
run_cli replay-original ticket create --project SMOKE --input "$INPUTS/replay.json" --request-key fg86-replay
run_cli before-active ticket list --project SMOKE --sort created_at --direction asc
run_cli before-trash ticket list --project SMOKE --trash
sqlite3 "$DATA" ".backup '$EVIDENCE/store-before-replacement.sqlite3'"
record_tree "$PREFERENCES_DIR" "$EVIDENCE/preferences-before-replacement.txt"

# No command remains active after foreground CLI calls
# return. Replace the complete bundle while retaining the canonical datastore.
PREVIOUS_APP="$HOME/Applications/Forge.app.previous"
mv "$APP" "$PREVIOUS_APP"
install_from_mounted_dmg
rm -rf "$PREVIOUS_APP"
PREVIOUS_APP=
record_tree "$APP" "$EVIDENCE/app-after-replacement.txt"
cmp -s "$EVIDENCE/app-before-replacement.txt" "$EVIDENCE/app-after-replacement.txt"
[[ "$(shasum -a 256 "$CLI" | awk '{print $1}')" == "$CLI_HASH" ]]
[[ "$(shasum -a 256 "$DESKTOP" | awk '{print $1}')" == "$DESKTOP_HASH" ]]
[[ "$(readlink "$LINK")" == "$CLI" && -x "$LINK" ]]
run_cli replay-after-replacement ticket create --project SMOKE --input "$INPUTS/replay.json" --request-key fg86-replay
[[ "$(field "$EVIDENCE/replay-after-replacement.json" data replayed)" == true ]]
run_cli after-active ticket list --project SMOKE --sort created_at --direction asc
run_cli after-trash ticket list --project SMOKE --trash
cmp -s "$EVIDENCE/before-active.json" "$EVIDENCE/after-active.json"
cmp -s "$EVIDENCE/before-trash.json" "$EVIDENCE/after-trash.json"

# Exercise a recognized prior format through the packaged CLI. Failure and
# interruption schedules remain in the real-SQLite durability suite because
# release binaries intentionally exclude fault injection.
MIGRATION_DIR="$EVIDENCE/migration-data"
mkdir -p "$MIGRATION_DIR"
sqlite3 "$MIGRATION_DIR/forge.sqlite3" < "$ROOT/crates/forge-core/tests/fixtures/storage-v6.sql"
FORGE_ENV=test FORGE_DATA_DIR="$MIGRATION_DIR" "$CLI" project get AT > "$EVIDENCE/migration-success.json"
INCOMPATIBLE_DIR="$EVIDENCE/incompatible-data"
mkdir -p "$INCOMPATIBLE_DIR"
sqlite3 "$DATA" ".backup '$INCOMPATIBLE_DIR/forge.sqlite3'"
sqlite3 "$INCOMPATIBLE_DIR/forge.sqlite3" 'UPDATE storage_metadata SET compatibility_version = 99;'
INCOMPATIBLE_BEFORE=$(shasum -a 256 "$INCOMPATIBLE_DIR/forge.sqlite3" | awk '{print $1}')
set +e
FORGE_ENV=test FORGE_DATA_DIR="$INCOMPATIBLE_DIR" "$CLI" project list > "$EVIDENCE/incompatible.json"
INCOMPATIBLE_STATUS=$?
set -e
[[ "$INCOMPATIBLE_STATUS" -ne 0 ]]
[[ "$(field "$EVIDENCE/incompatible.json" error code)" == storage_incompatible ]]
[[ "$(shasum -a 256 "$INCOMPATIBLE_DIR/forge.sqlite3" | awk '{print $1}')" == "$INCOMPATIBLE_BEFORE" ]]
"$ROOT/scripts/run-durability-verification.sh" 2>&1 | tee "$EVIDENCE/migration-failure-interruption.log"

# Uninstall only the app and its exact Forge-owned link, then prove data and
# existing preference files are byte-identical before reinstalling the same pair.
record_tree "$DATA_DIR" "$EVIDENCE/data-before-uninstall.txt"
record_tree "$PREFERENCES_DIR" "$EVIDENCE/preferences-before-uninstall.txt"
rm "$LINK"
rm -rf "$APP"
[[ ! -e "$APP" && ! -e "$LINK" && -f "$DATA" ]]
record_tree "$DATA_DIR" "$EVIDENCE/data-after-uninstall.txt"
record_tree "$PREFERENCES_DIR" "$EVIDENCE/preferences-after-uninstall.txt"
cmp -s "$EVIDENCE/data-before-uninstall.txt" "$EVIDENCE/data-after-uninstall.txt"
cmp -s "$EVIDENCE/preferences-before-uninstall.txt" "$EVIDENCE/preferences-after-uninstall.txt"

install_from_mounted_dmg
record_tree "$APP" "$EVIDENCE/app-after-reinstall.txt"
cmp -s "$EVIDENCE/app-before-replacement.txt" "$EVIDENCE/app-after-reinstall.txt"
[[ "$(shasum -a 256 "$APP/Contents/MacOS/forge" | awk '{print $1}')" == "$CLI_HASH" ]]
[[ "$(shasum -a 256 "$APP/Contents/MacOS/forge-desktop" | awk '{print $1}')" == "$DESKTOP_HASH" ]]
"$APP/Contents/Resources/setup-forge-cli" | tee "$EVIDENCE/setup-reinstall.txt"
run_cli replay-after-reinstall ticket create --project SMOKE --input "$INPUTS/replay.json" --request-key fg86-replay
[[ "$(field "$EVIDENCE/replay-after-reinstall.json" data replayed)" == true ]]
run_cli after-reinstall-active ticket list --project SMOKE --sort created_at --direction asc
run_cli after-reinstall-trash ticket list --project SMOKE --trash
cmp -s "$EVIDENCE/before-active.json" "$EVIDENCE/after-reinstall-active.json"
cmp -s "$EVIDENCE/before-trash.json" "$EVIDENCE/after-reinstall-trash.json"

record_tree "$DATA_DIR" "$EVIDENCE/data-after-reinstall.txt"
record_tree "$PREFERENCES_DIR" "$EVIDENCE/preferences-after-reinstall.txt"
{
  echo 'result=inconclusive'
  echo 'installation_data_neutral=true'
  echo 'replacement_complete_bundle=true'
  echo 'receipt_replay_retained=true'
  echo 'uninstall_preserved_domain_data=true'
  echo 'coverage_gap=native GUI, quit, and rendered preference persistence retired by FG-96; no GUI run performed'
  echo 'runtime_network=denied for version/schema checks'
  echo 'runtime_path=/usr/bin:/bin'
  echo 'limitation=no distinct older release artifact exists; stale incompatible executable behavior is covered by the retained durability/compatibility evidence, not relabeled as an exact-package replacement result'
} > "$EVIDENCE/result.txt"

hdiutil detach "$MOUNT" >/dev/null
MOUNTED=0
printf 'FG-86 install/reinstall scenarios passed, but stale predecessor acceptance remains inconclusive. Evidence: %s\n' "$EVIDENCE" >&2
exit 1
