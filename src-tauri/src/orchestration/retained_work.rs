//! Read-only comparison against the live result; no repository is rediscovered from a report.
use super::{GroupStatus, GroupTarget, Orchestration, WorkspaceSnapshot, workspaces::Workspace};
use forge_core::{CoreError, ErrorCode, ProjectWorkflow, Result, Stage};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
pub struct RetainedWorkPlan {
    /// The workflow the group ran, as it is called now, or as the group knew it once it was deleted.
    pub workflow_name: String,
    /// That workflow was deleted, so the work continues with the group's own copy of its steps.
    pub own_copy: bool,
    pub revisions: BTreeMap<String, String>,
    pub environment: String,
    pub combined_verification: bool,
    pub integrated: Vec<String>,
    pub reusable: BTreeMap<String, String>,
    pub blocked: BTreeMap<String, String>,
    pub waiting: BTreeMap<String, Vec<String>>,
    pub problems: Vec<String>,
}

#[derive(serde::Deserialize, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct ContinueRetainedWork {
    pub target: GroupTarget,
    pub expected: RetainedWorkPlan,
}

impl From<&WorkspaceSnapshot> for Workspace {
    fn from(w: &WorkspaceSnapshot) -> Self {
        Self {
            reference: w.reference.clone(),
            path: w.path.clone().into(),
            commit: w.commit.clone(),
        }
    }
}

pub(super) fn same_child_scope(inspected: &forge_core::TicketDetails, current: &forge_core::TicketDetails) -> bool {
    current.ticket.direct_subticket_count == inspected.ticket.direct_subticket_count
}

pub(super) fn eligible_parent(
    parent: &forge_core::TicketDetails,
    current: &forge_core::TicketDetails,
    staged: bool,
) -> bool {
    ((current.ticket.stage == Stage::InProgress) == staged)
        && current.ticket.parent_ref.is_none()
        && same_child_scope(parent, current)
        && current.blocker_refs == parent.blocker_refs
        && !matches!(current.ticket.stage, Stage::Canceled | Stage::Done)
}

impl super::ScopePreview {
    pub(super) fn dependent_tickets<'a>(&'a self, prerequisite: &'a str) -> BTreeSet<&'a str> {
        let mut affected = BTreeSet::new();
        let mut pending = vec![prerequisite];
        while let Some(reference) = pending.pop() {
            if let Some(p) = self
                .prerequisites
                .iter()
                .find(|p| p.ticket.ticket.reference == reference)
            {
                for dependent in &p.dependent_refs {
                    if affected.insert(dependent.as_str()) {
                        pending.push(dependent);
                    }
                }
            }
        }
        affected
    }
}

impl super::GroupSnapshot {
    pub(super) fn retain_writer_head(&mut self, id: &str, observed: &super::ObservedCandidate) {
        let a = self.assignment_by_id(id).unwrap();
        if a.step.is_some()
            && let Some(candidate) = self.retained_candidates.get_mut(&a.ticket_ref.clone())
            && candidate
                .workspace
                .as_ref()
                .is_some_and(|w| w.reference == observed.reference && w.path == observed.path)
        {
            candidate.head = observed.head.clone();
        }
    }
}

impl Orchestration {
    pub(super) fn eligible_project(&self, scope: &super::ScopePreview) -> Result<bool> {
        let project = self.store.get_project(&scope.parent.ticket.project_prefix)?;
        Ok(!project.archived && project.repository.as_ref() == scope.starting_point.as_ref().map(|s| &s.repository))
    }

    pub(super) fn eligible_direct_children(&self, scope: &super::ScopePreview) -> Result<bool> {
        let children = self.tickets(
            &scope.parent.ticket.project_prefix,
            Some(&scope.parent.ticket.reference),
            false,
        )?;
        Ok(children.iter().all(|t| {
            scope.included.iter().any(|o| o.ticket.reference == t.reference)
                || matches!(t.stage, Stage::Canceled | Stage::Done)
                    && scope.excluded.iter().any(|o| o.ticket.reference == t.reference)
        }))
    }

    /// The workflow the group ran, as saved now, or the group's own copy once it was deleted; returns whether it is.
    fn workflow_to_continue(&self, group: &super::GroupSnapshot) -> Result<(ProjectWorkflow, bool)> {
        let prefix = &group.scope.parent.ticket.project_prefix;
        match self.store.workflow(prefix, &group.workflow_id) {
            Err(error) if error.code() == ErrorCode::NotFound => {
                let copy = ProjectWorkflow {
                    id: group.workflow_id.clone(),
                    name: group.workflow_name.clone(),
                    is_default: false,
                    revision: group.native.settings_revision.clone(),
                    workflow: group.workflow.clone(),
                };
                Ok((copy, true))
            }
            saved => Ok((saved?, false)),
        }
    }

    #[expect(clippy::too_many_lines)]
    pub fn inspect_retained_work(&self, target: GroupTarget) -> Result<RetainedWorkPlan> {
        let (group, repository, occupied) = {
            let state = self.live.lock().unwrap();
            let group = state
                .group_by_id(&target.group_id)
                .filter(|g| g.status == GroupStatus::Stopped)
                .ok_or_else(|| CoreError::from_cli("No retained stopped result."))?;
            (
                group.clone(),
                state.groups[&target.group_id].repository.clone(),
                state.shutting_down
                    || !state.groups[&target.group_id].worker_finished
                    || state.occupying_ticket(&group.scope.parent.ticket.reference).is_some()
                    || group.native_cleanup_pending
                    || group.has_unreleased_current_root()
                    || self.ticket_has_roots(&state, &group.scope.parent.ticket.reference),
            )
        };
        let (workflow, own_copy) = self.workflow_to_continue(&group)?;
        let mut plan = RetainedWorkPlan {
            workflow_name: workflow.name,
            own_copy,
            environment: workflow.revision,
            ..Default::default()
        };
        if occupied {
            plan.problems
                .push("Exclusive writer ownership is not confirmed.".into());
        } else {
            // Left over from before Forge closed without ending them.
            for a in group.iter_assignments() {
                if let Some(process) = a.process.as_ref().filter(|p| p.is_running()) {
                    plan.problems.push(format!(
                        "{} · {} is still running from before Forge closed (process {}). Continue once it has exited; Forge does not end it.",
                        a.ticket_ref, a.profile.label, process.id
                    ));
                }
            }
        }
        let (Some(repository), Some(feature)) = (repository, group.feature.as_ref()) else {
            plan.problems.push("No retained feature worktree.".into());
            return Ok(plan);
        };
        let mut feature = Workspace::from(feature);
        match retained_feature(&group, &repository) {
            Ok(head) => feature.commit = head,
            Err(e) => plan.problems.push(format!("Retained feature: {e}")),
        }
        let ticket = &group.scope.parent.ticket;
        if self.is_queued(&ticket.project_prefix, &ticket.reference)? {
            plan.problems
                .push(super::queue::queued_ticket(&ticket.reference).message);
        }
        if !self.eligible_project(&group.scope)? {
            plan.problems.push("Project repository or availability changed.".into());
        }
        let current_parent = self.store.get_ticket(&group.scope.parent.ticket.reference)?;
        let parent = &group.scope.parent;
        let required = self.queueing_label(&current_parent.ticket.project_prefix)?;
        if !eligible_parent(parent, &current_parent, group.parent_stage_revision.is_some())
            || !super::meets(&current_parent.ticket, required.as_ref())
        {
            plan.problems.push(format!(
                "Parent {} scope, stage or prerequisites changed; confirm stage ownership before dispatch.",
                parent.ticket.reference
            ));
        }
        if !self.eligible_direct_children(&group.scope)? {
            plan.problems
                .push("Direct child scope changed; reconcile the parent before dispatch.".into());
        }
        plan.revisions.insert(
            current_parent.ticket.reference.clone(),
            current_parent.ticket.revision.clone(),
        );
        let candidates = &group.retained_candidates;
        for original in &group.scope.included {
            let reference = &original.ticket.reference;
            if let Some(workspace) = candidates.get(reference).and_then(|c| c.workspace.as_ref())
                && let Err(e) = repository.retained_ownership(&Workspace::from(workspace))
            {
                plan.problems.push(format!("{reference}: {e}"));
            }
            let mut inspect = || -> std::result::Result<Option<String>, String> {
                let current = self
                    .store
                    .get_ticket_including_trash(reference)
                    .map_err(|e| e.to_string())?;
                plan.revisions
                    .insert(reference.clone(), current.ticket.revision.clone());
                if current.ticket.trashed_at.is_some() || !same_child_scope(original, &current) {
                    return Err("Ticket was trashed or its child scope changed.".into());
                }
                if current.ticket.parent_ref != original.ticket.parent_ref
                    || current.blocker_refs != original.blocker_refs
                {
                    return Err("Ticket membership or prerequisites changed.".into());
                }
                if let Some(outcome) = group.integrated.iter().find(|o| &o.ticket_ref == reference) {
                    if !repository.contains(&feature, &outcome.head, &feature.commit)? {
                        return Err("Recorded integration is not on the feature.".into());
                    }
                    if !outcome.stage_accounted_for(&current) && reference != &group.scope.parent.ticket.reference {
                        return Err("Integrated outcome and ticket stage disagree.".into());
                    }
                    let merger = group
                        .assignment_by_id(&outcome.assignment_id)
                        .ok_or("Integrated assignment unavailable.")?;
                    let merged = merger
                        .workspace
                        .as_ref()
                        .ok_or("Integrated worktree identity unavailable.")?;
                    let mut w = Workspace::from(merged);
                    w.commit = outcome.head.clone();
                    repository
                        .current_feature(&w)
                        .map_err(|e| format!("Integrated child worktree: {e}"))?;
                    return Ok(None);
                }
                if current.ticket.stage == Stage::Done {
                    return Err("Ticket is done without recorded integration.".into());
                }
                if current.ticket.stage == Stage::Canceled {
                    return Err("Ticket was canceled.".into());
                }
                let Some(candidate) = candidates.get(reference) else {
                    if reference == &parent.ticket.reference
                        && group.parent_stage_attempted
                        && group.parent_stage_revision.is_none()
                    {
                        return Err(
                            "Standalone stage write was not confirmed; no stage write will be replayed.".into(),
                        );
                    }
                    let staged_parent = reference == &parent.ticket.reference && group.parent_stage_revision.is_some();
                    if staged_parent && group.parent_stage_revision.as_ref() != Some(&current.ticket.revision) {
                        return Err("Standalone ticket changed after Forge staged it; inspect before dispatch.".into());
                    }
                    if current.ticket.stage == Stage::InProgress && !staged_parent {
                        plan.problems.push(format!(
                            "{reference} is in progress without a retained writer; exclusive ownership is uncertain."
                        ));
                        return Err("Unrecorded writer.".into());
                    }
                    return Ok(Some("Not previously dispatched".into()));
                };
                if matches!(current.ticket.stage, Stage::Backlog | Stage::Todo)
                    && matches!(&candidate.stage_write, CandidateStageWrite::Pending(revision) if revision == &current.ticket.revision)
                {
                    return Ok(Some(candidate.verify(&repository)?.1));
                }
                if current.ticket.stage != Stage::InProgress {
                    return Err("Candidate and ticket stage disagree; no stage write will be replayed.".into());
                }
                if !matches!(candidate.stage_write, CandidateStageWrite::Staged)
                    && !(reference == &parent.ticket.reference && group.parent_stage_revision.is_some())
                {
                    plan.problems.push(format!("{reference} is in progress without a recorded Forge stage write; exclusive ownership is uncertain."));
                    return Err("Unrecorded writer.".into());
                }
                Ok(Some(candidate.verify(&repository)?.1))
            };
            match inspect() {
                Ok(None) => plan.integrated.push(reference.clone()),
                Ok(Some(head)) => {
                    plan.reusable.insert(reference.clone(), head);
                }
                Err(reason) => {
                    plan.blocked.insert(reference.clone(), reason);
                }
            }
        }
        let all_integrated = plan.integrated.len() == group.scope.included.len();
        let prerequisites = &group.scope.prerequisites;
        // Classify external blockers before evaluating integrated children as prerequisites.
        for p in prerequisites
            .iter()
            .filter(|p| p.external)
            .chain(prerequisites.iter().filter(|p| !p.external))
        {
            let satisfied = if p.external {
                self.store
                    .get_ticket(&p.ticket.ticket.reference)
                    .is_ok_and(|t| t.ticket.stage == Stage::Done)
            } else {
                plan.integrated.contains(&p.ticket.ticket.reference)
                    && !plan.blocked.contains_key(&p.ticket.ticket.reference)
            };
            if satisfied {
                continue;
            }
            if p.external {
                let affected = group.scope.dependent_tickets(&p.ticket.ticket.reference);
                if affected.contains(parent.ticket.reference.as_str()) {
                    plan.problems.push(format!(
                        "Parent prerequisite {} is not integrated.",
                        p.ticket.ticket.reference
                    ));
                }
                for dependent in plan
                    .integrated
                    .iter()
                    .filter(|id| **id != parent.ticket.reference && affected.contains(id.as_str()))
                {
                    let reason = format!(
                        "Integrated child {dependent} requires external prerequisite {} to be done.",
                        p.ticket.ticket.reference
                    );
                    if all_integrated {
                        plan.problems.push(reason);
                    } else {
                        plan.blocked.insert(dependent.clone(), reason);
                    }
                }
            }
            for dependent in &p.dependent_refs {
                if plan.reusable.remove(dependent).is_some() || plan.waiting.contains_key(dependent) {
                    plan.waiting
                        .entry(dependent.clone())
                        .or_default()
                        .push(p.ticket.ticket.reference.clone());
                }
            }
        }
        plan.combined_verification = all_integrated && plan.problems.is_empty();
        Ok(plan)
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) enum CandidateStageWrite {
    Pending(String),
    Staged,
    #[default]
    Unconfirmed,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct RetainedCandidate {
    pub(super) stage_write: CandidateStageWrite,
    pub(super) workspace: Option<WorkspaceSnapshot>,
    pub(super) head: String,
}

impl RetainedCandidate {
    /// The owned, clean retained worktree and the head work resumes from. Commits a run made before Stop settled
    /// it are kept: the head may move ahead of the recorded one, never behind or around it. An unfinished merge is
    /// never aborted: the operator discards or finishes it.
    pub(super) fn verify(
        &self,
        repository: &super::workspaces::Repository,
    ) -> std::result::Result<(Workspace, String), String> {
        let workspace = Workspace::from(self.workspace.as_ref().ok_or("Prior writer's worktree is unknown.")?);
        repository.retained_ownership(&workspace)?;
        if repository.merge_in_progress(&workspace) {
            return Err(format!(
                "A merge is still in progress in {}. Run `git merge --abort` there to discard it, or finish the merge yourself, then restart.",
                workspace.path.display()
            ));
        }
        let head = repository.candidate_at_base(&workspace)?.head;
        if head != self.head && !(repository.contains(&workspace, &self.head, &head)?) {
            return Err("Candidate ref diverged from the retained revision.".into());
        }
        Ok((workspace, head))
    }
}

/// The retained feature worktree's head, owned and clean: like a ticket branch, it keeps commits a group-level step
/// made before Stop, though only routing moves the recorded tip.
fn retained_feature(
    group: &super::GroupSnapshot,
    repository: &super::workspaces::Repository,
) -> std::result::Result<String, String> {
    let feature = group.feature.clone().ok_or("No retained feature worktree.")?;
    let candidate = RetainedCandidate {
        head: feature.commit.clone(),
        workspace: Some(feature),
        ..Default::default()
    };
    Ok(candidate.verify(repository)?.1)
}

impl Orchestration {
    #[expect(clippy::too_many_lines)]
    pub fn continue_retained_work(
        &self,
        target: GroupTarget,
        expected: RetainedWorkPlan,
    ) -> Result<super::GroupSnapshot> {
        use super::{PreparedLaunch, runtime::identity};
        use std::{
            collections::BTreeSet,
            sync::{Arc, atomic::AtomicBool},
        };
        let _admission = self.admit_preparation()?;
        let stale =
            || CoreError::from_cli("Retained work changed or is no longer available. Inspect again before dispatch.");
        let inspect = || -> Result<RetainedWorkPlan> {
            let plan = self.inspect_retained_work(target.clone())?;
            if plan != expected
                || !plan.problems.is_empty()
                || (plan.reusable.is_empty() && !plan.combined_verification)
            {
                return Err(stale());
            }
            Ok(plan)
        };
        inspect()?;
        let mut group = self
            .live
            .lock()
            .unwrap()
            .group_by_id(&target.group_id)
            .cloned()
            .ok_or_else(stale)?;
        let mut scope = group.scope.clone();
        for ticket in scope.included.iter_mut().chain(std::iter::once(&mut scope.parent)) {
            let current = self.store.get_ticket_including_trash(&ticket.ticket.reference)?;
            if expected.revisions.get(&ticket.ticket.reference) != Some(&current.ticket.revision) {
                return Err(stale());
            }
            if !expected.blocked.contains_key(&ticket.ticket.reference) {
                *ticket = current;
            }
        }
        for prerequisite in scope.prerequisites.iter_mut().filter(|p| p.external) {
            prerequisite.ticket = self
                .store
                .get_ticket_including_trash(&prerequisite.ticket.ticket.reference)?;
        }
        let (workflow, _) = self.workflow_to_continue(&group)?;
        let native = self.native_for_steps(&scope, &workflow.clone().into(), self.pi.as_ref(), None, None)?;
        if native.settings_revision != expected.environment
            || !native.problems.is_empty()
            || native.profiles.iter().any(|p| !p.problems.is_empty())
        {
            return Err(CoreError::from_cli(
                "Native environment unavailable or changed. Inspect before dispatch.",
            ));
        }
        // Also refuses a workflow saved or deleted during that check.
        let plan = inspect()?;
        // Git is read outside the lock; the worker rechecks the feature at this head.
        let repository = self
            .live
            .lock()
            .unwrap()
            .groups
            .get(&target.group_id)
            .and_then(|g| g.repository.clone())
            .ok_or_else(stale)?;
        let head = retained_feature(&group, &repository).map_err(|_| stale())?;
        group.feature.as_mut().unwrap().commit = head;
        let mut state = self.live.lock().unwrap();
        if state.shutting_down
            || state.occupying_ticket(&group.scope.parent.ticket.reference).is_some()
            || self.ticket_has_roots(&state, &group.scope.parent.ticket.reference)
            || !state
                .group_by_id(&target.group_id)
                .is_some_and(|s| s.status == GroupStatus::Stopped)
        {
            return Err(stale());
        }
        let ticket = &group.scope.parent.ticket;
        if self.is_queued(&ticket.project_prefix, &ticket.reference)? {
            return Err(super::queue::queued_ticket(&ticket.reference));
        }
        let repository = state.groups[&target.group_id].repository.clone().ok_or_else(stale)?;
        let feature = Workspace::from(group.feature.as_ref().ok_or_else(stale)?);
        let workspace_parent = feature.path.parent().ok_or_else(stale)?.display().to_string();
        let prepared = PreparedLaunch {
            id: identity(),
            scope,
            native: native.clone(),
            workspace_parent,
            problems: vec![],
            workflow: workflow.workflow,
            workflow_id: workflow.id,
            workflow_name: workflow.name,
        };
        let mut history = group
            .iter_assignments()
            .filter(|a| group.ticket_work_integrated(a))
            .cloned()
            .collect::<Vec<_>>()
            .into_iter();
        group.assignment = history.next();
        group.retained_assignments = history.collect();
        group.assignments.clear();
        group.native = native;
        group.scope = prepared.scope.clone();
        group.integration_slot = None;
        group.workflow = prepared.workflow.clone();
        group.workflow_id = prepared.workflow_id.clone();
        group.workflow_name = prepared.workflow_name.clone();
        if !group.retained_candidates.is_empty() {
            // Ticket branches exist: a preparation, finished or added since, never reruns, since its commits would
            // never reach them.
            group.workflow.preparation.clear();
        }
        // Every ticket workflow and the combined workflow restart from their first step; a finished preparation
        // keeps its summary for the restarted tickets.
        group
            .workflow_instances
            .retain(|w| w.part == super::workflow_engine::Part::Preparation && w.step.is_none());

        group.id = identity();
        group.source_group_id = Some(target.group_id.clone());
        group.preparation_id = prepared.id.clone();
        group.started_at = super::runtime::timestamp();
        group.ended_at = None;
        group.idle_since = None;
        group.superseded = false;
        group.revision = 0;
        group.startup_activity = "Starting fresh assignments against retained work".into();
        group.start_failures.clear();
        group.closed_unexpectedly = false;
        group.attention = plan
            .blocked
            .iter()
            .map(|(r, reason)| format!("{r}: {reason}"))
            .collect();
        let mut blocked: BTreeSet<_> = plan.blocked.keys().cloned().collect();
        for (reference, prerequisite) in &plan.waiting {
            for external in prerequisite.iter().filter(|r| {
                group
                    .scope
                    .prerequisites
                    .iter()
                    .any(|p| p.external && &p.ticket.ticket.reference == *r)
            }) {
                group.attention.push(format!(
                    "{reference}: waiting for external prerequisite {external} to be done."
                ));
            }
            if prerequisite.iter().any(|r| {
                blocked.contains(r)
                    || group
                        .scope
                        .prerequisites
                        .iter()
                        .any(|p| p.external && &p.ticket.ticket.reference == r)
            }) {
                blocked.insert(reference.clone());
            }
        }
        group.status = if blocked.is_empty() {
            GroupStatus::Starting
        } else {
            GroupStatus::Attention
        };
        let stop = Arc::new(AtomicBool::new(false));
        let runtime = self.for_group(&group.id);
        let signal = stop.clone();
        let repo = repository.clone();
        let parent_staged = group.parent_stage_attempted;
        // The worker's first group read waits for installation below; spawn failure consumes nothing.
        std::thread::Builder::new()
            .name("forge-retained-work".into())
            .spawn(move || {
                if let Err(e) = repo
                    .retained_ownership(&feature)
                    .and_then(|_| repo.current_feature(&feature))
                {
                    runtime.attention(e);
                    runtime.finish_worker();
                    return;
                }
                // A group stopped before staging its parent stages it now, as a fresh start does.
                if !parent_staged && !signal.load(std::sync::atomic::Ordering::SeqCst) {
                    runtime.stage(&prepared.scope.parent);
                    runtime.update(|g| g.parent_stage_attempted = true);
                }
                runtime.run_workflow(&repo, &prepared, &feature, signal);
                runtime.finish_worker();
            })
            .map_err(|e| CoreError::from_cli(format!("Cannot start retained-work worker: {e}")))?;
        let group_id = group.id.clone();
        let mut successor = super::runtime::Group::new(group);
        successor.repository = Some(repository);
        successor.stage_revisions = plan.revisions;
        successor.stop = stop;
        successor.blocked_tickets = blocked;
        successor.assignment_stops = successor
            .snapshot
            .iter_assignments()
            .map(|a| (a.id.clone(), Arc::new(AtomicBool::new(true))))
            .collect();
        state.admit(successor);
        // The successor now writes in these worktrees; only resume_command reads session_id.
        let old = state.group_mut(&target.group_id);
        old.repository = None;
        let old = &mut old.snapshot;
        for a in old.assignment.iter_mut().chain(old.retained_assignments.iter_mut()) {
            a.session_id = None;
        }
        let view = state.changed_view(&group_id);
        self.run_queue(&mut state);
        Ok(view)
    }
}
