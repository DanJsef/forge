---
status: accepted
---

# Queue work groups under a soft limit

ADR 0014 let any number of work groups run at once and left load to the operator. The operator now wants to line up more work than should run together and have Forge start it as room appears. Each project gets a **work group limit** (default 1, at least 1) and an ordered, reorderable queue, and every new work group enters through that queue. A group starts at once when there is room and the queue is not held.

**The limit is soft.** It only decides whether the queue starts another group; it never stops or holds back a live one. Lowering it lets running groups finish. A live group counts while anything in it works, including preparation, integration and cleanup. An **idle work group** stops counting once its **answer window** (per project, default 5 minutes) has passed, so one unanswered request does not stall the queue. Answering it resumes it immediately, even past the limit.

**One exception to the queue.** Continuing retained work starts immediately, even past the limit or while the queue is held, and counts towards the limit. It resumes existing work, and the state it needs lives only in memory, so a saved queue entry could not survive a restart.

**What an entry fixes.** Only the ticket's reference, the starting ref and the feature branch name. Subtickets, workflow and the starting ref's commit are read when the group starts. `HEAD` is saved as the branch checked out when queueing, so a later checkout does not redirect the group; a ref relative to it, such as `HEAD~1`, is saved as its commit. The full Start checks run both when queueing and when starting. An entry that cannot start keeps its place, shows why and counts as needing attention, and the queue moves on to the next one.

_Amended by [ADR 0021](0021-projects-own-named-workflows.md):_ an entry also stores which of the project's workflows the group runs. The workflow's steps are still read when the group starts.

**The queue is saved; execution is not.** The queue, its order, the hold, the limit and the answer window survive quitting. They are the operator's plan, so ADR 0005 still holds: live groups remain in memory only and do not return to the queue. Opening Forge with a non-empty queue holds it until the operator resumes it, so opening the app never starts agents.

_Amended by [ADR 0020](0020-paused-work-groups-survive-quitting.md):_ live groups now survive quitting as paused groups. A paused or stopped group keeps its place in the limit, with no answer window, until it is resumed, restarted or dismissed, so stopping a group no longer makes room.

Considered options:

- **A hard limit**, where an answered group waits for room or lowering the limit stops groups. It would hold up work already begun, and its worktrees, to protect a number.
- **A direct Start that bypasses the queue.** Two ways in would make the order and the limit advisory. Reordering and raising the limit cover urgent work.
- **A limit of 0 to hold the queue.** Holding loses the real limit and hides the intent, so it is its own control.
- **Queueing a ticket with unmet blockers.** A completed group sets its ticket to Done, but its feature branch is not merged, so the dependent group would start from a base without that work. Queueing keeps Start's blocker check until groups can be based on one another's feature branches.

Consequences:

- Stopping a group makes room, so the next one starts after cleanup unless the queue is held.
- More groups than the limit may be working at once.
- Every group left unanswered past its answer window lets another one start, so an operator who is away can come back to several idle groups.
- There is no app-wide limit: several projects each run up to their own.
