//! Starting work groups from their projects' saved queues (ADR 0018):
//! while fewer groups count than the project's limit, start the first entry that can start.
use super::{
    GitSelection, GroupSnapshot, Orchestration, PrepareLaunch, PrepareScope, PreparedLaunch, ScopePreview, StartGroup,
    git::starting_commit,
    runtime::{NotStarted, State, error},
};
use chrono::{DateTime, Utc};
use forge_core::{
    CoreError, DeleteWorkflow, ErrorCode, QueueHolder, QueueWorkGroup, QueuedWorkGroup, Result, WorkGroupQueue,
    WorkflowMutation,
};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Condvar},
    thread,
    time::Duration,
};
use ts_rs::TS;

/// How soon a start held up by a temporary condition is tried again.
const DELAYED_RETRY: Duration = Duration::from_millis(500);
/// The longest wait for an answer window to run out: a wait stands still while the machine sleeps, the window does not.
const WINDOW_CHECK: Duration = Duration::from_secs(1);

/// What the running app knows about the saved queues. ADR 0005: memory only.
#[derive(Default)]
pub(super) struct Progress {
    /// Wakes the thread below.
    wake: Arc<Condvar>,
    /// One thread at a time applies the queue rule, so checks run one entry at a time across the app.
    advancing: bool,
    /// Something changed since the thread last read the queues.
    changed: bool,
    /// The queued ticket whose start checks are running.
    pub(super) starting: Option<String>,
    /// The queued tickets that cannot start.
    blocked: BTreeMap<String, Blocked>,
}

/// Why a queued ticket's group did not start. It is not polled, because its checks can take 20 seconds.
struct Blocked {
    reason: String,
    /// The entry's own workflow, the only one whose changes matter to it.
    workflow_id: String,
    /// What the failed start read, so that a change to it tries the entry again.
    inputs: Option<Inputs>,
    /// Something changed that may have fixed it, so its checks run again.
    retry: bool,
}

/// What Forge watches of everything a start depends on: the ticket with its scope, its workflow's steps
/// and its project's repository.
#[derive(Clone, PartialEq)]
struct Inputs {
    scope: ScopePreview,
    settings_revision: String,
    repository: Option<String>,
}

/// What puts a started group back in its queue when its start is rejected before it had any effect.
pub(super) struct Origin {
    entry: QueueWorkGroup,
    /// The tickets queued before it.
    ahead: Vec<String>,
    inputs: Inputs,
    /// The ticket's earlier results this group superseded.
    pub(super) superseded: Vec<String>,
}

impl Progress {
    /// Marks entries that cannot start to be checked again: a project's, or every one.
    fn retry(&mut self, prefix: Option<&str>) {
        for (ticket, blocked) in &mut self.blocked {
            blocked.retry |= prefix.is_none_or(|prefix| project_of(ticket) == prefix);
        }
    }

    /// Has the running thread apply the queue rule again.
    pub(super) fn reconsider(&mut self) {
        self.changed = true;
        self.wake.notify_all();
    }
}

fn project_of(ticket: &str) -> &str {
    ticket.rsplit_once('-').map_or(ticket, |(prefix, _)| prefix)
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct QueueSnapshot {
    pub limit: u32,
    pub answer_window_minutes: u32,
    /// Who held the queue; null while it is not held.
    pub held_by: Option<QueueHolder>,
    /// A group added now starts right away instead of waiting.
    pub starts_at_once: bool,
    /// The tickets whose stopped group a group added now takes over from, starting right away even without room.
    pub starts_in_place: Vec<String>,
    /// The workflows a group can run, the project's default first.
    pub workflows: Vec<WorkflowChoice>,
    pub entries: Vec<QueueEntry>,
}
#[derive(Debug, Clone, Serialize, TS)]
pub struct WorkflowChoice {
    pub id: String,
    pub name: String,
}
#[derive(Debug, Clone, Serialize, TS)]
pub struct QueueEntry {
    #[serde(flatten)]
    pub group: QueuedWorkGroup,
    /// Its start checks are running and it starts when they pass.
    pub starting: bool,
    /// Its checks run, or are about to, without starting it yet: it could not start before, or the queue is held.
    pub checking: bool,
    /// Why it cannot start; it keeps its place.
    pub reason: Option<String>,
}

/// Where Forge keeps the worktrees it creates, beside its data file.
pub fn workspace_parent(data_dir: &Path) -> PathBuf {
    data_dir.join("worktrees")
}

pub(super) fn queued_ticket(ticket: &str) -> CoreError {
    error(format!(
        "{ticket} is queued. It starts from its project's queue when there is room."
    ))
}

impl State {
    /// The project's groups that take a place, each with when its answer window ends if it is idle.
    fn answer_windows(&self, prefix: &str, queue: &WorkGroupQueue) -> impl Iterator<Item = Option<DateTime<Utc>>> {
        let minute = Duration::from_secs(60);
        #[cfg(test)]
        let minute = self.answer_minute.unwrap_or(minute);
        let window = minute * queue.answer_window_minutes;
        self.groups
            .values()
            .filter(move |g| g.takes_place() && g.snapshot.scope.parent.ticket.project_prefix == prefix)
            .map(move |g| {
                let since = DateTime::parse_from_rfc3339(g.snapshot.idle_since.as_deref()?);
                Some(since.expect("Forge stamped it").to_utc() + window)
            })
    }
    /// The tickets of the project's stopped groups that still take a place.
    fn stopped_tickets(&self, prefix: &str) -> impl Iterator<Item = &String> {
        self.groups
            .values()
            .filter(|g| g.takes_place() && !g.occupies())
            .map(|g| &g.snapshot.scope.parent.ticket.reference)
            .filter(move |ticket| project_of(ticket) == prefix)
    }
    /// Whether the project's queue is not held and its limit leaves room for another group, or for `ticket`'s, which
    /// takes over the place of the ticket's stopped group. A live group counts until it has been idle for the
    /// project's answer window; a paused, stopped or unreadable one has no window.
    pub(super) fn lets_start(&self, prefix: &str, queue: &WorkGroupQueue, ticket: Option<&str>) -> bool {
        let now = Utc::now();
        let counted = self
            .answer_windows(prefix, queue)
            .filter(|end| end.is_none_or(|end| now < end))
            .count();
        let of_project = |g: &&super::UnreadableGroup| g.project_prefix.as_deref() == Some(prefix);
        let counted = counted + self.unreadable.iter().filter(of_project).count();
        let taken_over = self
            .stopped_tickets(prefix)
            .any(|stopped| Some(stopped.as_str()) == ticket);
        queue.held_by.is_none() && counted - usize::from(taken_over) < queue.limit as usize
    }
    /// Whether a group added to the end of `queue`, `ticket`'s if given, is the first that can start.
    fn starts_at_once(&self, prefix: &str, queue: &WorkGroupQueue, ticket: Option<&str>) -> bool {
        self.lets_start(prefix, queue, ticket)
            && queue.entries.iter().all(|entry| {
                let waits = self.queue.blocked.get(&entry.ticket_ref).is_some_and(|b| !b.retry)
                    || !self.lets_start(prefix, queue, Some(&entry.ticket_ref));
                waits && self.queue.starting.as_ref() != Some(&entry.ticket_ref)
            })
    }
}

impl Orchestration {
    pub fn work_group_queue(&self, prefix: &str) -> Result<QueueSnapshot> {
        let mut queue = self.store.work_group_queue(prefix)?;
        // Read after the queue, so every entry's workflow is among them: one in use is not deleted.
        let workflows = self.store.workflows(prefix)?;
        let state = self.live.lock().unwrap();
        // An entry whose group was reserved since the read is that live group now.
        queue
            .entries
            .retain(|entry| state.occupying_ticket(&entry.ticket_ref).is_none());
        Ok(QueueSnapshot {
            limit: queue.limit,
            answer_window_minutes: queue.answer_window_minutes,
            held_by: queue.held_by,
            starts_at_once: state.starts_at_once(prefix, &queue, None),
            starts_in_place: state
                .stopped_tickets(prefix)
                .filter(|ticket| state.starts_at_once(prefix, &queue, Some(ticket)))
                .cloned()
                .collect(),
            workflows: workflows
                .into_iter()
                .map(|workflow| WorkflowChoice {
                    id: workflow.id,
                    name: workflow.name,
                })
                .collect(),
            entries: queue
                .entries
                .into_iter()
                .map(|group| {
                    let blocked = state.queue.blocked.get(&group.ticket_ref);
                    let checks_run = state.queue.starting.as_ref() == Some(&group.ticket_ref);
                    // A hold abandons the start, though its checks may still be running.
                    let starting = checks_run && queue.held_by.is_none() && blocked.is_none();
                    QueueEntry {
                        starting,
                        checking: !starting && (checks_run || blocked.is_some_and(|b| b.retry)),
                        reason: blocked.map(|b| b.reason.clone()),
                        group,
                    }
                })
                .collect(),
        })
    }

    /// How many queued groups cannot start, by project prefix; projects without one are left out.
    pub fn queue_attention(&self) -> BTreeMap<String, u32> {
        let mut counts = BTreeMap::new();
        for ticket in self.live.lock().unwrap().queue.blocked.keys() {
            *counts.entry(project_of(ticket).to_owned()).or_default() += 1;
        }
        counts
    }

    /// Checks a queued ticket that cannot start again, and starts it when it can and there is room.
    pub fn retry_queued_work_group(&self, prefix: &str, ticket: &str) -> Result<QueueSnapshot> {
        {
            let mut state = self.live.lock().unwrap();
            if let Some(blocked) = state.queue.blocked.get_mut(ticket) {
                blocked.retry = true;
                state.notify();
            }
        }
        self.advance_queues();
        self.work_group_queue(prefix)
    }

    /// Tries entries that cannot start again after room opened or something they all need changed.
    pub(super) fn retry_queues(&self, prefix: Option<&str>) {
        self.live.lock().unwrap().queue.retry(prefix);
        self.advance_queues();
    }

    /// Saves the project's work group limit. Raising it starts the queued groups that now fit; lowering it stops none.
    pub fn set_work_group_limit(&self, prefix: &str, limit: u32) -> Result<QueueSnapshot> {
        self.store.set_work_group_limit(prefix, limit)?;
        self.queue_setting_saved(prefix)
    }

    /// Saves how many minutes an idle group still counts towards the project's limit. Groups already idle follow it.
    pub fn set_answer_window(&self, prefix: &str, minutes: u32) -> Result<QueueSnapshot> {
        self.store.set_answer_window(prefix, minutes)?;
        self.queue_setting_saved(prefix)
    }

    fn queue_setting_saved(&self, prefix: &str) -> Result<QueueSnapshot> {
        self.live.lock().unwrap().notify();
        self.retry_queues(Some(prefix));
        self.work_group_queue(prefix)
    }

    /// Holds the project's queue, abandoning a start still being checked, or resumes it and starts what now fits.
    pub fn set_work_group_queue_held(&self, prefix: &str, held: bool) -> Result<QueueSnapshot> {
        {
            // Under the lock, so no group is reserved from a queue read before the hold.
            let mut state = self.live.lock().unwrap();
            self.store.set_work_group_queue_held(prefix, held)?;
            if !held {
                state.queue.retry(Some(prefix));
            }
            state.notify();
        }
        self.advance_queues();
        self.work_group_queue(prefix)
    }

    /// Deletes a workflow no queued group uses. One whose group is still starting counts as used, because a rejected
    /// start returns to the queue. Running and ended groups keep their own copy of the steps.
    pub fn delete_workflow(&self, request: DeleteWorkflow) -> Result<WorkflowMutation> {
        // Under the lock, so no group leaves its queue or returns to it meanwhile.
        let state = self.live.lock().unwrap();
        let starting: Vec<String> = state
            .groups
            .values()
            .filter(|g| g.may_return_to_queue() && g.snapshot.workflow_id == request.workflow_id)
            .map(|g| g.snapshot.scope.parent.ticket.reference.clone())
            .collect();
        self.store.delete_workflow(request, &starting)
    }

    /// Whether the ticket's group waits in its project's queue.
    pub(super) fn is_queued(&self, prefix: &str, ticket: &str) -> Result<bool> {
        let queue = self.store.work_group_queue(prefix)?;
        Ok(queue.entries.iter().any(|entry| entry.ticket_ref == ticket))
    }

    /// Adds a prepared group to the end of its project's queue, and returns it if it started right away.
    pub fn queue_work_group(&self, request: StartGroup) -> Result<Option<GroupSnapshot>> {
        let id = &request.preparation_id;
        let (selection, prepared) = self.live.lock().unwrap().startable(id)?;
        self.check_launch_repository(&selection)?;
        let entry = saved_entry(&selection, &prepared)?;
        let ticket = &prepared.scope.parent.ticket;
        let prefix = &ticket.project_prefix;
        let at_once = {
            // The saved queue changes under the lock, so a ticket never gains both an entry and a live group.
            let mut state = self.live.lock().unwrap();
            state.startable(id)?;
            let queue = self.store.work_group_queue(prefix)?;
            let at_once = state.starts_at_once(prefix, &queue, Some(&ticket.reference));
            self.store.queue_work_group(entry)?;
            state.queue.blocked.remove(&ticket.reference);
            state.queue.retry(Some(prefix));
            at_once
        };
        if at_once && let Ok(group) = self.start_prepared(&request) {
            self.advance_queues();
            return Ok(Some(group));
        }
        // It waits, or the queue records why it cannot start after all.
        let mut state = self.live.lock().unwrap();
        state.prepared.remove(id);
        state.notify();
        drop(state);
        self.advance_queues();
        Ok(None)
    }

    /// Saves a prepared group's starting ref, branch and workflow over its ticket's queued entry, which keeps its place.
    pub fn edit_queued_work_group(&self, request: StartGroup) -> Result<()> {
        let id = &request.preparation_id;
        let (selection, prepared) = self
            .live
            .lock()
            .unwrap()
            .prepared
            .get(id)
            .cloned()
            .ok_or_else(|| error("Preparation is stale. Prepare again."))?;
        self.check_launch_repository(&selection)?;
        let entry = saved_entry(&selection, &prepared)?;
        let ticket = &prepared.scope.parent.ticket;
        self.change_entry(&ticket.project_prefix, &ticket.reference, false, |state| {
            state.startable(id)?;
            self.store.edit_queued_work_group(entry)?;
            state.prepared.remove(id);
            state.queue.blocked.remove(&ticket.reference);
            Ok(())
        })
    }

    /// Moves the ticket's entry before another one, or to the end without one.
    pub fn move_queued_work_group(&self, prefix: &str, ticket: &str, before: Option<&str>) -> Result<QueueSnapshot> {
        self.change_entry(prefix, ticket, true, |_| {
            self.store.move_queued_work_group(ticket, before)
        })?;
        self.work_group_queue(prefix)
    }

    pub fn remove_queued_work_group(&self, prefix: &str, ticket: &str) -> Result<QueueSnapshot> {
        self.change_entry(prefix, ticket, false, |state| {
            self.store.remove_queued_work_group(ticket)?;
            state.queue.blocked.remove(ticket);
            Ok(())
        })?;
        self.work_group_queue(prefix)
    }

    /// Changes a waiting entry under the lock, so it cannot start meanwhile, then applies the queue rule.
    /// `reorders` changes only its place, which checks that will not start it do not read.
    fn change_entry(
        &self,
        prefix: &str,
        ticket: &str,
        reorders: bool,
        change: impl FnOnce(&mut State) -> Result<()>,
    ) -> Result<()> {
        let mut state = self.live.lock().unwrap();
        let checks_run = state.queue.starting.as_deref() == Some(ticket);
        let starting = checks_run
            && !state.queue.blocked.contains_key(ticket)
            && self.store.work_group_queue(prefix)?.held_by.is_none();
        if starting || state.occupying_ticket(ticket).is_some() {
            return Err(error(format!(
                "{ticket} has just started, so it can no longer be changed."
            )));
        }
        if checks_run && !reorders {
            // The checks still read the old entry.
            return Err(error(format!(
                "{ticket}'s start checks are still running. Try again in a moment."
            )));
        }
        change(&mut state)?;
        state.queue.retry(Some(prefix));
        state.notify();
        drop(state);
        self.advance_queues();
        Ok(())
    }

    /// Applies the queue rule on its own thread after something changed that may let an entry start.
    /// An entry that cannot start is tried again only if it is marked or what it read has changed.
    pub fn advance_queues(&self) {
        let mut state = self.live.lock().unwrap();
        state.queue.reconsider();
        self.run_queue(&mut state);
    }

    /// Runs the thread that applies the queue rule. It stays while any group is live, because an answer window runs
    /// out without any other event.
    pub(super) fn run_queue(&self, state: &mut State) {
        if state.shutting_down || state.queue.advancing {
            return;
        }
        let runtime = self.clone();
        state.queue.advancing = thread::Builder::new()
            .name("forge-queue".into())
            .spawn(move || runtime.apply_queue_rule())
            .is_ok();
    }

    fn apply_queue_rule(&self) {
        let mut next_window_end = None;
        let mut marked = Utc::now();
        while self.queue_changed(next_window_end) {
            let began = Utc::now();
            self.mark_changed();
            // A failed read is reported below, and leaves these windows to the next pass.
            if self.mark_new_room(marked, began).is_ok() {
                marked = began;
            }
            match self.start_queued(began) {
                Ok(end) => next_window_end = end,
                Err(NotStarted::Delayed(_)) => {
                    thread::sleep(DELAYED_RETRY);
                    self.live.lock().unwrap().queue.changed = true;
                }
                Err(NotStarted::Refused(error)) => {
                    // A window end already past would start another pass at once, over and over.
                    next_window_end = None;
                    eprintln!("The work group queues could not be read: {error}");
                }
            }
        }
    }

    /// Marks the entries that cannot start whose ticket, workflow or repository changed since they were tried.
    fn mark_changed(&self) {
        let blocked: Vec<_> = {
            let state = self.live.lock().unwrap();
            let waiting = state.queue.blocked.iter().filter(|(_, blocked)| !blocked.retry);
            waiting
                .map(|(ticket, blocked)| (ticket.clone(), blocked.workflow_id.clone(), blocked.inputs.clone()))
                .collect()
        };
        for (ticket, workflow_id, inputs) in blocked {
            if self.inputs(&ticket, &workflow_id).ok() != inputs
                && let Some(blocked) = self.live.lock().unwrap().queue.blocked.get_mut(&ticket)
            {
                blocked.retry = true;
            }
        }
    }

    fn inputs(&self, ticket: &str, workflow_id: &str) -> Result<Inputs> {
        let scope = self.prepare_scope(PrepareScope {
            parent_ref: ticket.into(),
            git: None,
        })?;
        let prefix = &scope.parent.ticket.project_prefix;
        Ok(Inputs {
            settings_revision: self.store.workflow(prefix, workflow_id)?.revision,
            repository: self.store.get_project(prefix)?.repository,
            scope,
        })
    }

    /// Marks the entries that cannot start in each project where an answer window ran out after `last`, up to `now`:
    /// the group stopped counting, which may have opened room.
    fn mark_new_room(&self, last: DateTime<Utc>, now: DateTime<Utc>) -> Result<()> {
        // Reading every project's queue is wasted work when there is nothing to mark.
        if self.live.lock().unwrap().queue.blocked.is_empty() {
            return Ok(());
        }
        for project in self.store.list_projects(false)? {
            let queue = self.store.work_group_queue(&project.prefix)?;
            let mut state = self.live.lock().unwrap();
            let mut ends = state.answer_windows(&project.prefix, &queue).flatten();
            let ran_out = ends.any(|end| last < end && end <= now);
            drop(ends);
            if ran_out {
                state.queue.retry(Some(&project.prefix));
            }
        }
        Ok(())
    }

    /// Waits until the queue rule should be applied again; false ends its thread.
    fn queue_changed(&self, next_window_end: Option<DateTime<Utc>>) -> bool {
        let mut state = self.live.lock().unwrap();
        let wake = state.queue.wake.clone();
        while !state.shutting_down && !state.queue.changed && state.occupying().is_some() {
            state = match next_window_end.map(|end| (end - Utc::now()).to_std()) {
                None => wake.wait(state).unwrap(),
                Some(Ok(left)) => wake.wait_timeout(state, left.min(WINDOW_CHECK)).unwrap().0,
                Some(Err(_)) => {
                    // The group stopped counting, which the app shows too.
                    state.notify();
                    state.queue.changed = true;
                    state
                }
            };
        }
        let changed = state.queue.changed && !state.shutting_down;
        if changed {
            state.queue.changed = false;
        } else {
            state.queue.advancing = false;
        }
        changed
    }

    /// One pass over every project. One that cannot start keeps its place and is not picked again until marked.
    /// Returns when the next answer window after `began` runs out.
    fn start_queued(&self, began: DateTime<Utc>) -> std::result::Result<Option<DateTime<Utc>>, NotStarted> {
        let mut next_window_end = None;
        for project in self.store.list_projects(false)? {
            loop {
                let entry = {
                    // Read under the lock, so the entry cannot change before it is marked Starting.
                    let mut state = self.live.lock().unwrap();
                    let queue = self.store.work_group_queue(&project.prefix)?;
                    // Without room, checking a marked entry again still clears a reason that is gone.
                    let next = queue
                        .entries
                        .iter()
                        .find(|e| match state.queue.blocked.get(&e.ticket_ref) {
                            Some(blocked) => blocked.retry,
                            None => state.lets_start(&project.prefix, &queue, Some(&e.ticket_ref)),
                        });
                    let Some(entry) = next.filter(|_| !state.shutting_down) else {
                        // Counted from the start of the pass, so a window that ran out during it leads to another.
                        let ends = state.answer_windows(&project.prefix, &queue).flatten();
                        next_window_end = ends.filter(|end| *end > began).chain(next_window_end).min();
                        break;
                    };
                    state.queue.starting = Some(entry.ticket_ref.clone());
                    state.notify();
                    entry.clone()
                };
                let ticket = &entry.ticket_ref;
                let inputs = self.inputs(ticket, &entry.workflow_id).ok();
                let outcome = self.start_entry(&project.prefix, &entry, inputs.as_ref());
                // A change, a quit or another start of its group during the checks says nothing about the entry:
                // check it again later.
                let overtaken = outcome.is_err() && self.inputs(ticket, &entry.workflow_id).ok() != inputs;
                let mut state = self.live.lock().unwrap();
                state.queue.starting = None;
                let overtaken = overtaken || state.shutting_down || state.occupying_ticket(ticket).is_some();
                let outcome = match outcome {
                    Err(NotStarted::Refused(error)) if overtaken => Err(NotStarted::Delayed(error)),
                    outcome => outcome,
                };
                match &outcome {
                    // A group whose start was already rejected is back in the queue with its own reason.
                    Ok(started) => {
                        if !started {
                            state.queue.blocked.remove(ticket);
                        }
                    }
                    Err(NotStarted::Refused(error)) => {
                        let blocked = Blocked {
                            reason: error.message.clone(),
                            workflow_id: entry.workflow_id.clone(),
                            inputs,
                            retry: false,
                        };
                        state.queue.blocked.insert(ticket.clone(), blocked);
                    }
                    Err(NotStarted::Delayed(_)) => {}
                }
                state.notify();
                drop(state);
                if let Err(delayed @ NotStarted::Delayed(_)) = outcome {
                    return Err(delayed);
                }
            }
        }
        Ok(next_window_end)
    }

    /// Runs today's Start checks for the entry outside the runtime lock, then reserves its group if there is room.
    /// Returns whether it started.
    fn start_entry(
        &self,
        prefix: &str,
        entry: &QueuedWorkGroup,
        inputs: Option<&Inputs>,
    ) -> std::result::Result<bool, NotStarted> {
        // Held throughout, so no agent runtime installation is saved while the checks run.
        let _admission = self.admit_preparation().map_err(NotStarted::Delayed)?;
        let repository = inputs
            .and_then(|inputs| inputs.repository.clone())
            .ok_or_else(|| error("Set a local repository in Project settings → Repository."))?;
        let data_dir = self
            .store
            .data_dir()
            .ok_or_else(|| error("Forge's data directory is unknown."))?;
        let prepared = self.prepare_launch(PrepareLaunch {
            binding: None,
            scope: PrepareScope {
                parent_ref: entry.ticket_ref.clone(),
                git: Some(GitSelection {
                    repository,
                    starting_ref: entry.starting_ref.clone(),
                    feature_branch: entry.feature_branch.clone(),
                }),
            },
            workspace_parent: workspace_parent(data_dir).display().to_string(),
            workflow_id: entry.workflow_id.clone(),
        })?;
        let queue = self.store.work_group_queue(prefix);
        let started = if !prepared.problems.is_empty() {
            Err(error(prepared.problems.join(" ")).into())
        } else if queue.is_ok_and(|queue| {
            self.live
                .lock()
                .unwrap()
                .lets_start(prefix, &queue, Some(&entry.ticket_ref))
        }) {
            self.start_prepared(&StartGroup {
                preparation_id: prepared.id.clone(),
            })
            .map(|_| true)
        } else {
            Ok(false)
        };
        self.live.lock().unwrap().prepared.remove(&prepared.id);
        started
    }

    /// Takes the prepared ticket's entry out of its queue, which must have room and not be held.
    pub(super) fn leave_queue(
        &self,
        state: &mut State,
        selection: &PrepareLaunch,
        prepared: &PreparedLaunch,
    ) -> std::result::Result<Origin, NotStarted> {
        let ticket = &prepared.scope.parent.ticket;
        // The saved queue is read and changed under the lock, so an entry becomes exactly one live group.
        let queue = self.store.work_group_queue(&ticket.project_prefix)?;
        let place = queue.entries.iter().position(|e| e.ticket_ref == ticket.reference);
        let Some(place) = place.filter(|_| state.lets_start(&ticket.project_prefix, &queue, Some(&ticket.reference)))
        else {
            return Err(NotStarted::Delayed(error(format!(
                "{} has no room to start, or its queue is held.",
                ticket.reference
            ))));
        };
        self.store.remove_queued_work_group(&ticket.reference)?;
        state.queue.blocked.remove(&ticket.reference);
        let entry = &queue.entries[place];
        Ok(Origin {
            entry: QueueWorkGroup {
                ticket_ref: entry.ticket_ref.clone(),
                starting_ref: entry.starting_ref.clone(),
                feature_branch: entry.feature_branch.clone(),
                workflow_id: entry.workflow_id.clone(),
            },
            ahead: queue.entries[..place].iter().map(|e| e.ticket_ref.clone()).collect(),
            inputs: Inputs {
                scope: ScopePreview {
                    starting_point: None,
                    ..prepared.scope.clone()
                },
                settings_revision: prepared.native.settings_revision.clone(),
                repository: selection.scope.git.as_ref().map(|git| git.repository.clone()),
            },
            superseded: vec![],
        })
    }

    /// Puts a rejected start's entry back in its place with the reason.
    pub(super) fn return_to_queue(&self, state: &mut State, origin: Origin, reason: &str) -> Result<()> {
        let ticket = origin.entry.ticket_ref.clone();
        let workflow_id = origin.entry.workflow_id.clone();
        self.store.return_queued_work_group(origin.entry, &origin.ahead)?;
        let blocked = Blocked {
            reason: reason.into(),
            workflow_id,
            inputs: Some(origin.inputs),
            retry: false,
        };
        state.queue.blocked.insert(ticket, blocked);
        Ok(())
    }
}

impl From<CoreError> for NotStarted {
    fn from(error: CoreError) -> Self {
        if error.code() == ErrorCode::Contention {
            Self::Delayed(error)
        } else {
            Self::Refused(error)
        }
    }
}

fn saved_entry(selection: &PrepareLaunch, prepared: &PreparedLaunch) -> Result<QueueWorkGroup> {
    let git = selection
        .scope
        .git
        .as_ref()
        .ok_or_else(|| error("Choose a starting ref and a feature branch before queueing."))?;
    Ok(QueueWorkGroup {
        ticket_ref: prepared.scope.parent.ticket.reference.clone(),
        starting_ref: saved_starting_ref(git, prepared.scope.starting_point.as_ref()),
        feature_branch: git.feature_branch.clone(),
        workflow_id: prepared.workflow_id.clone(),
    })
}

/// A symbolic `HEAD` is saved as the branch it named when the checks ran, or as its commit when detached. A ref
/// relative to `HEAD`, such as `HEAD~1` or `@{-1}`, is saved as its commit.
fn saved_starting_ref(git: &GitSelection, start: Option<&super::GitStartingPoint>) -> String {
    let Some(start) = start else {
        return git.starting_ref.clone();
    };
    let typed = start.starting_ref.as_str();
    let after_head = typed.strip_prefix("HEAD").or_else(|| typed.strip_prefix('@'));
    if typed.starts_with("@{") || after_head.is_some_and(|rest| ["~", "^", "@{"].iter().any(|s| rest.starts_with(s))) {
        return start.commit.clone();
    }
    // Any other name that begins with HEAD is a ref of its own, such as the branch HEADER.
    if after_head != Some("") {
        return git.starting_ref.clone();
    }
    match &start.base_branch {
        // A tag of the same name makes the short name ambiguous.
        Some(branch) if starting_commit(Path::new(&start.repository), branch).is_err() => {
            format!("refs/heads/{branch}")
        }
        Some(branch) => branch.clone(),
        None => start.commit.clone(),
    }
}
