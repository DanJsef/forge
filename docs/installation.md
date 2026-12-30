# Install Forge on macOS

Forge's first release supports Apple Silicon and macOS 27.0 or newer. The DMG,
app, and CLI are one owner-only, locally built release unit. It is
signed with Forge's own certificate, not Developer ID signed or notarized.

## Install

1. Quit any running Forge copy.
2. Copy `Forge.app` from the DMG to exactly `~/Applications/Forge.app`.
3. Run the bundled setup tool manually:

   ```sh
   ~/Applications/Forge.app/Contents/Resources/setup-forge-cli
   ```

The tool creates this fixed symbolic link:

```text
~/.local/bin/forge -> ~/Applications/Forge.app/Contents/MacOS/forge
```

Re-running setup with that exact link is harmless. Setup refuses to replace any
other file, directory, or symbolic link, including an unrelated broken link.
It does not open Forge data or edit shell profiles.

The CLI can always be run by its absolute bundled path. To use `forge` by name,
add `$HOME/.local/bin` to the environment used by both interactive shells and
agent launchers. For example, an interactive zsh may contain this explicit
user-managed line:

```sh
export PATH="$HOME/.local/bin:$PATH"
```

Agent launchers do not necessarily read interactive shell files. Configure the
launcher's environment explicitly and restart it, then check `command -v forge`.

## The `forge` CLI agents use

Work groups do not need `forge` on your PATH. Agents always run the CLI from the app
that started them, even when another installation's `forge`, or Foundry's, comes first
on your PATH or in your shell startup files. Forge does this only inside the agents'
shells: Claude Code runs Forge's `agent-shell-setup.sh`, in Forge's data directory,
through `CLAUDE_ENV_FILE` (your own `CLAUDE_ENV_FILE` runs first), and Pi runs it after
your `shellCommandPrefix`. Your PATH and shell files are not changed.

Before a work group starts or resumes, preflight runs the agents' shell and checks which
`forge` it finds. If that is not the app's own, for example because a startup file makes
PATH read-only, the start stops and names the `forge` that would have run. A group's
Details show the CLI its agents use. A Claude Code `SessionStart` hook that puts another
`forge` first is not checked.

A build run from source uses the `forge` beside its executable, such as
`target/debug/forge`. Without one, preflight asks you to run `cargo build -p forge-cli`.

## Pi and Node for work groups

Finder and Dock launches need no terminal PATH setup. At app start Forge runs your
login shell (`$SHELL`, interactive login mode) once to read its PATH; if the shell
fails, prints nothing or takes over five seconds, it keeps the PATH it inherited.
This resolved PATH is Forge's desktop PATH: discovery searches it, and Pi and Claude
Code sessions and Forge's Git commands receive it. Forge first uses the Pi/Node pair on its desktop PATH. If either executable is missing, it looks in
`/opt/homebrew/bin`, `/usr/local/bin`, `~/.local/bin`, `~/.npm-global/bin`, and
`$NVM_DIR/versions/node/*/bin` (defaulting to `~/.nvm` when `NVM_DIR` is absent).
It prefers Node beside a detected Pi, otherwise Node from PATH. If that pairing
is incompatible, it checks the other discovered Nodes and requires a choice when
several compatible alternatives remain. Relative PATH entries are ignored;
Forge never searches a repository for executables.

Discovery checks executable permissions, Pi package identity and Node compatibility
without executing the Pi CLI or importing its configuration. If fallback discovery
finds exactly one compatible pair, Forge uses it. Multiple compatible pairs require
an operator choice; Forge never guesses the newest version. A complete but unusable
PATH pair is reported, not silently replaced.

In **Agent runtimes → Native runtime**, select a detected installation or enter
absolute **Pi executable** and **Node executable** paths for an unlisted installation.
Choose **Save runtime** to remember the selection. Choose **Automatic detection**
and save to clear it. A missing or incompatible saved selection blocks preparation
rather than falling back; update it after removing an nvm version. Reload saved
runtime settings to reconcile an unconfirmed save without losing your draft.
A missing command acknowledgement times out without replay; an unreadable settings
file does not clear the uncertain-save warning.

The selection lives in `native-runtime.json` beside the desktop's database, so
release, development and explicit `FORGE_DATA_DIR` stores stay isolated. It contains
only executable paths, not credentials, workflows, transcripts or work-group
state. Do not edit it while Forge is open. Finish discovery/preparation and pause
or stop active work before changing the runtime; a successful save invalidates the old
preparation. No restart is required.

Agent runtimes → Native runtime lists detected Pi executable paths. After you confirm Start, Forge
runs preflight without a separate success screen. It refuses a changed runtime
before opening another Pi and repeats its trust and resource checks in managed
worktrees. Native sessions inherit the selected executable directories plus the
absolute desktop PATH entries; no global environment is changed. Native Pi still
owns authentication, configuration and worktree trust. Discovery is not a sandbox,
a provider test, or automatic installation/update of Pi or Node.

### If Forge retains a worktree

Inspect the path in the group warning before removing anything manually. Clean
Git status does not account for data such as macOS resource forks. Forge keeps a
worktree when its entries, contents, metadata or ownership cannot be verified.
Private Git checkpoints, per-worktree configuration, or an unfamiliar index or
reflog also prevent automatic removal. Forge does not roll back a branch in a
packed ref store without proof of which data deletion would change.
A cleanup warning after acceptance does not undo the reviewed commit or stage updates.

Keep external writers out of managed worktrees while Forge owns them. Forge
rechecks Git ownership and filesystem metadata before non-forced removal, but
these observations are not a filesystem lock against a write after the last check.

## Fixed location and repair

Moving or renaming the app is unsupported. The PATH link deliberately continues
to target the canonical location and will break after a move. Return the whole
app to `~/Applications/Forge.app`; do not copy out the CLI, rewrite the link to
another app copy, or rely on automatic discovery.

## Manual update

1. Stop starting new agent commands.
2. Let every running CLI command finish.
3. Quit Forge desktop.
4. Replace the complete `Forge.app` bundle at the canonical location. Never
   replace the desktop or CLI executable independently.
5. Verify `forge version` matches the app's release and build in Finder's Get
   Info (or `Info.plist`) and verify `command -v forge` resolves to
   `~/.local/bin/forge` before resuming use.

If replacement is interrupted, reinstall the **complete bundle** before using
either executable. Do not assemble a mixed release from individual files.

Forge data remains at `~/Library/Application Support/dev.danieljosef.forge/forge.sqlite3` and
is not selected by the app location. Setup never accesses it.

### Work Groups workflow upgrades

Upgrading converts each project's saved execution profiles into the default
workflow. Runtime, model and reasoning carry over to the matching steps: the
implementer profile to Implement, Verify, Fix and Repair, the Standards/Spec reviewer to
Review, the Ponytail reviewer to Ponytail and the merger to the Merger. A project
with "Explore before implementation" on gains an Explore step in its preparation
workflow. Old prompts are dropped; the default targets replace them. New projects
start with the built-in workflow. Edits affect future groups; active groups keep
their launch snapshot.

A project whose combined workflow still sends a failed Verify straight to Fix
gains a Repair step on upgrade: Verify `failed` leads to Repair, which takes Fix's
runtime, model and reasoning and leads back to Verify. Projects with other
combined routing are left as they are.

Tickets, comments, native Pi configuration, credentials, trust and durable mutation
receipts are preserved. Older binaries cannot operate on the upgraded format;
update and restart all paired copies. No downgrade conversion is provided.

### Database backup before a format change

When a newer Forge opens a database in an older format, the app or the CLI,
whichever opens it first, saves a copy before changing the format:

```text
~/Library/Application Support/Forge/forge.sqlite3.before-format-change
```

With `FORGE_DATA_DIR` set, the copy is in that folder instead. It holds every
project, ticket and comment from just before the latest format change, and only
your account can read it. Forge keeps one copy; the next format change replaces
it. If Forge cannot make the copy, for example because the disk is full, it
leaves the format unchanged and reports why. Free some space and open Forge again.

**Attachments are not part of the copy.** A format change does not touch the
`attachments` folder beside the database, so leave that folder in place when you
restore. After a restore, an attachment removed since the copy was made is listed
but its file is gone. One added since is no longer listed, but its file stays in
the folder.

To go back to the copy, which loses every change made since the upgrade:

1. Quit Forge and let every running CLI command finish.
2. Install the older Forge version. A newer one would change the format again
   as soon as it opens the database.
3. Before opening Forge or running `forge`, move the current database aside and
   put the copy in its place:

   ```sh
   (
     set -e
     cd ~/Library/Application\ Support/Forge
     mkdir replaced-database
     for file in forge.sqlite3 forge.sqlite3-wal forge.sqlite3-shm; do
       if [ -e "$file" ]; then mv "$file" replaced-database/; fi
     done
     cp -p forge.sqlite3.before-format-change forge.sqlite3
   )
   ```

   Move the `-wal` and `-shm` files too when they exist: they belong to the
   database you are replacing.
4. Open Forge and check your tickets. Then delete `replaced-database` when you
   no longer need it.

## Manual removal and reinstall

1. Quit Forge and let every running CLI command finish.
2. Remove `~/Applications/Forge.app`.
3. Remove `~/.local/bin/forge` only if it is Forge's link to
   `~/Applications/Forge.app/Contents/MacOS/forge`.

Do not remove `~/Library/Application Support/dev.danieljosef.forge`, the developer
build's `~/Library/Application Support/Forge` or WebKit's Forge website
data when removing the application. Those locations hold domain data and local
navigation preferences. Reinstall the complete compatible app bundle and run
its setup tool again; the retained store and preferences are then available to
the paired desktop and CLI. Complete erasure is a separate, explicit manual
operation and is never part of setup, update, or application removal.

## Isolated release install verification

FG-86's destructive canonical-path acceptance harness must run only in a fresh,
disposable macOS 27.0 Apple Silicon account. It verifies non-GUI installation and
CLI behavior; no exclusive GUI session is required:

```sh
export FORGE_RELEASE_TEST_ACCOUNT=1
npm run test:release-install -- /exact/path/to/Forge.dmg
```

The harness refuses an existing canonical app, Forge PATH link, datastore, or
WebKit preferences. It retains artifact identity, command resolution, offline
CLI checks, before/after file inventories, request replay, migration, replacement,
removal, and reinstall results under `target/fg86-evidence/`. The project seed
uses shared core and subsequent data assertions use the packaged CLI. File
inventories do not verify native rendering or rendered preference persistence;
those GUI checks are retired under [current verification policy](testing/verification-policy.md).
The missing distinct predecessor artifact still produces a nonzero, inconclusive
result, not release acceptance. The harness never installs tools or changes
permissions/TCC settings.

## Build and runtime requirements

Building requires Node 22+, Rust stable, Xcode command-line tools, and the
repository dependencies. The packaged app's ticket-management features and CLI require none of Node, Rust,
the repository, build tools, or network access at runtime. Pi work groups additionally
require an installed Pi and compatible Node runtime, discovered/configured as above.
Claude Code work groups instead require an installed, signed-in Claude Code
(2.1.335 or newer) and no Node. Forge looks on the desktop PATH, then Homebrew,
user-local and nvm global bins; multiple installations need a choice in
Agent runtimes → Claude Code, saved in `native-runtime.json` beside the Pi selection.
