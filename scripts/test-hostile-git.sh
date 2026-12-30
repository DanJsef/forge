#!/bin/sh
# Runs the operator Git module's Rust tests with HOME at a fixture home whose global Git
# config is hostile. HOME is the lever because Forge strips every GIT_* variable.
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
FIXTURE_HOME="$ROOT/src-tauri/src/orchestration/hostile-git-home"

export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
unset XDG_CONFIG_HOME
for name in $(env | sed -n 's/^\(GIT_CONFIG[A-Za-z0-9_]*\)=.*/\1/p'); do
  unset "$name"
done
export HOME="$FIXTURE_HOME"
export PATH="$FIXTURE_HOME/bin:$PATH"

[ "$(git config --global color.ui)" = always ] || {
  echo "Git does not read the fixture config at $FIXTURE_HOME/.gitconfig" >&2
  exit 1
}

cd "$ROOT"
exec cargo test -p forge-desktop --lib --locked -- \
  local_changes_tests remote_exchange_tests branch_operations_tests repository_browser_tests \
  repository_fetch_tests repository_pull_tests operator_branches_tests \
  stashes_tests tag_operations_tests repository_merge_tests repository_rebase_tests \
  remote_checkout_tests git_release_walkthroughs_tests runtime_tests::operator_git
