//! What Resume checks before a paused group continues (ADR 0020), and how it takes over the commits the operator made
//! in the group's worktrees meanwhile.
use super::{
    NativePreflight, Orchestration,
    runtime_contracts::*,
    workflow_engine::Part,
    workspaces::{Repository, Workspace, WorktreeState},
};
use forge_core::{ProjectExecutionSettings, StepRole};
use std::collections::{BTreeMap, BTreeSet};

/// The state of each worktree, by its path.
pub(super) type WorktreeStates = BTreeMap<String, WorktreeState>;

/// What a group that may resume continues with.
pub(super) struct ResumeCheck {
    pub native: NativePreflight,
    pub worktrees: WorktreeStates,
}

impl GroupSnapshot {
    /// The feature worktree and each started ticket's, with the commits Forge recorded on its branch.
    fn worktrees(&self) -> Vec<(&WorkspaceSnapshot, BTreeSet<&str>)> {
        let tickets = self.workflow_instances.iter().filter(|w| w.part == Part::Ticket);
        self.feature
            .iter()
            .chain(tickets.map(|w| &w.workspace))
            .map(|worktree| {
                let starts = self
                    .workflow_instances
                    .iter()
                    .filter(|w| w.workspace.path == worktree.path)
                    .map(|w| w.workspace.commit.as_str());
                let results = self
                    .iter_assignments()
                    .filter(|a| a.runs_in(&worktree.path) && !self.step_session_ended(&a.id))
                    .filter_map(|a| a.result.as_ref()?.observed_git.as_ref())
                    .map(|git| git.head.as_str());
                let commits = starts.chain(results).chain([worktree.commit.as_str()]).collect();
                (worktree, commits)
            })
            .collect()
    }

    /// The worktrees as the pause leaves them. One Git cannot read is left out, and counts as changed at Resume.
    pub(super) fn worktree_states(&self, repository: &Repository) -> WorktreeStates {
        self.worktrees()
            .into_iter()
            .filter_map(|(w, _)| Some((w.path.clone(), repository.worktree_state(&Workspace::from(w)).ok()?)))
            .collect()
    }

    /// Continues the worktree from `to`, the operator's commits on top of `from`, wherever Forge expects HEAD to be
    /// exactly `from`. An Implementer's run keeps its start, so its result shows the whole change.
    pub(super) fn adopt_head(&mut self, path: &str, from: &str, to: &str) {
        if let Some(feature) = self.feature.as_mut().filter(|w| w.path == path && w.commit == from) {
            feature.commit = to.into();
        }
        // A parallel step keeps its start: Run again on one target then sees the new commits and repeats them all.
        let parallel: Vec<_> = self
            .workflow_instances
            .iter()
            .map(|w| w.run_id.as_ref().is_some_and(|id| self.unrouted_parallel_target(id)))
            .collect();
        for (instance, parallel) in self.workflow_instances.iter_mut().zip(parallel) {
            if !parallel && instance.workspace.path == path && instance.workspace.commit == from {
                instance.workspace.commit = to.into();
            }
        }
        let current: Vec<_> = self
            .iter_assignments()
            .filter(|a| a.runs_in(path) && !self.step_session_ended(&a.id) && !self.ticket_work_integrated(a))
            .map(|a| (a.id.clone(), self.unrouted_parallel_target(&a.id)))
            .collect();
        for (id, parallel) in current {
            let a = self.assignment_mut(&id);
            let reviewer = a.step.as_ref().is_some_and(|run| run.role == StepRole::Reviewer);
            match &mut a.result {
                // A Reviewer still working must leave HEAD where it starts.
                None if reviewer => {
                    if let Some(workspace) = a.workspace.as_mut().filter(|w| w.commit == from) {
                        workspace.commit = to.into();
                    }
                }
                // An accepted result waits to be integrated.
                Some(result) if result.candidate_ready && a.attention.is_empty() && !parallel => {
                    if let Some(git) = result.observed_git.as_mut().filter(|git| git.head == from) {
                        git.head = to.into();
                    }
                }
                _ => {}
            }
        }
    }
}

impl AssignmentSnapshot {
    fn runs_in(&self, path: &str) -> bool {
        self.workspace.as_ref().is_some_and(|w| w.path == path)
    }
}

impl Orchestration {
    /// Checks that a paused group can continue, or returns every reason it cannot. Uncommitted changes are no reason.
    pub(super) fn check_resume(
        &self,
        group: &GroupSnapshot,
        repository: Option<&Repository>,
    ) -> Result<ResumeCheck, Vec<String>> {
        let mut problems = vec![];
        let start = group.scope.starting_point.as_ref().map(|s| s.repository.as_str());
        match self.store.get_project(&group.scope.parent.ticket.project_prefix) {
            Ok(project) => {
                if project.archived {
                    problems.push("The project is archived. Restore it first.".into());
                }
                if project.repository.as_deref() != start {
                    problems.push(format!(
                        "The project has another repository. Set it back to {} in Project settings → Repository.",
                        start.unwrap_or_default()
                    ));
                }
            }
            Err(e) => problems.push(format!("The project could not be read: {e}")),
        }
        let mut worktrees = BTreeMap::new();
        let mut found = true;
        if let Some(repository) = repository {
            if repository.verify().is_ok() {
                for (worktree, commits) in group.worktrees() {
                    let workspace = Workspace::from(worktree);
                    let refused = repository.resume_problems(&workspace, commits);
                    if refused.is_empty() {
                        match repository.worktree_state(&workspace) {
                            Ok(state) => _ = worktrees.insert(worktree.path.clone(), state),
                            Err(e) => problems.push(format!("Cannot read the worktree {}: {e}", worktree.path)),
                        }
                    }
                    problems.extend(refused);
                }
            } else {
                found = false;
                problems.push(format!(
                    "The group's repository {} was moved or replaced, or cannot be read.",
                    start.unwrap_or_default()
                ));
            }
        }
        // The agents are checked in that repository.
        if !found {
            return Err(problems);
        }
        // The workflow the group started with, whatever the project's settings say now.
        let settings = ProjectExecutionSettings {
            revision: group.native.settings_revision.clone(),
            workflow: group.workflow.clone(),
        };
        match self.native_for_steps(&group.scope, &settings, self.pi.as_ref(), None, None) {
            Ok(native) => {
                problems.extend(native.all_problems());
                if problems.is_empty() {
                    return Ok(ResumeCheck { native, worktrees });
                }
            }
            Err(e) => problems.push(e.to_string()),
        }
        Err(problems)
    }
}
