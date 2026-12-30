use super::runtime_contracts::{AssignmentSnapshot, ConversationBlock, ConversationOutcome, ToolStatus};
use super::session_protocol::*;
use serde_json::Value;

// Streamed updates are delta-only; a block index identifies blocks within a message lifecycle.
#[derive(Default)]
pub(super) struct ConversationProjection {
    active: Option<usize>,
    observed_input: Option<u32>,
}
impl ConversationProjection {
    /// For a reopened session, whose earlier messages are already recorded.
    pub(super) fn reopened(assignment: &AssignmentSnapshot) -> Self {
        Self {
            active: None,
            observed_input: assignment
                .steering_messages
                .iter()
                .filter(|m| m.consumed)
                .map(|m| m.revision)
                .max(),
        }
    }
    pub(super) fn interrupt(&mut self, assignment: &mut AssignmentSnapshot, outcome: ConversationOutcome) {
        if let Some(entry) = self.active.and_then(|i| assignment.conversation.get_mut(i))
            && entry.kind == "assistant"
            && !entry.completed
            && entry.outcome.is_none()
        {
            entry.outcome = Some(outcome);
        }
    }
    pub(super) fn observe(
        &mut self,
        assignment: &mut AssignmentSnapshot,
        event: &SessionEvent,
        submitted: &str,
        input_revision: u32,
        operator_stopped: bool,
    ) {
        let kind = event.label();
        match event {
            SessionEvent::Message(message) => {
                self.message(assignment, message, kind, submitted, input_revision, operator_stopped)
            }
            SessionEvent::AssistantDelta { index, delta } => self.delta(assignment, *index, delta),
            // Runtimes repeat the output so far in every update, so only the tool block keeps the newest.
            SessionEvent::ToolUpdated(tool) => self.tool_activity(assignment, tool, false, false),
            SessionEvent::ToolStarted(tool) => {
                self.tool_activity(assignment, tool, false, false);
                assignment.push_conversation(kind, tool.log.clone());
            }
            SessionEvent::ToolEnded(tool) | SessionEvent::ReportSubmitted { tool, .. } => {
                self.tool_activity(assignment, tool, true, false);
                assignment.push_conversation(kind, tool.log.clone());
            }
            SessionEvent::TurnEnded {
                reason: Some(reason), ..
            } => {
                assignment.push_conversation(kind, format!("{kind}: {reason}"));
            }
            SessionEvent::TurnStarted
            | SessionEvent::RunEnded
            | SessionEvent::TurnEnded { .. }
            | SessionEvent::Compaction { .. }
            | SessionEvent::Retry { .. } => {
                assignment.push_conversation(kind, kind.into());
            }
            _ => {}
        }
    }
    fn message(
        &mut self,
        assignment: &mut AssignmentSnapshot,
        message: &Message,
        kind: &str,
        submitted: &str,
        input_revision: u32,
        operator_stopped: bool,
    ) {
        let start = message.phase == MessagePhase::Start;
        if start {
            assignment.push_conversation(kind, kind.into());
        }
        let role = match message.role {
            MessageRole::User => "user",
            MessageRole::Assistant => "assistant",
            _ => {
                if let Some(tool) = &message.tool {
                    self.tool_activity(assignment, tool, true, true);
                }
                // Tool results and other non-prose messages remain available in Logs.
                assignment.push_conversation(kind, message.log.clone());
                return;
            }
        };
        let mut blocks = message.content.clone();
        preserve_tool_activity(&assignment.conversation, &mut blocks);
        let text = block_text(&blocks);
        if start {
            self.active = None;
        }
        let index = self
            .active
            .take()
            .filter(|i| {
                assignment.conversation[*i].kind == role
                    || role == "user" && assignment.conversation[*i].kind == "submitted_input"
            })
            .or_else(|| {
                if role == "user"
                    && let Some(message) = assignment
                        .steering_messages
                        .iter()
                        .find(|m| m.text == text && m.revision > self.observed_input.unwrap_or(0) && m.consumed)
                {
                    self.observed_input = Some(message.revision);
                    return assignment.conversation.iter().position(|entry| entry.id == message.id);
                }
                if role == "user"
                    && input_revision == 0
                    && text == submitted
                    && self.observed_input != Some(input_revision)
                {
                    self.observed_input = Some(input_revision);
                    // The instructions come first; an operator message may already be admitted after them.
                    assignment.conversation.iter().position(|e| e.kind == "submitted_input")
                } else {
                    None
                }
            })
            .unwrap_or_else(|| assignment.push_conversation(role, String::new()));
        let entry = &mut assignment.conversation[index];
        let failed = message.stop.is_some();
        // Failed final snapshots may omit output already observed while streaming.
        if !failed || entry.blocks.is_empty() {
            entry.blocks = blocks;
            entry.text = text;
        }
        entry.completed = !start && !failed;
        entry.outcome = failed.then_some(if message.stop == Some(MessageStop::Aborted) && operator_stopped {
            ConversationOutcome::Stopped
        } else {
            ConversationOutcome::Interrupted
        });
        if !entry.completed {
            self.active = Some(index);
        }
    }
    fn delta(&mut self, assignment: &mut AssignmentSnapshot, index: Option<usize>, delta: &BlockDelta) {
        let Some(entry) = self
            .active
            .and_then(|i| assignment.conversation.get_mut(i))
            .filter(|e| e.kind == "assistant" && e.outcome.is_none())
        else {
            return;
        };
        let Some(index) = index else {
            return;
        };
        // Valid blocks arrive in order; never allocate from an untrusted arbitrary index.
        if index > entry.blocks.len() {
            return;
        }
        if index == entry.blocks.len() {
            let block = match delta {
                BlockDelta::TextStart | BlockDelta::Text(_) => ConversationBlock::Text { text: String::new() },
                BlockDelta::ThinkingStart | BlockDelta::Thinking(_) => ConversationBlock::Thinking {
                    thinking: String::new(),
                },
                BlockDelta::ToolCallStart { id, name } => ConversationBlock::ToolCall {
                    id: id.clone(),
                    name: name.clone(),
                    arguments: String::new(),
                    status: ToolStatus::Running,
                    output: String::new(),
                    error: None,
                },
                _ => return,
            };
            entry.blocks.push(block);
        }
        match (&mut entry.blocks[index], delta) {
            (ConversationBlock::Text { text }, BlockDelta::Text(Some(delta))) => text.push_str(delta),
            (ConversationBlock::Text { text }, BlockDelta::TextEnd(Some(content))) => *text = content.clone(),
            (ConversationBlock::Thinking { thinking }, BlockDelta::Thinking(Some(delta))) => thinking.push_str(delta),
            (ConversationBlock::Thinking { thinking }, BlockDelta::ThinkingEnd(Some(content))) => {
                *thinking = content.clone()
            }
            (ConversationBlock::ToolCall { arguments, .. }, BlockDelta::ToolCallArguments(Some(delta))) => {
                arguments.push_str(delta)
            }
            (block @ ConversationBlock::ToolCall { .. }, BlockDelta::ToolCallEnd(Some(final_block))) => {
                let mut final_block = final_block.clone();
                preserve_block_activity(block, &mut final_block);
                *block = final_block;
            }
            _ => {}
        }
        entry.text = block_text(&entry.blocks);
    }
    fn tool_activity(
        &mut self,
        assignment: &mut AssignmentSnapshot,
        tool: &ToolActivity,
        ended: bool,
        result_echo: bool,
    ) {
        if tool.call.is_empty() {
            return;
        }
        let call_id = tool.call.as_str();
        let position = assignment.conversation.iter().enumerate().find_map(|(i, entry)| {
            entry
                .blocks
                .iter()
                .position(|b| matches!(b, ConversationBlock::ToolCall { id, .. } if id == call_id))
                .map(|j| (i, j))
        });
        let (i, j) = position.unwrap_or_else(|| {
            let i = assignment.push_conversation("assistant", String::new());
            assignment.conversation[i].blocks.push(ConversationBlock::ToolCall {
                id: call_id.into(),
                name: tool.name.clone().unwrap_or_else(|| "Tool".into()),
                arguments: tool.arguments.as_ref().map(Value::to_string).unwrap_or_default(),
                status: ToolStatus::Running,
                output: String::new(),
                error: None,
            });
            (i, 0)
        });
        let ConversationBlock::ToolCall {
            name,
            arguments,
            status,
            output,
            error,
            ..
        } = &mut assignment.conversation[i].blocks[j]
        else {
            return;
        };
        if let Some(tool_name) = &tool.name {
            *name = tool_name.clone();
        }
        if let Some(args) = &tool.arguments {
            *arguments = args.to_string();
        }
        // Execution completion retains richer details than the subsequent tool-result echo.
        if result_echo && *status != ToolStatus::Running && !output.is_empty() {
            return;
        }
        if let Some(result) = &tool.output {
            *output = result.clone();
            if let Some(failure) = &tool.error {
                *error = Some(failure.clone());
            }
        }
        if ended {
            *status = if tool.failed {
                ToolStatus::Error
            } else {
                ToolStatus::Success
            };
        }
    }
}
fn block_text(blocks: &[ConversationBlock]) -> String {
    blocks
        .iter()
        .filter_map(|b| match b {
            ConversationBlock::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn preserve_tool_activity(entries: &[super::runtime_contracts::ConversationEntry], blocks: &mut [ConversationBlock]) {
    for block in blocks {
        if let ConversationBlock::ToolCall { id, .. } = block
            && let Some(previous) = entries
                .iter()
                .flat_map(|e| &e.blocks)
                .find(|b| matches!(b, ConversationBlock::ToolCall { id: old, .. } if old == id))
        {
            preserve_block_activity(previous, block);
        }
    }
}
fn preserve_block_activity(previous: &ConversationBlock, block: &mut ConversationBlock) {
    if let (
        ConversationBlock::ToolCall {
            id: old_id,
            status: old_status,
            output: old_output,
            error: old_error,
            ..
        },
        ConversationBlock::ToolCall {
            id,
            status,
            output,
            error,
            ..
        },
    ) = (previous, block)
        && old_id == id
    {
        *status = old_status.clone();
        *output = old_output.clone();
        *error = old_error.clone();
    }
}
