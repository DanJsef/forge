//! Short Git admission/effect/observation, ordered with Stop and dependency dispatch.
use super::{Orchestration, runtime_contracts::*, workspaces};
use std::sync::atomic::Ordering;

/// Who publishes a ticket's candidate: Forge itself (fast-forward or its own clean merge) or the ticket's Merger.
#[derive(Clone, Copy)]
pub(super) enum Publisher<'a> {
    Forge,
    Merger(&'a str),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Publication {
    /// Published, refused at admission, or failed with attention recorded.
    Ended,
    /// Forge's own merge of the tip conflicted: left in progress for a workflow step's Merger, which keeps the
    /// slot.
    Conflicted,
}

impl Orchestration {
    #[expect(clippy::too_many_lines)]
    pub(super) fn publish_integration(
        &self,
        implementer_id: &str,
        publisher: Publisher,
        head: &str,
        repository: &workspaces::Repository,
        feature: &workspaces::Workspace,
        workspace: &workspaces::Workspace,
    ) -> Publication {
        // The assignment whose accepted result is published: the implementer's own when Forge publishes.
        let merger_id = match publisher {
            Publisher::Forge => implementer_id,
            Publisher::Merger(id) => id,
        };
        // Serialize short Git effects with dispatch. Never hold admission across inference.
        let _effects = repository.effects.lock().unwrap();
        #[cfg(test)]
        {
            let probe = self.live.lock().unwrap().publication_probe.clone();
            if let Some(hook) = probe.as_ref().and_then(|p| p.before_admission.as_ref()) {
                hook();
            }
        }
        let mut state = self.live.lock().unwrap();
        let live = &state.groups[self.worker_id()];
        let group = &live.snapshot;
        let merger = group.assignment_by_id(merger_id).unwrap();
        let writer = group.assignment_by_id(implementer_id).unwrap();
        // A merger publishes from its own slot; a fast-forward needs a free slot and the tip it was observed on.
        let slot_owned = group
            .integration_slot
            .as_ref()
            .map_or(matches!(publisher, Publisher::Forge), |s| s.assignment_id == merger_id);
        if !slot_owned
            || group.feature.as_ref().unwrap().commit != feature.commit
            || live.stop.load(Ordering::SeqCst)
            || group.status.is_paused()
            // An ended session's stop no longer guards anything; its settled result does.
            || live.assignment_stops[implementer_id].load(Ordering::SeqCst) && !writer.root.is_released()
            || live.assignment_stops[merger_id].load(Ordering::SeqCst) && !merger.settled
            || !merger.result.as_ref().is_some_and(|r| r.candidate_ready)
            || !merger.settled
            || merger.input != InputState::Accounted
            || !merger.attention.is_empty()
            || !writer.settled
            || writer.input != InputState::Accounted
            || !writer.attention.is_empty()
        {
            return Publication::Ended;
        }
        // A candidate publishing itself while behind the tip first gets Forge's own merge of that tip.
        let behind = matches!(publisher, Publisher::Forge)
            && writer
                .result
                .as_ref()
                .and_then(|r| r.observed_git.as_ref())
                .is_some_and(|g| g.base != feature.commit);
        let successor = group.source_group_id.is_some();
        let ticket_ref = writer.ticket_ref.clone();
        state
            .group_mut(self.worker_id())
            .snapshot
            .integration_slot
            .get_or_insert(IntegrationSlot {
                assignment_id: merger_id.into(),
                ticket_ref: ticket_ref.clone(),
                publishing: false,
            })
            .publishing = true;
        state.changed(self.worker_id());
        #[cfg(test)]
        let probe = state.publication_probe.clone();
        drop(state);
        #[cfg(test)]
        if let Some(hook) = probe.as_ref().and_then(|p| p.admitted.as_ref()) {
            hook();
        }
        let merged;
        let head = if behind {
            merged = match repository.merge_feature_tip(feature, workspace, head, &ticket_ref, successor) {
                Ok(Some(merge)) => merge,
                Ok(None) => return Publication::Conflicted,
                Err(e) => return self.merge_not_verified(implementer_id, e),
            };
            merged.as_str()
        } else {
            head
        };
        #[cfg(test)]
        let publication_measurement = self.measure("git_publication_and_observation", Some(merger_id));
        let response = repository.publish(
            feature,
            workspace,
            head,
            successor,
            #[cfg(test)]
            probe.as_ref().and_then(|p| p.before_ref_update.as_deref()),
        );
        #[cfg(test)]
        let response = if probe.as_ref().is_some_and(|p| p.response_lost) {
            Err("Controlled lost publication response".into())
        } else {
            response
        };
        // Even a failed response is not rollback. Observe both artifacts directly, never replay.
        let observed = repository.verify_published(feature, workspace, head, successor);
        #[cfg(test)]
        drop(publication_measurement);
        let mut state = self.live.lock().unwrap();
        let control = state.group_mut(self.worker_id());
        let group = &mut control.snapshot;
        if observed.is_ok() {
            group.feature = Some(WorkspaceSnapshot {
                reference: feature.reference.clone(),
                path: feature.path.display().to_string(),
                commit: head.into(),
            });
            let ticket_ref = group.assignment_by_id(implementer_id).unwrap().ticket_ref.clone();
            let mut tracking_discrepancy = None;
            if ticket_ref != group.scope.parent.ticket.reference
                && let Some(warning) = self.synchronize_done(&ticket_ref, &control.stage_revisions[&ticket_ref])
            {
                tracking_discrepancy = warning.observed;
                group.warnings.push(warning.message);
            }
            group.integrated.push(IntegratedOutcome {
                tracking_discrepancy,
                ticket_ref,
                assignment_id: merger_id.into(),
                base: feature.commit.clone(),
                head: head.into(),
                no_change: head == feature.commit,
            });
            group.assignment_mut(implementer_id).activity = "outcome integrated".into();
            if let Err(e) = response {
                group.warnings.push(format!(
                    "Publication response failed, but exact Git outcome was directly verified; not replayed: {e}"
                ));
            }
        } else {
            fail(
                group,
                implementer_id,
                "Publication not verified; preserve and inspect retained Git effects. No automatic replay.",
                format!("Publication requires attention. Response: {response:?}; direct observation: {observed:?}"),
            );
        }
        group.integration_slot = None;
        state.changed(self.worker_id());
        drop(state);
        #[cfg(test)]
        if let Some(hook) = probe.as_ref().and_then(|p| p.recorded.as_ref()) {
            hook();
        }
        Publication::Ended
    }

    /// Forge's own merge of the tip into a candidate behind it failed unverified: publication ends.
    fn merge_not_verified(&self, implementer_id: &str, e: String) -> Publication {
        let mut state = self.live.lock().unwrap();
        let group = &mut state.group_mut(self.worker_id()).snapshot;
        fail(
            group,
            implementer_id,
            "Integration merge not verified; preserve and inspect retained Git effects. No automatic replay.",
            format!("Integration merge requires attention: {e}"),
        );
        group.integration_slot = None;
        state.changed(self.worker_id());
        Publication::Ended
    }
}

fn fail(group: &mut GroupSnapshot, implementer_id: &str, reason: &str, attention: String) {
    group.raise_attention();
    let a = group.assignment_mut(implementer_id);
    a.invalidate_candidate(reason);
    a.attention.push(attention);
}
