use super::{EffectiveProfile, NativePreflight, PrepareScope, ScopePreview, workspaces};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub use forge_core::WorkflowPart;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PrepareLaunch {
    #[serde(skip)]
    #[ts(skip)]
    pub(super) binding: Option<std::sync::Arc<workspaces::RepositoryBinding>>,
    pub scope: PrepareScope,
    pub workspace_parent: String,
    /// The project's workflow the group runs.
    pub workflow_id: String,
}
#[derive(Debug, Clone, Serialize, TS)]
pub struct PreparedLaunch {
    /// The project's workflow when preparation read its settings; a started group keeps this copy.
    #[serde(skip)]
    #[ts(skip)]
    pub(super) workflow: forge_core::Workflow,
    #[serde(skip)]
    #[ts(skip)]
    pub(super) workflow_id: String,
    #[serde(skip)]
    #[ts(skip)]
    pub(super) workflow_name: String,
    pub id: String,
    pub scope: ScopePreview,
    pub native: NativePreflight,
    pub workspace_parent: String,
    pub problems: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct StartGroup {
    pub preparation_id: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct GroupTarget {
    pub group_id: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AssignmentTarget {
    pub group_id: String,
    pub assignment_id: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AuthorizeAttempt {
    pub target: AssignmentTarget,
    pub expected_input_revision: u32,
}
/// Routes a workflow step at Needs attention as if it had reported `outcome`; `note` is forwarded as the summary.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ChooseOutcome {
    pub target: AssignmentTarget,
    pub expected_input_revision: u32,
    pub outcome: String,
    pub note: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PauseAssignment {
    pub target: AssignmentTarget,
    pub expected_input_revision: u32,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SendMessage {
    pub target: AssignmentTarget,
    pub expected_input_revision: u32,
    pub message: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct InspectAssignment {
    pub target: AssignmentTarget,
    // None opens the newest bounded batch; explicit offsets read older retained records.
    pub offset: Option<usize>,
    pub limit: usize,
    // Omitted/false preserves the mixed retained-record paging used by Logs.
    #[serde(default)]
    #[ts(optional)]
    pub conversation_only: Option<bool>,
}
#[derive(Debug, Clone, Serialize, TS)]
pub struct AssignmentPage {
    pub group_id: String,
    pub revision: u32,
    pub offset: usize,
    pub total: usize,
    pub assignment: AssignmentSnapshot,
}
#[derive(Debug, Clone, Serialize, TS)]
pub struct AssignmentChanges {
    pub group_id: String,
    pub assignment_id: String,
    pub revision: u32,
    pub base: String,
    pub head: String,
    pub patch: String,
}
#[derive(Debug, Clone, Serialize, TS)]
pub struct AssignmentSummary {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pause: Option<PauseState>,
    pub id: String,
    pub ticket_ref: String,
    /// The step's label: its name, with the target's for a parallel target.
    pub label: String,
    /// The workflow part a step assignment runs in.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub part: Option<WorkflowPart>,
    /// The step's declared outcomes, which Choose outcome offers; absent for the Merger.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<String>>", optional)]
    pub outcomes: Vec<String>,
    /// A parallel step's target that has its outcome while its step waits for the other targets.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub waits_for_targets: bool,
    /// Pausing the group closed this run's session or ended its command; resuming the group opens or runs it again.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub suspended: bool,
    pub activity: String,
    pub root: RootState,
    pub attention: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum GroupStatus {
    Starting,
    Running,
    Attention,
    Pausing,
    /// Paused by the operator: nothing in it runs until it is resumed or stopped.
    Paused,
    Stopping,
    Stopped,
    Completed,
    Rejected,
}
impl GroupStatus {
    pub(super) fn is_terminal(&self) -> bool {
        matches!(self, Self::Stopped | Self::Rejected | Self::Completed)
    }
    /// Whether it can still be paused: neither paused, on its way there, nor ending.
    pub(super) fn can_pause(&self) -> bool {
        matches!(self, Self::Starting | Self::Running | Self::Attention)
    }
    /// The operator paused the whole group, so nothing new starts in it. Also true while it is still Pausing.
    pub(super) fn is_paused(&self) -> bool {
        matches!(self, Self::Pausing | Self::Paused)
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum RootState {
    Pending,
    Owned,
    Uncertain,
    NoSpawn,
    Exited,
}
impl RootState {
    pub(super) fn is_released(&self) -> bool {
        matches!(self, Self::Exited | Self::NoSpawn)
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum InputState {
    NotSubmitted,
    Submitted,
    Accepted,
    Handled,
    Accounted,
    Uncertain,
    Cleared,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SteeringState {
    Held,
    Admitted,
    Submitted,
    Accepted,
    Handled,
    Rejected,
    Uncertain,
    Cleared,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PauseState {
    Pausing,
    Paused,
    Resuming,
    Uncertain,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SteeringMessage {
    pub id: String,
    pub revision: u32,
    pub text: String,
    pub state: SteeringState,
    pub consumed: bool,
    // Tells the agent its paused group resumed, so it is no automatic continuation.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(skip)]
    pub(super) group_resumed: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct WorkspaceSnapshot {
    pub reference: String,
    pub path: String,
    pub commit: String,
}
impl From<&workspaces::Workspace> for WorkspaceSnapshot {
    fn from(w: &workspaces::Workspace) -> Self {
        Self {
            reference: w.reference.clone(),
            path: w.path.display().to_string(),
            commit: w.commit.clone(),
        }
    }
}
/// Who sent a message to the agent: the operator, or Forge on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum MessageOrigin {
    Operator,
    Forge,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ConversationEntry {
    // Stable within retained assignment history, including partial/final replacements.
    pub id: String,
    pub kind: String,
    // Set at admission for messages to the agent; null for everything the agent or its runtime produced.
    pub origin: Option<MessageOrigin>,
    // Prose-only projection for inspection consumers; non-prose blocks remain ordered below.
    pub text: String,
    pub blocks: Vec<ConversationBlock>,
    // Content completion is not session settlement, report authority or acceptance.
    pub completed: bool,
    // Incomplete content only; never process exit, settlement or report authority.
    pub outcome: Option<ConversationOutcome>,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ConversationOutcome {
    Stopped,
    Interrupted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ToolStatus {
    Running,
    Success,
    Error,
}
/// How a command step run's command ended; breaking the Git rule counts as an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum CommandEnd {
    Success,
    Error,
    Stopped,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ConversationBlock {
    Text {
        text: String,
    },
    Thinking {
        thinking: String,
    },
    ToolCall {
        id: String,
        name: String,
        arguments: String,
        status: ToolStatus,
        output: String,
        error: Option<String>,
    },
}
pub(super) const PAUSED_ATTENTION: &str =
    "Agent paused; work is not accepted. Resume requires the original live conversation.";

impl AssignmentSnapshot {
    pub(super) fn owns_settled_session(&self) -> bool {
        self.root == RootState::Owned && self.settled && self.input == InputState::Accounted
    }

    pub(super) fn steering_accounted(&self) -> bool {
        self.steering_messages
            .iter()
            .all(|message| message.consumed || matches!(message.state, SteeringState::Handled | SteeringState::Cleared))
    }

    pub(super) fn sent_by_forge(&self, message: &SteeringMessage) -> bool {
        self.conversation
            .iter()
            .any(|e| e.id == message.id && e.origin == Some(MessageOrigin::Forge))
    }

    /// Records a message to the agent as it is admitted.
    pub(super) fn push_message(&mut self, origin: MessageOrigin, text: String) -> usize {
        let index = self.push_conversation("submitted_input", text);
        self.conversation[index].origin = Some(origin);
        index
    }

    pub(super) fn push_conversation(&mut self, kind: &str, text: String) -> usize {
        let index = self.conversation.len();
        let blocks = if kind == "submitted_input" {
            vec![ConversationBlock::Text { text: text.clone() }]
        } else {
            vec![]
        };
        self.conversation.push(ConversationEntry {
            id: format!("{}:{index}", self.id),
            kind: kind.into(),
            // The operator's messages are always recorded at admission, so an unrecorded one is not theirs.
            origin: (kind == "user").then_some(MessageOrigin::Forge),
            text,
            blocks,
            completed: true,
            outcome: None,
        });
        index
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct AssignmentSnapshot {
    // The workflow step this assignment runs, on the workflow engine.
    #[serde(skip)]
    #[ts(skip)]
    pub(super) step: Option<super::workflow_engine::StepRun>,
    // The runtime's own session ID, never shown; Forge reopens it only when a paused group resumes.
    #[serde(skip)]
    #[ts(skip)]
    pub(super) session_id: Option<String>,
    // Its agent or command as last started, so that a later launch can tell whether it still runs.
    #[serde(skip)]
    #[ts(skip)]
    pub(super) process: Option<super::process::Process>,
    // Pausing the group closed this run's session or ended its command; Resume opens or runs it again, then clears this.
    #[serde(skip)]
    #[ts(skip)]
    pub(super) suspended: bool,
    // Offered only once Forge released the session and its worktree is still on disk.
    pub resume_command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pause: Option<PauseState>,
    // Why the agent runtime cannot pause this session; Stop still works.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pause_unavailable: Option<String>,
    // A command step run's command line; it takes no messages and its conversation is the command's output.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub command: Option<String>,
    // Absent until that command has ended.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub command_end: Option<CommandEnd>,
    pub id: String,
    pub ticket_ref: String,
    pub workspace: Option<WorkspaceSnapshot>,
    pub profile: EffectiveProfile,
    pub context: String,
    pub result: Option<super::AssignmentResult>,
    pub report_history: Vec<super::ReportReceipt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub operator_choice: Option<super::OperatorChoice>,
    pub integration: Option<MergerSubject>,
    pub activity: String,
    pub input: InputState,
    pub input_revision: u32,
    pub steering_messages: Vec<SteeringMessage>,
    // How many steering messages precede the current run's own; its automatic continuations count from here.
    #[serde(skip)]
    #[ts(skip)]
    pub(super) run_messages_start: usize,
    pub settled: bool,
    pub root: RootState,
    pub input_open: bool,
    pub clear_queue_acknowledged: bool,
    pub abort_acknowledged: bool,
    pub conversation: Vec<ConversationEntry>,
    pub attention: Vec<String>,
    pub warnings: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct MergerSubject {
    pub implementer_id: String,
    pub head: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct IntegrationSlot {
    pub assignment_id: String,
    pub ticket_ref: String,
    pub publishing: bool,
}
/// A workflow in flight on the workflow engine: a ticket's ticket workflow, or the group's preparation or
/// combined workflow under the parent ticket.
#[derive(Debug, Clone, Serialize, TS)]
pub struct WorkflowLane {
    pub part: WorkflowPart,
    pub ticket_ref: String,
    /// The step to run or running; null once the workflow reached done.
    pub step: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct IntegratedOutcome {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(skip)]
    pub(super) tracking_discrepancy: Option<(forge_core::Stage, String)>,
    pub ticket_ref: String,
    pub assignment_id: String,
    pub base: String,
    pub head: String,
    pub no_change: bool,
}
impl IntegratedOutcome {
    pub(super) fn stage_accounted_for(&self, ticket: &forge_core::TicketDetails) -> bool {
        ticket.ticket.stage == forge_core::Stage::Done
            || self
                .tracking_discrepancy
                .as_ref()
                .is_some_and(|(stage, revision)| stage == &ticket.ticket.stage && revision == &ticket.ticket.revision)
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct GroupSnapshot {
    // The workflow frozen at Start; later settings edits never reach a started group.
    #[serde(skip)]
    #[ts(skip)]
    pub(super) workflow: forge_core::Workflow,
    pub workflow_id: String,
    /// The workflow's name when the group started.
    pub workflow_name: String,
    #[serde(skip)]
    #[ts(skip)]
    pub(super) workflow_instances: Vec<super::workflow_engine::WorkflowInstance>,
    // Read-only projection of `workflow_instances`, populated by view().
    #[serde(skip_deserializing)]
    pub workflow_lanes: Vec<WorkflowLane>,
    pub source_group_id: Option<String>,
    #[serde(skip)]
    #[ts(skip)]
    pub(super) parent_stage_attempted: bool,
    #[serde(skip)]
    #[ts(skip)]
    pub(super) parent_stage_revision: Option<String>,
    #[serde(skip)]
    #[ts(skip)]
    pub(super) retained_candidates: std::collections::BTreeMap<String, super::retained_work::RetainedCandidate>,
    pub started_at: String,
    /// Set when the status first becomes terminal; cleared when retained work continues.
    pub ended_at: Option<String>,
    /// Since when the group is an idle work group; null while anything in it works.
    pub idle_since: Option<String>,
    pub integration_slot: Option<IntegrationSlot>,
    pub integrated: Vec<IntegratedOutcome>,
    // Managed roots with unconfirmed exit, not descendant cleanup warnings.
    pub native_cleanup_pending: bool,
    pub finishing_cleanup: bool,
    /// A later group of its ticket took over from this ended one, which stays as a read-only result.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub superseded: bool,
    pub revision: u32,
    pub id: String,
    pub preparation_id: String,
    pub status: GroupStatus,
    pub startup_activity: String,
    pub scope: ScopePreview,
    pub native: NativePreflight,
    pub feature: Option<WorkspaceSnapshot>,
    pub assignment: Option<AssignmentSnapshot>,
    // Likewise a projection of the runs.
    #[serde(skip_deserializing)]
    pub assignments: Vec<AssignmentSummary>,
    #[serde(skip)]
    #[ts(skip)]
    pub(super) retained_assignments: Vec<AssignmentSnapshot>,
    pub attention: Vec<String>,
    /// Why the last Resume was refused; the group stays paused and needs attention until it resumes or is stopped.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<String>>", optional)]
    pub resume_refused: Vec<String>,
    /// Forge ended without closing normally while the group was live, so it came back stopped from its last save.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub closed_unexpectedly: bool,
    /// Each ticket's start failure once Forge stopped retrying it; cleared when the group is continued.
    pub start_failures: std::collections::BTreeMap<String, String>,
    pub warnings: Vec<String>,
}
