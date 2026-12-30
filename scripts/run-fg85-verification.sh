#!/bin/bash
set -euo pipefail

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
# shellcheck disable=SC1091
source "$ROOT/scripts/release-runtime.sh"
[[ "$#" -eq 1 ]] || { echo 'usage: run-fg85-verification.sh /exact/path/to/Forge.app' >&2; exit 2; }
[[ "$(uname -s)" == Darwin ]] || { echo 'FG-85 release verification requires macOS.' >&2; exit 1; }

APP=$(cd "$(dirname "$1")" && pwd -P)/$(basename "$1")
CLI="$APP/Contents/MacOS/forge"
DESKTOP="$APP/Contents/MacOS/forge-desktop"
[[ -d "$APP" && -x "$CLI" && -x "$DESKTOP" ]] || { echo "Packaged Forge executables not found: $APP" >&2; exit 1; }
if pgrep -f -x -- "$DESKTOP" >/dev/null; then
  echo 'The supplied packaged desktop is already running; refusing to interfere with it.' >&2
  exit 1
fi

for tool in cargo codesign lsof node otool plutil shasum sqlite3 strings; do
  command -v "$tool" >/dev/null || { echo "$tool is required; no toolchain will be installed." >&2; exit 1; }
done

STAMP=$(date -u +%Y%m%dT%H%M%SZ)
EVIDENCE_ROOT="$ROOT/target/fg85-evidence"
EVIDENCE_DIR="$EVIDENCE_ROOT/$STAMP"
[[ ! -e "$EVIDENCE_DIR" ]] || { echo "Evidence path already exists: $EVIDENCE_DIR" >&2; exit 1; }
DATA_DIR="$EVIDENCE_DIR/data"
INPUT_DIR="$EVIDENCE_DIR/inputs"
HOME_DIR="$EVIDENCE_DIR/home"
PROFILE="$EVIDENCE_DIR/offline.sb"
mkdir -p "$DATA_DIR" "$INPUT_DIR" "$HOME_DIR"
chmod 700 "$DATA_DIR" "$HOME_DIR"

forge_write_offline_profile "$PROFILE"

DESKTOP_PID=
FULL_MOUNT=
cleanup() {
  if [[ -n "$FULL_MOUNT" ]] && mount | grep -Fq " on $FULL_MOUNT "; then
    hdiutil detach "$FULL_MOUNT" >/dev/null || true
  fi
  forge_stop_packaged_desktop "$DESKTOP" "$DESKTOP_PID"
}
trap cleanup EXIT HUP INT TERM

restricted() {
  local data_dir=$1
  shift
  forge_restricted "$PROFILE" "$HOME_DIR" "$data_dir" "$@"
}

run_cli() {
  local name=$1
  shift
  restricted "$DATA_DIR" "$CLI" "$@" | tee "$EVIDENCE_DIR/$name.json"
}

field() {
  local file=$1
  shift
  node -e '
    const fs = require("fs");
    let value = JSON.parse(fs.readFileSync(process.argv[1], "utf8"));
    for (const key of process.argv.slice(2)) value = value[key];
    process.stdout.write(String(value));
  ' "$file" "$@"
}

expect_failure() {
  local name=$1 expected_code=$2 data_dir=$3
  shift 3
  set +e
  restricted "$data_dir" "$CLI" "$@" > "$EVIDENCE_DIR/$name.json" 2> "$EVIDENCE_DIR/$name.stderr"
  local status=$?
  set -e
  [[ "$status" -ne 0 ]] || { echo "$name unexpectedly succeeded" >&2; exit 1; }
  [[ "$(field "$EVIDENCE_DIR/$name.json" error code)" == "$expected_code" ]] || {
    echo "$name did not return $expected_code" >&2
    cat "$EVIDENCE_DIR/$name.json" >&2
    exit 1
  }
}

{
  printf 'timestamp=%s\n' "$STAMP"
  printf 'commit=%s\n' "$(git -C "$ROOT" rev-parse HEAD)"
  printf 'source_status=\n'
  git -C "$ROOT" status --short
  printf 'app=%s\n' "$APP"
  printf 'uname=%s\n' "$(uname -a)"
  printf 'cli_sha256=%s\n' "$(shasum -a 256 "$CLI" | awk '{print $1}')"
  printf 'desktop_sha256=%s\n' "$(shasum -a 256 "$DESKTOP" | awk '{print $1}')"
  printf 'capability_sha256=%s\n' "$(shasum -a 256 "$ROOT/src-tauri/capabilities/default.json" | awk '{print $1}')"
  printf 'tauri_config_sha256=%s\n' "$(shasum -a 256 "$ROOT/src-tauri/tauri.conf.json" | awk '{print $1}')"
  printf 'safety=disposable FORGE_DATA_DIR and HOME only; no installed app, PATH command, default datastore, TCC setting, or WAL file is replaced or removed\n'
} > "$EVIDENCE_DIR/identity.txt"

plutil -p "$APP/Contents/Info.plist" > "$EVIDENCE_DIR/info-plist.txt"
codesign -d --entitlements - "$APP" > "$EVIDENCE_DIR/entitlements.plist" 2> "$EVIDENCE_DIR/entitlements.stderr"
if [[ ! -s "$EVIDENCE_DIR/entitlements.plist" ]]; then
  printf '%s\n' '<no entitlements>' > "$EVIDENCE_DIR/entitlements.txt"
else
  plutil -lint "$EVIDENCE_DIR/entitlements.plist" > "$EVIDENCE_DIR/entitlements.txt"
fi
codesign -dvvv "$APP" > /dev/null 2> "$EVIDENCE_DIR/codesign.txt"
otool -L "$CLI" "$DESKTOP" > "$EVIDENCE_DIR/dynamic-dependencies.txt"
find "$APP/Contents" -type f -print | sort > "$EVIDENCE_DIR/bundle-files.txt"
SHIPPED_CAPABILITY="$APP/Contents/Resources/default-capability.json"
[[ -f "$SHIPPED_CAPABILITY" ]] || { echo 'The package does not contain its capability manifest.' >&2; exit 1; }
cp "$SHIPPED_CAPABILITY" "$EVIDENCE_DIR/capability.json"
cp "$ROOT/src-tauri/tauri.conf.json" "$EVIDENCE_DIR/tauri-config.json"
[[ "$(shasum -a 256 "$SHIPPED_CAPABILITY" | awk '{print $1}')" == "$(shasum -a 256 "$ROOT/src-tauri/capabilities/default.json" | awk '{print $1}')" ]]

node -e '
  const fs = require("fs");
  const capability = JSON.parse(fs.readFileSync(process.argv[1], "utf8"));
  if (JSON.stringify(capability.permissions) !== JSON.stringify(["core:default"])) process.exit(1);
  if (JSON.stringify(capability.windows) !== JSON.stringify(["main"])) process.exit(1);
' "$SHIPPED_CAPABILITY"
if grep -Eq 'tauri-plugin-(fs|shell|sql|http|upload|websocket)' "$ROOT/src-tauri/Cargo.toml"; then
  echo 'A broad filesystem, shell, SQL, or network Tauri plugin entered the release adapter.' >&2
  exit 1
fi
if grep -Eqi 'com\.apple\.security\.(network|files\.|get-ticket-allow)|disable-library-validation' "$EVIDENCE_DIR/entitlements.plist"; then
  echo 'Unexpected broad entitlement found.' >&2
  exit 1
fi
RELEASE_STRINGS="$EVIDENCE_DIR/release-strings.txt"
strings "$CLI" "$DESKTOP" > "$RELEASE_STRINGS"
for debug_name in FORGE_TEST_FAULT_POINT FORGE_TEST_FAULT_MARKER FORGE_TEST_FAULT_ACTION FORGE_TEST_SQLITE_MAX_PAGE_COUNT; do
  if grep -F "$debug_name" "$RELEASE_STRINGS" >/dev/null; then
    echo "Debug-only control shipped in release binaries: $debug_name" >&2
    exit 1
  fi
done

# Build tools seed disposable state before runtime isolation. The packaged app
# and every packaged CLI command below run with network denied and a PATH that
# contains no Node, Rust, Cargo, or development server.
forge_seed_release_smoke "$ROOT" "$DATA_DIR"

restricted "$DATA_DIR" "$DESKTOP" > "$EVIDENCE_DIR/desktop.stdout" 2> "$EVIDENCE_DIR/desktop.stderr" &
DESKTOP_PID=$!
sleep 3
if ! kill -0 "$DESKTOP_PID" 2>/dev/null; then
  wait "$DESKTOP_PID" || true
  echo 'Packaged desktop did not stay running while network was denied.' >&2
  cat "$EVIDENCE_DIR/desktop.stderr" >&2
  exit 1
fi
lsof -Pan -p "$DESKTOP_PID" -i > "$EVIDENCE_DIR/desktop-network.txt" 2>&1 || true
if grep -Eq ' (TCP|UDP) ' "$EVIDENCE_DIR/desktop-network.txt"; then
  echo 'Packaged desktop opened an IP network socket.' >&2
  cat "$EVIDENCE_DIR/desktop-network.txt" >&2
  exit 1
fi
lsof -Pan -p "$DESKTOP_PID" -U > "$EVIDENCE_DIR/desktop-local-ipc.txt" 2>&1 || true
forge_stop_packaged_desktop "$DESKTOP" "$DESKTOP_PID"
DESKTOP_PID=

run_cli schema schema
printf '%s\n' '{"name":"Offline"}' > "$INPUT_DIR/label.json"
run_cli label-create label create --project SMOKE --input "$INPUT_DIR/label.json" --request-key fg85-label
LABEL_ID=$(field "$EVIDENCE_DIR/label-create.json" data label id)

cat > "$INPUT_DIR/parent.json" <<EOF
{"title":"Offline parent","stage":"to-do","description":"# Notes\\n\\n- local list\\n\\n\u0060\u0060\u0060ts\\nconst local = true;\\n\u0060\u0060\u0060\\n\\n[Web](https://example.invalid/docs) [Local](file:///etc/passwd) ![Remote](https://example.invalid/pixel.png)\\n\\n<iframe src=\"https://example.invalid/embed\"></iframe>","label_ids":["$LABEL_ID"]}
EOF
run_cli parent-create ticket create --project SMOKE --input "$INPUT_DIR/parent.json" --request-key fg85-parent
PARENT_REV=$(field "$EVIDENCE_DIR/parent-create.json" data ticket revision)

printf '%s\n' '{"title":"Offline child","parent_ref":"SMOKE-1"}' > "$INPUT_DIR/child.json"
run_cli child-create ticket create --project SMOKE --input "$INPUT_DIR/child.json" --request-key fg85-child
CHILD_REV=$(field "$EVIDENCE_DIR/child-create.json" data ticket revision)
printf '%s\n' '{"title":"Offline blocker"}' > "$INPUT_DIR/blocker.json"
run_cli blocker-create ticket create --project SMOKE --input "$INPUT_DIR/blocker.json" --request-key fg85-blocker
BLOCKER_REV=$(field "$EVIDENCE_DIR/blocker-create.json" data ticket revision)

run_cli dependency-add dependency add SMOKE-3 SMOKE-2 \
  --expect "SMOKE-3=$BLOCKER_REV" --expect "SMOKE-2=$CHILD_REV" --request-key fg85-dependency-add
BLOCKER_REV=$(field "$EVIDENCE_DIR/dependency-add.json" data blocker revision)
CHILD_REV=$(field "$EVIDENCE_DIR/dependency-add.json" data dependent revision)
run_cli dependency-remove dependency remove SMOKE-3 SMOKE-2 \
  --expect "SMOKE-3=$BLOCKER_REV" --expect "SMOKE-2=$CHILD_REV" --request-key fg85-dependency-remove
BLOCKER_REV=$(field "$EVIDENCE_DIR/dependency-remove.json" data blocker revision)
CHILD_REV=$(field "$EVIDENCE_DIR/dependency-remove.json" data dependent revision)
run_cli dependency-readd dependency add SMOKE-3 SMOKE-2 \
  --expect "SMOKE-3=$BLOCKER_REV" --expect "SMOKE-2=$CHILD_REV" --request-key fg85-dependency-readd
CHILD_REV=$(field "$EVIDENCE_DIR/dependency-readd.json" data dependent revision)

printf '%s\n' '{"title":"Edited offline child","stage":"in-progress"}' > "$INPUT_DIR/edit.json"
run_cli ticket-edit ticket update SMOKE-2 --input "$INPUT_DIR/edit.json" --if-revision "$CHILD_REV" --request-key fg85-edit
CHILD_REV=$(field "$EVIDENCE_DIR/ticket-edit.json" data ticket revision)
run_cli ticket-read ticket get SMOKE-2
run_cli hierarchy-navigation ticket list --project SMOKE --descendants-of SMOKE-1 --sort title --direction asc
run_cli label-navigation ticket list --project SMOKE --label "$LABEL_ID" --sort title --direction asc

# Guard and domain failures are asserted against the packaged binary and the
# same store without altering the current ticket or its retained Markdown.
printf '%s\n' '{"title":"Must not save"}' > "$INPUT_DIR/stale.json"
expect_failure stale-read revision_conflict "$DATA_DIR" ticket update SMOKE-2 \
  --input "$INPUT_DIR/stale.json" --if-revision stale-revision --request-key fg85-stale
expect_failure domain-failure invalid_input "$DATA_DIR" dependency add SMOKE-2 SMOKE-2 \
  --expect "SMOKE-2=$CHILD_REV" --request-key fg85-self-link

run_cli trash-preview ticket trash SMOKE-1 --if-revision "$PARENT_REV" --dry-run
run_cli trash ticket trash SMOKE-1 --if-revision "$PARENT_REV" --request-key fg85-trash
run_cli trash-list ticket list --project SMOKE --trash
run_cli trashed-parent ticket get SMOKE-1 --include-trash
run_cli trashed-child ticket get SMOKE-2 --include-trash
PARENT_TRASH_REV=$(field "$EVIDENCE_DIR/trashed-parent.json" data revision)
CHILD_TRASH_REV=$(field "$EVIDENCE_DIR/trashed-child.json" data revision)
printf '{"tickets":[{"ref":"SMOKE-1","expected_revision":"%s"},{"ref":"SMOKE-2","expected_revision":"%s"}]}\n' \
  "$PARENT_TRASH_REV" "$CHILD_TRASH_REV" > "$INPUT_DIR/restore.json"
run_cli restore ticket restore --input "$INPUT_DIR/restore.json" --request-key fg85-restore
run_cli final-list ticket list --project SMOKE --sort created_at --direction asc
run_cli project-read project get SMOKE
PROJECT_REV=$(field "$EVIDENCE_DIR/project-read.json" data revision)
run_cli project-archive project archive SMOKE --if-revision "$PROJECT_REV" --request-key fg85-project-archive
ARCHIVED_REV=$(field "$EVIDENCE_DIR/project-archive.json" data project revision)
run_cli archived-navigation project list --include-archived
run_cli project-restore project restore SMOKE --if-revision "$ARCHIVED_REV" --request-key fg85-project-restore

# Bound real SQLite lock contention while retaining the ordinary database and
# WAL. The lock holder uses SQLite itself; no recovery files are deleted.
printf '%s\n' '{"title":"Contended write"}' > "$INPUT_DIR/contended.json"
({ printf 'BEGIN EXCLUSIVE;\n'; sleep 7; printf 'COMMIT;\n'; } | sqlite3 "$DATA_DIR/forge.sqlite3") &
LOCK_PID=$!
sleep 1
expect_failure contention contention "$DATA_DIR" ticket create --project SMOKE \
  --input "$INPUT_DIR/contended.json" --request-key fg85-contended
wait "$LOCK_PID"

# Exercise real SQLITE_FULL on a disposable bounded disk image, then enlarge
# that same volume and prove the identical keyed request succeeds rather than
# being consumed. The database and its normal SQLite recovery files stay intact.
FULL_IMAGE="$EVIDENCE_DIR/full-volume.dmg"
FULL_MOUNT="$EVIDENCE_DIR/full-volume"
FULL_DIR="$FULL_MOUNT/data"
mkdir -p "$FULL_MOUNT"
hdiutil create -quiet -size 5m -fs HFS+ -volname "ForgeFG85-$STAMP" "$FULL_IMAGE"
hdiutil attach -quiet -nobrowse -mountpoint "$FULL_MOUNT" "$FULL_IMAGE"
mkdir -p "$FULL_DIR"
forge_seed_release_smoke "$ROOT" "$FULL_DIR"
node -e 'require("fs").writeFileSync(process.argv[1], JSON.stringify({title:"Too large",description:"x".repeat(16*1024*1024)}))' "$INPUT_DIR/large.json"
expect_failure disk-full storage "$FULL_DIR" ticket create --project SMOKE --input "$INPUT_DIR/large.json" --request-key fg85-full
hdiutil detach "$FULL_MOUNT" >/dev/null
hdiutil resize -size 32m "$FULL_IMAGE" > "$EVIDENCE_DIR/full-volume-resize.txt"
hdiutil attach -quiet -nobrowse -mountpoint "$FULL_MOUNT" "$FULL_IMAGE"
restricted "$FULL_DIR" "$CLI" ticket create --project SMOKE --input "$INPUT_DIR/large.json" --request-key fg85-full \
  > "$EVIDENCE_DIR/disk-full-retry.json"
[[ "$(field "$EVIDENCE_DIR/disk-full-retry.json" data replayed)" == false ]]
hdiutil detach "$FULL_MOUNT" >/dev/null
FULL_MOUNT=

CORRUPT_DIR="$EVIDENCE_DIR/corrupt-data"
mkdir -p "$CORRUPT_DIR"
printf 'not sqlite' > "$CORRUPT_DIR/forge.sqlite3"
CORRUPT_BEFORE=$(shasum -a 256 "$CORRUPT_DIR/forge.sqlite3" | awk '{print $1}')
expect_failure corrupt-open storage_corrupt "$CORRUPT_DIR" project list
[[ "$(shasum -a 256 "$CORRUPT_DIR/forge.sqlite3" | awk '{print $1}')" == "$CORRUPT_BEFORE" ]]

INCOMPATIBLE_DIR="$EVIDENCE_DIR/incompatible-data"
mkdir -p "$INCOMPATIBLE_DIR"
sqlite3 "$INCOMPATIBLE_DIR/forge.sqlite3" 'CREATE TABLE unrelated(value TEXT);'
INCOMPATIBLE_BEFORE=$(shasum -a 256 "$INCOMPATIBLE_DIR/forge.sqlite3" | awk '{print $1}')
expect_failure incompatible-open storage_incompatible "$INCOMPATIBLE_DIR" project list
[[ "$(shasum -a 256 "$INCOMPATIBLE_DIR/forge.sqlite3" | awk '{print $1}')" == "$INCOMPATIBLE_BEFORE" ]]

OPEN_DIR="$EVIDENCE_DIR/open-data"
mkdir -p "$OPEN_DIR"
forge_seed_release_smoke "$ROOT" "$OPEN_DIR"
chmod 000 "$OPEN_DIR/forge.sqlite3"
expect_failure permission-open storage_open "$OPEN_DIR" project list
chmod 600 "$OPEN_DIR/forge.sqlite3"

[[ "$(stat -f '%OLp' "$DATA_DIR")" == 700 ]]
for file in "$DATA_DIR"/forge.sqlite3*; do
  [[ -e "$file" ]] || continue
  [[ "$(stat -f '%OLp' "$file")" == 600 ]]
done
stat -f '%Sp %OLp %N' "$DATA_DIR" "$DATA_DIR"/forge.sqlite3* > "$EVIDENCE_DIR/data-permissions.txt"

{
  printf 'result=passed\n'
  printf 'runtime_network=denied by sandbox-exec; no packaged desktop IP listener observed\n'
  printf 'runtime_path=/usr/bin:/bin\n'
  printf 'package_tools=node/rust/cargo/dev server absent from runtime PATH\n'
  printf 'trust_boundary=local account and private application-data permissions; no malicious same-account filesystem-process protection claimed\n'
  printf 'preferences=isolated disposable HOME separate from FORGE_DATA_DIR; no domain reset performed\n'
} > "$EVIDENCE_DIR/result.txt"

printf 'FG-85 release verification passed. Evidence: %s\n' "$EVIDENCE_DIR"
