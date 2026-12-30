//! Read-only, live-memory inspection. Session disposal never owns transcript disposal.
use super::{Orchestration, runtime_contracts::*};
use forge_core::{CoreError, Result};

impl AssignmentSnapshot {
    // Clone only the requested entries, never the entire retained transcript.
    pub(super) fn page(&self, offset: usize, limit: usize) -> Self {
        Self {
            step: self.step.clone(),
            session_id: self.session_id.clone(),
            process: self.process.clone(),
            suspended: self.suspended,
            // Inspection fills it in from the group's frozen installations.
            resume_command: None,
            pause: self.pause.clone(),
            pause_unavailable: self.pause_unavailable.clone(),
            command: self.command.clone(),
            command_end: self.command_end,
            id: self.id.clone(),
            ticket_ref: self.ticket_ref.clone(),
            workspace: self.workspace.clone(),
            profile: self.profile.clone(),
            context: self.context.clone(),
            result: self.result.clone(),
            report_history: self.report_history.clone(),
            operator_choice: self.operator_choice.clone(),
            integration: self.integration.clone(),
            activity: self.activity.clone(),
            input: self.input.clone(),
            input_revision: self.input_revision,
            steering_messages: self.steering_messages.clone(),
            run_messages_start: self.run_messages_start,
            settled: self.settled,
            root: self.root.clone(),
            input_open: self.input_open,
            clear_queue_acknowledged: self.clear_queue_acknowledged,
            abort_acknowledged: self.abort_acknowledged,
            conversation: self.conversation.iter().skip(offset).take(limit).cloned().collect(),
            attention: self.attention.clone(),
            warnings: self.warnings.clone(),
        }
    }

    /// A page for inspection, with the terminal command that continues this agent's session.
    fn inspected(&self, offset: usize, limit: usize, group: &GroupSnapshot) -> Self {
        Self {
            resume_command: self.resume_command(group),
            ..self.page(offset, limit)
        }
    }

    /// A terminal command continuing the runtime's own session file with the installation preparation froze,
    /// once Forge no longer owns the session nor writes in its worktree (ADR 0005 exclusive writer).
    fn resume_command(&self, group: &GroupSnapshot) -> Option<String> {
        let (Some(id), Some(workspace)) = (&self.session_id, &self.workspace) else {
            return None;
        };
        // Left over from before Forge closed, it still writes in the worktree.
        if self.process.as_ref().is_some_and(super::process::Process::is_running) {
            return None;
        }
        // A paused group's agents continue in Forge.
        if group.status.is_paused() || self.root != RootState::Exited || !std::path::Path::new(&workspace.path).is_dir()
        {
            return None;
        }
        let shares = |w: &Option<WorkspaceSnapshot>| w.as_ref().is_some_and(|w| w.path == workspace.path);
        let other_owner = group
            .iter_assignments()
            .any(|a| a.id != self.id && !a.root.is_released() && shares(&a.workspace));
        if other_owner || (shares(&group.feature) && !group.status.is_terminal()) {
            return None;
        }
        let native = &group.native;
        let resume = match self.profile.configured.runtime {
            forge_core::AgentRuntime::Pi => native
                .tuple
                .as_ref()
                .map(|pi| format!("{} {} --session", quote(&pi.runtime), quote(&pi.executable)))?,
            forge_core::AgentRuntime::ClaudeCode => {
                let installation = native.claude_code.as_ref()?.installation.as_ref()?;
                format!("{} --resume", quote(&installation.executable))
            }
        };
        Some(format!("cd {} && {resume} {}", quote(&workspace.path), quote(id)))
    }
}
impl GroupSnapshot {
    pub(super) fn iter_assignments(&self) -> impl Iterator<Item = &AssignmentSnapshot> {
        self.assignment.iter().chain(&self.retained_assignments)
    }
    pub(super) fn assignment_by_id(&self, id: &str) -> Option<&AssignmentSnapshot> {
        self.iter_assignments().find(|a| a.id == id)
    }
    pub(super) fn has_unreleased_current_root(&self) -> bool {
        self.iter_assignments().any(|a| !a.root.is_released())
    }
    /// Whether `a` is a command that exited but has yet to be checked and settled, before it routes or asks.
    pub(super) fn settling_command(&self, a: &AssignmentSnapshot) -> bool {
        a.command.is_some()
            && a.root.is_released()
            && !a.settled
            && !a.suspended
            && a.attention.is_empty()
            && self.workflow_instances.iter().any(|w| w.run_id.as_ref() == Some(&a.id))
    }
    pub(super) fn ticket_work_integrated(&self, a: &AssignmentSnapshot) -> bool {
        a.step
            .as_ref()
            .is_none_or(|run| run.part == super::workflow_engine::Part::Ticket)
            && self.integrated.iter().any(|o| o.ticket_ref == a.ticket_ref)
    }
    pub(super) fn assignment_mut(&mut self, id: &str) -> &mut AssignmentSnapshot {
        self.assignment
            .iter_mut()
            .chain(self.retained_assignments.iter_mut())
            .find(|a| a.id == id)
            .expect("installed assignment")
    }
    pub(super) fn add_assignment(&mut self, assignment: AssignmentSnapshot) {
        if self.assignment.is_none() {
            self.assignment = Some(assignment);
        } else {
            self.retained_assignments.push(assignment);
        }
    }
    pub(super) fn view(&self) -> Self {
        Self {
            workflow: self.workflow.clone(),
            workflow_id: self.workflow_id.clone(),
            workflow_name: self.workflow_name.clone(),
            workflow_instances: self.workflow_instances.clone(),
            workflow_lanes: self
                .workflow_instances
                .iter()
                .map(|w| WorkflowLane {
                    part: w.part,
                    ticket_ref: w.ticket_ref.clone(),
                    step: w.step.clone(),
                })
                .collect(),
            source_group_id: self.source_group_id.clone(),
            retained_candidates: Default::default(),
            start_failures: self.start_failures.clone(),
            closed_unexpectedly: self.closed_unexpectedly,
            resume_refused: self.resume_refused.clone(),
            parent_stage_attempted: self.parent_stage_attempted,
            parent_stage_revision: None,
            started_at: self.started_at.clone(),
            ended_at: self.ended_at.clone(),
            idle_since: self.idle_since.clone(),
            integration_slot: self.integration_slot.clone(),
            integrated: self.integrated.clone(),
            finishing_cleanup: self.finishing_cleanup,
            superseded: self.superseded,
            native_cleanup_pending: self.native_cleanup_pending
                || self.iter_assignments().any(|a| a.root == RootState::Uncertain),
            revision: self.revision,
            id: self.id.clone(),
            preparation_id: self.preparation_id.clone(),
            status: self.status.clone(),
            startup_activity: self.startup_activity.clone(),
            scope: self.scope.clone(),
            native: self.native.clone(),
            feature: self.feature.clone(),
            // Only inspecting a run reads its conversation.
            assignment: self.assignment.as_ref().map(|a| a.inspected(0, 0, self)),
            assignments: self
                .iter_assignments()
                .map(|a| AssignmentSummary {
                    pause: a.pause.clone(),
                    id: a.id.clone(),
                    ticket_ref: a.ticket_ref.clone(),
                    label: a.profile.label.clone(),
                    part: a.step.as_ref().map(|run| run.part),
                    outcomes: self.choosable_outcomes(a),
                    waits_for_targets: self.waits_for_targets(a),
                    suspended: a.suspended,
                    activity: a.activity.clone(),
                    root: a.root.clone(),
                    attention: a.attention.clone(),
                })
                .collect(),
            retained_assignments: vec![],
            attention: self.attention.clone(),
            warnings: self.warnings.clone(),
        }
    }
}
impl Orchestration {
    /// Only independently observed immutable commits identify a pass's changes. Never follow a later HEAD.
    pub fn assignment_changes(&self, target: AssignmentTarget) -> Result<AssignmentChanges> {
        let page = self.inspect_assignment(InspectAssignment {
            conversation_only: None,
            target: target.clone(),
            offset: Some(0),
            limit: 1,
        })?;
        let observed = page
            .assignment
            .result
            .as_ref()
            .and_then(|r| r.observed_git.as_ref())
            .ok_or_else(|| CoreError::from_cli("No committed changes yet"))?;
        let repository = self
            .snapshot_for_group(GroupTarget {
                group_id: target.group_id.clone(),
            })?
            .scope
            .starting_point
            .ok_or_else(|| CoreError::from_cli("No repository observed."))?
            .repository;
        let patch = super::git::commit_diff(std::path::Path::new(&repository), &observed.base, &observed.head)
            .map_err(CoreError::from_cli)?;
        Ok(AssignmentChanges {
            group_id: target.group_id,
            assignment_id: target.assignment_id,
            revision: page.revision,
            base: observed.base.clone(),
            head: observed.head.clone(),
            patch,
        })
    }

    pub fn inspect_assignment(&self, request: InspectAssignment) -> Result<AssignmentPage> {
        if !(1..=500).contains(&request.limit) {
            return Err(CoreError::from_cli(
                "Conversation page limit must be between 1 and 500.",
            ));
        }
        let state = self.live.lock().unwrap();
        let group = state
            .group_by_id(&request.target.group_id)
            .ok_or_else(|| CoreError::from_cli("Unknown work group."))?;
        let assignment = group
            .assignment_by_id(&request.target.assignment_id)
            .ok_or_else(|| CoreError::from_cli("Unknown assignment/pass."))?;
        let conversation_only = request.conversation_only == Some(true);
        let messages = || {
            assignment.conversation.iter().filter(|entry| {
                matches!(
                    entry.kind.as_str(),
                    "user" | "submitted_input" | "assistant" | super::workflow_engine::COMMAND_OUTPUT_KIND
                )
            })
        };
        let total = if conversation_only {
            messages().count()
        } else {
            assignment.conversation.len()
        };
        let offset = request.offset.unwrap_or_else(|| total.saturating_sub(request.limit));
        if offset > total {
            return Err(CoreError::from_cli(
                "Conversation offset exceeds the retained conversation.",
            ));
        }
        let page = if conversation_only {
            let mut page = assignment.inspected(0, 0, group);
            page.conversation = messages().skip(offset).take(request.limit).cloned().collect();
            page
        } else {
            assignment.inspected(offset, request.limit, group)
        };
        Ok(AssignmentPage {
            group_id: group.id.clone(),
            revision: group.revision,
            offset,
            total,
            assignment: page,
        })
    }
}

/// POSIX single-quoting for a copyable shell command.
pub(super) fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}
