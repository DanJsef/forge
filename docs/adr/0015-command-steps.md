---
status: accepted
---

# Command steps in workflows

A fresh managed worktree holds only committed files, so anything a repository installs (`vendor/`, `node_modules/`) is missing there. When a project's own MCP server needs it, as Laravel Boost does through `php artisan`, Claude Code reports the server failed when the agent starts, and Forge rejects the turn (ADR 0007 fails closed) before the agent can follow any setup instruction in `AGENTS.md`. FG-51 had dropped FG-17's bootstrap commands, assuming agents could prepare their own worktree from repository instructions. FG-271 found a case where they cannot.

A workflow step may now be a **command step**: one command line the operator writes, which Forge runs instead of an agent. The operator places it like any other step. Typical uses are first in the ticket workflow to prepare each ticket's worktree, last to tear down what that created, or in between to format and commit.

- Forge runs the line with `/bin/sh -c` from the worktree root, in the environment agents get, plus `FORGE_TICKET`. That holds the ticket's reference in a ticket workflow, and the top-level ticket's reference in the preparation and combined workflows.
- Exit 0 leads to the step's next step, or ends its part. A command step declares no outcomes of its own; Forge stores its route as a single `succeeded` outcome. Any other exit needs attention: the ticket's in a ticket workflow, the group's otherwise. The message gives the exit status and the last lines of output.
- Command steps follow the Implementer's Git rule: leave a clean worktree, and keep HEAD containing the commit the step started from. Commits are allowed; ignored files are not checked. Breaking the rule needs attention and names the files.
- At needs attention, Additional attempt runs the command again, and Choose outcome continues as if it had succeeded. Send message and Pause do not apply.
  _Amendment (FG-329):_ the answer box names these Run again and "Or finish as"; a command step's box has no Answer, Send or Pause.
- There is no timeout. Stop and Quit end the command and the processes it started, under the same root-exit and descendant-warning rules as agents (ADR 0005).
  _Amendment ([ADR 0020](0020-paused-work-groups-survive-quitting.md)):_ pausing the group, which Quit now does, also ends the command. It runs again from its start on Resume, without counting towards max runs.
- A command step has a name, a command line, max runs and a next step. It may sit in the preparation, ticket or combined workflow, but not in the Merger's place. Any number may run at once (ADR 0014).
- The Workbench shows a command step's run with its combined output, bounded and kept in memory only.
  _Amendment (FG-323):_ the run also records how its command ended (success, error or stopped), so an earlier run keeps its mark after Run again or Stop. Breaking the Git rule counts as an error.

**Effect on earlier ADRs.**

- **ADR 0013 is amended.** A step is either a role run by an agent or a command step; the three roles are still kinds of agent. Workflows remain data in project execution settings, not code.
- **FG-51's exclusion of command-runner and bootstrap configuration is reversed**, as a step type rather than a separate setting.
- **ADR 0007 is unchanged.** An MCP server failure at agent start still fails closed.

Considered options:

- **A bootstrap setting per repository (the FG-18 shape)**, run whenever Forge creates a worktree. It would be configuration beside the workflow, could not express teardown or format-and-commit, and its ordered argument lists, shells and timeouts were more than needed.
- **A setup file checked into the repository that Forge finds and runs.** Forge would run code the operator never approved in Forge.
- **Treating project MCP server failures as warnings.** Agents would lose tools the preflight saw, contradicting ADR 0007.
- **Git checkout hooks.** Forge deliberately disables hooks for every managed Git operation.

Consequences:

- Forge runs shell commands the operator wrote. Only project execution settings define them, and the `forge` CLI does not edit those settings, so agents cannot add command steps.
- Commands should be safe to run twice: restarting on retained work runs each ticket workflow again from its first step, in the same worktree.
- Teardown at the end of a ticket workflow runs before integration, so a conflict Merger works without what it removed. A group that is stopped or left at needs attention never reaches teardown, so per-worktree resources such as test databases can be left behind.
