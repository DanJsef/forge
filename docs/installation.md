# Install Forge on macOS

Forge needs a Mac with Apple Silicon, macOS 27 or newer, and [Homebrew](https://brew.sh).

```sh
brew install --cask danjsef/tap/forge-app
```

This installs `/Applications/Forge.app` and puts its CLI, `forge`, on your PATH. If you
also use Foundry, read [Foundry's `forge` command](#foundrys-forge-command) first.

## Approve Forge once

Forge is signed with its own certificate and is not notarized by Apple, so macOS blocks it
the first time. You approve it once, for the app and the CLI together:

1. Open Forge from your Applications folder. macOS says it was not opened. Click **Done**,
   not **Move to Trash**.
2. Open **System Settings → Privacy & Security** and scroll down to **Security**.
3. Next to the message that Forge was blocked, click **Open Anyway**. The button is there
   for about an hour after step 1; if it is gone, open Forge again.
4. If macOS asks again, confirm with **Open Anyway**, then enter your login password or use
   Touch ID.

Forge opens with no projects. Upgrades do not need a new approval. Tickets work straight
away; work groups also need [Claude Code or Pi](#build-and-runtime-requirements).

**If you run `forge` before approving the app**, macOS shows a popup with a **Done** button
and the terminal prints `killed`. Nothing is broken: click **Done**, follow the steps above,
then run the command again.

## Upgrade

```sh
brew upgrade --cask forge-app
```

If Forge is open, Homebrew asks it to quit, upgrades it and opens it again. Forge first asks
you when it has live work groups or unsaved edits. **If Forge is still open after about ten
seconds, the upgrade is cancelled** and Homebrew's error includes "Forge is still open". The
old app and CLI are untouched and keep working together.

To upgrade then, answer Forge's question or quit Forge yourself, and run the command again
once it has closed. Quitting pauses live work groups; resume them after you open Forge again.

## Uninstall

```sh
brew uninstall --cask forge-app
```

This removes the app and the CLI link. It is cancelled in the same way while Forge is open.
Your tickets stay, even with `--zap`, and installing again finds them.

## Your data

A release keeps everything in one folder:

```text
~/Library/Application Support/dev.danieljosef.forge
```

It holds the database with your projects and tickets, the attachments, saved work groups and
the Git worktrees of work groups. No install, upgrade or uninstall deletes it.

To delete it by hand:

1. Commit or copy out any work you want from the worktrees in its `worktrees` folder.
   Uncommitted changes there are lost; committed branches stay in your repositories.
2. Quit Forge and let every running `forge` command finish.
3. In Finder, choose **Go → Go to Folder**, enter `~/Library/Application Support`, and move
   the `dev.danieljosef.forge` folder to the Trash. **Emptying the Trash deletes your tickets
   for good.** The `Forge` folder beside it belongs to [Forge Dev](#developer-install-forge-dev).
4. In each repository that had work groups, run `git worktree prune` to clear Git's records
   of the deleted worktrees.

View preferences and caches are in `~/Library/WebKit/dev.danieljosef.forge` and
`~/Library/Caches/dev.danieljosef.forge`. You can delete those too.

## Foundry's `forge` command

Foundry, the Ethereum toolkit, also installs a command called `forge`. This only matters in
a terminal: [agents always get the right one](#the-forge-cli-agents-use).

- **Foundry from Homebrew:** both want the same link, and Homebrew leaves Forge's out while
  Foundry's is there. Run `brew unlink foundry` before installing Forge. This takes all of
  Foundry's commands off your PATH. If Forge is already installed, unlink Foundry and then
  run `brew reinstall --cask forge-app`.
- **Foundry installed another way:** both stay installed and your PATH decides. `which forge`
  shows the one that runs.

To keep Foundry's `forge` in your terminal, run Forge's by its full path,
`/Applications/Forge.app/Contents/MacOS/forge`.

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

For Claude models in Pi, use an Anthropic API key or a supported cloud provider, such as
Amazon Bedrock. To use a Claude subscription, choose Claude Code as the agent runtime
instead; see [Build and runtime requirements](#build-and-runtime-requirements).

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

## Work Groups workflow upgrades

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

## Database backup before a format change

When a newer Forge opens a database in an older format, the app or the CLI,
whichever opens it first, saves a copy before changing the format:

```text
~/Library/Application Support/dev.danieljosef.forge/forge.sqlite3.before-format-change
```

Forge Dev's copy is in `~/Library/Application Support/Forge` instead, and with
`FORGE_DATA_DIR` set the copy is in that folder. It holds every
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
   as soon as it opens the database. For a release, download the older DMG from the
   [releases page](https://github.com/DanJsef/forge/releases) and replace
   `/Applications/Forge.app` with the app inside; macOS may ask you to approve it
   again. For Forge Dev, check out the older source and install it again.
3. Before opening Forge or running `forge`, move the current database aside and
   put the copy in its place. For Forge Dev, use its folder in the `cd` line:

   ```sh
   (
     set -e
     cd ~/Library/Application\ Support/dev.danieljosef.forge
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

## Developer install: Forge Dev

Forge Dev is Forge built from the current source, ahead of the next release. It has its
own app, data and CLI, so it can be installed and open beside a release. It is signed
with Forge's certificate when that is in your keychain, and ad hoc otherwise.

### Install or update

Install the [build requirements](#build-and-runtime-requirements), clone
[the repository](https://github.com/DanJsef/forge), run `npm install` in it, quit
Forge Dev, let running `forge` commands finish, then run:

```sh
npm run install:dev
```

It builds the current source, installs `~/Applications/Forge Dev.app` and links its
CLI:

```text
~/.local/bin/forge -> ~/Applications/Forge Dev.app/Contents/MacOS/forge
```

Run it again to update. After pulling new source, run `npm install` first.

- It stops before changing anything while Forge Dev is open. An open release does
  not matter.
- The first run also removes the earlier hand-copied `~/Applications/Forge.app` and
  replaces its CLI link. That app has to be closed too.
- Any other app, file or link in the way is left alone and named.
- If it fails part way, the previous app or the new one is still installed. Run it
  again to finish.
- It never opens or changes Forge's data.

At the end it checks which `forge` a login shell runs. If that is not Forge Dev, it
names the one it found and the PATH change to make. It never edits shell files. The
change is this line, after every other PATH change in your shell startup file:

```sh
export PATH="$HOME/.local/bin:$PATH"
```

Agent launchers do not necessarily read interactive shell files. Configure the
launcher's environment explicitly and restart it, then check `command -v forge`.

Do not move or rename Forge Dev: the CLI link points at its fixed location. If it was
moved, run the install again. Never replace the app or the CLI inside it separately.

### Run it beside a release

| | Release | Forge Dev |
|---|---|---|
| App | `/Applications/Forge.app` | `~/Applications/Forge Dev.app` |
| CLI link | `/opt/homebrew/bin/forge` | `~/.local/bin/forge` |
| Data | `~/Library/Application Support/dev.danieljosef.forge` | `~/Library/Application Support/Forge` |

- Both can be open at once. They share no tickets or settings, and upgrading the release
  leaves Forge Dev running.
- In a terminal, `forge` is whichever folder comes first on your PATH. `forge version`
  shows its `kind`: `release` or `developer`. To reach the other one, use its full path.
- **Do not run work groups from both in one repository.** Neither knows about the other's
  groups, so they could pick the same branch names. To try work groups in the other
  installation, use a throwaway repository.

### Remove Forge Dev

1. Quit Forge Dev and let every running CLI command finish.
2. Remove `~/Applications/Forge Dev.app`.
3. Remove `~/.local/bin/forge` only if it is the link to
   `~/Applications/Forge Dev.app/Contents/MacOS/forge`.

This keeps your tickets in `~/Library/Application Support/Forge`, and installing again
finds them there. Deleting that folder is a separate step that no install, update or
removal does for you. The [warnings about deleting a release's data](#your-data) apply
to it too.

## Build and runtime requirements

Building requires Node 22+, Rust stable, Xcode command-line tools, and the
repository dependencies. The packaged app's ticket-management features and CLI require none of Node, Rust,
the repository, build tools, or network access at runtime. Pi work groups additionally
require an installed Pi and compatible Node runtime, discovered/configured as above.
Claude Code work groups instead require an installed Claude Code (2.1.335 or newer)
with [authentication set up](#claude-code-authentication), and no Node. Forge looks on the desktop PATH, then Homebrew,
user-local and nvm global bins; multiple installations need a choice in
Agent runtimes → Claude Code, saved in `native-runtime.json` beside the Pi selection.

### Claude Code authentication

Forge runs your own `claude` with whichever authentication it uses, and never reads, stores
or forwards the credentials. Any of these work:

- a Claude subscription: run `claude` in a terminal and sign in
- an API key: `ANTHROPIC_API_KEY`, or `apiKeyHelper` in Claude Code's settings
- a token: `ANTHROPIC_AUTH_TOKEN` or `CLAUDE_CODE_OAUTH_TOKEN`
- a cloud provider: Amazon Bedrock, Google Cloud's Agent Platform or Microsoft Foundry

**Set keys and cloud settings in Claude Code's settings, not only in your shell.** Opened from
Finder or the Dock, Forge reads only `PATH` from your login shell, so variables exported in
`~/.zshrc` never reach `claude`. Put them in the `env` block of `~/.claude/settings.json`:

```json
{
  "env": {
    "ANTHROPIC_API_KEY": "your-key"
  }
}
```

**An API key is used ahead of your subscription.** When both are set up, agents are billed to
the key. Forge does not ask first, but **Check Claude Code** in Agent runtimes → Claude Code
shows the active method and says when a key is used instead of the subscription. So do a work
group's Details.

Forge checks only that authentication is set up, not that it works. A rejected credential
fails on the agent's first turn. Variables in Forge's own environment, including these, also
reach command steps.

## For the operator: publish a release

### Before you start

- The "Forge Release Signing" certificate and its private key are in your login keychain.
- `gh auth status` shows an account that can publish to `DanJsef/forge`, and you can push to
  `main` there and to `DanJsef/homebrew-tap`.
- You are on `main`, with nothing uncommitted and the same commits as GitHub.

### Publish

```sh
npm run publish:release -- 1.2.3 --dry-run
npm run publish:release -- 1.2.3
```

The dry run builds, verifies and shows the cask change, and publishes nothing. The DMG and
logs stay in `target/publish/`. The real run builds again, lists what will become public and
waits for `yes`. Then it pushes the version commit and tag, publishes the DMG on the releases
page and updates the cask last, so users get the previous release until everything is ready.

- **If it fails**, run the same command again. It finishes what is left.
- **If a published release is bad**, publish a newer version. A published DMG is never replaced.
- Only this command changes the version. Do not edit it or the tap by hand: the cask's source
  is `homebrew/Casks/forge-app.rb`.
- An upgrade runs the "still open" check of the version already installed, so a mistake in
  that check can only be fixed for the upgrade after next.

`npm run release:macos` builds and verifies the app and DMG without publishing them.

### Back up the certificate

Users keep their approval only while every release is signed with this exact certificate. If it
is lost, `RELEASE_CERTIFICATE_SHA1` in `release.env` has to name a new one and every user has to
approve Forge again.

1. In Keychain Access, select the **login** keychain, then **My Certificates**, and select
   **Forge Release Signing**.
2. Choose **File → Export Items**, pick the file format **Personal Information Exchange
   (.p12)** and set a strong password.
3. Store the file and its password in your password manager, then delete the exported file.
   Never put either in the repository.

### Restore the certificate

1. Save the `.p12` file from your password manager, then import it. macOS asks for its password:

   ```sh
   security import ForgeReleaseSigning.p12 -k ~/Library/Keychains/login.keychain-db -T /usr/bin/codesign
   ```

2. Check that the SHA-1 shown is the one in `release.env`:

   ```sh
   security find-identity -p codesigning | grep 'Forge Release Signing'
   grep RELEASE_CERTIFICATE_SHA1 release.env
   ```

   macOS lists the certificate as not trusted. That is expected: do not mark it as trusted, and
   do not add `-v`, which hides it.
3. Delete the saved file, then do a dry run. If macOS asks whether `codesign` may use the key,
   choose **Always Allow**.
