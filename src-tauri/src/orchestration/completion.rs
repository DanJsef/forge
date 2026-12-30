//! Local code acceptance and individually guarded stage writes, never a cross-system transaction.
use super::{Orchestration, runtime, runtime_contracts::*};
use forge_core::{Stage, UpdateTicket, UpdateTicketInput};

pub(super) struct StageWriteWarning {
    pub message: String,
    pub observed: Option<(Stage, String)>,
}

impl Orchestration {
    pub(super) fn synchronize_done(&self, reference: &str, expected_revision: &str) -> Option<StageWriteWarning> {
        let error = self
            .store
            .update_ticket(UpdateTicket {
                request_key: None,
                reference: reference.into(),
                expected_revision: expected_revision.into(),
                input: UpdateTicketInput {
                    stage: Some(Stage::Done),
                    title: None,
                    description: None,
                    parent_ref: None,
                    label_ids: None,
                },
            })
            .err()?;
        let (observed, discrepancy) = match self.store.get_ticket(reference) {
            Ok(ticket) => (
                format!(
                    "observed stage {:?} at revision {}",
                    ticket.ticket.stage, ticket.ticket.revision
                ),
                Some((ticket.ticket.stage, ticket.ticket.revision)),
            ),
            Err(read_error) => (format!("current stage unknown: {read_error}"), None),
        };
        Some(StageWriteWarning {
            message: format!(
                "Completion warning: stage synchronization failed for {reference}: {error}; {observed}. No retry. Confirmed Git work is unchanged."
            ),
            observed: discrepancy,
        })
    }

    /// Accepts the integrated work: the parent's stage goes to done, then every managed worktree and integrated ticket branch is disposed (ADR 0016).
    // Called with the Git-effects and live control locks held, after every session root is released.
    pub(super) fn complete_group<'a>(
        &'a self,
        mut control: std::sync::MutexGuard<'a, runtime::State>,
        repository: &super::workspaces::Repository,
        feature: &super::workspaces::Workspace,
    ) {
        let shutting_down = control.shutting_down;
        let state = control.group_mut(self.worker_id());
        if state.stop.load(std::sync::atomic::Ordering::SeqCst) || shutting_down {
            return;
        }
        let group = &mut state.snapshot;
        // Retain our last successful revision, rather than re-reading and overwriting unexpected edits.
        let parent = &group.scope.parent.ticket.reference;
        if let Some(warning) = self.synchronize_done(parent, &state.stage_revisions[parent]) {
            group.warnings.push(warning.message);
        }
        let group_id = group.id.clone();
        let feature_ref = parent.clone();
        let mut children = Vec::new();
        for outcome in &group.integrated {
            let Some(workspace) = group
                .assignment_by_id(&outcome.assignment_id)
                .and_then(|a| a.workspace.as_ref())
            else {
                group.warnings.push(format!("Completion warning: cleanup failed for {}: workspace ownership is unknown; retained Git work was not removed.", outcome.ticket_ref));
                continue;
            };
            children.push((
                outcome.ticket_ref.clone(),
                super::workspaces::Workspace::from(workspace),
            ));
        }
        group.status = GroupStatus::Completed;
        group.finishing_cleanup = true;
        for a in group.assignment.iter_mut().chain(group.retained_assignments.iter_mut()) {
            a.input_open = false;
        }
        control.changed(self.worker_id());
        #[cfg(test)]
        let probe = control.workspace_cleanup_probe.clone();
        drop(control);
        #[cfg(test)]
        if let Some(probe) = probe {
            probe();
        }
        let mut warnings = vec![];
        use super::workspaces::DisposalFailure;
        for (ticket, child) in children {
            let branch = child.reference.strip_prefix("refs/heads/").unwrap_or(&child.reference);
            match repository.dispose(&child, Some(branch)) {
                Ok(()) => {}
                Err(DisposalFailure::Worktree(e)) => warnings.push(format!(
                    "Completion warning: cleanup failed for {ticket} ({}): {e}; its branch {branch} was kept.",
                    child.path.display()
                )),
                Err(DisposalFailure::Branch(e)) => warnings.push(format!(
                    "Completion warning: cleanup failed for {ticket}: branch {branch} was not deleted: {e}"
                )),
            }
        }
        if let Err(DisposalFailure::Worktree(e) | DisposalFailure::Branch(e)) = repository.dispose(feature, None) {
            warnings.push(format!(
                "Completion warning: cleanup failed for {feature_ref} feature worktree ({}): {e}",
                feature.path.display()
            ));
        }
        if !warnings.is_empty() {
            let mut state = self.live.lock().unwrap();
            // Worker ownership prevents replacement or dismissal until disposal returns.
            state.group_mut(&group_id).snapshot.warnings.extend(warnings);
            state.changed(&group_id);
        }
    }
}
