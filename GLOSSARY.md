# Forge

Forge organizes work into projects and tickets, including subtickets, comments, attachments, and blocking relationships.

## Language

**Project**:
An independent collection of tickets.

**Archived project**:
A project retained for reference but hidden from normal working views and frozen against edits until restored.

**Project prefix**:
An immutable, user-chosen identifier unique to a project, composed of one to ten uppercase letters.

**Module**:
One of a project's working areas: Tickets, Trash, Work groups, Git or Settings.
_Avoid_: Section, page, view

**Ticket reference**:
A stable human-readable identifier combining a project's prefix with a never-reused ticket number within that project.

**Ticket**:
An item of work belonging to exactly one project.
_Avoid_: Task

**Agent-ready ticket**:
A ticket that meets its project's label requirement for queueing work groups, which is any ticket when the project has none. Agent readiness does not determine the workflow or imply that the work can proceed without human involvement.

**Ticket draft**:
Editable field values for a new or existing ticket, kept separate from committed ticket state. A draft may contain newer edits than a submitted change whose outcome is not yet confirmed.

**Subticket**:
A ticket with exactly one parent ticket in the same project. Subtickets may themselves have subtickets.
_Avoid_: Subtask

**Work group**:
A single execution effort scoped to one top-level ticket and, when present, its pending direct subtickets. With no subtickets, the ticket itself is the executable work. Several work groups may run at once, within a project up to its work group limit and across projects, each unaffected by the others; a top-level ticket belongs to at most one live or queued work group, which it identifies.

**Base branch**:
The branch a work group's feature branch was created from, recorded at Prepare and kept when the group's work is continued. A tag or commit starting ref, or a detached HEAD, has none. It is not the feature branch itself.

**Live work group**:
A work group from its start until it has ended, as completed, stopped or rejected, and finished its cleanup. Retained work belongs to an ended group; continuing it starts a new live group.

**Queued work group**:
A work group waiting in its project's queue to start, in an order the operator chooses. It is not live: nothing of it exists beyond its top-level ticket, workflow choice, starting ref and feature branch name.
_Avoid_: Scheduled, pending

**Idle work group**:
A live work group that needs attention and in which nothing is working, whether an agent asked the operator or the operator paused that agent. A group with any work still going on is not idle, even when it needs attention, and neither is a paused work group.
_Avoid_: Blocked, stalled

**Paused work group**:
A live work group the operator paused, or that quitting Forge paused: no agent or command in it runs, and it keeps its place in every workflow, its conversations and its worktrees until the operator resumes it. It survives closing Forge and never resumes by itself. Distinct from an agent pause, which interrupts one agent while the rest of its group carries on.
_Avoid_: Suspended, saved, frozen

**Work group limit**:
How many of a project's work groups may count before its queue stops starting more. A group counts while anything in it works, and a paused or stopped group counts until the operator resumes, restarts or dismisses it. The limit never stops or holds back a live group, so more groups than the limit may be working.
_Avoid_: Cap, maximum, slots

**Answer window**:
How long an idle work group still counts towards its project's work group limit, giving the operator time to answer before the queue starts another group in its place. A group that works again and later goes idle gets a new window.
_Avoid_: Timeout, grace period, threshold

**Held queue**:
A project's queue that starts nothing, even when the work group limit leaves room, until the operator resumes it. The operator holds it, or archives its project; Forge holds a queue with entries when it opens. Its order is kept and still editable, and live groups carry on.
_Avoid_: Paused queue, stopped queue

**Workflow**:
A named composition of steps that a work group runs, in three parts: a preparation workflow, a ticket workflow and a combined workflow. It belongs to one project, which may have several, and each work group runs one of them.
_Avoid_: Preset, template, profile

**Default workflow**:
The one of a project's workflows that a new work group runs unless the operator picks another.
_Avoid_: Main workflow, active workflow

**Built-in workflow**:
The workflow Forge ships with, which a new project starts with and any new workflow can start from. It is not the default workflow, which is each project's own choice.

**Preparation workflow**:
The part of a workflow run once on the feature branch before any included ticket starts.

**Ticket workflow**:
The part of a workflow run separately for each included ticket, on that ticket's own branch, before the ticket integrates.

**Combined workflow**:
The part of a workflow run once on the feature branch after every included ticket has integrated.
_Avoid_: Final review

**Integration**:
Forge bringing a ticket's finished branch into the feature branch, one ticket at a time, between that ticket's workflow and the combined workflow. Forge merges itself and hands only a conflicting merge to a Merger.

**Role**:
One of three built-in kinds of agent, defined by what Forge enforces rather than by instructions: an Implementer changes and commits work, a Reviewer leaves the worktree unchanged, and a Merger resolves an integration conflict when Forge invokes it.
_Avoid_: Role profile, agent type

**Step**:
One configured unit of a workflow: either a role run by an agent, with its targets, the outcomes it may report and where each leads; or a command step.
_Avoid_: Stage, phase

**Target**:
What one agent of a step is asked to do, and the agent runtime, model and reasoning it runs on. A Reviewer step may have several, run in parallel by separate agents whose results join into the step's single outcome.
_Avoid_: Prompt, branch, path

**Command step**:
A step that runs one command line the operator wrote, in its worktree, instead of an agent. It leads to its next step when the command succeeds and needs attention otherwise.
_Avoid_: Script step, shell step, setup step, hook, bootstrap

**Outcome**:
A named result a step declares and its agent reports, which decides where the workflow goes next: another step, the end of that workflow, or the operator. Every step can also report needs attention.

**Agent runtime**:
The external coding-agent program that hosts an agent's conversations, such as Pi or Claude Code.
_Avoid_: Adapter, harness, provider, backend

**Agent pause**:
An operator-requested interruption of an agent's current turn that retains its conversation for explicit continuation and cancels steering messages the agent has not yet received. Pausing one agent neither pauses independent agents nor accepts the paused agent's work.

**Conversation continuation**:
Resuming an agent's work with the same conversation context, optionally guided by a new operator instruction. It is distinct from starting a fresh conversation against retained work.

**Steering message**:
An operator instruction guiding an agent's assigned work. Successive steering messages are separate instructions in send order, not replacements for earlier messages.

**Automatic continuation**:
A bounded Forge instruction that sends an agent back to its step in the same live conversation, when its turn ended without a valid report or Forge's Git observation rejected its work, before the operator is asked. It is delivered like a steering message but is not an operator instruction, a fresh attempt or acceptance.

**Assignment report**:
An agent's account of one run of a step: an outcome and a summary. A report is a claim, not acceptance of the work.

**Operator request**:
What an agent reporting `needs_attention` asks of the operator in its summary: the concrete question to answer or thing to provide. Problems the agent can solve itself, such as failures its change caused or flaky checks, are not operator requests.

**Needs attention**:
The state of a step run or work group whose progress waits on something only the operator can resolve, such as an operator request, a step reaching its run limit, or work Forge's own Git observation keeps rejecting. Distinct from a ticket having unmet blockers, and from warnings.
_Avoid_: Blocked, stuck

**Comment**:
An unattributed, durable note or decision recorded on exactly one ticket, distinct from its description.

**Comment draft**:
Editable text for a new or existing comment, kept separate from the recorded comment and from ticket drafts. A draft may contain newer text than a submitted change whose outcome is not yet confirmed.

**Attachment**:
A file Forge keeps its own copy of, belonging to exactly one ticket. Its name is unique within that ticket, and it is only ever added or removed, never edited or replaced.
_Avoid_: File, upload, asset

**Command worktree**:
The one worktree of the project's repository that the operator's Git commands and Local changes act on, chosen in the Git module's toolbar.

**Managed worktree**:
A worktree Forge creates for one work group, on its feature branch or on one ticket's own branch. Its branch carries the group's work; anything else in it is disposable.
_Avoid_: Workspace, work tree

**Label**:
A project-owned tag used to categorize its tickets. A ticket may have multiple labels.

**Label requirement**:
A project's choice of the one label a ticket must have before Forge allows a given action on it, such as queueing its work group. Forge defines the actions; one without a label requirement is open to any ticket.
_Avoid_: Label action, label mapping, label rule, trigger

**Trash**:
The collection of recoverably removed tickets, distinct from any stage.

**Ticket restoration**:
The atomic return of explicitly selected tickets from Trash without changing their stages or hierarchy. Required trashed ancestors must be explicitly included in the selection.

**Bulk change**:
One change (a stage, a label added or removed, or removal to trash) applied atomically to explicitly selected tickets of one project: all of them change or none do.
_Avoid_: Batch edit, mass update, bulk action

**Stage**:
A ticket's explicitly chosen state of progress: backlog, to-do, in-progress, done, or canceled. It is not derived from its parent's or descendants' stages.
_Avoid_: Phase

**Backlog**:
The stage for captured work not yet selected to pursue.

**To-do**:
The stage for selected work that has not started; it does not imply the ticket is unblocked.

**In-progress**:
The stage for work currently underway.

**Done**:
The stage indicating that a ticket's intended outcome has been achieved.

**Canceled**:
The stage indicating a deliberate decision not to pursue a ticket further, distinct from removing it to trash.

**Reopening**:
An explicit change from done or canceled to backlog, to-do, or in-progress.

**Blocking relationship**:
An explicit, directed dependency between tickets in the same project, independent of hierarchy; a ticket may have multiple blockers and dependents. It informs readiness without preventing stage changes.

**Unmet blocker**:
A directly linked blocking ticket whose stage is neither done nor canceled. Indirect dependencies do not count as blockers of the ticket.

**Unblocked**:
A ticket with no unmet blockers.

**Ready**:
A to-do ticket that is unblocked, not trashed, and belongs to a project that is not archived. Readiness is derived rather than a separate stage.

**Release**:
A published version of Forge that anyone can install. Its version number changes only when it ships.
_Avoid_: Production build, stable version

**Developer build**:
Forge built from source ahead of the next release and installed as Forge Dev, with its own data. It and a release on the same Mac do not affect each other.
_Avoid_: Development version, nightly, beta
