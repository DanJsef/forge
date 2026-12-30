---
status: accepted
---

# Projects own named workflows, copied rather than shared

ADR 0013 gave each project a single workflow, which every work group ran. Different work needs different steps: a small fix does not need the review a large feature does. Editing the one workflow before queueing a group and back afterwards also changed what every waiting group would run.

**Shape.** A project has one or more named **workflows**, and exactly one is its **default workflow**, which a new work group runs unless the operator picks another. Each workflow is complete, with all three parts and its Merger. Names are unique within a project, ignoring case. A workflow's revision covers its steps only, so renaming it or making it the default neither conflicts with unsaved edits nor interrupts a start.

**Copies, not links.** A workflow belongs to one project. A new one starts as a copy of the built-in workflow or of another workflow, from any project, and is independent from then on: changing or deleting either never affects the other.

**What a queue entry fixes.** An entry stores which workflow the group runs, but not its steps. The choice survives a later change of the default, while improvements to that workflow still reach groups that are waiting. A started group freezes the steps, as before, and records the workflow's ID and its name at that moment.

**Upgrade.** Each project's workflow becomes its default, named Standard, with its steps and revision unchanged, and every queued entry refers to it.

**Effect on earlier ADRs.**

- **ADR 0013** is amended: a project owns several named workflows instead of one.
- **ADR 0018** is amended: an entry holds its workflow beside the ticket, starting ref and branch.

Considered options:

- **A library shared by all projects.** Editing a shared workflow for one project would silently change which commands agents run in the others, and projects need different commands and targets anyway.
- **Copies that follow their source.** Merging a changed source into an edited copy needs conflict rules for little gain.
- **Freezing the steps when queueing.** A corrected step would not reach the groups waiting for it, and the queue would hold a copy that nothing shows or edits.
- **Following the default when an entry stores no choice.** Changing the default would change what is already planned.

Consequences:

- An improvement made in one project has to be repeated in the others.
- A workflow that queued entries use cannot be deleted.
