---
status: proposed
---

# Agents read tickets via the Forge CLI

Work-group agents pull **Ticket** requirements, dependencies, **Comments** and **Attachments** on demand through the `forge` CLI instead of receiving host-pushed `TicketDetails` dumps and full descriptions in the assignment briefing. This partly reverses **Read ticket requirements when each agent starts (FG-106)**: scope and coarse obligations are still computed at assignment start and tickets are still assumed unchanged during a **Work group** (no edit watchers, automatic restarts or invalidation), while briefings carry only bare ticket references (no titles or descriptions) and short CLI instructions across all eight roles.

Every spawned Pi and Claude Code session receives `FORGE_DATA_DIR` set to the running desktop app's data directory so CLI calls always hit the active store, and work-group preflight fails closed if `forge` is unavailable on the resolved desktop `PATH`. Agents read tickets with `forge ticket get <ref>` (which includes attachments and stored file paths) and `forge ticket comment list <ref>`, plus any read-only `forge` commands needed to follow parents, subtickets or blockers. Compliance is instruction-only: `forge_report_result` is not gated on prior CLI reads.

Restricted reviewers (`standards`, `spec` and `ponytail`) receive shell access (`Bash` on Claude Code, `bash` on Pi) allowlisted in Forge's tool-approval hooks (`can_use_tool` and Pi's `tool_call` hook) strictly to single, direct, read-only `forge` CLI invocations (`ticket get/list`, `ticket comment list/get`, `ticket attachment list/get`, `label list/get`, `project get/list`, `version`, `schema`, `--help`, and the `task` alias). Shell chaining, pipes, redirection, command substitution, mutating `forge` commands and all other executables are denied. This amends [ADR 0007](0007-claude-code-agent-runtime.md) while keeping reviewers read-only and preserving [ADR 0008](0008-full-suites-only-in-final-review.md)'s rule that reviewers never run verification suites.

To keep briefings short and avoid parsing ticket prose into host-pushed text, Forge drops `- [ ]` checklist extraction (`criterion-N` obligations), `Forge-Input: criterion-N` declarations and prose-edit drift detection for already-integrated tickets during retained-work resume. Obligations shrink to coarse bare-reference pointers (`ticket`, `parent`, `verification` for ticket roles; `parent`, subticket references, `full-verification`, `acceptance` for final roles), while `Forge-Input` targets only `ticket`, `verification`, `acceptance` and `full-verification`.

Rejected:
- **A new read-only `forge_read_ticket` host tool on both runtimes.** Keeps reviewers completely shell-free and avoids `PATH`/`FORGE_DATA_DIR` plumbing, but duplicates the CLI's read surface across Pi and Claude Code and limits agents from exploring related tickets, lists and dependencies with the same `forge` CLI used outside work groups.
- **Unrestricted shell for reviewers.** Simpler, but lets reviewers run test suites, modify worktree files or invoke mutating `forge` commands.
- **Keeping `criterion-N` extraction and retained-work prose-edit checks.** Requires extracting and tracking description prose that the bare-reference pull model deliberately stops pushing.

Consequences: work groups now require the `forge` CLI on the operator's resolved desktop `PATH`, and `docs/testing/verification-policy.md` drops `criterion-N` `Forge-Input` examples. Reviewers still need `Read` access to attachment paths under `<FORGE_DATA_DIR>/attachments/` outside the worktree.

Amended by [ADR 0019](0019-homebrew-cask-signed-with-our-own-certificate.md): a release and a developer build can be installed on one Mac, so each app gives the agents it starts its own bundled `forge` CLI instead of whichever `forge` comes first on the desktop `PATH`. Preflight checks that the agents' `forge` is that one, so work groups no longer require `forge` on the desktop `PATH`.
