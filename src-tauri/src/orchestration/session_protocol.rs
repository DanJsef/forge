//! Runtime-neutral session protocol: the only vocabulary orchestration uses with agents.
//! Each agent runtime translates its own wire protocol beneath `AgentSession`.
use super::runtime_contracts::ConversationBlock;
use serde_json::Value;

pub(super) const REPORT_TOOL: &str = "forge_report_result";
/// `AgentSession::poll` error when output closed before the root exit was observed.
pub(super) const OUTPUT_CLOSED: &str = "Agent output closed; managed root exit is not yet confirmed.";

/// Commands carrying `input` or `request` are answered by an `Acknowledged` event with that ID.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum SessionCommand {
    /// Replace the assignment's report-validation context before further input.
    ConfigureReport(Value),
    /// Start or continue a turn with a user message.
    StartTurn {
        input: String,
        text: String,
    },
    /// Deliver a steering message at the next boundary, or start a turn when idle.
    Steer {
        input: String,
        text: String,
    },
    /// Cancel queued input.
    CancelQueued {
        request: String,
    },
    /// Interrupt the current turn.
    Interrupt {
        request: String,
    },
    /// Interrupt the current turn and cancel queued input, without reporting what was cancelled.
    InterruptCancellingQueue {
        request: String,
    },
    /// Ask for idle/busy state; answered with `Acknowledgement::idle`.
    QueryState {
        request: String,
    },
    CloseInput,
    Kill,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Disposition {
    /// Consumed without starting inference.
    Handled,
    Started,
    Queued,
    /// Missing or unknown; delivery is uncertain.
    Unsupported,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Acknowledgement {
    pub request: String,
    /// `None` when the runtime did not say.
    pub success: Option<bool>,
    pub disposition: Disposition,
    pub idle: bool,
    /// Diagnostic line for Logs.
    pub log: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MessagePhase {
    Start,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MessageRole {
    User,
    Assistant,
    ToolResult,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MessageStop {
    Error,
    Aborted,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Message {
    pub phase: MessagePhase,
    pub role: MessageRole,
    pub content: Vec<ConversationBlock>,
    /// Only on `End`: why a message failed.
    pub stop: Option<MessageStop>,
    /// Only on assistant `End`: final readable prose, never report authority.
    pub prose: Option<String>,
    /// Only on tool-result `End`: the result echo for its tool call.
    pub tool: Option<ToolActivity>,
    /// Diagnostic record for Logs.
    pub log: String,
}

/// Streamed change to the assistant content block at `index` of the active message.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum BlockDelta {
    TextStart,
    Text(Option<String>),
    TextEnd(Option<String>),
    ThinkingStart,
    Thinking(Option<String>),
    ThinkingEnd(Option<String>),
    ToolCallStart { id: String, name: String },
    ToolCallArguments(Option<String>),
    ToolCallEnd(Option<ConversationBlock>),
    Other,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct ToolActivity {
    /// Empty when the runtime omitted it.
    pub call: String,
    pub name: Option<String>,
    pub arguments: Option<Value>,
    /// Rendered result so far, when the runtime supplied one.
    pub output: Option<String>,
    /// First error line, only with `output` from a failed call.
    pub error: Option<String>,
    pub failed: bool,
    /// Diagnostic record for Logs.
    pub log: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum SessionEvent {
    Acknowledged(Acknowledgement),
    /// The runtime reports its session ID; informational, never agent activity.
    SessionIdentity {
        session_id: String,
    },
    /// The installation cannot interrupt with queued-input cancellation, so Pause is unavailable; Stop still works.
    PauseUnavailable {
        reason: String,
    },
    TurnStarted,
    /// A run finished but the turn may still settle.
    RunEnded,
    /// The turn settled; nothing further is running. `reason` is the runtime's terminal reason, when it gives one.
    TurnEnded {
        aborted: bool,
        reason: Option<String>,
    },
    Compaction {
        ended: bool,
    },
    Retry {
        ended: bool,
        failed: bool,
    },
    QueueChanged {
        pending: bool,
        empty: bool,
    },
    Message(Message),
    AssistantDelta {
        index: Option<usize>,
        delta: BlockDelta,
    },
    ToolStarted(ToolActivity),
    ToolUpdated(ToolActivity),
    ToolEnded(ToolActivity),
    /// A report tool call that the runtime translation verified as Forge's own tool.
    ReportSubmitted {
        tool: ToolActivity,
        payload: Value,
    },
    /// The operator's subscription usage limit refused the turn; `resets_at` is epoch seconds when reported.
    /// Forge never waits or retries; the assignment needs operator attention.
    UsageLimit {
        resets_at: Option<i64>,
        message: String,
    },
    /// Informational runtime output; content is withheld from the conversation.
    Informational,
    /// Unsupported interaction or runtime error; needs operator attention.
    Failure {
        label: String,
    },
    /// Anything else the runtime emitted, shown only as activity.
    Notice {
        label: String,
    },
}

impl SessionEvent {
    /// Activity and Logs label, independent of the runtime that emitted the event.
    pub(super) fn label(&self) -> &str {
        match self {
            Self::Acknowledged(_) => "acknowledgement",
            Self::SessionIdentity { .. } => "session_identity",
            Self::PauseUnavailable { .. } => "pause_unavailable",
            Self::TurnStarted => "turn_started",
            Self::RunEnded => "run_ended",
            Self::TurnEnded { .. } => "turn_ended",
            Self::Compaction { ended: false } => "compaction_started",
            Self::Compaction { ended: true } => "compaction_ended",
            Self::Retry { ended: false, .. } => "retry_started",
            Self::Retry { ended: true, .. } => "retry_ended",
            Self::QueueChanged { .. } => "queue_changed",
            Self::Message(Message {
                phase: MessagePhase::Start,
                ..
            }) => "message_started",
            Self::Message(Message {
                phase: MessagePhase::End,
                ..
            }) => "message_ended",
            Self::AssistantDelta { .. } => "assistant_delta",
            Self::ToolStarted(_) => "tool_started",
            Self::ToolUpdated(_) => "tool_updated",
            Self::ToolEnded(_) | Self::ReportSubmitted { .. } => "tool_ended",
            Self::UsageLimit { .. } => "usage_limit",
            Self::Informational => "informational",
            Self::Failure { label } | Self::Notice { label } => label,
        }
    }
}

pub(super) trait AgentSession: Send {
    /// Validate the launched session in its worktree before any input.
    fn initialize(&mut self) -> Result<(), String>;
    fn send(&mut self, command: SessionCommand) -> Result<(), String>;
    fn poll(&mut self) -> Result<Option<SessionEvent>, String>;
    /// The process ID of the session's root, when it has one.
    fn process_id(&self) -> Option<u32> {
        None
    }
    /// Root exit is observed independently of output closing.
    fn root_exited(&mut self) -> Result<bool, String>;
}
