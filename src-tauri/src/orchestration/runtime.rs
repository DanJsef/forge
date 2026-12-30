//! Desktop-owned live dispatch and ownership. No Tauri policy; `saved_groups` owns persistence.
use super::{
    EffectiveProfile, Orchestration, conversation::ConversationProjection, pi_translation::PiAgentRuntime,
    process::Process, runtime_contracts::*, saved_groups::SavedGroups, session_protocol::*, workspaces,
};
use forge_core::{CoreError, Result, Stage, UpdateTicket, UpdateTicketInput};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
};

/// Unique across launches; group IDs also name ticket branches and worktree folders.
pub(super) fn identity() -> String {
    uuid::Uuid::new_v4().to_string()
}
pub(super) fn timestamp() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, true)
}
fn occupied_group(group: &GroupSnapshot) -> CoreError {
    let ticket = &group.scope.parent.ticket.reference;
    if group.status.is_terminal() {
        error(format!(
            "{ticket} is finishing cleanup. Wait for cleanup before starting another group."
        ))
    } else {
        error(format!(
            "{ticket} already owns the live work group. Open the running group before starting another."
        ))
    }
}
pub(super) fn error(message: impl AsRef<str>) -> CoreError {
    CoreError::from_cli(message.as_ref())
}

/// Why a group did not start. A `Delayed` start passes by itself, so it is never shown as a queued entry's reason.
pub(super) enum NotStarted {
    Delayed(CoreError),
    Refused(CoreError),
}
impl NotStarted {
    fn into_error(self) -> CoreError {
        match self {
            Self::Delayed(error) | Self::Refused(error) => error,
        }
    }
}

pub(super) struct LaunchFailure {
    pub message: String,
    pub root: RootState,
    pub startup_root: Option<super::native_process::StartupRoot>,
}
impl From<String> for LaunchFailure {
    fn from(message: String) -> Self {
        Self {
            message,
            root: RootState::NoSpawn,
            startup_root: None,
        }
    }
}
impl From<&str> for LaunchFailure {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

#[cfg(test)]
#[derive(Default)]
pub(super) struct PublicationProbe {
    pub before_admission: Option<Box<dyn Fn() + Send + Sync>>,
    pub admitted: Option<Box<dyn Fn() + Send + Sync>>,
    pub before_ref_update: Option<Box<dyn Fn() + Send + Sync>>,
    pub recorded: Option<Box<dyn Fn() + Send + Sync>>,
    pub response_lost: bool,
}

#[derive(Default)]
struct Confirmation {
    id: String,
    binding: Option<Arc<workspaces::RepositoryBinding>>,
}

/// One work group's snapshot and the controls its worker shares with operator commands.
pub(super) struct Group {
    pub(super) snapshot: GroupSnapshot,
    pub(super) repository: Option<Arc<workspaces::Repository>>,
    pub(super) stage_revisions: BTreeMap<String, String>,
    pub(super) stop: Arc<AtomicBool>,
    pub(super) worker_finished: bool,
    /// Loaded without its worker, which Resume starts.
    pub(super) needs_worker: bool,
    /// When to try again to save the group, after that failed.
    pub(super) save_again: Option<std::time::Instant>,
    /// What each ended run looked like when it was last saved.
    pub(super) saved_runs: BTreeMap<String, u64>,
    pub(super) messages: BTreeMap<String, std::collections::VecDeque<SendMessage>>,
    pub(super) assignment_stops: BTreeMap<String, Arc<AtomicBool>>,
    pub(super) operator_stops: std::collections::BTreeSet<String>,
    /// Runs Resume opens again, until the engine launches them.
    pub(super) reopening: Vec<String>,
    /// Its worktrees as the last pause left them.
    pub(super) paused_worktrees: super::resume_checks::WorktreeStates,
    /// Its place in the queue it started from.
    origin: Option<super::queue::Origin>,
    /// Why its start was rejected before it had any effect.
    rejection: Option<String>,
    /// Included tickets this group will not start: their start failed for good, or their retained work is blocked.
    pub(super) blocked_tickets: std::collections::BTreeSet<String>,
}
impl Group {
    pub(super) fn new(snapshot: GroupSnapshot) -> Self {
        Self {
            snapshot,
            repository: None,
            stage_revisions: BTreeMap::new(),
            stop: Arc::default(),
            worker_finished: false,
            needs_worker: false,
            save_again: None,
            saved_runs: BTreeMap::new(),
            messages: BTreeMap::new(),
            assignment_stops: BTreeMap::new(),
            operator_stops: Default::default(),
            reopening: vec![],
            paused_worktrees: Default::default(),
            origin: None,
            rejection: None,
            blocked_tickets: Default::default(),
        }
    }
    /// Live until ended, its worker finished and its cleanup observed.
    pub(super) fn occupies(&self) -> bool {
        !self.snapshot.status.is_terminal() || !self.worker_finished
    }
    /// Whether it counts towards its project's limit, apart from an answer window: while live, and once stopped until
    /// it is continued, dismissed or its ticket starts afresh.
    pub(super) fn takes_place(&self) -> bool {
        self.occupies() || self.snapshot.status == GroupStatus::Stopped && !self.snapshot.superseded
    }
    /// Whether it goes back to its queue if its start is rejected, which can happen until its feature worktree exists.
    pub(super) fn may_return_to_queue(&self) -> bool {
        self.origin.is_some()
            && self.snapshot.feature.is_none()
            && self.snapshot.status != GroupStatus::Stopping
            && !self.worker_finished
    }
    pub(super) fn stop(&mut self) -> bool {
        let s = &mut self.snapshot;
        if s.status.is_terminal() {
            return false;
        }
        s.status = GroupStatus::Stopping;
        s.resume_refused.clear();
        for id in self.reopening.drain(..) {
            s.assignment_mut(&id).root = RootState::Exited;
        }
        for a in s.assignment.iter_mut().chain(s.retained_assignments.iter_mut()) {
            self.operator_stops.insert(a.id.clone());
            if std::mem::take(&mut a.suspended) && a.root.is_released() {
                a.activity = "root exited".into();
            }
            a.pause = None;
            a.input_open = false;
            a.invalidate_candidate("Group stopped; retained evidence cannot authorize handoff.");
        }
        self.stop.store(true, Ordering::SeqCst);
        for stop in self.assignment_stops.values() {
            stop.store(true, Ordering::SeqCst);
        }
        if self.worker_finished {
            s.status = GroupStatus::Stopped;
        }
        true
    }
}

#[derive(Default)]
pub(super) struct State {
    #[cfg(test)]
    pub publication_probe: Option<Arc<PublicationProbe>>,
    #[cfg(test)]
    pub shutdown_probe: Option<Arc<dyn Fn() + Send + Sync>>,
    #[cfg(test)]
    pub before_feature_creation: Option<Arc<dyn Fn() + Send + Sync>>,
    #[cfg(test)]
    pub command_exited: Option<Arc<dyn Fn() + Send + Sync>>,
    #[cfg(test)]
    pub workspace_cleanup_probe: Option<Arc<dyn Fn() + Send + Sync>>,
    #[cfg(test)]
    pub drift_check_probe: Option<Arc<dyn Fn() + Send + Sync>>,
    #[cfg(test)]
    pub before_milestone_save: Option<Arc<dyn Fn() + Send + Sync>>,
    pub(super) shutting_down: bool,
    preparations: usize,
    selecting_runtime: bool,
    confirmation: Confirmation,
    /// Preparations awaiting Start, by preparation id.
    pub(super) prepared: BTreeMap<String, (PrepareLaunch, PreparedLaunch)>,
    pub(super) queue: super::queue::Progress,
    /// Live and ended groups by group id.
    pub(super) groups: BTreeMap<String, Group>,
    /// Saved groups that could not be opened, until dismissed.
    pub(super) unreadable: Vec<super::UnreadableGroup>,
    subscribers: Vec<SyncSender<()>>,
    #[cfg(test)]
    pub automatic_continuation_limit: Option<usize>,
    /// How long a minute of a project's answer window lasts.
    #[cfg(test)]
    pub answer_minute: Option<std::time::Duration>,
    /// How long a session may take to answer.
    #[cfg(test)]
    pub session_timeout: Option<std::time::Duration>,
}
impl State {
    fn clear_confirmation(&mut self) {
        self.confirmation = Confirmation::default();
        self.prepared.retain(|_, (request, _)| request.binding.is_none());
    }

    pub(super) fn group_by_id(&self, id: &str) -> Option<&GroupSnapshot> {
        self.groups.get(id).map(|g| &g.snapshot)
    }
    /// The group a worker owns; workers never outlive their group's entry.
    pub(super) fn group_mut(&mut self, id: &str) -> &mut Group {
        self.groups.get_mut(id).expect("worker owns its group")
    }
    /// A group that has not been superseded by a later Start.
    pub(super) fn current_mut(&mut self, id: &str) -> Option<&mut Group> {
        self.groups.get_mut(id).filter(|g| !g.snapshot.superseded)
    }
    #[cfg(test)]
    /// The latest started group not yet superseded.
    pub(super) fn current(&self) -> Option<&Group> {
        self.groups
            .values()
            .filter(|g| !g.snapshot.superseded)
            .max_by(|a, b| a.snapshot.started_at.cmp(&b.snapshot.started_at))
    }
    pub(super) fn occupying(&self) -> Option<&GroupSnapshot> {
        self.groups.values().find(|g| g.occupies()).map(|g| &g.snapshot)
    }
    /// The live or still-cleaning group of a top-level ticket; at most one exists.
    pub(super) fn occupying_ticket(&self, ticket: &str) -> Option<&GroupSnapshot> {
        self.groups
            .values()
            .find(|g| g.occupies() && g.snapshot.scope.parent.ticket.reference == ticket)
            .map(|g| &g.snapshot)
    }
    /// Moves the ticket's current group to the ended results and admits its successor.
    pub(super) fn admit(&mut self, mut group: Group) {
        let ticket = &group.snapshot.scope.parent.ticket.reference;
        for (id, g) in &mut self.groups {
            if &g.snapshot.scope.parent.ticket.reference == ticket && !g.snapshot.superseded {
                g.snapshot.superseded = true;
                if let Some(origin) = &mut group.origin {
                    origin.superseded.push(id.clone());
                }
            }
        }
        self.groups.insert(group.snapshot.id.clone(), group);
    }

    /// Publishes a command's change and returns the group's fresh view.
    pub(super) fn changed_view(&mut self, id: &str) -> GroupSnapshot {
        self.changed(id);
        self.groups[id].snapshot.view()
    }
    pub(super) fn changed(&mut self, id: &str) {
        if let Some(g) = self.groups.get_mut(id) {
            let idle = g.is_idle();
            let s = &mut g.snapshot;
            s.revision += 1;
            // Likewise everything that starts or ends work, so this stamps each idle period once.
            if !idle {
                s.idle_since = None;
            } else if s.idle_since.is_none() {
                s.idle_since = Some(timestamp());
                self.queue.reconsider();
            }
            // Every status change publishes through here, so the first terminal change stamps the end.
            if s.status.is_terminal() && s.ended_at.is_none() {
                s.ended_at = Some(timestamp());
            }
        }
        self.notify();
    }
    pub(super) fn notify(&mut self) {
        self.subscribers
            .retain(|s| !matches!(s.try_send(()), Err(mpsc::TrySendError::Disconnected(_))));
    }
    /// The unblocked preparation `id`, while Forge admits starts and its ticket has no live group.
    pub(super) fn startable(&self, id: &str) -> std::result::Result<(PrepareLaunch, PreparedLaunch), CoreError> {
        self.check_startable(id).map_err(NotStarted::into_error)
    }
    fn check_startable(&self, id: &str) -> std::result::Result<(PrepareLaunch, PreparedLaunch), NotStarted> {
        if self.shutting_down {
            return Err(NotStarted::Delayed(error(
                "Forge is quitting. Keep Forge open to start work groups.",
            )));
        }
        if self.selecting_runtime {
            return Err(NotStarted::Delayed(error(
                "Native runtime selection is being saved. Prepare again after it completes.",
            )));
        }
        let (selection, prepared) = self
            .prepared
            .get(id)
            .cloned()
            .ok_or_else(|| error("Preparation is stale. Prepare again."))?;
        if let Some(current) = self.occupying_ticket(&prepared.scope.parent.ticket.reference) {
            return Err(NotStarted::Delayed(occupied_group(current)));
        }
        if !prepared.problems.is_empty() {
            return Err(error("Resolve preparation problems before starting the work group.").into());
        }
        Ok((selection, prepared))
    }
}
pub(super) struct PreparationAdmission {
    state: Arc<Mutex<State>>,
    selecting_runtime: bool,
}
impl Drop for PreparationAdmission {
    fn drop(&mut self) {
        let mut state = self.state.lock().unwrap();
        state.preparations -= 1;
        if self.selecting_runtime {
            state.selecting_runtime = false;
        }
    }
}
impl Orchestration {
    pub(super) fn with_pi<P: super::pi_translation::RuntimePi + 'static>(
        store: forge_core::ForgeStore,
        pi: Arc<P>,
    ) -> Self {
        Self::with_pi_runtime(store, pi)
    }
    pub(super) fn with_pi_runtime(store: forge_core::ForgeStore, pi: Arc<dyn PiAgentRuntime>) -> Self {
        let claude_code: Arc<super::claude_code::ClaudeCode> = Arc::default();
        let saved = SavedGroups::of(&store);
        let mut state = State::default();
        let (groups, mut unreadable) = saved.load();
        for group in groups {
            state.groups.insert(group.snapshot.id.clone(), group);
        }
        for group in &mut unreadable {
            // Damaged data may name a project that does not exist, where nobody would find the group.
            group
                .project_prefix
                .take_if(|prefix| store.get_project(prefix).is_err());
        }
        state.unreadable = unreadable;
        Self {
            saved,
            store,
            desktop_path: std::env::var_os("PATH").unwrap_or_default(),
            agent_cli: Default::default(),
            pi,
            claude_sessions: claude_code.clone(),
            claude_code,
            live: Arc::new(Mutex::new(state)),
            worker_group: None,
            #[cfg(test)]
            measurement: Arc::new(Mutex::new(None)),
        }
    }
    /// A clone whose worker-only calls resolve this group.
    pub(super) fn for_group(&self, id: &str) -> Self {
        Self {
            worker_group: Some(id.into()),
            ..self.clone()
        }
    }
    /// Tests drive worker-only calls against the current group.
    #[cfg(test)]
    pub(super) fn current_worker(&self) -> Self {
        let id = self.live.lock().unwrap().current().unwrap().snapshot.id.clone();
        self.for_group(&id)
    }
    pub(super) fn worker_id(&self) -> &str {
        self.worker_group
            .as_deref()
            .expect("worker-only call outside a group worker")
    }
    pub(super) fn admit_preparation(&self) -> Result<PreparationAdmission> {
        let mut state = self.live.lock().unwrap();
        if state.shutting_down {
            return Err(error("Forge is quitting. Keep Forge open before preparing new work."));
        }
        if state.selecting_runtime {
            return Err(error(
                "Native runtime selection is being saved. Retry preparation after it completes.",
            ));
        }
        state.preparations += 1;
        Ok(PreparationAdmission {
            state: self.live.clone(),
            selecting_runtime: false,
        })
    }

    pub fn native_runtime_settings(&self) -> Result<super::NativeRuntimeSettings> {
        let _admission = self.admit_preparation()?;
        self.pi.runtime_settings().map_err(error)
    }

    pub fn select_native_runtime(&self, selected: Option<super::NativeInstallation>) -> Result<()> {
        let admission = self.admit_runtime_selection()?;
        self.pi.select_runtime(selected).map_err(error)?;
        self.live.lock().unwrap().prepared.clear();
        drop(admission);
        self.retry_queues(None);
        Ok(())
    }

    pub fn claude_code_settings(&self) -> Result<super::ClaudeCodeSettings> {
        let _admission = self.admit_preparation()?;
        Ok(self.claude_code.settings())
    }

    pub fn select_claude_code(&self, selected: Option<String>) -> Result<()> {
        let admission = self.admit_runtime_selection()?;
        self.claude_code.select(selected).map_err(error)?;
        self.live.lock().unwrap().prepared.clear();
        drop(admission);
        self.retry_queues(None);
        Ok(())
    }

    /// Installation-level check in a scratch directory; preparation repeats it in the project checkout.
    pub fn claude_code_preflight(&self) -> Result<super::ClaudeCodePreflight> {
        let _admission = self.admit_preparation()?;
        let scratch = tempfile::tempdir()
            .map_err(|_| error("A scratch directory for the Claude Code check could not be created."))?;
        let directory = scratch
            .path()
            .to_str()
            .ok_or_else(|| error("The scratch directory is not UTF-8."))?;
        Ok(self.claude_code.preflight(directory, &mut []))
    }

    pub fn claude_code_models(&self) -> Result<Vec<super::ClaudeCodeModel>> {
        let _admission = self.admit_preparation()?;
        self.claude_code.models().map_err(error)
    }

    fn admit_runtime_selection(&self) -> Result<PreparationAdmission> {
        Ok({
            let mut state = self.live.lock().unwrap();
            if state.shutting_down {
                return Err(error(
                    "Forge is quitting. Keep Forge open before changing the native runtime.",
                ));
            }
            if state.preparations != 0 {
                return Err(error(
                    "Wait for native discovery or preparation to finish before changing the runtime.",
                ));
            }
            // A paused group runs nothing, and Resume uses the installation present then.
            let working = |g: &Group| g.occupies() && g.snapshot.status != GroupStatus::Paused;
            if self.pi.has_roots() || state.groups.values().any(working) {
                return Err(error(
                    "Pause or stop active work and wait for native cleanup before changing the runtime.",
                ));
            }
            state.selecting_runtime = true;
            state.preparations += 1;
            PreparationAdmission {
                state: self.live.clone(),
                selecting_runtime: true,
            }
        })
    }
    /// Closes effectful admission, the queue included, and pauses every live group.
    pub fn begin_shutdown(&self) {
        {
            let mut state = self.live.lock().unwrap();
            state.shutting_down = true;
            self.pause_all(&mut state);
        }
        #[cfg(test)]
        {
            let probe = self.live.lock().unwrap().shutdown_probe.clone();
            if let Some(probe) = probe {
                probe();
            }
        }
    }
    /// Keeping Forge open leaves the groups paused.
    pub fn cancel_shutdown(&self) {
        self.live.lock().unwrap().shutting_down = false;
        self.advance_queues();
    }
    pub fn begin_confirmation(&self) -> String {
        let id = identity();
        let mut state = self.live.lock().unwrap();
        state.clear_confirmation();
        state.confirmation = Confirmation {
            id: id.clone(),
            binding: None,
        };
        id
    }

    pub fn release_confirmation(&self, id: &str) {
        let mut state = self.live.lock().unwrap();
        if state.confirmation.id == id {
            state.clear_confirmation();
        }
    }

    pub fn open_confirmation(
        &self,
        id: String,
        parent_ref: String,
        repository: String,
    ) -> Result<(super::ScopePreview, String)> {
        let scope = self.prepare_scope(super::PrepareScope { parent_ref, git: None })?;
        if self
            .store
            .get_project(&scope.parent.ticket.project_prefix)?
            .repository
            .as_deref()
            != Some(&repository)
        {
            return Err(error("The saved repository changed. Reopen Queue work group."));
        }
        let binding = workspaces::RepositoryBinding::capture(Path::new(&repository)).map_err(error)?;
        let mut state = self.live.lock().unwrap();
        if state.confirmation.id != id {
            return Err(error(
                "Confirmation was superseded. Review the current Queue work group dialog.",
            ));
        }
        state.confirmation.binding = Some(Arc::new(binding));
        Ok((scope, id))
    }

    pub fn prepare_confirmation(
        &self,
        scope: super::PrepareScope,
        workflow_id: String,
        workspace_parent: String,
        confirmation: String,
    ) -> Result<PreparedLaunch> {
        let binding = {
            let state = self.live.lock().unwrap();
            state
                .confirmation
                .binding
                .clone()
                .filter(|_| state.confirmation.id == confirmation)
                .ok_or_else(|| error("Confirmation is stale. Reopen Queue work group."))?
        };
        self.prepare_launch(PrepareLaunch {
            binding: Some(binding),
            scope,
            workspace_parent,
            workflow_id,
        })
    }
    pub(super) fn check_launch_repository(&self, request: &PrepareLaunch) -> Result<()> {
        let ticket = self.store.get_ticket(&request.scope.parent_ref)?;
        let project = self.store.get_project(&ticket.ticket.project_prefix)?;
        let repository = project
            .repository
            .as_deref()
            .ok_or_else(|| error("Set a local repository in Project settings → Repository."))?;
        if request.scope.git.as_ref().map(|git| git.repository.as_str()) != Some(repository)
            || std::fs::canonicalize(repository).ok().as_deref() != Some(Path::new(repository))
        {
            return Err(error(
                "The saved repository changed. Reopen Queue work group to review the current repository.",
            ));
        }
        if let Some(binding) = &request.binding {
            binding.verify(Path::new(repository)).map_err(error)?;
        }
        Ok(())
    }
    /// Blocking native inspection; desktop should run preparation on its blocking worker pool.
    pub fn prepare_launch(&self, request: PrepareLaunch) -> Result<PreparedLaunch> {
        #[cfg(test)]
        let _measurement = self.measure("prepare_launch", None);
        let _admission = self.admit_preparation()?;
        {
            let state = self.live.lock().unwrap();
            if let Some(current) = state.occupying_ticket(&request.scope.parent_ref) {
                return Err(occupied_group(current));
            }
        }
        self.check_launch_repository(&request)?;
        let scope = self.prepare_scope(request.scope.clone())?;
        if !scope.problems.is_empty() {
            return Err(error(scope.problems.join(" ")));
        }
        if scope.starting_point.as_ref().map(|s| &s.repository) != request.scope.git.as_ref().map(|g| &g.repository) {
            return Err(error(
                "The configured directory is no longer the repository root. Review Project settings → Repository.",
            ));
        }
        self.check_launch_repository(&request)?;
        let native = self.native_for_scope(&scope, &request.workflow_id, self.pi.as_ref(), None, None)?;
        let mut problems = native.all_problems();
        let workspace_parent = std::fs::canonicalize(&request.workspace_parent)
            .map_err(|e| error(format!("Workspace parent must exist: {e}")))?;
        if !workspace_parent.is_dir() {
            return Err(error("Workspace parent must be a directory."));
        }
        let workflow = self
            .store
            .workflow(&scope.parent.ticket.project_prefix, &request.workflow_id)?;
        if workflow.revision != native.settings_revision {
            problems.push("Execution settings changed during preparation. Prepare again.".into());
        }
        self.check_launch_repository(&request)?;
        let prepared = PreparedLaunch {
            workflow: workflow.workflow,
            workflow_id: workflow.id,
            workflow_name: workflow.name,
            id: identity(),
            scope,
            native,
            workspace_parent: workspace_parent.display().to_string(),
            problems,
        };
        let mut state = self.live.lock().unwrap();
        if let Some(binding) = &request.binding
            && !state
                .confirmation
                .binding
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, binding))
        {
            return Err(error("Confirmation is stale. Reopen Queue work group."));
        }
        state.prepared.insert(prepared.id.clone(), (request, prepared.clone()));
        Ok(prepared)
    }
    pub fn reconcile_start(&self, id: &str) -> Option<GroupSnapshot> {
        let mut state = self.live.lock().unwrap();
        if let Some(group) = state
            .groups
            .values()
            .map(|g| &g.snapshot)
            .find(|g| g.preparation_id == id)
        {
            return Some(group.view());
        }
        state.prepared.remove(id);
        None
    }
    /// Starts a prepared group without its project's queue or limit, for tests about the group itself.
    #[cfg(test)]
    pub fn start(&self, request: StartGroup) -> Result<GroupSnapshot> {
        self.reserve(&request, |_, _, _| Ok(None))
            .map_err(NotStarted::into_error)
    }
    /// Starts a queued group if its project's queue is not held and has room, and takes its entry out of the queue.
    pub(super) fn start_prepared(&self, request: &StartGroup) -> std::result::Result<GroupSnapshot, NotStarted> {
        self.reserve(request, |state, selection, prepared| {
            self.leave_queue(state, selection, prepared).map(Some)
        })
    }
    /// Reserves the ticket's group, once `admit` lets it in, before spawning a worker.
    /// Revalidation and inference never hold this lock.
    fn reserve(
        &self,
        request: &StartGroup,
        admit: impl Fn(
            &mut State,
            &PrepareLaunch,
            &PreparedLaunch,
        ) -> std::result::Result<Option<super::queue::Origin>, NotStarted>,
    ) -> std::result::Result<GroupSnapshot, NotStarted> {
        let mut checked = None;
        let (mut state, selection, prepared, origin) = loop {
            let mut state = self.live.lock().unwrap();
            let (selection, prepared) = state.check_startable(&request.preparation_id)?;
            let reference = &prepared.scope.parent.ticket.reference;
            if self.ticket_has_roots(&state, reference) {
                return Err(NotStarted::Delayed(error(format!(
                    "{reference}'s previous work group still has native processes. Wait for them to exit."
                ))));
            }
            if let Some(result) = checked {
                result?;
                let origin = admit(&mut state, &selection, &prepared)?;
                break (state, selection, prepared, origin);
            }
            drop(state);
            checked = Some(self.check_launch_repository(&selection));
        };
        let snapshot = GroupSnapshot {
            workflow: prepared.workflow.clone(),
            workflow_id: prepared.workflow_id.clone(),
            workflow_name: prepared.workflow_name.clone(),
            workflow_instances: vec![],
            workflow_lanes: vec![],
            source_group_id: None,
            parent_stage_attempted: false,
            parent_stage_revision: None,
            retained_candidates: Default::default(),
            start_failures: Default::default(),
            closed_unexpectedly: false,
            resume_refused: vec![],
            started_at: timestamp(),
            ended_at: None,
            idle_since: None,
            integration_slot: None,
            integrated: vec![],
            revision: 0,
            id: identity(),
            preparation_id: prepared.id.clone(),
            status: GroupStatus::Starting,
            startup_activity: "Checking prepared launch".into(),
            scope: prepared.scope.clone(),
            native: prepared.native.clone(),
            feature: None,
            assignment: None,
            assignments: vec![],
            retained_assignments: vec![],
            attention: vec![],
            warnings: vec![],
            native_cleanup_pending: false,
            finishing_cleanup: false,
            superseded: false,
        };
        let group_id = snapshot.id.clone();
        let mut group = Group::new(snapshot);
        group.origin = origin;
        #[cfg(test)]
        self.measured_event("start_admitted", None);
        group.stage_revisions = prepared
            .scope
            .included
            .iter()
            .chain(std::iter::once(&prepared.scope.parent))
            .map(|t| (t.ticket.reference.clone(), t.ticket.revision.clone()))
            .collect();
        let stop = group.stop.clone();
        let result = group.snapshot.view();
        state.prepared.remove(&prepared.id);
        state.admit(group);
        for earlier in state.groups.values().filter(|g| g.snapshot.superseded) {
            if earlier.snapshot.scope.parent.ticket.reference == prepared.scope.parent.ticket.reference {
                self.save_superseded(earlier);
            }
        }
        state.changed(&group_id);
        let runtime = self.for_group(&group_id);
        let worker = thread::Builder::new().name("forge-implementer".into()).spawn(move || {
            runtime.run(selection, prepared, stop);
            runtime.finish_worker();
        });
        if let Err(e) = worker {
            let message = format!("Runtime worker could not start: {e}");
            state.group_mut(&group_id).worker_finished = true;
            self.settle_rejection(&mut state, &group_id, message);
            return Err(error("Runtime worker could not start.").into());
        }
        self.run_queue(&mut state);
        Ok(result)
    }
    #[cfg(test)]
    pub fn snapshot(&self) -> Option<GroupSnapshot> {
        self.live.lock().unwrap().current().map(|g| g.snapshot.view())
    }
    /// GLOSSARY "Live work group": not ended, or still finishing cleanup; oldest start first.
    pub fn live_groups(&self) -> Vec<GroupSnapshot> {
        let mut groups = self.current_groups();
        groups.retain(|g| !g.status.is_terminal() || g.finishing_cleanup);
        groups
    }
    /// Every group not superseded by a later Start of its ticket, oldest start first.
    pub fn current_groups(&self) -> Vec<GroupSnapshot> {
        let state = self.live.lock().unwrap();
        let mut groups: Vec<_> = state
            .groups
            .values()
            .filter(|g| !g.snapshot.superseded)
            .map(|g| g.snapshot.view())
            .collect();
        groups.sort_by(|a, b| a.started_at.cmp(&b.started_at));
        groups
    }
    /// Managed processes of a ticket's groups; other groups' agents never block it.
    pub(super) fn ticket_has_roots(&self, state: &State, ticket: &str) -> bool {
        state
            .groups
            .values()
            .filter(|g| g.snapshot.scope.parent.ticket.reference == ticket)
            .any(|g| self.pi.group_has_roots(&g.snapshot.id))
    }
    /// Read a current or retained ended group by exact identity; never reopen its controls.
    pub fn retained_results(&self) -> Vec<GroupSnapshot> {
        self.live
            .lock()
            .unwrap()
            .groups
            .values()
            .filter(|g| g.snapshot.superseded)
            // Another group took over, so how this one ended asks nothing any more.
            .map(|g| GroupSnapshot {
                closed_unexpectedly: false,
                ..g.snapshot.view()
            })
            .collect()
    }
    /// Saved groups this Forge cannot open. `dismiss_result` deletes what is saved of one.
    pub fn unreadable_groups(&self) -> Vec<super::UnreadableGroup> {
        self.live.lock().unwrap().unreadable.clone()
    }
    pub fn snapshot_for_group(&self, target: GroupTarget) -> Result<GroupSnapshot> {
        let state = self.live.lock().unwrap();
        state
            .group_by_id(&target.group_id)
            .map(GroupSnapshot::view)
            .ok_or_else(|| error("Unknown work group."))
    }
    /// Coalesced refresh hints, not an event log. Subscribe first, then read snapshot and compare revisions.
    pub fn subscribe(&self) -> Receiver<()> {
        let (send, receive) = mpsc::sync_channel(1);
        self.live.lock().unwrap().subscribers.push(send);
        receive
    }
    /// Compare the input generation, not the token-by-token snapshot revision. Never replay stale input.
    pub fn send_message(&self, request: SendMessage) -> Result<GroupSnapshot> {
        if request.message.trim().is_empty() {
            return Err(error("Message must not be blank."));
        }
        let operator_head = self.operator_head(&request.target);
        let mut state = self.live.lock().unwrap();
        let shutting_down = state.shutting_down;
        let group_id = request.target.group_id.clone();
        let group = state.current_mut(&group_id);
        if shutting_down || group.as_ref().is_some_and(|g| g.stop.load(Ordering::SeqCst)) {
            return Err(error("Assignment is stopping or input is unresolved."));
        }
        let group = group
            .filter(|g| matches!(g.snapshot.status, GroupStatus::Running | GroupStatus::Attention))
            .ok_or_else(|| error("Stale or ended work group."))?;
        let s = &mut group.snapshot;
        if s.assignment_by_id(&request.target.assignment_id).is_none() {
            return Err(error("Stale assignment."));
        }
        let a = s.assignment_mut(&request.target.assignment_id);
        if !a.input_open
            || a.root != RootState::Owned
            || a.input_revision != request.expected_input_revision
            || a.input_revision == 0 && a.input == InputState::Submitted
            || !matches!(
                a.input,
                InputState::Submitted | InputState::Accepted | InputState::Handled | InputState::Accounted
            )
        {
            return Err(error(
                "Assignment is completed, input is unresolved, or this action is stale.",
            ));
        }
        let step = a.step.is_some();
        // A Reviewer answered at Needs attention judges its next report from the operator's commits; an
        // Implementer's start stays, so its result still shows the whole run's change.
        if let Some(head) = operator_head
            && a.step
                .as_ref()
                .is_some_and(|run| run.role == forge_core::StepRole::Reviewer)
            && !a.attention.is_empty()
        {
            a.workspace.as_mut().unwrap().commit = head;
        }
        let request = s.admit_input(&request.target.assignment_id, MessageOrigin::Operator, request.message);
        if step {
            s.attention_resolved();
        }
        group
            .messages
            .entry(request.target.assignment_id.clone())
            .or_default()
            .push_back(request);
        state.changed(&group_id);
        Ok(state.group_by_id(&group_id).unwrap().view())
    }
    /// Forget only safely ended live results. Git and core storage are deliberately untouched.
    pub fn dismiss_result(&self, target: GroupTarget) -> Result<()> {
        let mut state = self.live.lock().unwrap();
        let delete = || {
            let deleted = self.saved.delete(&target.group_id);
            deleted.map_err(|e| error(format!("The group's saved copy could not be deleted: {e}")))
        };
        if let Some(at) = state.unreadable.iter().position(|g| g.id == target.group_id) {
            delete()?;
            let group = state.unreadable.remove(at);
            state.notify();
            drop(state);
            if group.project_prefix.is_some() {
                self.retry_queues(group.project_prefix.as_deref());
            }
            return Ok(());
        }
        let group = state
            .groups
            .get(&target.group_id)
            .ok_or_else(|| error("Unknown or already dismissed live result."))?;
        let s = &group.snapshot;
        // Historical passes may share a retained root; only its current assignment owns release.
        if !group.worker_finished
            || !s.status.is_terminal()
            || s.native_cleanup_pending
            || s.has_unreleased_current_root()
        {
            return Err(error(
                "Work group is not safely ended. Wait for observed root exit and refresh before dismissal.",
            ));
        }
        let prefix = group
            .takes_place()
            .then(|| s.scope.parent.ticket.project_prefix.clone());
        delete()?;
        state.groups.remove(&target.group_id);
        state.changed(&target.group_id);
        drop(state);
        if prefix.is_some() {
            self.retry_queues(prefix.as_deref());
        }
        Ok(())
    }
    pub fn stop_group(&self, target: GroupTarget) -> Result<GroupSnapshot> {
        let mut state = self.live.lock().unwrap();
        let group = state
            .current_mut(&target.group_id)
            .ok_or_else(|| error("Stale work group."))?;
        let stopped = group.stop();
        // Without its worker nothing else saves how its runs ended.
        let unsaved = stopped && group.worker_finished;
        if stopped {
            self.save_stop(group);
            state.changed(&target.group_id);
        }
        let view = state.group_by_id(&target.group_id).unwrap().view();
        drop(state);
        if unsaved {
            self.for_group(&target.group_id).save_group(Some(GroupStatus::Stopped));
        }
        Ok(view)
    }
    pub fn stop_assignment(&self, target: AssignmentTarget) -> Result<GroupSnapshot> {
        let mut state = self.live.lock().unwrap();
        let group = state
            .current_mut(&target.group_id)
            .ok_or_else(|| error("Stale work group."))?;
        let s = &mut group.snapshot;
        if s.status == GroupStatus::Completed {
            return Err(error("Completed groups are read-only."));
        }
        if s.status.is_paused() {
            return Err(error("The work group is paused. Resume it or stop the whole group."));
        }
        s.assignment_by_id(&target.assignment_id)
            .ok_or_else(|| error("Stale assignment."))?;
        s.raise_attention();
        let a = s.assignment_mut(&target.assignment_id);
        a.pause = None;
        a.input_open = false;
        a.invalidate_candidate("Assignment stopped by the operator; retained evidence cannot authorize handoff.");
        if a.attention.is_empty() {
            a.attention
                .push("Assignment stopped by the operator; work is not accepted.".into());
        }
        group.operator_stops.insert(target.assignment_id.clone());
        if let Some(stop) = group.assignment_stops.get(&target.assignment_id) {
            stop.store(true, Ordering::SeqCst);
        }
        state.changed(&target.group_id);
        Ok(state.group_by_id(&target.group_id).unwrap().view())
    }
    /// Normal quit closes admission with begin_shutdown, then waits here, keeping draft guards intact.
    pub fn can_quit(&self) -> bool {
        let state = self.live.lock().unwrap();
        if self.pi.has_roots() {
            return false;
        }
        state.preparations == 0 && state.queue.starting.is_none() && !self.saved.is_saving()
            // A paused group is saved, and nothing in it runs.
            && !state
                .groups
                .values()
                .any(|g| g.occupies() && g.snapshot.status != GroupStatus::Paused)
    }
    /// Irreversible normal Exit, never ExitRequested or readiness polling.
    pub fn finish_shutdown(&self) -> Result<()> {
        if !self.can_quit() {
            return Err(error("Managed sessions are not safely disposed."));
        }
        if !self.live.lock().unwrap().shutting_down {
            return Err(error("Shutdown was canceled or not admitted."));
        }
        Ok(())
    }
    /// Nonblocking observation for standalone preflight cleanup. Poll while pending; no background reaper.
    pub fn native_cleanup_pending(&self) -> bool {
        self.pi.pending_cleanup()
    }

    pub(super) fn finish_worker(&self) {
        self.finish_native_cleanup();
        // Saved before anything can take the group for ended.
        let ending = {
            let mut state = self.live.lock().unwrap();
            let group = state.group_mut(self.worker_id());
            match group.snapshot.status.clone() {
                _ if group.rejection.is_some() => None,
                GroupStatus::Completed => None,
                GroupStatus::Stopping => {
                    group.snapshot.ended_at = Some(timestamp());
                    Some(GroupStatus::Stopped)
                }
                status => Some(status),
            }
        };
        if ending.is_some() {
            self.save_group(ending.clone());
        }
        // A group that completed at once may never have been saved in place of the one it continues.
        let (completed, source) = self.read_group(|g| (g.status == GroupStatus::Completed, g.source_group_id.clone()));
        if completed
            && let Err(e) = source
                .iter()
                .map(String::as_str)
                .chain([self.worker_id()])
                .try_for_each(|id| self.saved.delete(id))
        {
            self.update(|s| {
                s.warnings
                    .push(format!("The group's saved copy could not be deleted: {e}"))
            });
        }
        let mut state = self.live.lock().unwrap();
        let group = state.group_mut(self.worker_id());
        group.worker_finished = true;
        group.snapshot.finishing_cleanup = false;
        if let Some(message) = group.rejection.take() {
            if self.settle_rejection(&mut state, self.worker_id(), message) {
                drop(state);
                // Its end is no new room: entries that cannot start would keep trying each other.
                self.advance_queues();
                return;
            }
        } else {
            let s = &mut group.snapshot;
            if s.status == GroupStatus::Stopping {
                s.status = GroupStatus::Stopped;
            }
            if s.status == GroupStatus::Completed {
                group.repository = None;
            }
            state.changed(self.worker_id());
        }
        let group = state.group_mut(self.worker_id());
        let made_room = !group.takes_place();
        let prefix = group.snapshot.scope.parent.ticket.project_prefix.clone();
        // Stopped after it was saved above, or during a rejected start.
        let unsaved = group.snapshot.status == GroupStatus::Stopped && ending != Some(GroupStatus::Stopped);
        drop(state);
        if unsaved {
            self.save_group(Some(GroupStatus::Stopped));
        }
        if made_room {
            self.retry_queues(Some(&prefix));
        }
        self.finish_pausing();
    }
    /// Ends a group whose start was rejected before it had any effect. One the operator did not stop goes back to
    /// the queue it came from, leaving no result; returns whether it did.
    fn settle_rejection(&self, state: &mut State, id: &str, message: String) -> bool {
        let group = state.group_mut(id);
        let stopped = group.snapshot.status == GroupStatus::Stopping;
        group.snapshot.status = if stopped {
            GroupStatus::Stopped
        } else {
            GroupStatus::Rejected
        };
        group.snapshot.attention.push(message.clone());
        if let Some(origin) = group.origin.take().filter(|_| !stopped) {
            let superseded = origin.superseded.clone();
            match self.return_to_queue(state, origin, &message) {
                Ok(()) => {
                    state.groups.remove(id);
                    for earlier in superseded {
                        if let Some(earlier) = state.groups.get_mut(&earlier) {
                            earlier.snapshot.superseded = false;
                            self.save_superseded(earlier);
                        }
                    }
                    state.notify();
                    return true;
                }
                // Another entry took its branch meanwhile, so the result is all that is left to say why.
                Err(e) => state
                    .group_mut(id)
                    .snapshot
                    .attention
                    .push(format!("It could not return to the queue: {e}")),
            }
        }
        state.changed(id);
        false
    }
    /// Records whether a later group of its ticket took over from a saved one.
    fn save_superseded(&self, group: &Group) {
        if let Err(e) = self.saved.update_status(group) {
            eprintln!("Forge could not update a saved work group: {e}");
        }
    }
    fn finish_native_cleanup(&self) {
        if self.pi.group_has_roots(self.worker_id()) {
            self.update(|s| {
                s.native_cleanup_pending = true;
                s.raise_attention();
                s.attention.push("Managed native startup root exit is unconfirmed. Cleanup was attempted; ownership is retained until exit is observed.".into());
            });
            while self.pi.group_has_roots(self.worker_id()) {
                thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        self.update(|s| s.native_cleanup_pending = false);
    }
    pub(super) fn update(&self, change: impl FnOnce(&mut GroupSnapshot)) {
        let mut state = self.live.lock().unwrap();
        change(&mut state.group_mut(self.worker_id()).snapshot);
        state.changed(self.worker_id());
    }
    fn stopped_without_root(&self) {
        self.update(|s| {
            if let Some(a) = &mut s.assignment {
                a.root = RootState::NoSpawn;
                a.input_open = false;
            }
        });
    }
    pub(super) fn stage(&self, ticket: &forge_core::TicketDetails) {
        use super::retained_work::CandidateStageWrite;
        let result = self.store.update_ticket(UpdateTicket {
            request_key: None,
            reference: ticket.ticket.reference.clone(),
            expected_revision: ticket.ticket.revision.clone(),
            input: UpdateTicketInput {
                stage: Some(Stage::InProgress),
                title: None,
                description: None,
                parent_ref: None,
                label_ids: None,
            },
        });
        match result {
            Ok(updated) => {
                let mut state = self.live.lock().unwrap();
                let live = state.group_mut(self.worker_id());
                let group = &mut live.snapshot;
                if updated.ticket.reference == group.scope.parent.ticket.reference {
                    group.parent_stage_revision = Some(updated.ticket.revision.clone());
                }
                if let Some(candidate) = group.retained_candidates.get_mut(&updated.ticket.reference) {
                    candidate.stage_write = CandidateStageWrite::Staged;
                }
                live.stage_revisions
                    .insert(updated.ticket.reference, updated.ticket.revision);
            }
            Err(e) => self.update(|s| {
                if let Some(candidate) = s.retained_candidates.get_mut(&ticket.ticket.reference) {
                    candidate.stage_write = CandidateStageWrite::Unconfirmed;
                }
                s.warnings.push(format!(
                    "Stage synchronization failed for {}: {e}",
                    ticket.ticket.reference
                ));
            }),
        }
    }
    /// Each runtime the group uses must still be the installation preparation checked.
    pub(super) fn check_frozen_runtimes(&self, native: &super::NativePreflight) -> std::result::Result<(), String> {
        if let Some(frozen) = &native.tuple
            && self.pi.discover()? != *frozen
        {
            return Err(
                "Native runtime changed since preparation. Prepare again; no replacement Pi was opened.".into(),
            );
        }
        if let Some(frozen) = native
            .claude_code
            .as_ref()
            .and_then(|report| report.installation.as_ref())
            && self.claude_code.discover()? != *frozen
        {
            return Err("Claude Code installation changed since preparation. Prepare again; no replacement Claude Code was opened.".into());
        }
        Ok(())
    }
    fn run(&self, request: PrepareLaunch, prepared: PreparedLaunch, stop: Arc<AtomicBool>) {
        if stop.load(Ordering::SeqCst) {
            self.stopped_without_root();
            return;
        }
        let validate = || -> std::result::Result<workspaces::Repository, String> {
            #[cfg(test)]
            let _measurement = self.measure("start_validation", None);
            let scope = self.prepare_scope(request.scope.clone()).map_err(|e| e.to_string())?;
            if scope != prepared.scope {
                return Err("Ticket scope, revisions or Git changed since preparation. Prepare again.".into());
            }
            if self
                .store
                .workflow(&scope.parent.ticket.project_prefix, &prepared.workflow_id)
                .map_err(|e| e.to_string())?
                .revision
                != prepared.native.settings_revision
            {
                return Err("Saved execution settings changed since preparation. Prepare again.".into());
            }
            // Reuse prepared profiles; each working agent validates its own worktree before input.
            self.update(|s| s.startup_activity = "Checking agent runtime installation".into());
            self.check_frozen_runtimes(&prepared.native)?;
            // Recheck after installation discovery, before the first effect.
            let scope = self.prepare_scope(request.scope.clone()).map_err(|e| e.to_string())?;
            if scope != prepared.scope
                || self
                    .store
                    .workflow(&scope.parent.ticket.project_prefix, &prepared.workflow_id)
                    .map_err(|e| e.to_string())?
                    .revision
                    != prepared.native.settings_revision
            {
                return Err("Preparation changed during Start. Prepare again.".into());
            }
            #[cfg(test)]
            let _git_measurement = self.measure("start_git_revalidation", None);
            self.check_launch_repository(&request).map_err(|e| e.to_string())?;
            workspaces::revalidate(
                request.scope.git.as_ref().unwrap(),
                prepared.scope.starting_point.as_ref().unwrap(),
                request.binding.clone(),
            )
        };
        let repository = match validate() {
            Ok(r) => r,
            Err(e) => {
                self.reject_start(e);
                return;
            }
        };
        if stop.load(Ordering::SeqCst) {
            self.stopped_without_root();
            return;
        }
        let group_id = self.worker_id().to_owned();
        let repository = Arc::new(repository);
        self.live.lock().unwrap().group_mut(&group_id).repository = Some(repository.clone());
        let feature_path = Path::new(&prepared.workspace_parent).join(format!("forge-{group_id}-feature"));
        self.update(|s| s.startup_activity = "Creating feature workspace".into());
        #[cfg(test)]
        let feature_measurement = self.measure("feature_workspace_creation", None);
        #[cfg(test)]
        {
            let probe = self.live.lock().unwrap().before_feature_creation.take();
            if let Some(probe) = probe {
                probe();
            }
        }
        let feature = match repository.create_feature(&feature_path) {
            Ok(w) => w,
            Err(e) => {
                self.workspace_failed(None, e);
                return;
            }
        };
        #[cfg(test)]
        drop(feature_measurement);
        self.update(|s| s.feature = Some((&feature).into()));
        if stop.load(Ordering::SeqCst) {
            self.stopped_without_root();
            return;
        }
        self.stage(&prepared.scope.parent);
        self.update(|g| g.parent_stage_attempted = true);
        self.run_workflow(&repository, &prepared, &feature, stop);
    }

    #[expect(clippy::too_many_lines)]
    pub(super) fn run_assignment(
        &self,
        assignment_id: &str,
        stop: Arc<AtomicBool>,
        repository: &workspaces::Repository,
        workspace: workspaces::Workspace,
        profile: EffectiveProfile,
        context: String,
    ) {
        if stop.load(Ordering::SeqCst) {
            self.end_for_pause(assignment_id, RootState::NoSpawn);
            return;
        }
        // A run that already took input continues its own conversation, never a new one.
        let (reopens, session_id) = self.read_assignment(assignment_id, |a| {
            (a.input != InputState::NotSubmitted, a.session_id.clone())
        });
        if reopens && session_id.is_none() {
            if !self.end_for_pause(assignment_id, RootState::NoSpawn) {
                self.not_reopened(assignment_id, "Its agent never named a session.");
            }
            return;
        }
        if !reopens {
            self.update(|s| s.assignment_mut(assignment_id).activity = "Starting agent".into());
        }
        #[cfg(test)]
        let launch_measurement = self.measure("session_launch", Some(assignment_id));
        let mut session = match self.launch_session(
            workspace.path.to_str().unwrap(),
            &profile,
            session_id.as_deref(),
            stop.clone(),
        ) {
            Ok(session) => session,
            Err(e) => {
                let abandoned = self.end_for_pause(assignment_id, e.root);
                if reopens && !abandoned {
                    self.not_reopened(assignment_id, &e.message);
                }
                self.update(|s| {
                    if reopens || abandoned || s.replaced_target(assignment_id) {
                        return;
                    }
                    let a = s.assignment_mut(assignment_id);
                    a.attention.push(e.message);
                    s.raise_attention();
                });
                if let Some(root) = e.startup_root {
                    while !root.exited() {
                        thread::sleep(std::time::Duration::from_millis(10));
                    }
                    self.update(|s| {
                        let assignment = s.assignment_mut(assignment_id);
                        assignment.root = RootState::Exited;
                        assignment.activity = "startup failed; managed root exit observed".into();
                    });
                }
                return;
            }
        };
        #[cfg(test)]
        drop(launch_measurement);
        let process = session.process_id().and_then(Process::running);
        self.update(|s| {
            let assignment = s.assignment_mut(assignment_id);
            assignment.process = process;
            assignment.root = RootState::Owned;
            if !reopens {
                assignment.activity = "Checking agent in its workspace".into();
            }
        });
        if !stop.load(Ordering::SeqCst) {
            #[cfg(test)]
            let _measurement = self.measure("session_initialize", Some(assignment_id));
            if let Err(e) = session.initialize() {
                // A stop, or a pause, that cut the opening short is handled like any other session's.
                if reopens && !stop.load(Ordering::SeqCst) {
                    let conversation = self.read_assignment(assignment_id, ConversationProjection::reopened);
                    if !self.close_for_pause(assignment_id, session, conversation, "", true) {
                        self.not_reopened(assignment_id, &e);
                    }
                    return;
                }
                if !self.is_pausing() {
                    self.attention_for(assignment_id, e);
                }
                stop.store(true, Ordering::SeqCst);
            }
        }
        if reopens {
            self.reopened(assignment_id);
        }
        if reopens && !stop.load(Ordering::SeqCst) {
            if let Err(e) = session.send(SessionCommand::ConfigureReport(self.report_context(assignment_id))) {
                self.attention_for(assignment_id, e);
                stop.store(true, Ordering::SeqCst);
            }
        } else if !stop.load(Ordering::SeqCst) {
            // Submission admission and Stop share this short order; no native I/O under the lock.
            let admitted = {
                let mut state = self.live.lock().unwrap();
                let group = state.group_mut(self.worker_id());
                if group.stop.load(Ordering::SeqCst) || stop.load(Ordering::SeqCst) || group.snapshot.status.is_paused()
                {
                    false
                } else {
                    let s = &mut group.snapshot;
                    if s.status == GroupStatus::Starting {
                        s.status = GroupStatus::Running;
                    }
                    let a = s.assignment_mut(assignment_id);
                    a.activity = "Waiting for agent response".into();
                    a.input = InputState::Submitted;
                    a.input_open = true;
                    // A run paused before its agent answered starts over with the instructions already shown.
                    if !a.conversation.iter().any(|e| e.kind == "submitted_input") {
                        a.push_message(MessageOrigin::Forge, context.clone());
                    }
                    a.suspended = false;
                    state.changed(self.worker_id());
                    true
                }
            };
            if admitted {
                #[cfg(test)]
                let _measurement = self.measure("first_prompt_delivery", Some(assignment_id));
                if let Err(e) = session
                    .send(SessionCommand::ConfigureReport(self.report_context(assignment_id)))
                    .and_then(|()| {
                        session.send(SessionCommand::StartTurn {
                            input: "initial".into(),
                            text: context.clone(),
                        })
                    })
                {
                    self.update(|s| s.assignment_mut(assignment_id).input = InputState::Uncertain);
                    self.attention_for(assignment_id, e);
                    stop.store(true, Ordering::SeqCst);
                }
            }
        }
        self.observe(assignment_id, session, stop, repository, &workspace, reopens);
    }
    /// Each role launches on its own runtime, with the installation preparation froze.
    fn launch_session(
        &self,
        worktree: &str,
        profile: &EffectiveProfile,
        session: Option<&str>,
        stop: Arc<AtomicBool>,
    ) -> std::result::Result<Box<dyn AgentSession>, LaunchFailure> {
        let (group, native) = self.read_group(|g| {
            (
                g.id.clone(),
                (
                    g.native.tuple.clone(),
                    g.native.claude_code.as_ref().and_then(|c| c.installation.clone()),
                ),
            )
        });
        match profile.configured.runtime {
            forge_core::AgentRuntime::Pi => self.pi.launch(
                native
                    .0
                    .as_ref()
                    .ok_or("Pi was not prepared for this step. Prepare again.")?,
                worktree,
                &group,
                profile,
                session,
                stop,
            ),
            forge_core::AgentRuntime::ClaudeCode => {
                let installation = native
                    .1
                    .ok_or("Claude Code was not prepared for this step. Prepare again.")?;
                self.claude_sessions
                    .launch(&installation.executable, worktree, profile, session, stop)
            }
        }
    }
    /// Settled once the worker has finished, so a rejected start never shows as one before it is back in its queue.
    fn reject_start(&self, message: String) {
        let mut state = self.live.lock().unwrap();
        state.group_mut(self.worker_id()).rejection = Some(message);
    }
    fn workspace_failed(&self, assignment_id: Option<&str>, e: workspaces::WorkspaceFailure) {
        if assignment_id.is_none() && e.effect_free {
            self.reject_start(e.message);
            return;
        }
        let message = format!(
            "Workspace creation failed; inspect effects at {} ({}): {}. Observations: {:?}",
            e.path.display(),
            e.reference,
            e.message,
            (e.observed.reference, e.observed.path_exists, e.observed.worktrees)
        );
        if let Some(assignment_id) = assignment_id {
            self.attention_for(assignment_id, message);
        } else {
            self.attention(message);
        }
    }
    pub(super) fn attention(&self, message: String) {
        self.update(|s| {
            s.raise_attention();
            if !s.attention.contains(&message) {
                s.attention.push(message);
            }
        });
    }
    pub(super) fn attention_for(&self, assignment_id: &str, message: String) {
        self.attention_locked(&mut self.live.lock().unwrap(), assignment_id, message);
    }
    /// Raises drift attention only if, under the same lock, the drift check still applies to `expected_head`.
    pub(super) fn drift_attention(&self, assignment_id: &str, expected_head: &str, message: String) {
        let mut state = self.live.lock().unwrap();
        let group = &state.groups[self.worker_id()].snapshot;
        if group.drift_expected_head(assignment_id).as_deref() == Some(expected_head) {
            self.attention_locked(&mut state, assignment_id, message);
        }
    }
    fn attention_locked(&self, state: &mut State, assignment_id: &str, message: String) {
        let group = state.group_mut(self.worker_id());
        // A kept idle session's result is already routed: a failure only ends it, and its continue route
        // falls back to a fresh run.
        if group.snapshot.kept_idle_session(assignment_id) {
            group.assignment_stops[assignment_id].store(true, Ordering::SeqCst);
            return;
        }
        // A replaced target only has to end: how it ends asks nothing.
        if group.snapshot.replaced_target(assignment_id) {
            return;
        }
        let s = &mut group.snapshot;
        s.raise_attention();
        let a = s.assignment_mut(assignment_id);
        a.input_open = false;
        a.invalidate_candidate(&message);
        if !a.attention.contains(&message) {
            a.attention.push(message);
        }
        state.changed(self.worker_id());
    }
    // Worker-only reads: select live fields under the lock, never perform I/O in the callback.
    pub(super) fn read_group<T>(&self, read: impl FnOnce(&GroupSnapshot) -> T) -> T {
        let state = self.live.lock().unwrap();
        read(&state.groups[self.worker_id()].snapshot)
    }
    pub(super) fn read_assignment<T>(&self, id: &str, read: impl FnOnce(&AssignmentSnapshot) -> T) -> T {
        self.read_group(|group| read(group.assignment_by_id(id).unwrap()))
    }
    pub(super) fn assignment(&self, id: &str) -> AssignmentSnapshot {
        self.read_assignment(id, |a| a.page(0, 0))
    }
    pub(super) fn take_message(&self, assignment_id: &str) -> Option<SendMessage> {
        self.live
            .lock()
            .unwrap()
            .group_mut(self.worker_id())
            .messages
            .get_mut(assignment_id)
            .and_then(|queue| queue.pop_front())
    }
}
