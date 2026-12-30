---
status: accepted
---

# Paused work groups survive quitting

Quitting Forge stopped every live work group for good. Branches, worktrees and commits stayed, but the group itself was lost: its place in each workflow, its conversations and reports, and its record of what was integrated. Restart on retained work did not help, because it begins every unfinished ticket again from its first step and worked only until the quit. The operator wants to pause a group, close Forge, and later continue where it was.

**Pause and resume.** The operator can pause a whole work group, and quitting pauses every live group instead of stopping it.

- Pausing interrupts agents at once; it does not wait for their turns. An agent that does not stop promptly is killed. A Git merge or worktree creation that Forge itself is running finishes first.
- Resume reopens each interrupted agent's own conversation in its runtime and tells the agent it was interrupted. The step, conversation and files are the same, uncommitted files included. A command that was running is gone, and the agent decides whether to run it again.
- A command step has no conversation. It is ended and runs again from its start, without counting towards its max runs.
- An agent the operator had paused on its own stays paused when its group resumes.
- A paused group is readable and offers only Resume and Stop. Answering an agent needs Resume first, because it would otherwise restart the rest of the group.
- Opening Forge never resumes a group. Quitting asks once and names the groups it will pause; groups already paused do not cause the question. If the operator then keeps Forge open, the groups stay paused.

**Resume checks first.** The group stays paused, with the reason, if its project is archived or has another repository, a worktree is missing or on another branch, or recorded commits are gone. Commits and edits the operator made in the worktrees are kept, and the agent is told about them. The group keeps the workflow it started with but uses the Pi or Claude Code installation present at Resume, so a paused group does not block changing that installation. If a conversation cannot be reopened, only its step needs attention, and Run again starts a new one on the same files.

**After a crash.** Exact continuation is promised only after a pause or a quit. After a crash, force quit or power loss the group comes back from its last save as a stopped group, and the operator uses **Continue work**, which earlier ADRs call restarting on retained work. It waits until agents left over from the crash have exited, and still refuses worktrees with uncommitted changes.

**What is saved.** Each group has a folder in `work-groups/` beside the database, readable only by the operator's account. `group.json` holds everything needed to continue, and `runs/` has one file per agent or command run with its full conversation, reports and session ID. Forge saves whenever a step starts or ends, a ticket integrates, or the group pauses. The folder is deleted when the group completes, is rejected, is restarted or is dismissed. Stopped groups are therefore kept, while completed and rejected ones still disappear on quit. Code stays in the worktrees, and the runtimes keep their own session files.

Newer versions of Forge must read groups saved by older ones. A group that cannot be read is listed with the reason, nothing of it is deleted, and it offers only Dismiss.

**The work group limit.** A paused or stopped group keeps its place in its project's limit, with no answer window, until it is resumed, restarted or dismissed. Starting a stopped group's ticket afresh takes over its place. A paused group does not need attention unless Resume was refused; a group that came back stopped after a crash does.

**Effect on earlier ADRs.**

- **ADR 0005** no longer excludes durable execution state and restart. Its exclusion of a journal and of exact crash recovery stands.
- **ADR 0007** said Forge never resumes from the runtimes' session files. It now does, for paused groups only.
- **ADR 0014** kept groups in memory only, had Quit stop them, and refused changing an installation while any group is live. Groups are now saved, Quit pauses them, and a paused group does not block that change.
- **ADR 0015** has Quit end a command step for good. A pause now makes it run again on Resume.
- **ADR 0018** said stopping a group makes room, and that live groups do not survive quitting. Neither holds any more.

Considered options:

- **Exact recovery after a crash.** Forge could not tell whether a merge or ticket change had finished without the operation journal ADR 0005 dropped. Restart already checks Git and refuses when it is unsure.
- **Letting agents finish their step before pausing.** Quitting could take an hour.
- **Resuming when Forge opens.** Opening the app would start agents, which ADR 0018 rules out for the queue.
- **Saving in SQLite.** Long conversations would bloat the database every read and write shares; ADR 0009 made the same choice for attachments.
- **Reading conversations back from the runtimes' session files.** Their formats are not Forge's, they lack Forge's own reports and outcomes, and Claude Code deletes old ones.

Consequences:

- With a limit of 1, a paused or stopped group holds back the queue. Raising the limit lets other work run meanwhile.
- Conversations, including anything secret an agent printed, now stay on disk in Forge's data folder until the group ends.
- After a crash, conversation text since the last save is missing from Forge, and a ticket interrupted mid-edit stays blocked until the operator commits or discards its changes.
- Group and run IDs now outlive the process, so they must be unique across launches. Today they combine the process ID with a counter.
