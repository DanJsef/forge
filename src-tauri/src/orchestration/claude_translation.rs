//! Claude Code agent runtime: translates Claude Code stream-json and control-protocol records to and
//! from the neutral session protocol, and serves Forge's tools over the control channel.
//! Claude Code wire vocabulary must not appear above this boundary.
use super::{
    claude_report_tool,
    runtime_contracts::{ConversationBlock, ToolStatus},
    session_protocol::*,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// `system/init` capabilities the turn protocol relies on; preflight cannot see them.
pub(super) const TURN_CAPABILITIES: [&str; 1] = ["msg_lifecycle_v1"];
/// Names a failed MCP server's source and the fix for it, without the closing punctuation.
pub(super) fn mcp_failure(name: &str, source: Option<&str>, in_worktree: bool) -> String {
    let start = format!(
        "Claude Code MCP server {name} failed to start{}",
        if in_worktree { " in this worktree" } else { "" }
    );
    match source.filter(|s| !s.is_empty()) {
        Some("project") if in_worktree => format!(
            "{start} (source: project .mcp.json). The worktree holds only committed files: if the server needs installed dependencies, add a command step that installs them before the first agent step; otherwise fix or disable it in .mcp.json, then retry"
        ),
        Some("project") => format!("{start} (source: project .mcp.json). Fix or disable it in .mcp.json, then retry"),
        Some(s @ ("user" | "local")) => {
            format!("{start} (source: {s}). Fix or disable it in your {s} Claude Code settings, then retry")
        }
        Some(s) => {
            format!("{start} (source: {s}). Fix or disable it in its {s} configuration in Claude Code, then retry")
        }
        None => format!("{start}. Fix or disable it in Claude Code, then retry"),
    }
}

/// `system/init` capabilities Pause relies on; without them Pause is unavailable but the session runs.
const PAUSE_CAPABILITIES: [&str; 2] = ["interrupt_receipt_v1", "interrupt_cancel_queued_v1"];
const FORGE_TOOL_PREFIX: &str = "mcp__forge__";
const INITIALIZE: &str = "forge-initialize";

#[derive(Default)]
pub(super) struct ClaudeTranslation {
    context: Value,
    /// Claude Code listed Forge's tools, so their description carries the context of that listing.
    tools_listed: bool,
    next: u64,
    /// Result of the `initialize` control request, once answered.
    pub initialized: Option<Result<(), String>>,
    /// Our user messages by uuid, until Claude Code reports them queued or cancelled.
    unacknowledged: BTreeMap<String, String>,
    /// Our user messages not yet completed or cancelled.
    unfinished: BTreeSet<String>,
    /// Our control requests by request id.
    controls: BTreeMap<String, String>,
    queries: VecDeque<String>,
    turn_seen: bool,
    turn_running: bool,
    /// An interrupt cancelling queued input was sent mid-turn; idle waits for that turn's `result`.
    cancelling: bool,
    assistant: Option<Vec<ConversationBlock>>,
    tool_names: BTreeMap<String, String>,
    tool_inputs: BTreeMap<String, Value>,
    /// Reports Forge's own tool accepted, by tool use id.
    reports: BTreeMap<String, Value>,
    /// A reached usage limit was reported; the rate-limit event and the refused turn describe the same limit.
    usage_limit_reported: bool,
    events: VecDeque<SessionEvent>,
}

impl ClaudeTranslation {
    /// The `initialize` control request registering Forge's in-process MCP server.
    pub(super) fn initialize(&self) -> Value {
        json!({"type": "control_request", "request_id": INITIALIZE, "request": {"subtype": "initialize", "sdkMcpServers": ["forge"]}})
    }

    fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn control(&mut self, request: String, body: Value) -> Value {
        let id = format!("forge-{}", self.id());
        self.controls.insert(id.clone(), request);
        json!({"type": "control_request", "request_id": id, "request": body})
    }

    /// Records to write for a command; `CloseInput` and `Kill` belong to the process owner.
    pub(super) fn command(&mut self, command: SessionCommand) -> Result<Vec<Value>, String> {
        Ok(match command {
            SessionCommand::ConfigureReport(context) => self.configure_report(context),
            // A user message starts a turn when idle; mid-turn Claude Code queues it until after the running tool calls.
            SessionCommand::StartTurn { input, text } | SessionCommand::Steer { input, text } => {
                let time = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or_default();
                let uuid = uuid(self.id(), time);
                self.unacknowledged.insert(uuid.clone(), input);
                self.unfinished.insert(uuid.clone());
                vec![
                    json!({"type": "user", "message": {"role": "user", "content": text}, "parent_tool_use_id": null, "session_id": "", "uuid": uuid}),
                ]
            }
            SessionCommand::Interrupt { request } => vec![self.control(request, json!({"subtype": "interrupt"}))],
            SessionCommand::CancelQueued { request } | SessionCommand::InterruptCancellingQueue { request } => {
                self.cancelling |= self.turn_running;
                vec![self.control(request, json!({"subtype": "interrupt", "cancel_queued": true}))]
            }
            SessionCommand::QueryState { request } => {
                self.queries.push_back(request);
                vec![]
            }
            SessionCommand::CloseInput | SessionCommand::Kill => vec![],
        })
    }

    /// A changed context after listing asks Claude Code to list the tools again, as the Agent SDK does
    /// (`mcp_message` carrying `notifications/tools/list_changed`); validation already reads the new context.
    fn configure_report(&mut self, context: Value) -> Vec<Value> {
        let changed = self.tools_listed && self.context != context;
        self.context = context;
        if !changed {
            return vec![];
        }
        let id = format!("forge-tools-changed-{}", self.id());
        vec![
            json!({"type": "control_request", "request_id": id, "request": {"subtype": "mcp_message", "server_name": "forge",
            "message": {"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}}}),
        ]
    }

    /// Next event; with the output drained, a pending state query is answered from what was observed.
    pub(super) fn next_event(&mut self, drained: bool) -> Option<SessionEvent> {
        if let Some(event) = self.events.pop_front() {
            return Some(event);
        }
        if !drained || self.cancelling {
            return None;
        }
        let request = self.queries.pop_front()?;
        let idle = !self.turn_running && self.unfinished.is_empty();
        Some(SessionEvent::Acknowledged(Acknowledgement {
            log: format!("Claude Code state {request}: idle={idle}"),
            request,
            success: Some(true),
            disposition: Disposition::Unsupported,
            idle,
        }))
    }

    /// Translates one output record; returns the replies Forge must write.
    pub(super) fn record(&mut self, record: &Value) -> Result<Vec<Value>, String> {
        let nested = !record["parent_tool_use_id"].is_null();
        match record["type"].as_str().unwrap_or("") {
            "control_response" => self.control_response(&record["response"]),
            "control_request" => return Ok(self.control_request(record)),
            "system" if record["subtype"] == "init" => self.init(record)?,
            "command_lifecycle" => self.lifecycle(record),
            "user" if !nested => self.user(record),
            "stream_event" if !nested => self.stream(&record["event"]),
            "assistant" if !nested => self.assistant_record(record),
            "rate_limit_event" if record["rate_limit_info"]["status"] == "rejected" => {
                self.usage_limit(record["rate_limit_info"]["resetsAt"].as_i64(), String::new());
            }
            "result" => {
                let aborted = record["is_error"] == true;
                if let Some(blocks) = self.assistant.take() {
                    self.events
                        .push_back(assistant_end(blocks, aborted.then_some(MessageStop::Aborted), record));
                }
                self.turn_running = false;
                // Nothing queued survives the cancelling interrupt, though the interrupted command's lifecycle may trail.
                if std::mem::take(&mut self.cancelling) {
                    self.unfinished.clear();
                }
                self.events.push_back(SessionEvent::TurnEnded {
                    aborted,
                    reason: record["terminal_reason"].as_str().map(Into::into),
                });
            }
            // Hooks, status, rate limits and replays of the CLI's own requests carry no session state.
            _ => {}
        }
        Ok(vec![])
    }

    fn control_response(&mut self, response: &Value) {
        let Some(request) = response["request_id"].as_str().and_then(|id| {
            if id == INITIALIZE {
                Some(INITIALIZE.into())
            } else {
                self.controls.remove(id)
            }
        }) else {
            return;
        };
        let success = response["subtype"] == "success";
        if request == INITIALIZE {
            self.initialized = Some(if success && response["response"]["claude_code_version"].is_string() {
                Ok(())
            } else {
                Err("Claude Code rejected Forge's session initialization. Check Claude Code in this worktree, then retry.".into())
            });
            return;
        }
        self.events.push_back(SessionEvent::Acknowledged(Acknowledgement {
            log: format!("Claude Code control {request}: {}", response["subtype"]),
            request,
            success: Some(success),
            disposition: Disposition::Unsupported,
            idle: false,
        }));
    }

    fn control_request(&mut self, record: &Value) -> Vec<Value> {
        let id = record["request_id"].as_str().unwrap_or("").to_owned();
        let request = &record["request"];
        match request["subtype"].as_str() {
            Some("mcp_message") if request["server_name"] == "forge" => {
                self.mcp(&id, &request["message"]).into_iter().collect()
            }
            Some("can_use_tool") => {
                // Every step launches with writer permissions; Git observation, not a tool policy, holds reviewers read-only.
                let decision = json!({"behavior": "allow", "updatedInput": request["input"]});
                vec![
                    json!({"type": "control_response", "response": {"subtype": "success", "request_id": id, "response": decision}}),
                ]
            }
            _ => vec![
                json!({"type": "control_response", "response": {"subtype": "error", "request_id": id, "error": "Forge does not support this control request."}}),
            ],
        }
    }

    fn mcp(&mut self, request: &str, message: &Value) -> Option<Value> {
        let Some(id) = message.get("id").cloned() else {
            return Some(mcp_response(request, json!({"jsonrpc": "2.0", "result": {}})));
        };
        let result = match message["method"].as_str().unwrap_or("") {
            "initialize" => {
                json!({"protocolVersion": message["params"]["protocolVersion"], "capabilities": {"tools": {"listChanged": true}}, "serverInfo": {"name": "forge", "version": env!("CARGO_PKG_VERSION")}})
            }
            "tools/list" => {
                self.tools_listed = true;
                json!({"tools": claude_report_tool::tools(&self.context)})
            }
            "tools/call" => {
                let call = message["params"]["_meta"]["claudecode/toolUseId"]
                    .as_str()
                    .unwrap_or("")
                    .to_owned();
                let arguments = &message["params"]["arguments"];
                match message["params"]["name"].as_str() {
                    Some(REPORT_TOOL) => match claude_report_tool::validate(arguments, &self.context) {
                        Ok(()) => {
                            self.reports.insert(call, arguments.clone());
                            text_result("Report received; acceptance pending", false)
                        }
                        // The listed description may predate the current context, so the rejection restates it.
                        Err(error) => text_result(
                            &format!(
                                "Report rejected: {error}. Correct the arguments and call forge_report_result again in this run. Current host-bound context: {}",
                                self.context
                            ),
                            true,
                        ),
                    },
                    _ => text_result("Unknown Forge tool.", true),
                }
            }
            _ => {
                return Some(mcp_response(
                    request,
                    json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "Method not found"}}),
                ));
            }
        };
        Some(mcp_response(
            request,
            json!({"jsonrpc": "2.0", "id": id, "result": result}),
        ))
    }

    fn init(&mut self, record: &Value) -> Result<(), String> {
        if !self.turn_seen {
            let capabilities = record["capabilities"].as_array().cloned().unwrap_or_default();
            let lacks = |c: &&&str| !capabilities.iter().any(|v| v == **c);
            if let Some(missing) = TURN_CAPABILITIES.iter().find(lacks) {
                return Err(format!(
                    "Claude Code lacks the {missing} turn capability Forge requires. Update Claude Code and retry; no result was accepted."
                ));
            }
            // Preparation checked the project checkout; this worktree may load servers that fail.
            let servers = record["mcp_servers"].as_array().into_iter().flatten();
            if let Some(failed) = servers
                .filter(|s| s["status"] == "failed")
                .find(|s| s["name"].is_string())
            {
                let name = failed["name"].as_str().unwrap_or_default();
                let problem = mcp_failure(name, failed["source"].as_str(), true);
                return Err(format!("{problem}; no result was accepted."));
            }
            if let Some(missing) = PAUSE_CAPABILITIES.iter().find(lacks) {
                self.events.push_back(SessionEvent::PauseUnavailable {
                    reason: format!("Pause is unavailable: this Claude Code installation lacks the {missing} interrupt capability. Update Claude Code to pause agents; Stop still ends the turn and waits for the agent to exit."),
                });
            }
            self.turn_seen = true;
            self.events.push_back(SessionEvent::SessionIdentity {
                session_id: record["session_id"].as_str().unwrap_or("").into(),
            });
        }
        // `system/init` opens every turn.
        self.turn_running = true;
        self.events.push_back(SessionEvent::TurnStarted);
        Ok(())
    }

    fn lifecycle(&mut self, record: &Value) {
        let uuid = record["command_uuid"].as_str().unwrap_or("");
        let state = record["state"].as_str().unwrap_or("");
        if matches!(state, "completed" | "cancelled") {
            self.unfinished.remove(uuid);
        }
        // Unknown uuids (Claude Code's own commands) carry no acknowledgement.
        if matches!(state, "queued" | "started" | "cancelled")
            && let Some(input) = self.unacknowledged.remove(uuid)
        {
            let success = state != "cancelled";
            self.events.push_back(SessionEvent::Acknowledged(Acknowledgement {
                log: format!("Claude Code input {input}: {state}"),
                request: input,
                success: Some(success),
                disposition: if success {
                    Disposition::Started
                } else {
                    Disposition::Unsupported
                },
                idle: false,
            }));
        }
    }

    fn user(&mut self, record: &Value) {
        let content = &record["message"]["content"];
        if record["isReplay"] == true {
            let blocks = match content.as_str() {
                Some(text) => vec![ConversationBlock::Text { text: text.into() }],
                None => content
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|b| b["text"].as_str().map(|t| ConversationBlock::Text { text: t.into() }))
                    .collect(),
            };
            for phase in [MessagePhase::Start, MessagePhase::End] {
                self.events.push_back(SessionEvent::Message(Message {
                    phase,
                    role: MessageRole::User,
                    content: blocks.clone(),
                    stop: None,
                    prose: None,
                    tool: None,
                    log: record["message"].to_string(),
                }));
            }
            return;
        }
        for block in content
            .as_array()
            .into_iter()
            .flatten()
            .filter(|b| b["type"] == "tool_result")
        {
            let call = block["tool_use_id"].as_str().unwrap_or("").to_owned();
            let failed = block["is_error"] == true;
            let output = match &block["content"] {
                Value::String(text) => text.clone(),
                other => other
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|b| match b["text"].as_str() {
                        Some(text) => text.to_owned(),
                        None => format!("[Nontext content: {}]", b["type"].as_str().unwrap_or("unknown")),
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            };
            let tool = ToolActivity {
                name: self.tool_names.remove(&call),
                arguments: self.tool_inputs.remove(&call),
                error: failed.then(|| {
                    output
                        .lines()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("Tool execution failed")
                        .chars()
                        .take(200)
                        .collect()
                }),
                output: Some(output),
                failed,
                log: block.to_string(),
                call: call.clone(),
            };
            // Only a report Forge's own tool accepted in this session carries report authority.
            self.events
                .push_back(match self.reports.remove(&call).filter(|_| !failed) {
                    Some(payload) => SessionEvent::ReportSubmitted { tool, payload },
                    None => SessionEvent::ToolEnded(tool),
                });
        }
    }

    fn stream(&mut self, event: &Value) {
        let index = event["index"].as_u64().and_then(|i| usize::try_from(i).ok());
        let delta = match event["type"].as_str().unwrap_or("") {
            "message_start" => {
                self.assistant = Some(vec![]);
                self.events.push_back(SessionEvent::Message(Message {
                    phase: MessagePhase::Start,
                    role: MessageRole::Assistant,
                    content: vec![],
                    stop: None,
                    prose: None,
                    tool: None,
                    log: event.to_string(),
                }));
                return;
            }
            "message_stop" => {
                if let Some(blocks) = self.assistant.take() {
                    self.events.push_back(assistant_end(blocks, None, event));
                }
                return;
            }
            "content_block_start" => {
                let block = &event["content_block"];
                match block["type"].as_str() {
                    Some("text") => BlockDelta::TextStart,
                    Some("thinking") => BlockDelta::ThinkingStart,
                    Some("tool_use") => BlockDelta::ToolCallStart {
                        id: block["id"].as_str().unwrap_or("").into(),
                        name: tool_name(&block["name"]),
                    },
                    _ => BlockDelta::Other,
                }
            }
            "content_block_delta" => {
                let delta = &event["delta"];
                let text = |name: &str| delta[name].as_str().map(str::to_owned);
                match delta["type"].as_str() {
                    Some("text_delta") => BlockDelta::Text(text("text")),
                    Some("thinking_delta") => BlockDelta::Thinking(text("thinking")),
                    Some("input_json_delta") => BlockDelta::ToolCallArguments(text("partial_json")),
                    _ => return,
                }
            }
            _ => return,
        };
        self.events.push_back(SessionEvent::AssistantDelta { index, delta });
    }

    fn assistant_record(&mut self, record: &Value) {
        let message = &record["message"];
        let blocks: Vec<_> = message["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|block| {
                if block["type"] == "tool_use" {
                    let call = block["id"].as_str().unwrap_or("").to_owned();
                    let name = tool_name(&block["name"]);
                    self.tool_names.insert(call.clone(), name.clone());
                    self.tool_inputs.insert(call.clone(), block["input"].clone());
                    self.events.push_back(SessionEvent::ToolStarted(ToolActivity {
                        call,
                        name: Some(name),
                        arguments: Some(block["input"].clone()),
                        log: block.to_string(),
                        ..Default::default()
                    }));
                }
                content_block(block)
            })
            .collect();
        match &mut self.assistant {
            Some(open) => open.extend(blocks),
            // A synthetic message (for example a model error) arrives without streaming.
            None => {
                if record["api_error"] == "usage_limit_reached" {
                    let message = blocks
                        .iter()
                        .filter_map(|b| match b {
                            ConversationBlock::Text { text } => Some(text.as_str()),
                            _ => None,
                        })
                        .collect();
                    self.usage_limit(
                        record["api_error_params"]["rate_limit_info"]["resetsAt"].as_i64(),
                        message,
                    );
                }
                // Claude Code puts the API error beside the message, not inside it.
                let stop = record.get("error").filter(|e| !e.is_null()).map(|_| MessageStop::Error);
                self.events.push_back(SessionEvent::Message(Message {
                    phase: MessagePhase::Start,
                    role: MessageRole::Assistant,
                    content: vec![],
                    stop: None,
                    prose: None,
                    tool: None,
                    log: message.to_string(),
                }));
                self.events.push_back(assistant_end(blocks, stop, message));
            }
        }
    }

    fn usage_limit(&mut self, resets_at: Option<i64>, message: String) {
        if !std::mem::replace(&mut self.usage_limit_reported, true) {
            self.events.push_back(SessionEvent::UsageLimit { resets_at, message });
        }
    }
}

fn assistant_end(blocks: Vec<ConversationBlock>, stop: Option<MessageStop>, log: &Value) -> SessionEvent {
    let text: String = blocks
        .iter()
        .filter_map(|b| match b {
            ConversationBlock::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    SessionEvent::Message(Message {
        phase: MessagePhase::End,
        role: MessageRole::Assistant,
        content: blocks,
        stop,
        prose: (!text.trim().is_empty()).then_some(text),
        tool: None,
        log: log.to_string(),
    })
}

fn content_block(block: &Value) -> Option<ConversationBlock> {
    Some(match block["type"].as_str()? {
        "text" => ConversationBlock::Text {
            text: block["text"].as_str()?.into(),
        },
        "thinking" => ConversationBlock::Thinking {
            thinking: block["thinking"].as_str()?.into(),
        },
        "tool_use" => ConversationBlock::ToolCall {
            id: block["id"].as_str()?.into(),
            name: tool_name(&block["name"]),
            arguments: block["input"].to_string(),
            status: ToolStatus::Running,
            output: String::new(),
            error: None,
        },
        _ => return None,
    })
}

/// Forge's own tools are named without Claude Code's MCP prefix, as the loop knows them.
fn tool_name(name: &Value) -> String {
    let name = name.as_str().unwrap_or("");
    name.strip_prefix(FORGE_TOOL_PREFIX).unwrap_or(name).into()
}

fn text_result(text: &str, error: bool) -> Value {
    json!({"content": [{"type": "text", "text": text}], "isError": error})
}

fn mcp_response(request: &str, message: Value) -> Value {
    json!({"type": "control_response", "response": {"subtype": "success", "request_id": request, "response": {"mcp_response": message}}})
}

/// A version-4-shaped identifier for user messages; uniqueness within the session is what matters.
pub(super) fn uuid(counter: u64, time: u64) -> String {
    // Time and process tell sessions apart; the counter owns the last field, so messages within one clock tick still differ.
    format!(
        "{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}",
        (time >> 32) as u32,
        (time >> 16) as u16,
        time as u16 & 0xfff,
        std::process::id() as u16 & 0xfff,
        counter & 0xffff_ffff_ffff
    )
}
