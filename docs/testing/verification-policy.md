# Current verification policy — FG-96

[ADR 0006](../adr/0006-browser-visual-verification.md) supersedes macOS GUI/XCTest acceptance policy. For visual iteration, run `npm run dev:preview` and open `http://127.0.0.1:1421/preview.html?scenario=ticket-list`. Use `python3 scripts/browser-parity.py capture --help` and `python3 scripts/browser-parity.py compare --help` for capture and comparison options. Inspect actual images against the approved reference; capture success, automated tests, agent inspection and operator approval are distinct.

The landing page (`src/landing/`) is verified by its Playwright suite and the screenshots it saves, not by the browser-parity tool, which only knows dev-preview scenarios. Run `npm run test:landing`: it builds the page and checks it in Chromium and WebKit, saving screenshots at 320, 390, 768, 1050 and 1440px to `test-results/`.

The operator permits cutover while visual differences remain **unapproved**, tracked in **FG-198** (aligning every screen with the Quiet style guide). This is not parity approval or FG-90 completion.

## Which checks run where

[ADR 0013](../adr/0013-composable-work-group-workflows.md) records why; it supersedes ADR 0008.

- **Work group steps** run the checks their targets ask for. A project's workflow decides where the full suites run: a step's target names them, and Forge does not grant, schedule or confirm them. Forge's built-in workflow runs them in two combined steps. **Verify** runs the full suites on the combined result; when a suite fails, **Repair** fixes the failures and Verify runs them again, so Review only sees passing suites. **Fix** reruns them after fixing Review or Ponytail findings. Its **Implement** step and the Integration's **Merger** run focused checks only: tests for the code they changed (for the Merger, the files where it resolved conflicts) plus static checks of the packages they touched.
- **The full suites** are `npm test`, `cargo test --workspace --locked` and `npm run check`: the type check, ESLint, the Prettier and rustfmt format check, strict clippy, and the shared types check. `npm test` runs the frontend tests and, once they pass, the Node tests of the two scripts Forge loads into Pi (`npm run test:pi-scripts` runs only those). The shared types check (`npm run check:contracts`) regenerates `src/generated` from the Rust types and fails when the result differs from what is staged or committed; to update them, run `npm run generate:contracts`, then stage and commit `src/generated`. The Husky pre-push hook runs `npm run check`.
- **Focused static checks** are the linters and format check `npm run check` runs, scoped to what was touched: `npx tsc --noEmit`, `npx eslint --max-warnings 0 <paths>` and `npx prettier --check <paths>` for touched TypeScript/JavaScript files, and `cargo clippy -p <crate> --all-targets --locked -- -D warnings` and `cargo fmt -p <crate> --check` for each Rust crate touched. A change to a Rust type the frontend uses also runs `npm run check:contracts`, and a change to a Pi script `npm run test:pi-scripts`.
- **Script, release and preview-build checks** from the list below run when a change touches them: for example `npm run test:preview-build` for preview builds, and the `scripts/` and release checks for the files they cover.
- **Operator Git**: a change that touches operator Git code (the files listed in [the Git boundary](../git-boundary.md), their tests, or the hostile Git fixture) must run `npm run test:hostile-git` and pass it. It runs every operator Git test module (add new ones to `scripts/test-hostile-git.sh`) with `HOME` at `src-tauri/src/orchestration/hostile-git-home`, whose global Git config changes the bytes Git prints, signs tags (with a stand-in `gpg`) and pushes tags along. Test helpers build fixtures through `fixture_git` (`src-tauri/src/orchestration/test_git.rs`), which ignores that config; only production Git reads it.

## Retained coverage and commands

- `cargo test --workspace --locked`: core/SQLite/CLI, runtime orchestration, real Git/process/protocol, lifecycle and performance mathematics. Installed-Pi opt-in checks remain separately scoped; report skipped/unavailable checks honestly.
- `cargo test -p forge-desktop installed_claude_code -- --ignored --nocapture`: opt-in installed-Claude Code preflight smoke check beside the installed-Pi checks. It runs the operator's real `claude` in a scratch directory with control requests only: no model turn, no credential reads, no `--bare`, no Claude Code settings changes. It reports itself skipped when no usable installation is found, and is otherwise ignored by default; report it as skipped/unavailable when not run. Deterministic coverage uses the fake `claude` (`src-tauri/src/orchestration/fake-claude.mjs`) replaying the FG-153 wire fixtures; assignment sessions (launch, translation, Forge's report tool, Stop) use `fake-claude-session.mjs`, which speaks the same recorded shapes. No live Claude Code turn is run by any test.
- `npm test -- src/preview`, `npm test` (both also run the Pi script tests), `npm run test:preview-build`: fixture/production rendering, interactions, draft guards, real-adapter composition and production-build exclusion.
- `python3 scripts/test-browser-parity.py`: capture metadata and PNG provenance, equal-size comparison, rejection before output. It makes its own images and needs no browser. Browser captures require a named owned session, free loopback port and verified server/worktree correspondence.
- `python3 scripts/test-retired-gui.py`: removal/caller and active release-guidance regression checks.
- `python3 scripts/test-run-release-performance.py`: non-GUI manifest generation without Xcode, retaining required-metadata failures.
- `npm run test:notices`: the licence notices generator, run on a small Cargo workspace: what it includes and leaves out, and that a shipped dependency without a licence text fails the build. Release verification compares the licence and notices inside the DMG with the built ones.
- `npm run test:install-dev`: the developer install (`scripts/install-dev.sh`) in temporary homes with stand-in build tools: first install, update, open apps, files that are not Forge's own, failures part way and the login shell check. It needs macOS and never touches the real installation.
- `python3 -m unittest discover -s scripts -p 'test_*.py'`: the release performance checks' own tests: stress records, the CLI harness and which processes belong to a release.
- `npm run test:release-signing`: which signature each kind of build uses, and that release verification refuses any other signer. It signs stand-in apps with temporary certificates in a temporary keychain, never the operator's.
- `npm run test:publish-release`: the publish command against local repositories in place of GitHub and the tap, with stand-ins for the build and `gh`: its refusals, the confirmation, the dry run and finishing after a failure. It also runs the cask's "still open" check against stand-in apps and Homebrew's own style check (needs `brew`). It publishes nothing.
- Existing release safety, stress, install and package verification commands remain applicable to their documented disposable data/artifact/account boundaries. Release build/signing/delivery, executable/dependency checks, offline CLI assertions and process liveness/resource/coexistence checks remain. Process-only desktop startup in mixed release scripts is not GUI interaction, rendered smoke or native quit acceptance; it does not reserve an exclusive GUI session.
- `npm run test:performance -- /exact/Forge.app /exact/stress-evidence`: non-GUI CLI p95 (200 ms) for reads, including the ticket list of the busiest project, and writes, complete-operation contention maximum (5 seconds), and report-only idle resources. Exact artifact/fixture/stress identity, sample counts and invalid/missing-data rejection remain. Native launch-to-visible, action-to-visible and CLI-commit-to-visible gates are retired, not fabricated zero-time samples.

Run applicable checks on the exact candidate and preserve failed/unavailable results. A missing release artifact or isolated account is not a pass. Historical decision rows describe their original contract, not new GUI instructions.

## Release records

Per-revision evidence is what the steps that ran the checks report in their summaries; Forge records each step's outcome and summary, and does not verify the checks an agent claims. A committed release record lists each claim, the boundary that proves it and known gaps. It names no candidate revision and claims no capture matches the shipped head, so later fixes leave it true. Existing records keep their original form.

## Removed gates and coverage boundaries

The XCTest suite/project/assets, native runner/result handler, GUI-only live fixtures/guards, native screenshot normalization/reporting and ScreenCaptureKit/XCTest performance capture are removed. There is no disabled fallback and **no replacement mandatory manual native campaign**.

Browser evidence does **not** prove packaged Tauri/WebKit rendering, macOS accessibility, native focus/shortcuts, menus/Dock/windows, native quit, native UI-performance budgets, or end-to-end live Pi/Git/provider/process lifetime. Completed/stopped/check/ticket-sync fixtures are fictional projections. Frontend semantics and deterministic native API/protocol/process tests support only their actual seams. Native safety remains a product obligation even where packaged GUI evidence is no longer collected.

The real desktop adapters, draft/uncertain-command/quit safeguards, managed-root Stop ownership rules, runtime dependencies and release delivery behavior are unchanged. Browser fixtures are disposable development state, not authoritative execution state or a second backend.

## Specification supersession

This policy supersedes GUI verification requirements in the prior Pi-only handoff §§10–11, historical coverage maps, native release/performance reports and visual-capture instructions. It also supersedes the preserved **Work Groups aligned with ship-spec** handoff §7 qualification and §8 **N1** only insofar as they mandate a successful packaged-app real-provider workflow and native controls/Stop/normal-quit GUI qualification. Those are now explicit coverage gaps, not browser-proven facts. Independent installed-Pi capability/provenance, safe startup/trust/resource, RPC/report correlation, input/settlement and managed-root tests remain required. Functional Stop/quit, data preservation and all unrelated workflow/settings requirements remain binding.

Both handoffs were local working documents and are not in this repository. The ship-spec handoff remains workflow authority; where the Pi-only handoff conflicts with it, the Pi-only one is historical. Historical Plane and current Forge numbers do not establish ticket equivalence.

## Work Group verification inputs

When proof depends on a particular file, name it in the ticket: in its description, a comment or an attachment. Agents read tickets themselves with `forge ticket get <ref>` and `forge ticket comment list <ref>`. Forge does not parse declarations, check that inputs exist, or hold a step back for a missing file. A step that cannot run a check without a file reports `needs_attention` and asks for it in its summary.
