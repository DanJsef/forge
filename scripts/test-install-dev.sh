#!/bin/bash
# Runs the developer install in temporary homes, with stand-ins for the build tools only.
set -euo pipefail

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
TEST_ROOT=$(mktemp -d "${TMPDIR:-/tmp}/forge-install-dev-test.XXXXXX")
APP_PID=
cleanup() {
  close_app
  rm -rf "${TEST_ROOT:?}"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

fail() {
  printf 'FAIL: %s\n' "$1" >&2
  [[ ! -f "$TEST_ROOT/output" ]] || cat "$TEST_ROOT/output" >&2
  exit 1
}

# A copy of the scripts, so its build output never lands in this checkout.
REPO="$TEST_ROOT/repo"
TOOLS="$TEST_ROOT/tools"
KNOBS="$TEST_ROOT/knobs"
mkdir -p "$REPO/scripts" "$TOOLS"
cp "$ROOT/scripts/"{install-dev,build-developer,release-signing}.sh "$REPO/scripts/"
cp "$ROOT/release.env" "$REPO/"
printf '#include <unistd.h>\nint main(void) { sleep(120); return 0; }\n' > "$TEST_ROOT/desktop.c"
cc -o "$TEST_ROOT/desktop" "$TEST_ROOT/desktop.c"

# make_app PATH IDENTIFIER VERSION [KIND]
make_app() {
  mkdir -p "$1/Contents/MacOS"
  plutil -create xml1 "$1/Contents/Info.plist"
  plutil -insert CFBundleIdentifier -string "$2" "$1/Contents/Info.plist"
  plutil -insert CFBundleExecutable -string forge-desktop "$1/Contents/Info.plist"
  cp "$TEST_ROOT/desktop" "$1/Contents/MacOS/forge-desktop"
  printf '#!/bin/sh\necho '\''{"data":{"release":"%s","kind":"%s"}}'\''\n' "$3" "${4:-developer}" > "$1/Contents/MacOS/forge"
  chmod +x "$1/Contents/MacOS/forge"
  codesign --force --sign - "$1/Contents/MacOS/forge" 2>/dev/null
  codesign --force --sign - "$1" 2>/dev/null
}
export TEST_ROOT KNOBS
export -f make_app

cat > "$TOOLS/cargo" <<'TOOL'
#!/bin/bash
: > "$KNOBS/built"
mkdir -p target/aarch64-apple-darwin/release
cp "$TEST_ROOT/desktop" target/aarch64-apple-darwin/release/forge # The build signs it.
TOOL
cat > "$TOOLS/npm" <<'TOOL'
#!/bin/bash
set -e
[[ -z "${FORGE_BUILD_KIND:-}" ]] || { echo 'built as a release' >&2; exit 1; }
[[ ! -e "$KNOBS/build-fails" ]] || exit 1
make_app "target/aarch64-apple-darwin/release/bundle/macos/Forge Dev.app" \
  dev.danieljosef.forge.dev "$(cat "$KNOBS/version")" "$(cat "$KNOBS/kind")"
if [[ -e "$KNOBS/open-during-build" ]]; then
  "$HOME/Applications/Forge Dev.app/Contents/MacOS/forge-desktop" >/dev/null 2>&1 &
  echo $! > "$KNOBS/open-during-build"
fi
TOOL
# Each fails the one call whose arguments contain the text in its knob, and is the real tool otherwise.
for tool in mv ln; do
  cat > "$TOOLS/$tool" <<TOOL
#!/bin/bash
if [[ -s "\$KNOBS/$tool-fails" && "\$*" == *"\$(cat "\$KNOBS/$tool-fails")"* ]]; then
  echo "$tool stand-in failed" >&2
  exit 1
fi
exec /bin/$tool "\$@"
TOOL
done
chmod +x "$TOOLS"/*

new_home() {
  HOME_DIR="$TEST_ROOT/homes/$1"
  APPS="$HOME_DIR/Applications"
  DEV="$APPS/Forge Dev.app"
  OLD="$APPS/Forge.app"
  LINK="$HOME_DIR/.local/bin/forge"
  DATA="$HOME_DIR/Library/Application Support/Forge"
  mkdir -p "$DATA"
  printf 'tickets\n' > "$DATA/forge.sqlite3"
  # shellcheck disable=SC2016
  printf 'export PATH="$HOME/.local/bin:$PATH"\n' > "$HOME_DIR/.zshrc"
  rm -rf "${KNOBS:?}"
  mkdir "$KNOBS"
  echo 1.0.0 > "$KNOBS/version"
  echo developer > "$KNOBS/kind"
}

earlier_app() {
  mkdir -p "$APPS" "$(dirname "$LINK")"
  make_app "$OLD" "${1:-works.earendil.forge}" 0.19.0
}
earlier_install() {
  earlier_app
  ln -s "$OLD/Contents/MacOS/forge" "$LINK"
}

run_install() {
  env HOME="$HOME_DIR" SHELL=/bin/zsh FORGE_BUILD_KIND=release PATH="$TOOLS:/usr/bin:/bin:/usr/sbin:/sbin" \
    "$REPO/scripts/install-dev.sh" > "$TEST_ROOT/output" 2>&1
}
installs() { run_install || fail "$1"; }
refuses() { if run_install; then fail "$1"; fi; }
says() { grep -Fq -- "$1" "$TEST_ROOT/output" || fail "message does not contain: $1"; }
runs_version() { [[ "$("$1")" == *"\"$2\""* ]] || fail "$1 is not version $2"; }
snapshot() { (cd "$1" && find . -exec stat -f '%N %i %m %z %Y' {} + | sort); }
nothing_left_over() {
  [[ -z "$(find "$APPS" -mindepth 1 -maxdepth 1 -name '.*')" ]] || fail "$1 left files in Applications"
}
open_app() {
  "$1/Contents/MacOS/forge-desktop" &
  APP_PID=$!
  sleep 0.3
}
close_app() {
  [[ -z "$APP_PID" ]] || { kill "$APP_PID" && wait "$APP_PID"; } 2>/dev/null || true
  APP_PID=
}

# The first run replaces the hand-copied app and its link; the next one updates.
new_home first
earlier_install
data_before=$(snapshot "$DATA")
installs 'first install failed'
runs_version "$LINK" 1.0.0
[[ "$(readlink "$LINK")" == "$DEV/Contents/MacOS/forge" ]] || fail 'the link is not to Forge Dev'
[[ ! -e "$OLD" ]] || fail 'the earlier app stayed behind'
echo 1.1.0 > "$KNOBS/version"
installs 'update failed'
runs_version "$LINK" 1.1.0
nothing_left_over 'an update'
[[ "$(snapshot "$DATA")" == "$data_before" ]] || fail 'Forge data was touched'
if grep -Fq PATH "$TEST_ROOT/output"; then fail 'a working PATH was reported as wrong'; fi

# A clean Mac has neither folder yet.
new_home clean
installs 'install on a clean Mac failed'
runs_version "$LINK" 1.0.0

# Open apps, including one opened while the build runs.
new_home open
earlier_install
before=$(snapshot "$HOME_DIR")
open_app "$OLD"
refuses 'installed while the earlier app was open'
close_app
says "$OLD"
[[ "$(snapshot "$HOME_DIR")" == "$before" && ! -e "$KNOBS/built" ]] || fail 'a refused install changed something'
installs 'install after closing the earlier app failed'
before=$(snapshot "$DEV")
open_app "$DEV"
refuses 'installed while Forge Dev was open'
close_app
says "$DEV"
[[ "$(snapshot "$DEV")" == "$before" ]] || fail 'a refused update changed the app'
: > "$KNOBS/open-during-build"
refuses 'replaced an app opened during the build'
APP_PID=$(cat "$KNOBS/open-during-build")
close_app
[[ "$(snapshot "$DEV")" == "$before" ]] || fail 'an app opened during the build was changed'
nothing_left_over 'an app opened during the build'
rm "$KNOBS/open-during-build"
make_app "$TEST_ROOT/release/Forge.app" dev.danieljosef.forge 1.0.0 release
open_app "$TEST_ROOT/release/Forge.app"
installs 'an open release stopped the install'
close_app

# Things that are not Forge's own.
new_home foreign-app
earlier_app dev.danieljosef.forge
before=$(snapshot "$OLD")
installs 'an unrelated Forge.app stopped the install'
says "$OLD"
[[ "$(snapshot "$OLD")" == "$before" ]] || fail 'an unrelated Forge.app was changed'
for kind in file directory link broken-link link-to-unrelated-app app app-link; do
  new_home "occupied-$kind"
  earlier_app
  occupied=$LINK
  case "$kind" in
    file) echo mine > "$LINK" ;;
    directory) mkdir "$LINK" ;;
    link) ln -s /bin/ls "$LINK" ;;
    broken-link) ln -s "$HOME_DIR/missing" "$LINK" ;;
    link-to-unrelated-app)
      plutil -replace CFBundleIdentifier -string com.example.other "$OLD/Contents/Info.plist"
      ln -s "$OLD/Contents/MacOS/forge" "$LINK"
      ;;
    app)
      occupied=$DEV
      make_app "$DEV" com.example.other 1.0.0
      ;;
    app-link)
      occupied=$DEV
      ln -s "$OLD" "$DEV"
      ;;
  esac
  before=$(snapshot "$HOME_DIR")
  refuses "replaced an unrelated $kind"
  says "$occupied"
  [[ "$(snapshot "$HOME_DIR")" == "$before" ]] || fail "refusing an unrelated $kind changed something"
done

# Failures part way.
new_home failures
earlier_install
echo "$DEV/Contents/MacOS/forge $APPS" > "$KNOBS/ln-fails"
refuses 'a failed link was not reported'
says 'ln stand-in failed'
runs_version "$LINK" 0.19.0
rm "$KNOBS/ln-fails"
installs 'running again after a failure did not finish'
runs_version "$LINK" 1.0.0
[[ ! -e "$OLD" ]] || fail 'running again did not retire the earlier app'
echo 1.1.0 > "$KNOBS/version"
: > "$KNOBS/build-fails"
refuses 'a failed build was not reported'
runs_version "$LINK" 1.0.0
rm "$KNOBS/build-fails"
echo "new/Forge Dev.app $DEV" > "$KNOBS/mv-fails"
refuses 'a failed replacement was not reported'
says 'mv stand-in failed'
runs_version "$LINK" 1.0.0
nothing_left_over 'a failed replacement'
rm "$KNOBS/mv-fails"
echo release > "$KNOBS/kind"
refuses 'installed a release as Forge Dev'
runs_version "$LINK" 1.0.0

# What a login shell runs. The $HOME and $PATH below belong to that shell.
# shellcheck disable=SC2016
{
  path_change='export PATH="$HOME/.local/bin:$PATH"'
  new_home shadowed
  mkdir "$HOME_DIR/other"
  printf '#!/bin/sh\n' > "$HOME_DIR/other/forge"
  chmod +x "$HOME_DIR/other/forge"
  printf 'echo welcome\nexport PATH="$HOME/other:$HOME/.local/bin:$PATH"\n' > "$HOME_DIR/.zshrc"
  shell_file=$(cat "$HOME_DIR/.zshrc")
  installs 'another forge on PATH failed the install'
  says "$HOME_DIR/other/forge"
  says "$path_change"
  [[ "$(cat "$HOME_DIR/.zshrc")" == "$shell_file" ]] || fail 'a shell file was edited'
  printf 'export PATH=/usr/bin:/bin\n' > "$HOME_DIR/.zshrc"
  installs 'a PATH without forge failed the install'
  says 'finds no forge'
  says "$path_change"
  printf '%s\nalias forge=other-tool\n' "$path_change" > "$HOME_DIR/.zshrc"
  installs 'an alias failed the install'
  says 'other-tool'
  printf 'sleep 60\n' > "$HOME_DIR/.zshrc"
  installs 'a shell that hangs failed the install'
  says 'did not answer'
}

printf 'install-dev checks passed\n'
