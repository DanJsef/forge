---
status: proposed
---

# Compose work groups from roles and steps

Work groups replace the fixed eight-role pipeline (Explorer, Implementer, Merger, CombinedVerifier, Standards, Spec, Fixer, Ponytail) with a project-owned **Workflow** of **Steps**. Agents were receiving large, noisy briefings: a fixed report-protocol paragraph, SKILL.md instructions, obligations, check records bound to exact revisions and a full-suite capacity grant. The operator wants short instructions they write themselves and routing they control. The shape borrows from [mattpocock/sandcastle](https://github.com/mattpocock/sandcastle): short prompts written by the operator, minimal completion output, and routing decided by the orchestrator. It does not borrow sandcastle's sandboxing or its code-defined workflows.

**Shape.** A workflow has three parts:

- A **preparation workflow** runs once on the feature branch before any ticket starts. It is empty by default.
- A **ticket workflow** runs for each included ticket, in parallel, on that ticket's own branch.
- A **combined workflow** runs once on the feature branch after every ticket has integrated.

**Integration** between the ticket and combined workflows stays built into Forge and handles one ticket at a time. Forge fast-forwards or merges cleanly by itself and starts a Merger only when a merge conflicts. Implementers no longer merge the integration tip, and the `merge_conflict` outcome is gone. Routes never cross parts. Workflows live in project execution settings (FG-116), and each group freezes its own copy.

_Amended by [ADR 0021](0021-projects-own-named-workflows.md):_ a project owns one or more named workflows, one of them its default, instead of a single one. Each work group runs one of them.

_Amendment (FG-210 review):_ a Merger at Needs attention keeps the integration slot until the operator recovers it (Send message or Additional attempt) or stops the group. Meanwhile, other finished tickets wait to integrate. The Merger's unfinished merge sits in its ticket's worktree, and recovering it needs the slot. If Forge released the slot, it would let another ticket integrate onto a feature tip that the conflicted merge was not made against. Restart never aborts an integration merge still in progress: that ticket stays blocked until the operator discards or finishes the merge.

**Roles and steps.** There are three built-in roles. Each is defined by what Forge observes in Git after the run, not by instructions:

- An **Implementer** leaves a clean worktree, and HEAD still contains the commit it started from. New commits are optional.
- A **Reviewer** leaves the worktree and HEAD unchanged. It may run commands, including full suites.
- A **Merger** is started only by Forge and reports `merged` or `needs_attention`.

A step is a role plus a name, a short target, a runtime, model and reasoning, max runs (default 3), and declared outcomes. Each outcome has a hint for when to report it and a next step, or done.

- A Reviewer step may have several targets, each run as its own fresh agent in parallel. The step's result is the highest-priority outcome any of them reported, with `needs_attention` always first. Every summary is passed on.
  _Amendment (FG-334):_ each parallel target may choose its own runtime, model and reasoning; otherwise it uses the step's. A step's only target always uses the step's agent, so the last target left hands its own over to the step. Outcomes stay shared, since the join ranks them.
  _Amendment (FG-333):_ a target that needs attention asks at once while the others keep working, and `needs_attention` no longer takes part in the join.
  - Answer, Run again and "Finish as" act on that target alone. The step joins once every target has an outcome. A target finished as `approved` therefore does not overrule another's `changes_required`.
  - If the operator committed in the worktree since the step's run started, Run again reruns every target, because the others reviewed older code.
  - Run again on a target stays within the step's current run, so it does not count towards max runs.
  - When the step itself asks, because its next step used its max runs, the answer decides the whole step as before.
- A route to an Implementer step chooses `continue`, which reuses the same conversation if it is still open, or `fresh`. Routes to Reviewers are always fresh.
- If routing would exceed a step's max runs, the group needs attention instead.

**Report and prompt.** `forge_report_result` takes `{ outcome, summary }`. Forge's own text is a short template, and the target is not added to the Claude Code system prompt. The template holds:

- the step, ticket and group
- instructions to read the ticket with `forge ticket get`
- the worktree and branch
- the target
- the summary from the step that routed here
- the outcomes with their hints
- the rule to finish all work in the same turn

Forge no longer injects Git safety rules, skill instructions, obligations or capacity text. Its only verification is observing those Git facts. Suppose a turn ends without a valid report, or the work fails those Git facts. Any role then gets up to two automatic continuations before the group needs attention.

**Operator.** Pause and Stop are unchanged. At Needs attention the operator can do one of three things:

- **Send message** continues the conversation.
- **Additional attempt** reruns the step fresh and allows one more run.
- **Choose outcome** routes the step as if it had reported that outcome, with an optional note passed on as the summary. This replaces Dismiss finding.

_Amendment (FG-329):_ all three are given in one answer box below the conversation, where they read Answer, Run again and "Or finish as" with one button per outcome.

Restarting on retained work skips integrated tickets. Every other ticket workflow, and the combined workflow, restarts from its first step.

**Effect on earlier ADRs.**

- **ADR 0008 is superseded.** Full suites run wherever the workflow places them. CombinedVerifier, the full-suite capacity tool and check evidence are gone.
- **ADR 0005 is amended.**
  - Automatic continuation now covers every role, including turns that end without a report and work that fails the Git facts.
  - The explorer notes folder, its validation and the notes gate are gone.
  - Execution settings now hold a workflow instead of five role profiles and the explore toggle.
- **ADR 0007 is amended.**
  - Runtime, model and reasoning are chosen per step, not per role profile.
  - Reviewers are kept read-only by checking Git after the run, not by restricting their tools, so the FG-187 allowlisted-shell amendment is retired.
  - Preflight no longer checks for required skills.
  - The FG-168 background-task settings stay.
- **ADR 0010 is amended.** Obligations and the `Forge-Input` targets are gone. Agents still read tickets through the `forge` CLI.

Considered options:

- **Workflows as code, as in sandcastle.** This would need a JS runtime inside the Rust host. Project settings already hold execution choices (FG-116).
- **One graph that includes merging and fan-out.** This is too open: a workflow could break Forge's Git safety rules.
- **General fork and join for any role.** Parallel writers would need separate worktrees and a merge, so fan-out is limited to Reviewer targets.
  _Reconsidered 2026-12-28 and put on hold._ A fork whose paths each hold several steps, including their own fix loop, was weighed against a real multi-agent workflow. That workflow already fits a Reviewer step with several targets followed by fix and recheck steps. If paths share one worktree, fixes must wait for running reviews, which saves almost no time. Only a worktree per path and a merge would. Reopen this if waiting for fixes proves to be the slow part of real work groups.
- **Keeping revision-bound check evidence.** It was the main source of prompt noise. Observing Git catches the damage that matters.

Consequences:

- Forge no longer confirms that agents ran the checks they claim. A verdict stands unless the operator steers it or chooses an outcome.
- Breakage between tickets shows up only in the combined workflow.
- Existing projects migrate to the default workflow. They keep each profile's runtime, model and reasoning, and their old prompts are dropped.
- `docs/testing/verification-policy.md` must be rewritten to match.
