#!/bin/bash
# Builds the current source and installs it as Forge Dev, or updates it. Never opens Forge's data.
set -euo pipefail

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"

APP="$HOME/Applications/Forge Dev.app"
CLI="$APP/Contents/MacOS/forge"
APP_ID=dev.danieljosef.forge.dev
# The app installed by hand before Forge Dev existed.
EARLIER_APP="$HOME/Applications/Forge.app"
EARLIER_ID=works.earendil.forge
LINK="$HOME/.local/bin/forge"

stop() {
  printf 'Forge Dev install: %s\n' "$1" >&2
  exit 1
}

exists() { [[ -e "$1" || -L "$1" ]]; }

is_app() {
  [[ -d "$1" && ! -L "$1" ]] &&
    [[ "$(plutil -extract CFBundleIdentifier raw "$1/Contents/Info.plist" 2>/dev/null)" == "$2" ]]
}

# lsof, because pgrep leaves out its own ancestors: Forge itself when an agent runs this.
require_closed() {
  if [[ -n "$(lsof -t -a -d txt -- "$1/Contents/MacOS/forge-desktop" 2>/dev/null)" ]]; then
    stop "$1 is open. Quit it, then run this again. Nothing was installed."
  fi
}

link_is_ours() {
  [[ -L "$LINK" ]] || return 1
  case "$(readlink "$LINK")" in
    "$CLI") ;;
    "$EARLIER_APP/Contents/MacOS/forge") is_app "$EARLIER_APP" "$EARLIER_ID" || ! exists "$EARLIER_APP" ;;
    *) return 1 ;;
  esac
}

check_destinations() {
  if exists "$APP"; then
    is_app "$APP" "$APP_ID" || stop "$APP is not Forge Dev, so it was left alone. Move it away, then run this again."
    require_closed "$APP"
  fi
  if is_app "$EARLIER_APP" "$EARLIER_ID"; then require_closed "$EARLIER_APP"; fi
  if exists "$LINK" && ! link_is_ours; then
    stop "$LINK is not Forge's own link, so it was left alone. Move it away, then run this again."
  fi
}

# Prints what `forge` means in a new login shell. Fails when the shell does not answer.
login_shell_forge() {
  local answer="$STAGING/login-shell"
  # A session of its own keeps an interactive shell off this terminal; the alarm ends one that hangs.
  # The answer goes to a file because programs started by shell files can hold a pipe open.
  perl -MPOSIX -e '
    my $pid = fork // exit 1;
    if (!$pid) { setsid(); exec @ARGV or exit 1 }
    $SIG{ALRM} = sub { kill "KILL", -$pid; exit 1 };
    alarm 10;
    waitpid $pid, 0;
  ' env -i HOME="$HOME" USER="$(id -un)" LOGNAME="$(id -un)" SHELL="$1" TERM="${TERM:-dumb}" \
    PATH=/usr/bin:/bin:/usr/sbin:/sbin \
    "$1" -i -l -c 'echo; echo forge-is:; command -v forge; echo forge-end:' </dev/null >"$answer" 2>/dev/null || return 1
  grep -qx 'forge-end:' "$answer" || return 1
  sed -n '/^forge-is:$/,/^forge-end:$/p' "$answer" | sed '1d;$d'
}

report_login_shell() {
  local shell=${SHELL:-/bin/zsh} found
  if ! found=$(login_shell_forge "$shell"); then
    printf 'Could not check which forge a login shell runs: %s did not answer. Run: command -v forge\n' "$shell"
    return
  fi
  [[ ! "$found" -ef "$CLI" ]] || return 0
  case "$found" in
    '') printf '\nA login shell finds no forge.' ;;
    /*) printf '\nA login shell runs another forge: %s.' "$found" ;;
    *)
      printf '\nA login shell does not run Forge Dev, because its startup files define forge as:\n%s\nRemove that definition.\n' "$found"
      return
      ;;
  esac
  # shellcheck disable=SC2016
  printf ' To run Forge Dev, put this after every other PATH change in your shell startup file (for zsh, ~/.zshrc):\n\n  export PATH="$HOME/.local/bin:$PATH"\n\nThen open a new terminal.\n'
}

[[ "$(uname -s)" == Darwin && "$(uname -m)" == arm64 ]] || stop 'needs a Mac with Apple Silicon.'
command -v lsof >/dev/null || stop 'lsof is needed to check that Forge is closed.'
check_destinations

# shellcheck disable=SC1091
source "$ROOT/release.env"
unset FORGE_BUILD_KIND
export MACOSX_DEPLOYMENT_TARGET="$MINIMUM_MACOS_VERSION"
export PATH="$HOME/.cargo/bin:$PATH"
BUILT="$ROOT/target/$RELEASE_TARGET/release/bundle/macos/Forge Dev.app"
rm -rf "${BUILT:?}"
# The app bundles the CLI that was built last, so both are always built here.
cargo build --locked --release --target "$RELEASE_TARGET" -p forge-cli
npm exec tauri -- build --target "$RELEASE_TARGET" --bundles app --config \
  "{\"bundle\":{\"macOS\":{\"bundleVersion\":\"$BUILD_ID\",\"minimumSystemVersion\":\"$MINIMUM_MACOS_VERSION\"}}}"

mkdir -p "$HOME/Applications" "$(dirname "$LINK")"
# Beside the app, so that putting it in place is a rename.
STAGING=$(mktemp -d "$HOME/Applications/.forge-dev-install.XXXXXX")
cleanup() {
  # shortcut: kill -9 or a power cut between the two renames skips this; run the install again then.
  if [[ -d "$STAGING/previous.app" ]] && ! exists "$APP"; then
    mv "$STAGING/previous.app" "$APP" || {
      printf 'The previous app is in %s\n' "$STAGING" >&2
      return
    }
  fi
  rm -rf "${STAGING:?}"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

mkdir "$STAGING/new"
NEW="$STAGING/new/Forge Dev.app"
ditto "$BUILT" "$NEW"
codesign --verify --deep --strict "$NEW"
is_app "$NEW" "$APP_ID" || stop 'the build is not Forge Dev. Nothing was installed.'
VERSION=$("$NEW/Contents/MacOS/forge" version)
[[ "$VERSION" == *'"kind":"developer"'* ]] || stop 'the build is not a developer build. Nothing was installed.'

# Again, because the build takes minutes.
check_destinations
if exists "$APP"; then mv "$APP" "$STAGING/previous.app"; fi
mv "$NEW" "$APP"
ln -s "$CLI" "$STAGING/forge"
mv -fh "$STAGING/forge" "$LINK"
printf 'Installed %s\nLinked %s\n%s\n' "$APP" "$LINK" "$VERSION"

if is_app "$EARLIER_APP" "$EARLIER_ID"; then
  mv "$EARLIER_APP" "$STAGING/earlier.app"
  printf 'Removed the earlier app %s\n' "$EARLIER_APP"
elif exists "$EARLIER_APP"; then
  printf 'Left %s alone: it is not the earlier hand-copied Forge.\n' "$EARLIER_APP"
fi

report_login_shell
