//! Pi agent runtime: translates Pi RPC records to and from the neutral session protocol.
//! Pi command and event vocabulary must not appear above this boundary.
use super::{
    EffectiveProfile, NativeTuple,
    execution_choices::ExecutionChoices,
    native::{self, NativePi, state_is_idle},
    runtime::LaunchFailure,
    runtime_contracts::{ConversationBlock, ToolStatus},
    session_protocol::*,
};
use serde_json::{Value, json};
use std::sync::{Arc, atomic::AtomicBool};

/// A launched Pi process speaking raw Pi RPC records.
pub(super) trait PiRpcSession: Send {
    /// Pi's own session ID, known once initialized.
    fn session_id(&self) -> Option<&str>;
    fn initialize(&mut self) -> Result<(), String>;
    fn configure_report(&mut self, context: Value) -> Result<(), String>;
    fn send(&mut self, command: Value) -> Result<(), String>;
    fn poll(&mut self) -> Result<Option<Value>, String>;
    fn close_input(&mut self);
    fn kill(&mut self) -> Result<(), String>;
    fn process_id(&self) -> Option<u32> {
        None
    }
    fn root_exited(&mut self) -> Result<bool, String>;
}

pub(super) trait RuntimePi: NativePi + Send + Sync {
    // `session` is the ID of a session to reopen; without one a new session starts.
    // A failed launch identifies whether a startup root spawned; uncertain roots remain owned by this runtime.
    fn launch(
        &self,
        tuple: &NativeTuple,
        worktree: &str,
        group: &str,
        profile: &EffectiveProfile,
        session: Option<&str>,
        stop: Arc<AtomicBool>,
    ) -> Result<Box<dyn PiRpcSession>, LaunchFailure>;
}

/// Pi installation discovery and selection, plus preflight of Pi role profiles.
/// Pi-specific: Claude Code has its own discovery and preflight; `Orchestration` picks per role.
pub(super) trait PiPreflight {
    fn pending_cleanup(&self) -> bool {
        false
    }
    fn has_roots(&self) -> bool {
        self.pending_cleanup()
    }
    /// Whether this work group's managed roots are active or awaiting cleanup; `has_roots` covers every group.
    fn group_has_roots(&self, _group: &str) -> bool {
        self.has_roots()
    }
    fn discover(&self) -> Result<NativeTuple, String>;
    fn runtime_settings(&self) -> Result<super::NativeRuntimeSettings, String>;
    fn select_runtime(&self, selected: Option<super::NativeInstallation>) -> Result<(), String>;
    /// Resolve `effective.configured` in `repository`, filling model, reasoning and problems.
    fn resolve_profile(
        &self,
        tuple: &NativeTuple,
        repository: &str,
        effective: &mut EffectiveProfile,
        stop: Option<&Arc<AtomicBool>>,
    ) -> Result<(), String>;
    fn execution_choices(&self, model: Option<String>) -> Result<ExecutionChoices, String>;
}

/// Pi as an agent runtime: launches Pi roles as neutral sessions. The scripted test double implements it too.
pub(super) trait PiAgentRuntime: PiPreflight + Send + Sync {
    // `session` is the ID of a session to reopen; without one a new session starts.
    // A failed launch identifies whether a startup root spawned; uncertain roots remain owned by this runtime.
    fn launch(
        &self,
        tuple: &NativeTuple,
        worktree: &str,
        group: &str,
        profile: &EffectiveProfile,
        session: Option<&str>,
        stop: Arc<AtomicBool>,
    ) -> Result<Box<dyn AgentSession>, LaunchFailure>;
}

impl<T: NativePi + ?Sized> PiPreflight for T {
    fn pending_cleanup(&self) -> bool {
        NativePi::pending_cleanup(self)
    }
    fn has_roots(&self) -> bool {
        NativePi::has_roots(self)
    }
    fn group_has_roots(&self, group: &str) -> bool {
        NativePi::group_has_roots(self, group)
    }
    fn discover(&self) -> Result<NativeTuple, String> {
        NativePi::discover(self)
    }
    fn runtime_settings(&self) -> Result<super::NativeRuntimeSettings, String> {
        NativePi::runtime_settings(self)
    }
    fn select_runtime(&self, selected: Option<super::NativeInstallation>) -> Result<(), String> {
        NativePi::select_runtime(self, selected)
    }
    fn resolve_profile(
        &self,
        tuple: &NativeTuple,
        repository: &str,
        effective: &mut EffectiveProfile,
        stop: Option<&Arc<AtomicBool>>,
    ) -> Result<(), String> {
        let mut session = self.open(tuple, repository, &effective.configured.clone())?;
        if let Some(stop) = stop {
            session.set_stop(stop.clone());
        }
        let resolved = native::resolve(session.as_mut(), effective);
        let closed = session.close();
        resolved.and(closed)
    }
    fn execution_choices(&self, model: Option<String>) -> Result<ExecutionChoices, String> {
        super::execution_choices::pi_choices(self, model)
    }
}

impl<T: RuntimePi + ?Sized> PiAgentRuntime for T {
    fn launch(
        &self,
        tuple: &NativeTuple,
        worktree: &str,
        group: &str,
        profile: &EffectiveProfile,
        session: Option<&str>,
        stop: Arc<AtomicBool>,
    ) -> Result<Box<dyn AgentSession>, LaunchFailure> {
        RuntimePi::launch(self, tuple, worktree, group, profile, session, stop)
            .map(|rpc| Box::new(PiTranslation::new(rpc)) as Box<dyn AgentSession>)
    }
}

const QUEUE_CLEAR: &str = ":clear-queue";

pub(super) struct PiTranslation {
    rpc: Box<dyn PiRpcSession>,
    /// Session ID read at initialization, until announced.
    unannounced_session: Option<String>,
}

impl PiTranslation {
    pub(super) fn new(rpc: Box<dyn PiRpcSession>) -> Self {
        Self {
            rpc,
            unannounced_session: None,
        }
    }
}

impl AgentSession for PiTranslation {
    fn initialize(&mut self) -> Result<(), String> {
        self.rpc.initialize()?;
        // Pi has no record carrying its session ID; announce the one initialization read.
        self.unannounced_session = self.rpc.session_id().map(str::to_owned);
        Ok(())
    }
    fn send(&mut self, command: SessionCommand) -> Result<(), String> {
        let record = match command {
            SessionCommand::ConfigureReport(context) => return self.rpc.configure_report(context),
            SessionCommand::CloseInput => {
                self.rpc.close_input();
                return Ok(());
            }
            SessionCommand::Kill => return self.rpc.kill(),
            SessionCommand::StartTurn { input, text } => json!({"id":input,"type":"prompt","message":text}),
            // Pi's prompt chooses start versus boundary steering atomically with its own activity.
            SessionCommand::Steer { input, text } => {
                json!({"id":input,"type":"prompt","message":text,"streamingBehavior":"steer"})
            }
            SessionCommand::InterruptCancellingQueue { request } => {
                self.rpc
                    .send(json!({"id":format!("{request}{QUEUE_CLEAR}"),"type":"clear_queue"}))?;
                json!({"id":request,"type":"abort"})
            }
            SessionCommand::CancelQueued { request } => json!({"id":request,"type":"clear_queue"}),
            SessionCommand::Interrupt { request } => json!({"id":request,"type":"abort"}),
            SessionCommand::QueryState { request } => json!({"id":request,"type":"get_state"}),
        };
        self.rpc.send(record)
    }
    fn poll(&mut self) -> Result<Option<SessionEvent>, String> {
        if let Some(session_id) = self.unannounced_session.take() {
            return Ok(Some(SessionEvent::SessionIdentity { session_id }));
        }
        let Some(record) = self.rpc.poll()? else {
            return Ok(None);
        };
        let mut event = translate(&record);
        // Pi clears its queue as a separate command; only a failure surfaces, as the interrupt's.
        if let SessionEvent::Acknowledged(ack) = &mut event
            && let Some(request) = ack.request.strip_suffix(QUEUE_CLEAR)
        {
            if ack.success == Some(true) {
                return self.poll();
            }
            ack.request = request.into();
        }
        Ok(Some(event))
    }
    fn process_id(&self) -> Option<u32> {
        self.rpc.process_id()
    }
    fn root_exited(&mut self) -> Result<bool, String> {
        self.rpc.root_exited()
    }
}

pub(super) fn translate(record: &Value) -> SessionEvent {
    let kind = record["type"].as_str().unwrap_or("");
    match kind {
        "response" => SessionEvent::Acknowledged(acknowledgement(record)),
        "session_info_changed" | "entry_appended" => SessionEvent::Informational,
        _ if super::native_process::informational_ui(record) => SessionEvent::Informational,
        "extension_error" | "extension_ui_request" => SessionEvent::Failure { label: kind.into() },
        "queue_update" => {
            let queue = |name: &str| record[name].as_array().map(Vec::is_empty);
            SessionEvent::QueueChanged {
                pending: queue("steering") == Some(false) || queue("followUp") == Some(false),
                empty: queue("steering") == Some(true) && queue("followUp") == Some(true),
            }
        }
        "agent_start" => SessionEvent::TurnStarted,
        "agent_end" => SessionEvent::RunEnded,
        "agent_settled" => SessionEvent::TurnEnded {
            aborted: record["aborted"] == true,
            reason: None,
        },
        "compaction_start" => SessionEvent::Compaction { ended: false },
        "compaction_end" => SessionEvent::Compaction { ended: true },
        "auto_retry_start" => SessionEvent::Retry {
            ended: false,
            failed: false,
        },
        "auto_retry_end" => SessionEvent::Retry {
            ended: true,
            failed: record["success"] == false,
        },
        "message_start" | "message_end" => SessionEvent::Message(message(record, kind == "message_end")),
        "message_update" => {
            let update = &record["assistantMessageEvent"];
            SessionEvent::AssistantDelta {
                index: update["contentIndex"].as_u64().and_then(|i| usize::try_from(i).ok()),
                delta: delta(update),
            }
        }
        "tool_execution_start" => SessionEvent::ToolStarted(tool_activity(
            record,
            record.get("result").or_else(|| record.get("partialResult")),
        )),
        "tool_execution_update" => SessionEvent::ToolUpdated(tool_activity(
            record,
            record.get("result").or_else(|| record.get("partialResult")),
        )),
        "tool_execution_end" => {
            let tool = tool_activity(record, record.get("result").or_else(|| record.get("partialResult")));
            if record["toolName"] == REPORT_TOOL
                && record["isError"] == false
                && record["forge_report_verified"] == true
            {
                SessionEvent::ReportSubmitted {
                    tool,
                    payload: record["result"]["details"]["forge_report_result"]["payload"].clone(),
                }
            } else {
                SessionEvent::ToolEnded(tool)
            }
        }
        _ => SessionEvent::Notice { label: kind.into() },
    }
}

fn acknowledgement(record: &Value) -> Acknowledgement {
    let id = record["id"].as_str().unwrap_or("");
    let data = &record["data"];
    Acknowledgement {
        request: id.into(),
        success: record["success"].as_bool(),
        disposition: match data["disposition"].as_str() {
            Some("handled") => Disposition::Handled,
            Some("started") => Disposition::Started,
            Some("queued") => Disposition::Queued,
            _ => Disposition::Unsupported,
        },
        idle: state_is_idle(data),
        log: format!(
            "RPC {id}: success={}; disposition={}",
            record["success"], data["disposition"]
        ),
    }
}

fn message(record: &Value, ended: bool) -> Message {
    let message = &record["message"];
    let role = match message["role"].as_str() {
        Some("user") => MessageRole::User,
        Some("assistant") => MessageRole::Assistant,
        Some("toolResult") => MessageRole::ToolResult,
        _ => MessageRole::Other,
    };
    Message {
        phase: if ended { MessagePhase::End } else { MessagePhase::Start },
        role,
        content: message_blocks(message),
        stop: match message["stopReason"].as_str() {
            Some("error") if ended => Some(MessageStop::Error),
            Some("aborted") if ended => Some(MessageStop::Aborted),
            _ => None,
        },
        prose: if ended { assistant_text(record) } else { None },
        tool: (ended && role == MessageRole::ToolResult).then(|| {
            let mut tool = tool_activity(message, Some(message));
            tool.output = Some(json!({"content": message["content"], "details": message.get("details")}).to_string());
            tool
        }),
        log: message.to_string(),
    }
}

fn delta(update: &Value) -> BlockDelta {
    let text = |name: &str| update[name].as_str().map(str::to_owned);
    match update["type"].as_str().unwrap_or("") {
        "text_start" => BlockDelta::TextStart,
        "text_delta" => BlockDelta::Text(text("delta")),
        "text_end" => BlockDelta::TextEnd(text("content")),
        "thinking_start" => BlockDelta::ThinkingStart,
        "thinking_delta" => BlockDelta::Thinking(text("delta")),
        "thinking_end" => BlockDelta::ThinkingEnd(text("content")),
        "toolcall_start" => BlockDelta::ToolCallStart {
            id: update["id"].as_str().unwrap_or("").into(),
            name: update["toolName"].as_str().unwrap_or("").into(),
        },
        "toolcall_delta" => BlockDelta::ToolCallArguments(text("delta")),
        "toolcall_end" => BlockDelta::ToolCallEnd(content_block(&update["toolCall"])),
        _ => BlockDelta::Other,
    }
}

fn tool_activity(record: &Value, result: Option<&Value>) -> ToolActivity {
    let failed = record["isError"].as_bool() == Some(true);
    ToolActivity {
        call: record["toolCallId"].as_str().unwrap_or("").into(),
        name: record["toolName"].as_str().map(str::to_owned),
        arguments: record.get("args").cloned(),
        output: result.map(|result| serde_json::to_string_pretty(result).unwrap_or_default()),
        error: result.filter(|_| failed).map(|result| {
            result["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|block| block["text"].as_str())
                .flat_map(str::lines)
                .find(|line| !line.trim().is_empty())
                .unwrap_or("Tool execution failed")
                .chars()
                .take(200)
                .collect()
        }),
        failed,
        log: record.to_string(),
    }
}

fn content_block(block: &Value) -> Option<ConversationBlock> {
    Some(match block["type"].as_str()? {
        "text" => ConversationBlock::Text {
            text: block["text"].as_str()?.into(),
        },
        "thinking" => ConversationBlock::Thinking {
            thinking: block["thinking"].as_str()?.into(),
        },
        "toolCall" => ConversationBlock::ToolCall {
            id: block["id"].as_str()?.into(),
            name: block["name"].as_str()?.into(),
            arguments: block["arguments"].to_string(),
            status: ToolStatus::Running,
            output: String::new(),
            error: None,
        },
        _ => return None,
    })
}

fn message_blocks(message: &Value) -> Vec<ConversationBlock> {
    if let Some(text) = message["content"].as_str() {
        return vec![ConversationBlock::Text { text: text.into() }];
    }
    message["content"]
        .as_array()
        .map(|blocks| blocks.iter().filter_map(content_block).collect())
        .unwrap_or_default()
}

// Final assistant text is human-readable conversation only, never report authority.
fn assistant_text(record: &Value) -> Option<String> {
    let message = &record["message"];
    if message["role"] != "assistant" {
        return None;
    }
    let mut text = String::new();
    for block in message["content"].as_array()? {
        match block["type"].as_str()? {
            "text" => text.push_str(block["text"].as_str()?),
            "thinking" | "toolCall" => {}
            _ => return None,
        }
    }
    (!text.trim().is_empty()).then_some(text)
}
