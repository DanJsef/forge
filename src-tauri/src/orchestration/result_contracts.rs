//! A step report is the agent's outcome and summary; Forge routes on the outcome after observing Git.
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ObservedCandidate {
    pub base: String,
    pub head: String,
    pub reference: String,
    pub path: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct AssignmentResult {
    pub final_prose: Option<String>,
    pub observed_git: Option<ObservedCandidate>,
    pub problems: Vec<String>,
    // The run ended without a valid report: one of `problems` says so.
    pub missing_report: bool,
    // Accepted for routing: a valid report on a run Git observation accepted.
    pub candidate_ready: bool,
}

/// Model-authored `forge_report_result` arguments: one of the step's outcomes and a nonempty summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AssignmentReport {
    pub outcome: String,
    pub summary: String,
}
/// The outcome and summary the operator chose for a step run with Choose outcome, at that input revision. It
/// routes as the run's report, and Additional attempt reads it, without being a native report receipt.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct OperatorChoice {
    pub input_revision: u32,
    pub report: AssignmentReport,
    /// Chosen for one target of a parallel step, not for the whole step.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(skip)]
    pub target_only: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ReportReceipt {
    pub received_valid: bool,
    pub tool_call_id: String,
    pub assignment_id: String,
    pub input_revision: u32,
    #[ts(type = "number")]
    pub work_generation: u64,
    pub report: AssignmentReport,
    pub invalidated: Option<String>,
}
