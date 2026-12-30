---
status: accepted
---

# Run work groups concurrently

Forge held exactly one live work group in the whole app: starting a second group anywhere was refused until the first had ended and finished cleanup. The operator wants Forge to act as a control center for many efforts, so any number of work groups may now run at once, within a project and across projects, with no cap. Each group runs exactly as before; this changes how many groups exist, not how one behaves.

_Amended by [ADR 0018](0018-queue-work-groups-under-a-soft-limit.md):_ each project now has a queue and a work group limit, so "no cap" and the deferred queue below no longer hold. The rest stands.

_Amended by [ADR 0020](0020-paused-work-groups-survive-quitting.md):_ Quit pauses every live group instead of stopping it, live and stopped groups are saved, and a paused group does not block changing the Pi/Node or Claude Code installation.

**Exclusivity.** A top-level ticket belongs to at most one **live work group**: from Start reserving the group until it has ended and finished cleanup. Subtickets cannot overlap because every ticket has one parent. The mark is derived from the live groups in memory, not stored as a stage, label or ticket field, so a crash or app close can never leave it stale. Start refuses a marked ticket with the existing "already owns the live work group" and "finishing cleanup" messages, now scoped to that ticket. Continuing retained work starts a new live group for its ticket and is held to the same rule. The existing launch gate, which requires every blocker outside the group to be done, already keeps dependent groups from running together.

**No coordination between groups.** Forge isolates groups only by their own worktrees and branches. It does not coordinate ports, test databases, caches, CPU, tokens, or overlapping file changes across feature branches of one repository. Making several worktrees safe to run side by side is the repository setup's responsibility, and step targets must cope.

**App-wide behaviour.** Quit stops every live group in every project after one confirmation that lists them, with the existing draft and preservation safeguards. Changing the machine's Pi/Node or Claude Code installation stays refused while any group is live. Live and ended groups stay in memory only, as before.

**Effect on ADR 0005.** Amended: desktop-owned orchestration state holds many live groups instead of one, and every lock or guard that assumed a single group (start, retained-work continuation, native process roots, shutdown) now applies per group or to all groups. Durable execution state, crash recovery and restart remain out of scope.

Considered options:

- **One group per project.** Simpler state, but nothing in the domain ties a project to one effort, and it would still need cross-project concurrency.
- **A cap or a queue.** Deferred until load is a real problem; the operator decides what to run.
- **Forge-managed isolation (ports, caches, locks).** Would make Forge own repository concerns it cannot know; the repository setup already owns them.

Consequences:

- Two groups in one repository can make conflicting changes; that surfaces only when the operator merges their feature branches.
- Load (agents, suites, tokens) grows with the number of groups, with no guard.
- Archiving a project that has live groups is still unguarded, as before.
