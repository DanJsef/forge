//! One native reporting channel. Receipt is separate from settlement and Git acceptance.
use super::{result_contracts::*, runtime_contracts::*};
use serde_json::Value;

impl super::Orchestration {
    /// The context both runtimes serve `forge_report_result` from: the assignment's step outcomes.
    pub(super) fn report_context(&self, id: &str) -> Value {
        let state = self.live.lock().unwrap();
        let group = &state.groups[self.worker_id()].snapshot;
        let run = group.assignment_by_id(id).unwrap().step.as_ref().unwrap();
        super::workflow_engine::report_context(group, run)
    }
}

pub(super) fn record_receipt(group: &mut GroupSnapshot, receipt: ReportReceipt) {
    group
        .assignment_mut(&receipt.assignment_id)
        .report_history
        .push(receipt);
}

pub(super) fn invalidate(a: &mut AssignmentSnapshot, reason: &str) {
    for receipt in &mut a.report_history {
        if receipt.invalidated.is_none() {
            receipt.invalidated = Some(reason.into());
        }
    }
    if let Some(result) = &mut a.result {
        result.candidate_ready = false;
        if !result.problems.iter().any(|problem| problem == reason) {
            result.problems.push(reason.into());
        }
    }
}

pub(super) fn parse(value: Value, a: &AssignmentSnapshot, group: &GroupSnapshot) -> Result<AssignmentReport, String> {
    super::workflow_engine::parse_report(value, group, a.step.as_ref().unwrap())
}
