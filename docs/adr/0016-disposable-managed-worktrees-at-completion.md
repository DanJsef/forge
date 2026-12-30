---
status: accepted
---

# Managed worktrees and ticket branches are disposable at completion

Completion removed only an integrated ticket's worktree, and only after proving nothing uncommitted would be lost. The proof required file metadata unchanged since creation except what the ticket's commits explain, a worktree HEAD log of plain commits plus at most one clean merge, a reproducible staging area, and no local file other than ignored ones (FG-256). Ordinary agent work fails it: a temp file created and deleted, `commit --amend`, `reset`, `git fetch`, or a conflict merge resolved by a Merger. The feature worktree was never removed and no branch was deleted, so nearly every completed group left its worktrees and branches behind.

When a work group completes, everything Forge created for it except the feature branch is now disposable:

- Every managed worktree is removed, the feature worktree included, whatever it holds: untracked, modified or ignored files, an unfinished Git operation, and its own HEAD log, staging area and the commits only they reach.
- Every integrated ticket's own branch is deleted locally, wherever it points, once its worktree is gone. Only Forge works on those branches. A branch still checked out in any worktree is kept. Remotes are never touched.
- Forge still refuses to remove a directory that is not the one it created, is not registered as a worktree of the project's repository, or is locked.
- A removal or deletion that fails leaves a warning naming the path or branch. The group still ends. Forge removes only the registrations of worktrees it created, also when such a worktree's folder is already gone, and never prunes others.

Stopped and rejected groups keep everything, because continuing retained work needs it. The discard of a feature worktree whose starting branch moved during creation is gone, together with its strict proof: the group starts from the commit it checked. If a new worktree holds anything unexpected, the group needs attention and nothing is deleted. When `git worktree add` itself fails, Forge still removes the branch and empty folder it left.

**Effect on earlier ADRs.** ADR 0005 is amended: its "preserved work" no longer covers a completed group's managed worktrees or integrated ticket branches.

Considered options:

- **Widening the proof with more known-harmless changes**, as FG-256 did for ignored files. Every new tool or Git habit would need another exception, and the next unexpected change would still retain the worktree.
- **Deleting a ticket branch only while it points at the integrated commit, or while the feature branch contains it.** Only Forge works on those branches, so the check guards nothing real.

Consequences:

- Anything left in a managed worktree after completion, including one chosen as the command worktree, and any commit added to a ticket branch after integration, is lost.
- Worktrees and branches left by groups completed before this change are not cleaned up.
