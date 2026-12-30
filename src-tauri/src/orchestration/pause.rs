//! Live conversation continuation never creates or replaces a managed session.
use super::{Orchestration, runtime::State, runtime_contracts::*};
use forge_core::{CoreError, Result};
use std::sync::atomic::Ordering;

fn error(message: &str) -> CoreError {
    CoreError::from_cli(message)
}

fn continuable_assignment<'a>(state: &'a mut State, target: &AssignmentTarget) -> Result<&'a mut AssignmentSnapshot> {
    let id = &target.assignment_id;
    let shutting_down = state.shutting_down;
    let live = state.current_mut(&target.group_id);
    if shutting_down
        || live.as_ref().is_none_or(|g| {
            g.stop.load(Ordering::SeqCst) || g.assignment_stops.get(id).is_none_or(|s| s.load(Ordering::SeqCst))
        })
    {
        return Err(error("Session disposal has begun; continuation is unavailable."));
    }
    let group = &mut live.unwrap().snapshot;
    let a = group.assignment_by_id(id).ok_or_else(|| error("Stale assignment."))?;
    if !matches!(group.status, GroupStatus::Running | GroupStatus::Attention)
        || a.root != RootState::Owned
        || a.workspace.is_none()
        || group.ticket_work_integrated(a)
        || a.result.is_some() && a.pause != Some(PauseState::Paused)
        || a.input == InputState::Uncertain
    {
        return Err(error(
            "Conversation continuation is unavailable for ended, historical, completed or uncertain work. No fresh session will be started.",
        ));
    }
    let path = &a.workspace.as_ref().unwrap().path;
    if group.iter_assignments().any(|other| {
        other.id != a.id
            && !other.root.is_released()
            && other.workspace.as_ref().is_some_and(|w| w.path == *path)
            && !(other.owns_settled_session() && other.pause.is_none())
            && !parallel_targets(a, other)
    }) {
        return Err(error(
            "Another assignment owns this worktree. Continuation is unavailable until ownership is reconciled.",
        ));
    }
    if group.integration_slot.as_ref().is_some_and(|slot| {
        slot.assignment_id != a.id && slot.ticket_ref == a.ticket_ref || slot.assignment_id == a.id && slot.publishing
    }) {
        return Err(error("Integration ownership prevents continuation."));
    }
    Ok(group.assignment_mut(id))
}

/// Targets of one parallel Reviewer run share its worktree.
fn parallel_targets(a: &AssignmentSnapshot, other: &AssignmentSnapshot) -> bool {
    match (&a.step, &other.step) {
        (Some(x), Some(y)) => {
            x.target.is_some() && y.target.is_some() && (x.part, &x.step, x.run) == (y.part, &y.step, y.run)
        }
        _ => false,
    }
}

impl Orchestration {
    pub fn pause_assignment(&self, request: PauseAssignment) -> Result<GroupSnapshot> {
        let mut state = self.live.lock().unwrap();
        let a = continuable_assignment(&mut state, &request.target)?;
        if let Some(reason) = &a.pause_unavailable {
            return Err(error(reason));
        }
        if a.input_revision != request.expected_input_revision
            || a.pause.is_some()
            || a.input_revision == 0 && a.input == InputState::Submitted
        {
            return Err(error("Pause is stale or input admission is unresolved."));
        }
        a.pause = Some(PauseState::Pausing);
        a.input_revision += 1;
        a.input_open = false;
        a.settled = false;
        a.activity = "pausing".into();
        a.clear_queue_acknowledged = false;
        a.abort_acknowledged = false;
        super::reporting::invalidate(
            a,
            "Agent pause invalidated prior evidence; fresh checks and a new report are required after continuation.",
        );
        Ok(state.changed_view(&request.target.group_id))
    }

    pub fn resume_assignment(&self, request: SendMessage) -> Result<GroupSnapshot> {
        let mut state = self.live.lock().unwrap();
        let a = continuable_assignment(&mut state, &request.target)?;
        if a.pause != Some(PauseState::Paused) || a.input_revision != request.expected_input_revision {
            return Err(error(
                "Resume is stale or authoritative idle/held input is unconfirmed.",
            ));
        }
        a.input_revision += 1;
        if !request.message.trim().is_empty() {
            let entry = a.push_message(MessageOrigin::Operator, request.message.clone());
            a.steering_messages.push(SteeringMessage {
                id: a.conversation[entry].id.clone(),
                revision: a.input_revision,
                text: request.message,
                state: SteeringState::Held,
                consumed: false,
                group_resumed: false,
            });
        }
        a.result = None;
        a.pause = Some(PauseState::Resuming);
        a.input = InputState::Submitted;
        a.activity = "resuming".into();
        a.attention.retain(|message| message != PAUSED_ATTENTION);
        Ok(state.changed_view(&request.target.group_id))
    }
}
