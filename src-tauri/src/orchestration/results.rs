//! Live result transitions: input admission and automatic continuation.
use super::runtime_contracts::*;

impl AssignmentSnapshot {
    pub(super) fn invalidate_candidate(&mut self, reason: &str) {
        super::reporting::invalidate(self, reason);
    }
}

pub(super) const AUTOMATIC_CONTINUATION_LIMIT: usize = 2;

// A step whose live session stays open for input keeps working before the operator is asked.
pub(super) fn automatic_continuation(a: &AssignmentSnapshot, problems: &[String], limit: usize) -> Option<String> {
    // An operator message renews the budget.
    let used = a.steering_messages[a.run_messages_start..]
        .iter()
        .rev()
        .filter(|m| !m.group_resumed)
        .take_while(|m| a.sent_by_forge(m))
        .count();
    let task = "Fix this, finish the step's work in this turn and call forge_report_result again with one outcome and a summary.";
    if a.root != RootState::Owned || used >= limit {
        return None;
    }
    let problems: Vec<_> = problems
        .iter()
        .map(|p| format!("- {}", p.lines().next().unwrap_or(p)))
        .collect();
    Some(format!(
        "Forge automatic continuation {} of {limit}: this result is not ready for handoff.\n{}\n{task} Report needs_attention again only for a blocker a human must resolve, naming exactly what they must do.",
        used + 1,
        problems.join("\n")
    ))
}

impl GroupSnapshot {
    /// Shows that the group needs the operator, unless it is ending or paused: Resume then shows it.
    pub(super) fn raise_attention(&mut self) {
        if !self.status.is_paused() && !matches!(self.status, GroupStatus::Stopping | GroupStatus::Stopped) {
            self.status = GroupStatus::Attention;
        }
    }

    /// Admit one input to a live assignment; the caller queues the returned message for delivery.
    pub(super) fn admit_input(&mut self, assignment_id: &str, origin: MessageOrigin, message: String) -> SendMessage {
        let a = self.assignment_mut(assignment_id);
        let expected_input_revision = a.input_revision;
        a.input_revision += 1;
        a.input = InputState::Submitted;
        a.settled = false;
        let entry = a.push_message(origin, message.clone());
        a.steering_messages.push(SteeringMessage {
            id: a.conversation[entry].id.clone(),
            revision: a.input_revision,
            text: message.clone(),
            state: SteeringState::Admitted,
            consumed: false,
            group_resumed: false,
        });
        super::reporting::invalidate(
            a,
            "New input admitted; a fresh report must follow observed consumption.",
        );
        a.result = None;
        a.attention.clear();
        SendMessage {
            target: AssignmentTarget {
                group_id: self.id.clone(),
                assignment_id: assignment_id.into(),
            },
            expected_input_revision,
            message,
        }
    }
}
