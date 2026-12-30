//! One live authorization reruns one step at Needs attention, never a durable retry or action replay.
use super::{Orchestration, runtime_contracts::*};
use forge_core::{CoreError, Result};
use std::sync::atomic::Ordering;

impl Orchestration {
    pub fn authorize_attempt(&self, request: AuthorizeAttempt) -> Result<GroupSnapshot> {
        let operator_head = self.operator_head(&request.target);
        let run_head = self.run_head(&request.target);
        let mut state = self.live.lock().unwrap();
        let shutting_down = state.shutting_down;
        let live = state.current_mut(&request.target.group_id);
        if shutting_down || live.as_ref().is_some_and(|g| g.stop.load(Ordering::SeqCst)) {
            return Err(CoreError::from_cli(
                "Work group is stopping; the step cannot run again.",
            ));
        }
        let group = live
            .map(|g| &mut g.snapshot)
            .filter(|g| {
                matches!(g.status, GroupStatus::Running | GroupStatus::Attention)
                    && g.assignment_by_id(&request.target.assignment_id).is_some()
            })
            .ok_or_else(|| CoreError::from_cli("Stale or ended work group; no restart is available."))?;
        group.authorize_step_attempt(&request, operator_head, run_head)?;
        Ok(state.changed_view(&request.target.group_id))
    }
}
