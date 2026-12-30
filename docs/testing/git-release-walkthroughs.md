# Git module release walkthroughs — FG-144 evidence record

Records which boundary proves each claim of the four operator-approved walkthroughs (FG-133, FG-135 Testing Decisions) under [verification-policy.md](verification-policy.md). Rerun the commands below on the exact candidate. A pass here does not imply operator acceptance.

## Candidate

- The walkthrough tests below, the full suites and `npm run test:preview-build` are rerun on the final candidate head named in Forge's assignment report.
- The visual capture below was retaken at `0f3616084d77aa48a1877134e05361c5843be84f`. The candidate is the head of this record's commit; Forge's assignment report names it. Commits after `0f36160`: `3eb2aff` shared the Pull/Push/Publish target guard and removed an unreachable history-diff cap (Rust); `ecd9bf9` reported a switch followed by a failing post-checkout hook as switched and added `--no-show-signature` to graph reads (Rust); `50bf18b` kept the hook's error as a warning on that result, showed it in the branch result text (`CreateBranchActions.tsx`, generated types, preview fixture) and showed non-UTF-8 untracked text lossily (Rust); `9745151` dropped an unused `mut` (Rust); `1cb6a8f` remounted the Pull, Push and Publish panels when the selected worktree's branch changes (component keys in `GitBrowser.tsx`); `f80907a` refused Publish to an up-to-date existing branch with the "already exists" reason and showed a size note once (Rust), defaulted the command worktree to the saved repository when it is a linked worktree (`GitBrowser.tsx`) and added the `git-linked-worktree` preview scenario; `e1d6ef2` kept the size note on untracked entries named past the limit (Rust); `ddcfefb` added `diff.suppressBlankEmpty=false` to diff reads (Rust); the latest commit lists each new file in a new untracked folder separately in Local changes (Rust). Of these, the `src/` changes are the branch result sentence, the generated `warning` field, the preview fixture's switch result, the panel keys, the linked-worktree default and its preview scenario. None changes the captured `git-browser` History view: no branch action or panel is open there, and its saved repository is the first worktree, so the default target is unchanged. The capture was therefore not retaken at the candidate. Its hash equals the earlier captures at `ea98ea6` and `4a7987a`, so the agent inspection of that image still applies.

## Boundaries and evidence

| Walkthrough | Desktop Git on disposable repositories (actual effects) | Browser fixture (visible interaction only) |
|---|---|---|
| 1 Inspect without retargeting | `git_release_walkthroughs_tests::walkthrough_1_*`: compares the patch with `git diff` in both directions against a remote-only divergent tip, reads the other worktree's Local changes, gets the same pair again, and checks that neither worktree's HEAD, branch or status changed. | `Preview.gitRelease.test.tsx` walkthrough 1 runs click A, ⌘-click B, Swap, Side by side, then selects buoy in Local changes and returns to History, where the swapped pair, direction and buoy target are kept. Focused tests live in `Preview.git.test.tsx`. |
| 2 Commit exactly what was staged | `walkthrough_2_*`: creates a branch at the inspected commit with no upstream and no checkout moving, switches explicitly, stages and unstages the note, and checks both diffs. It then checks that the commit tree holds only the fix, the index matches HEAD, the debug edit and note stay on disk, and the other worktree is unchanged. It also renames a branch checked out in the other worktree and gets two refusals when deleting a branch that is checked out. Focused tests: `branch_operations_tests`, `operator_branches_tests`, `repository_browser_tests`. | `Preview.localChanges.test.tsx`, `Preview.gitBranches.test.tsx`, `Preview.git.test.tsx` (rename/delete). |
| 3 Exchange and stop on divergence | `walkthrough_3_publish_*` uses a bare remote and a second clone to run Publish (sets upstream; a second Publish is refused), Fetch (the remote-tracking ref advances but the local ref does not), a fast-forward Pull and a Push. Local, remote-tracking, remote and upstream config are checked after each step. After both sides diverge, Pull reports `Diverged`, the fetch has advanced the tracking ref, and HEAD, index, status and files are unchanged with no merge or rebase. `walkthrough_3_focused_*` covers a partial Fetch and an overwrite refusal that repeats on retry. More focused tests are in `repository_fetch_tests`, `repository_pull_tests` and `remote_exchange_tests`. | `Preview.git.test.tsx` (Fetch, Push, Publish) and `Preview.gitPull.test.tsx`. |
| 4 Alongside a live assignment | `runtime_tests::operator_git` drives a live desktop-managed assignment through `Orchestration` with a scripted session (root `owned`). The operator commits in the other worktree, selects the assignment worktree (still on its branch) and creates a ref at its HEAD. The agent's HEAD, branch, index and status, including an uncommitted agent file, are unchanged. The same group and assignment keep `root = owned` and the same workspace. | `Preview.gitRelease.test.tsx` walkthrough 4: with the `work-group-streaming` scenario running, a Delete confirmation shows no ownership warning and completes. The Git UI and `gitApi` have no work-group input, so acquiring a group cannot disable an operator action or warn about it. Existing managed-writer and handoff checks stay in the runtime suites unchanged. |

## Visual capture and inspection

- **Capture:** `python3 scripts/browser-parity.py capture --session fg144 --scenario git-browser --ready "From ea573c1 → To 5539086" --output /tmp/fg144-final/history-swapped` ran at 1440×900 with History showing the swapped pair (click 5539086, synthetic ⌘-click ea573c1, Swap). It recorded revision `0f36160…`, image SHA-256 `c2a3773d9c456b3da4d7b840cb465b81dc42512eab7c775921cacb8148274ee6` and metadata `inspection: not inspected, approval: not requested`. The evidence is stored outside the repository, so it is disposable.
- **Agent inspection** of that image (pixel-identical at `4a7987a` and `0f36160`) against layout A source (`b307be2:src/preview/GitLayoutPrototype.tsx`) matched these elements:
  - the History / Local changes switch, with the Command worktree selector, path and branch on the same bar;
  - Repository navigation on the left, listing local branches and remotes "as last fetched";
  - the commit graph above a full-width diff;
  - From/To markers on the rows;
  - the discoverable "⌘-click" hint;
  - Swap;
  - Inline / Side by side.

  It found these differences:
  - Fetch/Refresh and Pull…/Push…/Publish branch… replace the prototype's preview-only action buttons. Prototype buttons only show intent.
  - The diff heading wording differs.

  No reference PNG of the prototype exists, so there was no pixel comparison.
- **Operator design approval:** not requested here. Approval of the design (FG-134) and of the test plan (FG-133) is not production acceptance; that belongs to Forge's review.

## Not established or not run

- Browser fixtures do not prove Git effects, live assignment or provider behaviour, packaged Tauri/WebKit rendering, or native ⌘-click handling. In the capture the ⌘-click was dispatched as a synthetic `metaKey` event. No native GUI campaign was run, and this record does not introduce one.
- Walkthrough 4 uses a scripted session runtime, not a live Pi or Claude Code provider. `installed_claude_code` and the installed-Pi opt-in checks were **not run**.
- Full suites (`npm test`, `cargo test --workspace --locked`) were left to final review, as ADR 0008 requires.
- Environment note: under the default Homebrew Node 26.13.0, vitest fails on `localStorage`. The focused frontend tests ran under Node 22.23.4.
