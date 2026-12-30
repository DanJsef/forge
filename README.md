> [!WARNING]
> **Forge is under active development** and not yet stable. Features, the CLI and the data format may change between releases.

# Forge

Forge is a local-first project manager for macOS. You plan work as tickets, and
Forge can hand a ticket and its subtickets to coding agents (Claude Code or Pi)
that work in parallel, each in its own Git worktree. Projects contain tickets,
subtickets, comments, attachments, dependencies and labels, all stored in a
database on your Mac. The separate `forge` CLI gives agents and scripts the same
data as JSON.

Forge needs a Mac with Apple Silicon and macOS 27. There is no release to install
yet, so for now you build it from source.

## Build and run from source

Requirements: Apple Silicon, macOS 27, Xcode command-line tools, Node 22+ and
Rust stable.

```sh
git clone https://github.com/DanJsef/forge.git
cd forge
npm install
npm run tauri dev
```

This starts a debug build with its own development data. To build the app and a
DMG instead, see [Build the app and DMG](#build-the-app-and-dmg). Work groups also
need Claude Code or Pi, see the
[installation guide](docs/installation.md#pi-and-node-for-work-groups), and the CLI
beside the debug app: run `cargo build -p forge-cli` first.

## Contributing

- Issues are welcome.
- Pull requests are not accepted for now.
- Report security problems privately through
  [GitHub](https://github.com/DanJsef/forge/security/advisories/new), not in an issue.
- `FG-` references in the code and docs point to Forge's own tracker, which is not
  public.

## Develop

```sh
npm run generate:contracts
npm test
cargo test --workspace
```

For disposable production-UI inspection without Tauri, run `npm run dev:preview`
and open `http://127.0.0.1:1421/preview.html?scenario=ticket-list`.
See the [verification policy](docs/testing/verification-policy.md) for browser
capture commands and evidence requirements.

Debug builds use the isolated development store at
`~/Library/Application Support/Forge/development/forge.sqlite3`. Optimized
builds use `~/Library/Application Support/Forge/forge.sqlite3` as Forge Dev, or
`~/Library/Application Support/dev.danieljosef.forge/forge.sqlite3` when built as
a release with `npm run release:macos`. Every other build is a developer build. Set
`FORGE_DATA_DIR` to an explicit directory to override either path. `FORGE_ENV=test`
refuses to start without that override.

## CLI

```sh
cargo run -p forge-cli -- project list
cargo run -p forge-cli -- project list --include-archived
cargo run -p forge-cli -- project get PREFIX
cargo run -p forge-cli -- label list --project PREFIX
cargo run -p forge-cli -- label get LABEL_ID --project PREFIX
cargo run -p forge-cli -- label create --project PREFIX --input label.json --request-key KEY
cargo run -p forge-cli -- label update LABEL_ID --project PREFIX --input label.json --if-revision REVISION
cargo run -p forge-cli -- ticket trash PREFIX-1 --if-revision REVISION --dry-run
cargo run -p forge-cli -- ticket trash PREFIX-1 --if-revision REVISION --request-key KEY
cargo run -p forge-cli -- ticket list --project PREFIX --trash
cargo run -p forge-cli -- ticket get PREFIX-1 --include-trash
cargo run -p forge-cli -- schema
```

`forge ticket` is canonical. Existing `forge task` invocations still work with
legacy inputs, response keys, revision guards, and request receipts.

Comments are independent, unattributed Markdown notes. They do not change ticket
revisions, updated timestamps, ordering, or search. Use `ticket comment add REF
--input FILE --request-key KEY` with `{"body":"Markdown"}`; `list REF` returns
newest-first pages of 10 with an opaque `next_cursor`. `get ID` reads one note.
`update ID --input FILE --if-revision REV --request-key KEY` edits it.
`delete ID --confirm --if-revision REV --request-key KEY` permanently removes it.
Targeted commands optionally validate `--ticket REF`. Trashed-ticket reads require
`--include-trash`; Trash and archived projects prohibit comment mutations.
Retry an uncertain mutation with the identical input and key, never a new key.
See [agent ticket/comment usage](docs/agents/tickets-and-comments.md).

Label input is a JSON object containing only `name`. Ticket create/update inputs
accept `label_ids`; a supplied array replaces the complete assignment set and
an empty array clears it. Every command except `--help` and `--version` writes
exactly one JSON envelope to stdout. `forge version` reports the paired release
and build identity without opening storage.

## Expected load

Judge scale against this load:

- One operator in one desktop app.
- Up to 20 projects, matching the [stress workload](docs/stress-workload.md).
- Several work groups running at once across projects, each with parallel agents in separate worktrees.
- Repositories of up to about 100,000 commits and 50,000 tracked files.
- A diff larger than a few megabytes is shown cut off with a note rather than loaded in full. This limit is intended behaviour.

## Build the app and DMG

On Apple Silicon macOS 27.0, build and verify the app and DMG with:

```sh
npm run release:macos
```

This needs the "Forge Release Signing" certificate, which only the operator has.

The operator ships a release with one command. It sets the version, builds, verifies
and, after a yes, publishes the DMG and updates the Homebrew cask from
`homebrew/Casks/forge-app.rb`. Nothing else changes the version. `--dry-run`
publishes nothing; after a failure, run the same command again.

```sh
npm run publish:release -- 1.2.3 --dry-run
```

To build the current source and install it as Forge Dev, or update it, with its
CLI linked at `~/.local/bin/forge`:

```sh
npm run install:dev
```

To build Forge Dev without installing it:

```sh
npm run build:developer
```

Both sign with that certificate when it is in your keychain, and ad hoc otherwise.

The app bundles the headless CLI at `Forge.app/Contents/MacOS/forge` and
runs host checks against the actual artifacts. See the
[installation guide](docs/installation.md) for what the developer install changes
and for PATH setup.

Visual acceptance uses browser captures and comparisons. The macOS GUI suite
and its release gates are retired. See the [verification policy](docs/testing/verification-policy.md)
for retained checks and native coverage gaps; browser evidence is not native parity.

Run the exact disposable four-client correctness workload with the desktop both
closed and open using:

```sh
npm run test:stress -- --seed 81
```

See [the stress workload guide](docs/stress-workload.md) for fixture dimensions,
safety constraints, evidence layout, and the pass/fail oracle.

Release performance retains exact-artifact CLI/contention checks and report-only
process resources, not native UI timing. See the
[verification policy](docs/testing/verification-policy.md).

## Licence

[MIT](LICENSE)

The app also contains `third-party-notices.txt`, with the licence texts of the
crates and npm packages that ship in it. The build generates it and fails when a
shipped dependency has no licence text; then add the upstream text under
`licences/` and list it in `licences/supplied.json`.
