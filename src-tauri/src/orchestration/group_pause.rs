//! Pausing a whole work group and resuming it (ADR 0020), apart from an agent's own pause in `pause`. Pausing closes
//! every session and records nothing against its run; Resume opens each one again by its session ID. A command has no
//! session: pausing ends it, and Resume runs it again from its start as the same run.
use super::{
    Orchestration,
    conversation::ConversationProjection,
    resume_checks::{ResumeCheck, WorktreeStates},
    runtime::{Group, State, error},
    runtime_contracts::*,
    saved_groups::SAVE_FAILED,
    session_protocol::*,
    workspaces,
};
use forge_core::Result;
use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// What an agent interrupted mid-turn is told once its session is open again.
pub(super) const GROUP_RESUMED: &str = "Forge: the operator paused this work group and has now resumed it. Your turn was interrupted, and a command that was still running was cut off. Check the current state before you rely on that command, then finish the step's work in this turn and call forge_report_result with one outcome and a summary.";
/// Added to the message an agent continues with when its worktree is not as the pause left it.
pub(super) const WORKTREE_CHANGED: &str =
    " Files or commits in your worktree changed while the group was paused. Look at what changed and keep it.";
/// How long an agent may take to end its turn, and then to exit, before Forge kills it.
const CLOSE_BOUND: Duration = Duration::from_secs(2);

impl Group {
    fn pause(&mut self) -> Result<()> {
        let s = &mut self.snapshot;
        if !s.status.can_pause() {
            return Err(error("Only a running work group can be paused."));
        }
        s.status = GroupStatus::Pausing;
        // An agent still starting has had no input, so its startup is abandoned.
        for a in s.iter_assignments().filter(|a| !a.root.is_released() && opening(a)) {
            self.assignment_stops[&a.id].store(true, Ordering::SeqCst);
        }
        Ok(())
    }

    /// Continues from the worktrees as the checks found them.
    fn resume(&mut self, worktrees: WorktreeStates) {
        self.snapshot.resume_refused.clear();
        let paused = std::mem::take(&mut self.paused_worktrees);
        let mut changed = BTreeSet::new();
        for (path, now) in worktrees {
            let before = paused.get(&path);
            if let Some(before) = before.filter(|b| b.head != now.head) {
                self.snapshot.adopt_head(&path, &before.head, &now.head);
            }
            if before != Some(&now) {
                changed.insert(path);
            }
        }
        let suspended: Vec<_> = self
            .snapshot
            .iter_assignments()
            .filter(|a| a.suspended)
            .map(|a| a.id.clone())
            .collect();
        for id in suspended {
            self.reopen(id, &changed);
        }
        let s = &mut self.snapshot;
        s.status = GroupStatus::Attention;
        s.attention_resolved();
    }

    /// Prepares a suspended run's session to open again: waiting as it did, with a message it had not received, or
    /// told that its turn was interrupted and whether its worktree is among the `changed` ones.
    fn reopen(&mut self, id: String, changed: &BTreeSet<String>) {
        let s = &mut self.snapshot;
        let a = s.assignment_by_id(&id).unwrap();
        if s.step_session_ended(&id) || s.ticket_work_integrated(a) {
            s.assignment_mut(&id).suspended = false;
            return;
        }
        let a = s.assignment_mut(&id);
        a.root = RootState::Pending;
        let changed = a.workspace.as_ref().is_some_and(|w| changed.contains(&w.path));
        // Closing the session may have used its stop, and a group loaded from its saved copy has only used ones.
        self.assignment_stops.insert(id.clone(), Arc::default());
        if a.command.is_some() {
            a.suspended = false;
            a.command_end = None;
            a.activity = "starting".into();
            a.conversation.clear();
            a.attention.clear();
            a.warnings.clear();
            self.reopening.push(id);
            return;
        }
        let waits = a.settled || a.pause == Some(PauseState::Paused);
        // Before its first answer an agent has done nothing, and its runtime may not have saved the session.
        let answered = a.conversation.iter().any(|e| e.kind == "assistant" && e.completed);
        let unreceived = a
            .steering_messages
            .last_mut()
            .filter(|m| !m.consumed && !matches!(m.state, SteeringState::Cleared | SteeringState::Handled));
        if !waits && !answered {
            a.session_id = None;
            a.input = InputState::NotSubmitted;
        } else if !waits {
            let request = if let Some(message) = unreceived {
                message.state = SteeringState::Admitted;
                // An earlier Resume may have added it already.
                if changed && !message.text.ends_with(WORKTREE_CHANGED) {
                    message.text.push_str(WORKTREE_CHANGED);
                    let entry = a.conversation.iter_mut().find(|e| e.id == message.id).unwrap();
                    entry.text = message.text.clone();
                    entry.blocks = vec![ConversationBlock::Text {
                        text: message.text.clone(),
                    }];
                }
                let (expected_input_revision, message) = (message.revision - 1, message.text.clone());
                SendMessage {
                    target: AssignmentTarget {
                        group_id: s.id.clone(),
                        assignment_id: id.clone(),
                    },
                    expected_input_revision,
                    message,
                }
            } else {
                let told = if changed { WORKTREE_CHANGED } else { "" };
                let request = s.admit_input(&id, MessageOrigin::Forge, format!("{GROUP_RESUMED}{told}"));
                let a = s.assignment_mut(&id);
                a.steering_messages.last_mut().unwrap().group_resumed = true;
                a.input_open = true;
                request
            };
            s.assignment_mut(&id).activity = "resuming".into();
            self.messages.entry(id.clone()).or_default().push_back(request);
        }
        self.reopening.push(id);
    }

    /// Marks a run whose session the pause closed or whose command it ended. Forge never sends the operator's undelivered messages again.
    fn suspend(&mut self, id: &str) {
        self.messages.remove(id);
        let a = self.snapshot.assignment_mut(id);
        a.suspended = true;
        a.pause = match a.pause {
            Some(PauseState::Pausing) => {
                a.attention.push(PAUSED_ATTENTION.into());
                Some(PauseState::Paused)
            }
            Some(PauseState::Paused) => Some(PauseState::Paused),
            _ => None,
        };
        if !a.settled {
            a.activity = "paused".into();
        }
        a.end_calls("Interrupted when the work group was paused.");
        for index in 0..a.steering_messages.len() {
            let message = &a.steering_messages[index];
            if !message.consumed && message.state != SteeringState::Handled && !a.sent_by_forge(message) {
                a.steering_messages[index].state = SteeringState::Cleared;
            }
        }
    }
}

impl AssignmentSnapshot {
    /// A killed agent never reports how its running calls ended.
    pub(super) fn end_calls(&mut self, reason: &str) {
        for block in self.conversation.iter_mut().flat_map(|e| &mut e.blocks) {
            if let ConversationBlock::ToolCall { status, error, .. } = block
                && *status == ToolStatus::Running
            {
                *status = ToolStatus::Error;
                *error = Some(reason.into());
            }
        }
    }
}

fn title(group: &GroupSnapshot) -> String {
    let ticket = &group.scope.parent.ticket;
    format!("{}: {} {}", ticket.project_prefix, ticket.reference, ticket.title)
}

fn require_paused(group: &GroupSnapshot) -> Result<()> {
    if group.status != GroupStatus::Paused {
        return Err(error("Only a paused work group can be resumed."));
    }
    Ok(())
}

/// Whether the run's session is still starting or opening again.
fn opening(a: &AssignmentSnapshot) -> bool {
    a.command.is_none() && (a.input == InputState::NotSubmitted || a.suspended)
}

impl Orchestration {
    /// Pauses the whole group: nothing new starts, and every agent is interrupted and its session closed. It counts
    /// as paused once every process has exited and the group is saved.
    pub fn pause_group(&self, target: GroupTarget) -> Result<GroupSnapshot> {
        self.change_pause(&target, |group| self.start_pausing(group))
    }

    fn start_pausing(&self, group: &mut Group) -> Result<()> {
        group.pause()?;
        // Without its worker, as after a failed feature workspace, nothing else would save it.
        if group.worker_finished {
            let runtime = self.for_group(&group.snapshot.id);
            thread::spawn(move || runtime.finish_pausing());
        }
        Ok(())
    }

    /// Pauses every group for quitting. One that is already ending finishes as it would have.
    pub(super) fn pause_all(&self, state: &mut State) {
        let working = state.groups.iter().filter(|(_, g)| g.snapshot.status.can_pause());
        let ids: Vec<_> = working.map(|(id, _)| id.clone()).collect();
        for id in ids {
            if self.start_pausing(state.group_mut(&id)).is_ok() {
                state.changed(&id);
            }
        }
    }

    /// Names the groups quitting would pause, oldest start first.
    pub fn groups_to_pause(&self) -> Vec<String> {
        let groups = self.live_groups();
        groups.iter().filter(|g| g.status.can_pause()).map(title).collect()
    }

    /// Names the groups quitting still waits for, each with the reason, oldest start first.
    pub fn quit_blockers(&self) -> Vec<String> {
        let groups = self.live_groups();
        let waiting = groups.iter().filter(|g| g.status != GroupStatus::Paused);
        waiting
            .map(|g| {
                let reason = if let Some(warning) = g.warnings.iter().find(|w| w.starts_with(SAVE_FAILED)) {
                    warning
                } else if g.native_cleanup_pending {
                    "An agent's exit is not confirmed yet."
                } else if g.status == GroupStatus::Pausing {
                    "It is still pausing."
                } else {
                    "It is still ending."
                };
                format!("{}: {reason}", title(g))
            })
            .collect()
    }

    /// Resumes a paused group once its checks pass: every session the pause closed opens again. When they fail, the
    /// group stays paused and its view says why. Blocking: the checks read Git and run the agent runtimes.
    pub fn resume_group(&self, target: GroupTarget) -> Result<GroupSnapshot> {
        // Until the group is live again, no other installation may be selected and Forge does not quit.
        let _admission = self.admit_preparation()?;
        let (group, repository) = {
            let state = self.live.lock().unwrap();
            let group = state
                .groups
                .get(&target.group_id)
                .filter(|g| !g.snapshot.superseded)
                .ok_or_else(|| error("Stale work group."))?;
            require_paused(&group.snapshot)?;
            (group.snapshot.clone(), group.repository.clone())
        };
        let checked = self.check_resume(&group, repository.as_deref());
        self.change_pause(&target, |group| {
            require_paused(&group.snapshot)?;
            let ResumeCheck { native, worktrees } = match checked {
                Ok(check) => check,
                Err(reasons) => {
                    group.snapshot.resume_refused = reasons;
                    // The group is saved as paused either way; at worst it reopens without these reasons.
                    let _ = self.saved.update_status(group);
                    return Ok(());
                }
            };
            group.snapshot.native = native;
            if group.needs_worker {
                self.start_worker(group)?;
            }
            // The saved copy stops being a paused group before any agent moves on from it.
            group.snapshot.status = GroupStatus::Running;
            if let Err(e) = self.saved.update_status(group) {
                group.snapshot.status = GroupStatus::Paused;
                return Err(error(format!(
                    "The group stays paused because its saved copy could not be updated: {e}"
                )));
            }
            group.resume(worktrees);
            Ok(())
        })
    }

    /// Starts the engine of a group loaded without it. Its first look at the group waits for the runtime lock.
    fn start_worker(&self, group: &mut Group) -> Result<()> {
        let s = &group.snapshot;
        let unavailable = || error("The group's saved copy names no feature worktree.");
        let repository = group.repository.clone().ok_or_else(unavailable)?;
        let feature = workspaces::Workspace::from(s.feature.as_ref().ok_or_else(unavailable)?);
        let workspace_parent = feature.path.parent().ok_or_else(unavailable)?.display().to_string();
        let prepared = PreparedLaunch {
            workflow: s.workflow.clone(),
            workflow_id: s.workflow_id.clone(),
            workflow_name: s.workflow_name.clone(),
            id: s.preparation_id.clone(),
            scope: s.scope.clone(),
            native: s.native.clone(),
            workspace_parent,
            problems: vec![],
        };
        let stop = group.stop.clone();
        let runtime = self.for_group(&s.id);
        thread::Builder::new()
            .name("forge-resumed-group".into())
            .spawn(move || {
                runtime.run_workflow(&repository, &prepared, &feature, stop);
                runtime.finish_worker();
            })
            .map_err(|e| error(format!("The group's worker could not start: {e}")))?;
        group.worker_finished = false;
        group.needs_worker = false;
        Ok(())
    }

    fn change_pause(
        &self,
        target: &GroupTarget,
        change: impl FnOnce(&mut Group) -> Result<()>,
    ) -> Result<GroupSnapshot> {
        let mut state = self.live.lock().unwrap();
        if state.shutting_down {
            return Err(error(
                "Forge is quitting. Keep Forge open to pause or resume work groups.",
            ));
        }
        let group = state
            .current_mut(&target.group_id)
            .ok_or_else(|| error("Stale work group."))?;
        change(group)?;
        Ok(state.changed_view(&target.group_id))
    }

    pub(super) fn is_pausing(&self) -> bool {
        self.read_group(|g| g.status == GroupStatus::Pausing)
    }

    /// Whether the engine must start nothing. Only the engine calls this, or what stands in for it once it ended, so
    /// no start of its own is under way when it finds every process gone and every exited command settled: the group is
    /// then saved, with its worktrees as they are, and so paused.
    pub(super) fn held_by_pause(&self) -> bool {
        let (group, repository) = {
            let state = self.live.lock().unwrap();
            // A group without its worker may be stopped and dismissed meanwhile.
            let Some(group) = state.groups.get(self.worker_id()) else {
                return false;
            };
            if group.snapshot.status != GroupStatus::Pausing {
                return group.snapshot.status.is_paused();
            }
            if !group.is_at_rest() || group.save_waits() {
                return true;
            }
            (group.snapshot.clone(), group.repository.clone())
        };
        // Git is read outside the lock. No agent runs any more, so later changes are the operator's.
        let worktrees = repository.map(|r| group.worktree_states(&r)).unwrap_or_default();
        {
            let mut state = self.live.lock().unwrap();
            let Some(group) = state.groups.get_mut(self.worker_id()) else {
                return false;
            };
            group.paused_worktrees = worktrees;
        }
        let saved = self.save_group(Some(GroupStatus::Paused));
        let mut state = self.live.lock().unwrap();
        let Some(group) = state.groups.get_mut(self.worker_id()) else {
            return false;
        };
        if group.snapshot.status != GroupStatus::Pausing {
            // Stopped while it was being saved.
            self.save_stop(group);
        } else if saved {
            group.snapshot.status = GroupStatus::Paused;
        }
        let held = group.snapshot.status.is_paused();
        state.changed(self.worker_id());
        held
    }

    /// Sees a group whose engine ended through to paused, unless it is stopped first.
    pub(super) fn finish_pausing(&self) {
        let pausing = || {
            let state = self.live.lock().unwrap();
            let group = state.group_by_id(self.worker_id());
            group.is_some_and(|g| g.status == GroupStatus::Pausing)
        };
        while pausing() {
            self.held_by_pause();
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Launches the sessions Resume opens again and the commands it runs again.
    pub(super) fn reopen_sessions<'scope>(
        &'scope self,
        repository: &'scope workspaces::Repository,
        threads: &'scope thread::Scope<'scope, '_>,
    ) {
        let launches: Vec<_> = {
            let mut state = self.live.lock().unwrap();
            let group = state.group_mut(self.worker_id());
            std::mem::take(&mut group.reopening)
                .into_iter()
                .map(|id| {
                    let a = group.snapshot.assignment_by_id(&id).unwrap();
                    let workspace = workspaces::Workspace::from(a.workspace.as_ref().unwrap());
                    let launch = (workspace, a.profile.clone(), a.context.clone());
                    (group.assignment_stops[&id].clone(), launch, id)
                })
                .collect()
        };
        for (stop, (workspace, profile, context), id) in launches {
            let worker = id.clone();
            if let Err(e) = thread::Builder::new()
                .name("forge-reopen".into())
                .spawn_scoped(threads, move || {
                    if self.read_assignment(&worker, |a| a.command.is_some()) {
                        self.run_command(&worker, stop, repository, workspace);
                    } else {
                        self.run_assignment(&worker, stop, repository, workspace, profile, context);
                    }
                })
            {
                self.launch_failed(&id, format!("Assignment worker could not start: {e}"));
            }
        }
    }

    /// Records the end of a run's process. Under the same lock, as the group may count as paused right after, a
    /// pausing group marks the run for Resume; returns whether it did.
    pub(super) fn end_for_pause(&self, id: &str, root: RootState) -> bool {
        let mut state = self.live.lock().unwrap();
        let group = state.group_mut(self.worker_id());
        let a = group.snapshot.assignment_mut(id);
        a.root = root;
        a.suspended = false;
        let pausing = group.snapshot.status == GroupStatus::Pausing;
        if pausing {
            group.suspend(id);
        }
        state.changed(self.worker_id());
        pausing
    }

    /// The run's conversation could not be opened again, so only this run asks the operator. One that is settled and
    /// asks nothing, as a kept Implementer or a target that has reported, keeps its result and needs no session.
    pub(super) fn not_reopened(&self, id: &str, reason: &str) {
        let mut state = self.live.lock().unwrap();
        let group = state.group_mut(self.worker_id());
        group.messages.remove(id);
        let s = &mut group.snapshot;
        let a = s.assignment_mut(id);
        a.input_open = false;
        a.pause = None;
        for message in a
            .steering_messages
            .iter_mut()
            .filter(|m| m.state == SteeringState::Admitted)
        {
            message.state = SteeringState::Cleared;
        }
        if !a.settled || !a.attention.is_empty() {
            a.activity = "conversation could not be reopened".into();
            a.attention.retain(|m| m != PAUSED_ATTENTION);
            a.attention.push(format!(
                "Its conversation could not be reopened. Run again starts a new one in the same worktree. Reason: {reason}"
            ));
            s.raise_attention();
        }
        state.changed(self.worker_id());
    }

    /// The session is open again, or failed to start: from now on a pause treats it like any other.
    pub(super) fn reopened(&self, id: &str) {
        let mut state = self.live.lock().unwrap();
        let group = &mut state.group_mut(self.worker_id()).snapshot;
        if !group.status.is_paused() {
            group.assignment_mut(id).suspended = false;
        }
    }

    /// Whether the group's pause closes this session now. One that is already ending for another reason just ends.
    pub(super) fn pause_closes(&self, id: &str, stop: &AtomicBool) -> bool {
        self.read_group(|g| {
            g.status == GroupStatus::Pausing
                && (!stop.load(Ordering::SeqCst) || opening(g.assignment_by_id(id).unwrap()))
        })
    }

    /// Interrupts a running turn, closes the session and waits for its process to exit, killing it when it takes too
    /// long. What arrives meanwhile is shown but decides nothing. Returns whether the group's pause closed it.
    pub(super) fn close_for_pause(
        &self,
        id: &str,
        mut session: Box<dyn AgentSession>,
        mut conversation: ConversationProjection,
        submitted: &str,
        turn_ended: bool,
    ) -> bool {
        let (mut turn_ended, revision) = self.read_assignment(id, |a| {
            let idle = a.settled || opening(a) || a.pause == Some(PauseState::Paused);
            (turn_ended || idle, a.input_revision)
        });
        if !turn_ended {
            let request = "group-pause".into();
            turn_ended = session
                .send(SessionCommand::InterruptCancellingQueue { request })
                .is_err();
        }
        let mut deadline = Instant::now() + CLOSE_BOUND;
        let (mut input_closed, mut output_closed, mut killed) = (false, false, false);
        loop {
            for _ in 0..64 {
                if output_closed {
                    break;
                }
                match session.poll() {
                    Ok(Some(event)) => {
                        let Some(event) = self.record_session_detail(id, event) else {
                            continue;
                        };
                        turn_ended |= matches!(event, SessionEvent::TurnEnded { .. });
                        self.update(|s| {
                            conversation.observe(s.assignment_mut(id), &event, submitted, revision, false);
                        });
                    }
                    Ok(None) => break,
                    Err(_) => output_closed = true,
                }
            }
            if (turn_ended || output_closed) && !input_closed {
                input_closed = true;
                let _ = session.send(SessionCommand::CloseInput);
                deadline = Instant::now() + CLOSE_BOUND;
            }
            match session.root_exited() {
                Ok(true) => break,
                Ok(false) if killed || Instant::now() < deadline => {}
                // Not paused until its exit is seen: the group stays Pausing, and quitting still waits for it.
                _ => {
                    if !killed {
                        killed = true;
                        let _ = session.send(SessionCommand::Kill);
                    }
                    if self.read_assignment(id, |a| a.root != RootState::Uncertain) {
                        self.update(|s| s.assignment_mut(id).root = RootState::Uncertain);
                    }
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
        self.update(|s| {
            let stopped = s.status == GroupStatus::Stopping;
            let a = s.assignment_mut(id);
            conversation.interrupt(
                a,
                if stopped {
                    ConversationOutcome::Stopped
                } else {
                    ConversationOutcome::Interrupted
                },
            );
            if stopped {
                a.activity = "root exited".into();
            }
            if killed {
                a.warnings.push(
                    "The agent did not stop in time and was killed. A command it had started may still be running."
                        .into(),
                );
            }
        });
        self.end_for_pause(id, RootState::Exited)
    }
}
