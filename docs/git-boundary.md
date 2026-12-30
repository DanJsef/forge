# Git boundary

Rules for **operator Git**: the Git commands Forge runs on the operator's behalf in a project's saved repository (History, Local changes, branches, Fetch, Pull, Push, Publish). Apply every rule to new and changed operator Git code; a Standards review checks each one.

The operator's own Git configuration, hooks and locale are hostile input: Forge parses Git output that any of them can change.

Code map, all under `src-tauri/src/orchestration/`:

- `git.rs`: the command builders. `command()` serves managed worktrees and admission reads; `operator()` builds on it for every operator command. Helpers `read_display`, `read_display_limited` and `write` run on `operator()`.
- Operator Git callers: `repository_browser.rs`, `local_changes.rs`, `branch_operations.rs`, `operator_branches.rs`, `repository_fetch.rs`, `repository_pull.rs`, `remote_exchange.rs`, `stashes.rs`, `operation_guard.rs`, `repository_merge.rs`, `repository_rebase.rs`, `remote_checkout.rs`, `tag_operations.rs`.
- Minimum Git: 2.40 for stash Apply and Pop (`merge-tree --merge-base`); older Git refuses them with "Stash Apply and Pop need Git 2.40 or newer" before any write.

## Rules

### 1. Arguments passed separately, with `--end-of-options` or `--` before user input

Pass each argument as its own `Command` argument; never build a shell string. Put `--end-of-options` before a user-supplied revision and `--` before user-supplied paths or remote and refspec operands, so a value starting with `-` is never read as an option.

In code: `resolve_commit` (`repository_browser.rs`), `repository_fetch.rs` and `repository_pull.rs` use `--end-of-options`; `send` in `remote_exchange.rs` and Stage/Unstage in `local_changes.rs` use `--`.

### 2. Literal pathspecs, validated branch names and hex-only commit IDs

- Paths: pass each file as `:(literal)<path>`, so glob characters in a file name match only that file (`literal` in `local_changes.rs`).
- Branch names: validate with `git check-ref-format --branch` and refuse names starting with `-` (`valid_branch_name` in `repository_browser.rs`, also applied to existing names by `existing_tip` in `branch_operations.rs`).
- Worktree heads: `git worktree list` gives a branch without commits the all-zero object ID, which names no commit. `worktrees` reads it as no head, and an action that needs a commit refuses through `Worktree::needs_head` (`repository_browser.rs`).
- Commit IDs: accept only non-empty hex strings, then resolve with `rev-parse --verify --end-of-options <id>^{commit}` (`resolve_commit` in `repository_browser.rs`).

### 3. `LC_ALL=C` for any message matching, and `GIT_TERMINAL_PROMPT=0`

Forge recognises some refusals by Git's English wording, so every command runs with `LC_ALL=C`. `GIT_TERMINAL_PROMPT=0` makes Git fail and report instead of waiting on a terminal no one can see for credentials. Both are set in `git::command()`, which `operator()` builds on; keep new commands on these builders.

### 4. Command-line overrides for settings that change parsed output or widen a write

Any configuration that changes the bytes Forge parses gets a command-line override, because the operator's global config is otherwise in force. Current overrides:

- `-c core.quotePath=false` and `-c diff.suppressBlankEmpty=false` on diff reads (`local_changes.rs`, `repository_browser.rs`).
- `--no-color`, `--no-ext-diff`, `--no-textconv`, `--src-prefix=a/`, `--dst-prefix=b/`, `--submodule=short`, `--no-renames` on display diffs (`DIFF` in `local_changes.rs`).
- `--no-show-signature` on `git log` (`graph` in `repository_browser.rs`).

When adding a parsed read, list the config keys that change its output (for example `color.ui`, `diff.noprefix`, `diff.mnemonicPrefix`, `log.showSignature`, `core.autocrlf`, `diff.submodule`) and override each one.

The same holds for configuration that makes a write do more than the operator chose:

- `--no-follow-tags` and `--recurse-submodules=no` on every `git push`, deletions included (`remote_exchange.rs`), so `push.followTags` never publishes other tags.
- `--no-sign` on a tag without a message (`tag_operations.rs`), so `tag.gpgSign` does not turn it into a signed tag that needs one. A tag with a message follows the operator's signing settings.

### 5. Machine-readable formats where Git offers them

Use `-z`, `--porcelain` and explicit `--format` strings instead of parsing human output: `log -z` with a fixed format and `worktree list --porcelain -z` (`repository_browser.rs`), `diff --name-only -z` and `ls-files -z` (`local_changes.rs`, `repository_browser.rs`), `push --porcelain` (`remote_exchange.rs`). Match on English messages (rule 3) only where Git offers no machine-readable form.

### 6. Streamed reads that drain stderr and stop at a byte budget

A read whose output can grow with the repository (diffs, patches) streams stdout, drains stderr on its own thread and stops Git once the budget is read, then shows the result cut off with a note. Git blocks once a full stderr pipe is left unread, and a huge diff must never be produced or held in full. Use `git::read_display_limited`; current budgets are `MAX_DIFF` in `repository_browser.rs` and `MAX_TOTAL` in `local_changes.rs`, both 2 MiB.

### 7. A write Git completed is reported as completed even when the follow-up reread fails

After a successful write, Forge rereads state to show it. If that reread fails, report the write as done plus the reread failure; never report it as a failed write, or the operator retries an operation that already happened. In code: `reread_after` in `local_changes.rs` ("Staged …, but Local changes could not be reread"); `publish` in `remote_exchange.rs` ("Created …, but its tracking could not be set"); `push` in `stashes.rs` ("Stashed … and the stash was saved, but Git then failed"); Pop in `stashes.rs` ("Applied …, but the stash could not be deleted"), which also reports a failed `stash apply` that changed files as partway rather than as changing nothing.

### 8. A failing hook after a completed operation is a warning, not a refusal

Some Git commands exit non-zero because a hook failed after the operation already took effect. Check the actual state; when the operation happened, report success with the hook's message as a warning. In code: `switch` in `operator_branches.rs` compares the checked-out branch after a failing `git switch` and returns `Switched` with `warning`.

### 9. Managed-only environment settings never applied to operator Git

Settings that protect Forge-managed worktrees stay off operator Git, because the operator expects their own Git behaviour in their own repository. `operator()` removes `GIT_NO_LAZY_FETCH`, so partial clones fetch missing objects on demand. `-c core.hooksPath=/dev/null` is used only by managed workspace commands (`workspaces.rs`); operator Git runs the operator's hooks (rule 8).

### 10. Every Git command gets the PATH of the operator's login shell

An app opened from the Dock inherits a bare PATH, so Git would not find the operator's filters (Git LFS), signing program or the tools their hooks run. Forge reads the login shell's PATH once at app start and `git::command()` sets it on every command, for managed worktrees as well as operator Git. Build every Git command on `command()` or `operator()`; never call `Command::new("git")` elsewhere in the desktop app. If the login shell gives no PATH, Git keeps the inherited one.

### 11. Commit, Amend and Reset act only on what was shown

The screen sends the branch and commit it showed, and `Worktree::still_shown` (`repository_browser.rs`) refuses before any write when the worktree's branch or latest commit differs. Amend sends the commit it was ticked for, which a refresh does not change. A worktree without commits sends no commit.
