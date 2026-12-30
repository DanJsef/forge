//! Whether a live group is an idle work group (GLOSSARY): it needs attention, and nothing in it works or could start
//! by itself. Read from the state the engine acts on, since Needs attention also shows while other agents work.
use super::*;

impl runtime::Group {
    pub(in crate::orchestration) fn is_idle(&self) -> bool {
        self.snapshot.status == GroupStatus::Attention
            && !self.snapshot.native_cleanup_pending
            // Without its worker, as after a failed feature workspace, nothing in the group can work.
            && (self.worker_finished || !self.is_working())
    }

    /// Whether every process has exited and what it did is recorded.
    pub(in crate::orchestration) fn is_at_rest(&self) -> bool {
        let group = &self.snapshot;
        !group.has_unreleased_current_root() && !group.iter_assignments().any(|a| self.run_works(a))
    }

    fn is_working(&self) -> bool {
        let group = &self.snapshot;
        // The worker is still preparing the feature worktree.
        group.feature.is_none()
            || group.integration_slot.as_ref().is_some_and(|slot| slot.publishing)
            || group
                .iter_assignments()
                .any(|a| self.run_works(a) || group.ready_integration(&a.id).is_some())
            || self.can_start_step()
    }

    /// Whether the run's agent or command works, starts, or has yet to be seen exiting.
    fn run_works(&self, a: &AssignmentSnapshot) -> bool {
        let group = &self.snapshot;
        match a.root {
            RootState::Pending | RootState::Uncertain => true,
            RootState::Owned if a.pause == Some(PauseState::Paused) => false,
            // A settled session waits for input, unless Forge is about to release it.
            RootState::Owned => {
                a.pause.is_some()
                    || !a.owns_settled_session()
                    || self.assignment_stops[&a.id].load(Ordering::SeqCst)
                    || group.step_session_ended(&a.id)
                    || group.ticket_work_integrated(a)
            }
            RootState::Exited | RootState::NoSpawn => group.settling_command(a),
        }
    }

    /// Whether the engine loop has a step, ticket, group-level part or completion to start.
    fn can_start_step(&self) -> bool {
        let group = &self.snapshot;
        let unstarted = |part| !part_done(group, part) && !group.workflow_instances.iter().any(|w| w.part == part);
        group
            .workflow_instances
            .iter()
            .any(|w| w.step.is_some() && w.run_id.is_none() || !group.targets_to_rerun(w).is_empty())
            || unstarted(Part::Preparation)
            || part_done(group, Part::Preparation)
                && group
                    .scope
                    .included
                    .iter()
                    .any(|t| self.can_start_ticket(&t.ticket.reference))
            || all_integrated(group)
                && (unstarted(Part::Combined)
                    // Completion then waits only for the operator to repair the feature worktree.
                    || part_done(group, Part::Combined)
                        && !group.attention.iter().any(|m| m.starts_with(FEATURE_DIFFERS)))
    }

    /// Whether the ticket's workflow has not started and its included prerequisites have integrated.
    pub(super) fn can_start_ticket(&self, reference: &String) -> bool {
        let group = &self.snapshot;
        let integrated = |r: &str| group.integrated.iter().any(|o| o.ticket_ref == r);
        !self.blocked_tickets.contains(reference)
            && !integrated(reference)
            && group.instance(Part::Ticket, reference).is_none()
            && !group
                .scope
                .prerequisites
                .iter()
                .any(|p| !p.external && p.dependent_refs.contains(reference) && !integrated(&p.ticket.ticket.reference))
    }
}
