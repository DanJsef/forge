mod conversation;
mod git;
mod live_process;
pub mod local_changes;
#[cfg(test)]
mod local_changes_tests;
mod retained_work;
mod runtime;
pub use retained_work::{ContinueRetainedWork, RetainedWorkPlan};
mod attempts;
mod completion;
mod group_pause;
mod inspection;
#[cfg(test)]
mod measurement;
mod pause;
mod pi_translation;
mod process;
mod publication;
mod queue;
pub use queue::{QueueEntry, QueueSnapshot, WorkflowChoice, workspace_parent};
pub use saved_groups::UnreadableGroup;
mod reporting;
mod result_contracts;
mod results;
mod resume_checks;
mod runtime_contracts;
mod runtime_session;
mod saved_groups;
mod saving;
#[cfg(test)]
mod scripted_session;
mod session_protocol;
mod workflow_engine;
pub use result_contracts::*;
pub use runtime_contracts::{
    AssignmentChanges, AssignmentPage, AssignmentSnapshot, AssignmentSummary, AssignmentTarget, AuthorizeAttempt,
    ChooseOutcome, CommandEnd, ConversationBlock, ConversationEntry, ConversationOutcome, GroupSnapshot, GroupStatus,
    GroupTarget, InputState, InspectAssignment, IntegratedOutcome, IntegrationSlot, MergerSubject, MessageOrigin,
    PauseAssignment, PauseState, PrepareLaunch, PreparedLaunch, RootState, SendMessage, StartGroup, SteeringMessage,
    SteeringState, ToolStatus, WorkflowLane, WorkflowPart, WorkspaceSnapshot,
};
mod installations;
mod native;
mod native_output;
mod native_process;
pub use installations::{NativeInstallation, NativeRuntimeSettings};
mod claude_code;
pub use claude_code::{
    ClaudeCodeInstallation, ClaudeCodeMcpServer, ClaudeCodeModel, ClaudeCodePreflight, ClaudeCodeSettings,
    ClaudeCodeStep,
};
#[cfg(all(test, unix))]
mod claude_code_tests;
mod claude_report_tool;
mod claude_session;
#[cfg(all(test, unix))]
mod claude_session_tests;
mod claude_translation;
mod execution_choices;
#[cfg(all(test, unix))]
mod installation_tests;
#[cfg(all(test, unix))]
mod login_path_tests;
pub use execution_choices::ExecutionChoices;
pub mod branch_operations;
#[cfg(test)]
mod branch_operations_tests;
#[cfg(test)]
mod git_release_walkthroughs_tests;
mod operation_guard;
pub mod operator_branches;
#[cfg(test)]
mod operator_branches_tests;
mod owned_directory;
pub mod remote_checkout;
#[cfg(test)]
mod remote_checkout_tests;
pub mod remote_exchange;
#[cfg(test)]
mod remote_exchange_tests;
pub mod repository_browser;
#[cfg(test)]
mod repository_browser_tests;
pub mod repository_fetch;
#[cfg(test)]
mod repository_fetch_tests;
pub mod repository_merge;
#[cfg(test)]
mod repository_merge_tests;
pub mod repository_pull;
#[cfg(test)]
mod repository_pull_tests;
pub mod repository_rebase;
#[cfg(test)]
mod repository_rebase_tests;
pub mod stashes;
#[cfg(test)]
mod stashes_tests;
pub mod tag_operations;
#[cfg(test)]
mod tag_operations_tests;
#[cfg(test)]
mod test_git;
mod workspaces;
#[cfg(test)]
mod workspaces_tests;
pub use git::{GitSelection, GitStartingPoint, use_desktop_path};
pub use native::{EffectiveProfile, NativeModel, NativePreflight, NativeTuple};

use std::collections::BTreeMap;

use forge_core::{
    FindTickets, ForgeStore, Result, SortDirection, Stage, TicketAction, TicketDetails, TicketLabel, TicketListItem,
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PrepareScope {
    pub parent_ref: String,
    pub git: Option<GitSelection>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ScopePreview {
    pub starting_point: Option<GitStartingPoint>,
    pub parent: TicketDetails,
    pub included: Vec<TicketDetails>,
    pub excluded: Vec<TicketDetails>,
    pub prerequisites: Vec<ScopePrerequisite>,
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ScopePrerequisite {
    pub ticket: TicketDetails,
    pub dependent_refs: Vec<String>,
    pub external: bool,
}

#[derive(Clone)]
pub struct Orchestration {
    store: ForgeStore,
    desktop_path: std::ffi::OsString,
    pi: std::sync::Arc<dyn pi_translation::PiAgentRuntime>,
    claude_code: std::sync::Arc<claude_code::ClaudeCode>,
    claude_sessions: std::sync::Arc<dyn claude_session::ClaudeCodeLauncher>,
    live: std::sync::Arc<std::sync::Mutex<runtime::State>>,
    saved: saved_groups::SavedGroups,
    /// Set on a worker's clone: the group id its worker-only reads and updates resolve.
    worker_group: Option<std::sync::Arc<str>>,
    #[cfg(test)]
    measurement: std::sync::Arc<std::sync::Mutex<Option<measurement::Trace>>>,
}

/// The operator's login-shell PATH, or the inherited one; run it once per app start.
pub fn login_shell_path() -> std::ffi::OsString {
    installations::login_shell_path(
        std::env::var_os("SHELL"),
        installations::LOGIN_SHELL_TIMEOUT,
        std::env::var_os("PATH").unwrap_or_default(),
    )
}

impl Orchestration {
    pub fn new(store: ForgeStore) -> Self {
        let data_dir = store.data_dir().map(std::path::Path::to_path_buf);
        let claude_code = std::sync::Arc::new(claude_code::ClaudeCode::default().with_data_dir(data_dir.clone()));
        Self {
            claude_sessions: claude_code.clone(),
            claude_code,
            ..Self::with_pi(
                store,
                std::sync::Arc::new(native_process::InstalledPi::default().with_data_dir(data_dir)),
            )
        }
    }

    /// `desktop_path` is the PATH agents and executable discovery use: [`login_shell_path`] at app start.
    pub fn with_native_settings(store: ForgeStore, path: std::path::PathBuf, desktop_path: std::ffi::OsString) -> Self {
        let data_dir = store.data_dir().map(std::path::Path::to_path_buf);
        let claude_code = std::sync::Arc::new(
            claude_code::ClaudeCode::with_settings(path.clone(), desktop_path.clone()).with_data_dir(data_dir.clone()),
        );
        Self {
            desktop_path: desktop_path.clone(),
            claude_sessions: claude_code.clone(),
            claude_code,
            ..Self::with_pi(
                store,
                std::sync::Arc::new(
                    native_process::InstalledPi::with_settings(path, desktop_path).with_data_dir(data_dir),
                ),
            )
        }
    }

    fn native_for_scope<P: pi_translation::PiPreflight + ?Sized>(
        &self,
        scope: &ScopePreview,
        workflow_id: &str,
        pi: &P,
        stop: Option<&std::sync::Arc<std::sync::atomic::AtomicBool>>,
        frozen_tuple: Option<&NativeTuple>,
    ) -> Result<NativePreflight> {
        let prefix = &scope.parent.ticket.project_prefix;
        let settings = self.store.workflow(prefix, workflow_id)?.into();
        let mut result = self.native_for_steps(scope, &settings, pi, stop, frozen_tuple)?;
        if self.store.workflow(prefix, workflow_id)?.revision != settings.revision {
            result.problems.push("Saved Execution settings changed during native preflight. Check native Pi again before using these observations.".into());
        }
        Ok(result)
    }

    /// Checks the given steps, whether or not a saved workflow still holds them.
    fn native_for_steps<P: pi_translation::PiPreflight + ?Sized>(
        &self,
        scope: &ScopePreview,
        settings: &forge_core::ProjectExecutionSettings,
        pi: &P,
        stop: Option<&std::sync::Arc<std::sync::atomic::AtomicBool>>,
        frozen_tuple: Option<&NativeTuple>,
    ) -> Result<NativePreflight> {
        if let Some(start) = &scope.starting_point {
            let mut result = native::prepare_with_stop(&start.repository, settings, pi, stop, frozen_tuple);
            self.claude_code_for_steps(&start.repository, &mut result);
            match installations::verify_forge_cli(&self.desktop_path) {
                Ok(desktop_forge) => {
                    if let Some(tuple) = &result.tuple
                        && !tuple.path_entries.is_empty()
                    {
                        let runtime_bins: Vec<std::path::PathBuf> = tuple
                            .path_entries
                            .iter()
                            .map(std::path::PathBuf::from)
                            .filter(|p| p.is_absolute())
                            .collect();
                        if installations::find(&runtime_bins, "forge").as_ref() != Some(&desktop_forge) {
                            match std::env::join_paths(&tuple.path_entries) {
                                Ok(runtime_path) => {
                                    if let Err(error) = installations::verify_forge_cli(&runtime_path) {
                                        result.problems.push(error);
                                    }
                                }
                                Err(_) => {
                                    result.problems.push(
                                        "Native executable directories cannot be represented in PATH. Choose paths without the PATH separator."
                                            .into(),
                                    );
                                }
                            }
                        }
                    }
                }
                Err(error) => result.problems.push(error),
            }
            result.problems.extend(scope.problems.iter().cloned());
            Ok(result)
        } else {
            Err(forge_core::CoreError::from_cli(
                "Resolve the local Git starting point before native preflight.",
            ))
        }
    }

    /// Checks Claude Code in the project checkout, so project hooks and MCP servers count, only when a step uses it.
    fn claude_code_for_steps(&self, repository: &str, result: &mut NativePreflight) {
        let claude_step = |p: &EffectiveProfile| p.configured.runtime == forge_core::AgentRuntime::ClaudeCode;
        if !result.profiles.iter().any(claude_step) {
            return;
        }
        let report = self.claude_code.preflight(repository, &mut result.profiles);
        for step in &report.steps {
            if let Some(profile) = result
                .profiles
                .iter_mut()
                .find(|p| p.label == step.label && claude_step(p))
            {
                profile.problems.extend(step.problems.iter().cloned());
            }
        }
        result.problems.extend(report.problems.iter().cloned());
        result.claude_code = Some(report);
    }

    fn queueing_label(&self, project_prefix: &str) -> Result<Option<TicketLabel>> {
        self.store.required_label(project_prefix, TicketAction::QueueWorkGroup)
    }

    pub fn discover_parents(&self, project_prefix: &str) -> Result<Vec<TicketListItem>> {
        use std::collections::{HashMap, HashSet};
        let required = self.queueing_label(project_prefix)?;
        let rows = self.store.work_group_discovery_tickets(project_prefix)?;
        let tickets: HashMap<_, _> = rows.iter().map(|r| (r.ticket.reference.as_str(), &r.ticket)).collect();
        let pending = |stage| matches!(stage, Stage::Todo | Stage::Backlog);
        let mut has_pending_child = HashSet::new();
        let mut ineligible = HashSet::new();
        for row in &rows {
            let ticket = &row.ticket;
            let root = ticket.parent_ref.as_deref().unwrap_or(&ticket.reference);
            if ticket.parent_ref.is_some() {
                if ticket.stage == Stage::InProgress || pending(ticket.stage) && ticket.direct_subticket_count > 0 {
                    ineligible.insert(root);
                }
                if !pending(ticket.stage) {
                    continue;
                }
                has_pending_child.insert(root);
            }
            if row.blocker_refs.iter().any(|r| {
                !tickets.get(r.as_str()).is_some_and(|b| {
                    b.stage == Stage::Done || b.parent_ref.as_deref() == Some(root) && pending(b.stage)
                })
            }) {
                ineligible.insert(root);
            }
        }
        Ok(rows
            .iter()
            .map(|r| &r.ticket)
            .filter(|t| {
                t.parent_ref.is_none()
                    && pending(t.stage)
                    && meets(t, required.as_ref())
                    && !ineligible.contains(t.reference.as_str())
                    && (t.direct_subticket_count == 0 || has_pending_child.contains(t.reference.as_str()))
            })
            .cloned()
            .collect())
    }

    #[expect(clippy::too_many_lines)]
    pub fn prepare_scope(&self, request: PrepareScope) -> Result<ScopePreview> {
        let parent = self.store.get_ticket_including_trash(&request.parent_ref)?;
        let mut problems = vec![];
        let starting_point = request
            .git
            .as_ref()
            .and_then(|selection| match git::prepare(selection) {
                Ok(start) => Some(start),
                Err(error) => {
                    problems.push(error);
                    None
                }
            });
        if self.store.get_project(&parent.ticket.project_prefix)?.archived {
            problems.push("Restore the archived project before preparing work.".into());
        }
        if parent.ticket.trashed_at.is_some() {
            problems.push("Restore the parent from Trash before preparing work.".into());
        }
        if parent.ticket.parent_ref.is_some() {
            problems.push("Select a top-level parent ticket.".into());
        }
        if let Some(label) = self.queueing_label(&parent.ticket.project_prefix)?
            && !meets(&parent.ticket, Some(&label))
        {
            problems.push(format!(
                "{} needs the label {} before its work group can be queued.",
                parent.ticket.reference, label.name
            ));
        }
        if matches!(parent.ticket.stage, Stage::Done | Stage::Canceled | Stage::InProgress) {
            problems.push("Return the root to backlog/to-do before preparing new work.".into());
        }
        let children = self.tickets(&parent.ticket.project_prefix, Some(&parent.ticket.reference), false)?;
        let mut included = vec![];
        let mut excluded = vec![];
        if parent.ticket.direct_subticket_count == 0 && matches!(parent.ticket.stage, Stage::Backlog | Stage::Todo) {
            included.push(parent.clone());
        }
        for child in children {
            let details = self.store.get_ticket(&child.reference)?;
            let child = &details.ticket;
            if matches!(child.stage, Stage::Done | Stage::Canceled) {
                excluded.push(details);
            } else {
                if child.stage == Stage::InProgress {
                    problems.push(format!(
                        "{} is in-progress; finish or return it to backlog/to-do before preparation.",
                        child.reference
                    ));
                }
                if child.direct_subticket_count > 0 {
                    problems.push(format!(
                        "{} is unfinished and has its own children; only direct child work is supported.",
                        child.reference
                    ));
                }
                if matches!(child.stage, Stage::Backlog | Stage::Todo) {
                    included.push(details);
                }
            }
        }
        if included.is_empty() {
            problems.push("No pending executable work: the root has no backlog or to-do direct children.".into());
        }
        // Core owns graph invariants (including cycle rejection); inspect explicit blockers, not Ready.
        let mut prerequisites: BTreeMap<String, ScopePrerequisite> = BTreeMap::new();
        for dependent in std::iter::once(&parent).chain(
            included
                .iter()
                .filter(|ticket| ticket.ticket.reference != parent.ticket.reference),
        ) {
            for reference in &dependent.blocker_refs {
                if let Some(prerequisite) = prerequisites.get_mut(reference) {
                    prerequisite.dependent_refs.push(dependent.ticket.reference.clone());
                    continue;
                }
                let ticket = self.store.get_ticket_including_trash(reference)?;
                let external = !included.iter().any(|child| child.ticket.reference == *reference);
                let delivered = ticket.ticket.stage == Stage::Done && ticket.ticket.trashed_at.is_none();
                if external && !delivered {
                    problems.push(if ticket.ticket.stage == Stage::Canceled {
                        format!(
                            "{reference} is canceled, not delivered. Remove its blocking relationship before launch."
                        )
                    } else {
                        format!(
                            "{reference} is an external prerequisite that must be done and not trashed before launch."
                        )
                    });
                }
                prerequisites.insert(
                    reference.clone(),
                    ScopePrerequisite {
                        ticket,
                        dependent_refs: vec![dependent.ticket.reference.clone()],
                        external,
                    },
                );
            }
        }
        Ok(ScopePreview {
            starting_point,
            parent,
            included,
            excluded,
            prerequisites: prerequisites.into_values().collect(),
            problems,
        })
    }

    fn tickets(&self, prefix: &str, parent: Option<&str>, roots: bool) -> Result<Vec<TicketListItem>> {
        let mut tickets = vec![];
        let mut cursor = None;
        loop {
            let page = self.store.find_tickets(FindTickets {
                parent_ref: parent.map(str::to_owned),
                roots,
                direction: SortDirection::Asc,
                cursor,
                limit: Some(200),
                ..FindTickets::for_project(prefix)
            })?;
            tickets.extend(page.tickets);
            cursor = page.next_cursor;
            if cursor.is_none() {
                return Ok(tickets);
            }
        }
    }
}

/// Whether the ticket has the required label, or none is required.
fn meets(ticket: &TicketListItem, required: Option<&TicketLabel>) -> bool {
    required.is_none_or(|required| ticket.labels.iter().any(|label| label.id == required.id))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod claude_wire_fixture_tests;
#[cfg(test)]
mod native_tests;
#[cfg(test)]
mod pi_translation_tests;

#[cfg(test)]
mod native_output_tests;
#[cfg(test)]
mod native_process_tests;

#[cfg(test)]
mod runtime_tests;
