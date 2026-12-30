use super::super::scripted_session::{Script, ScriptedWire, events};
use super::super::session_protocol::*;
use super::neutral::NeutralFixture;
use super::support::{Prompt, prompt};
use super::*;

fn text(text: &str) -> ConversationBlock {
    ConversationBlock::Text { text: text.into() }
}
fn msg(phase: MessagePhase, role: MessageRole, content: Vec<ConversationBlock>, stop: Option<MessageStop>) -> Message {
    Message {
        phase,
        role,
        content,
        stop,
        prose: None,
        tool: None,
        log: "scripted message".into(),
    }
}
fn message(
    phase: MessagePhase,
    role: MessageRole,
    content: Vec<ConversationBlock>,
    stop: Option<MessageStop>,
) -> SessionEvent {
    SessionEvent::Message(msg(phase, role, content, stop))
}
fn assistant_start() -> SessionEvent {
    message(MessagePhase::Start, MessageRole::Assistant, vec![], None)
}
fn delta(index: usize, delta: BlockDelta) -> SessionEvent {
    SessionEvent::AssistantDelta {
        index: Some(index),
        delta,
    }
}
fn tool_call(id: &str, path: &str) -> ConversationBlock {
    ConversationBlock::ToolCall {
        id: id.into(),
        name: "read".into(),
        arguments: json!({"path":path}).to_string(),
        status: ToolStatus::Running,
        output: String::new(),
        error: None,
    }
}
/// Tool activity for `read`, rendering `result` as the runtime's output; `error` marks a failed call.
fn read(call: &str, result: Option<Value>, error: Option<&str>) -> ToolActivity {
    let output = result.map(|r| serde_json::to_string_pretty(&r).unwrap());
    ToolActivity {
        call: call.into(),
        name: Some("read".into()),
        output,
        error: error.map(str::to_owned),
        failed: error.is_some(),
        log: format!("scripted tool {call}"),
        ..Default::default()
    }
}

fn running() -> (NeutralFixture, ScriptedWire, GroupSnapshot, Prompt) {
    let f = NeutralFixture::new();
    let agent = f.agents.wire(None);
    let group = f.start();
    let p = prompt(&agent);
    (f, agent, group, p)
}
fn target(f: &NeutralFixture, group: &GroupSnapshot) -> AssignmentTarget {
    AssignmentTarget {
        group_id: group.id.clone(),
        assignment_id: f.runtime.snapshot().unwrap().assignment.unwrap().id,
    }
}
fn page(f: &NeutralFixture, target: &AssignmentTarget) -> AssignmentPage {
    f.runtime
        .inspect_assignment(InspectAssignment {
            conversation_only: None,
            target: target.clone(),
            offset: Some(0),
            limit: 50,
        })
        .unwrap()
}
fn stop_and_exit(f: &NeutralFixture, agent: &ScriptedWire, target: &AssignmentTarget) {
    f.runtime
        .stop_group(GroupTarget {
            group_id: target.group_id.clone(),
        })
        .unwrap();
    agent.exit();
    f.until(|s| s.status == GroupStatus::Stopped);
}

#[test]
#[expect(clippy::too_many_lines)]
fn conversation_pages_are_bounded_revisioned_and_retained_after_root_release() {
    let (f, agent, group, _) = running();
    for index in 0..125 {
        agent.emit(events::assistant(&format!("entry {index}")));
    }
    // A final marker establishes that the real observation loop consumed the whole burst.
    agent.emit(SessionEvent::ToolStarted(read("last", None, None)));
    let snapshot = f.until(|s| s.assignment.as_ref().is_some_and(|a| a.activity == "tool_started"));
    let target = AssignmentTarget {
        group_id: group.id.clone(),
        assignment_id: snapshot.assignment.as_ref().unwrap().id.clone(),
    };
    let page = f
        .runtime
        .inspect_assignment(InspectAssignment {
            conversation_only: None,
            target: target.clone(),
            offset: Some(1),
            limit: 20,
        })
        .unwrap();
    let newest = f
        .runtime
        .inspect_assignment(InspectAssignment {
            conversation_only: None,
            target: target.clone(),
            offset: None,
            limit: 20,
        })
        .unwrap();
    assert_eq!(newest.offset, 108);
    assert_eq!(newest.assignment.conversation.len(), 20);
    assert_eq!(newest.assignment.conversation[0].text, "entry 107");
    let older = f
        .runtime
        .inspect_assignment(InspectAssignment {
            conversation_only: None,
            target: target.clone(),
            offset: Some(newest.offset - 20),
            limit: 20,
        })
        .unwrap();
    assert_eq!(older.assignment.conversation.last().unwrap().text, "entry 106");
    assert_ne!(
        older.assignment.conversation.last().unwrap().id,
        newest.assignment.conversation[0].id
    );
    assert!(
        f.runtime
            .inspect_assignment(InspectAssignment {
                conversation_only: None,
                target: target.clone(),
                offset: Some(129),
                limit: 20
            })
            .is_err()
    );
    assert_eq!(page.revision, snapshot.revision);
    assert_eq!(page.total, 128); // submitted context, 125 messages, structured tool call and raw log
    assert_eq!(page.assignment.conversation.len(), 20);
    assert!(page.assignment.conversation[0].text.contains("entry 0"));
    assert!(page.assignment.conversation[19].text.contains("entry 19"));
    assert!(page.assignment.context.contains("RT-1"));
    assert!(!page.assignment.context.contains("Parent requirements"));
    assert!(
        serde_json::to_value(&snapshot)
            .unwrap()
            .get("requirements_path")
            .is_none()
    );
    assert!(snapshot.assignment.unwrap().conversation.is_empty());
    assert!(
        f.runtime
            .inspect_assignment(InspectAssignment {
                conversation_only: None,
                target: target.clone(),
                offset: Some(0),
                limit: 501
            })
            .is_err()
    );
    stop_and_exit(&f, &agent, &target);
    let retained = f
        .runtime
        .inspect_assignment(InspectAssignment {
            conversation_only: None,
            target,
            offset: Some(1),
            limit: 20,
        })
        .unwrap();
    assert_eq!(
        retained.assignment.conversation[0].text,
        page.assignment.conversation[0].text
    );
    assert!(!retained.assignment.input_open);
    assert!(
        f.runtime
            .inspect_assignment(InspectAssignment {
                conversation_only: None,
                target: AssignmentTarget {
                    group_id: group.id.clone(),
                    assignment_id: "unknown".into()
                },
                offset: Some(0),
                limit: 20
            })
            .is_err()
    );
    // Exercise the production assignment-install boundary without inventing retry/review dispatch.
    let mut next = retained.assignment.clone();
    next.id = "next-pass".into();
    next.conversation.clear();
    next.context = "later pass context".into();
    f.runtime.current_worker().update(|s| s.add_assignment(next));
    let previous = f
        .runtime
        .inspect_assignment(InspectAssignment {
            conversation_only: None,
            target: AssignmentTarget {
                group_id: group.id.clone(),
                assignment_id: page.assignment.id,
            },
            offset: Some(1),
            limit: 20,
        })
        .unwrap();
    assert!(previous.assignment.conversation[0].text.contains("entry 0"));
    assert_eq!(previous.assignment.context, page.assignment.context);
    assert_eq!(f.runtime.snapshot().unwrap().assignments.len(), 2);
    assert!(!previous.assignment.input_open);
}

#[test]
fn streamed_messages_reconcile_in_place_through_assignment_inspection() {
    let (f, agent, group, p) = running();
    let target = target(&f, &group);
    let inspect = || page(&f, &target);
    agent.emit(events::user_input(&p.text));
    agent.emit(message(MessagePhase::End, MessageRole::User, vec![text(&p.text)], None));
    agent.emit(assistant_start());
    agent.emit(delta(0, BlockDelta::TextStart));
    for d in ["H", "é", "\n", " ", "猫"] {
        agent.emit(delta(0, BlockDelta::Text(Some(d.into()))));
    }
    f.until(|_| {
        let a = inspect().assignment;
        a.activity == "assistant_delta" && a.conversation.iter().any(|e| e.text.contains('猫'))
    });
    let developing = inspect();
    let messages: Vec<_> = developing
        .assignment
        .conversation
        .iter()
        .filter(|e| matches!(e.kind.as_str(), "assistant" | "user" | "submitted_input"))
        .collect();
    assert_eq!(
        messages.len(),
        2,
        "one admitted user input and one developing assistant message"
    );
    let partial = messages[1];
    assert_eq!(partial.text, "Hé\n 猫");
    agent.emit(events::assistant("Corrected final\n\n- 猫"));
    f.until(|_| {
        let a = inspect().assignment;
        a.activity == "message_ended" && a.conversation.iter().any(|e| e.text == "Corrected final\n\n- 猫")
    });
    let finished = inspect();
    assert!(finished.revision > developing.revision);
    assert_eq!(finished.total, developing.total);
    let final_message = finished
        .assignment
        .conversation
        .iter()
        .find(|e| e.kind == "assistant")
        .unwrap();
    assert_eq!(final_message.id, partial.id);
    assert!(final_message.completed);
    assert_eq!(final_message.text, "Corrected final\n\n- 猫");
    // Identical completed text in a separate lifecycle is still a separate message.
    agent.emit(assistant_start());
    agent.emit(events::assistant("Corrected final\n\n- 猫"));
    f.until(|_| {
        inspect()
            .assignment
            .conversation
            .iter()
            .filter(|e| e.kind == "assistant")
            .count()
            == 2
    });
    assert!(inspect().assignment.result.is_none(), "conversation is never a report");
    stop_and_exit(&f, &agent, &target);
    assert!(
        inspect()
            .assignment
            .conversation
            .iter()
            .filter(|e| e.kind == "assistant")
            .all(|e| e.completed && e.outcome.is_none())
    );
}

#[test]
fn ordered_blocks_span_observation_batches_and_partial_output_survives_stop() {
    let (f, agent, group, _) = running();
    let target = target(&f, &group);
    let inspect = || page(&f, &target);
    agent.emit(assistant_start());
    agent.emit(delta(0, BlockDelta::TextStart));
    for d in "character-sized output across a bounded observation batch; retain every space and newline\n 猫".chars() {
        agent.emit(delta(0, BlockDelta::Text(Some(d.to_string()))));
    }
    for (index, update) in [
        (0, BlockDelta::TextEnd(Some("Authoritative block\n  猫".into()))),
        (1, BlockDelta::ThinkingStart),
        (1, BlockDelta::Thinking(Some("supplied reasoning".into()))),
        (1, BlockDelta::ThinkingEnd(Some("supplied reasoning corrected".into()))),
        (
            2,
            BlockDelta::ToolCallStart {
                id: "read-one".into(),
                name: "read".into(),
            },
        ),
        (2, BlockDelta::ToolCallArguments(Some("{\"path\":\"a\"}".into()))),
        (2, BlockDelta::ToolCallEnd(Some(tool_call("read-one", "final")))),
        (
            3,
            BlockDelta::ToolCallStart {
                id: "read-two".into(),
                name: "read".into(),
            },
        ),
        (4, BlockDelta::TextStart),
        (4, BlockDelta::Text(Some("\n\nAfter tools 猫".into()))),
    ] {
        agent.emit(delta(index, update));
    }
    f.until(|_| {
        let a = inspect().assignment;
        a.conversation.iter().any(|e| e.text.ends_with("After tools 猫"))
    });
    let partial = inspect();
    let message = partial
        .assignment
        .conversation
        .iter()
        .find(|e| e.kind == "assistant")
        .unwrap();
    assert!(!message.completed);
    assert_eq!(message.text, "Authoritative block\n  猫\n\nAfter tools 猫");
    assert_eq!(
        serde_json::to_value(&message.blocks).unwrap(),
        json!([
            {"type":"text","text":"Authoritative block\n  猫"},
            {"type":"thinking","thinking":"supplied reasoning corrected"},
            {"type":"toolCall","id":"read-one","name":"read","arguments":"{\"path\":\"final\"}","status":"running","output":"","error":null},
            {"type":"toolCall","id":"read-two","name":"read","arguments":"","status":"running","output":"","error":null},
            {"type":"text","text":"\n\nAfter tools 猫"},
        ])
    );
    assert!(
        partial
            .assignment
            .conversation
            .iter()
            .any(|e| e.kind == "message_started"),
        "lifecycle diagnostics stay accessible separately in Logs"
    );
    stop_and_exit(&f, &agent, &target);
    let retained = inspect();
    let retained_message = retained
        .assignment
        .conversation
        .iter()
        .find(|e| e.kind == "assistant")
        .unwrap();
    assert_eq!(retained_message.id, message.id);
    assert_eq!(retained_message.text, message.text);
    assert!(!retained_message.completed);
    assert_eq!(serde_json::to_value(retained_message).unwrap()["outcome"], "stopped");
    assert!(retained.assignment.result.is_none());
}

#[test]
#[expect(clippy::too_many_lines)]
fn partial_response_outcomes_follow_native_lifecycle_not_stop_intent() {
    for terminal in ["abort", "settled", "eof", "exit", "error", "unexpected_abort"] {
        let (f, agent, group, _) = running();
        let target = target(&f, &group);
        let inspect = || page(&f, &target);
        // A previous completed response must not inherit a later interruption.
        agent.emit(assistant_start());
        agent.emit(events::assistant("Finished earlier"));
        agent.emit(assistant_start());
        agent.emit(delta(0, BlockDelta::Text(Some("Useful partial\n 猫".into()))));
        f.until(|_| {
            inspect()
                .assignment
                .conversation
                .iter()
                .any(|e| e.text == "Useful partial\n 猫")
        });
        let before = inspect();
        let partial = before
            .assignment
            .conversation
            .iter()
            .find(|e| e.text.starts_with("Useful"))
            .unwrap();
        if matches!(terminal, "abort" | "settled") {
            f.runtime.stop_assignment(target.clone()).unwrap();
            assert!(matches!(agent.command(), SessionCommand::CancelQueued { .. }));
            assert!(matches!(agent.command(), SessionCommand::Interrupt { .. }));
            agent.script(Script::RootUncertain);
            f.until(|s| s.assignment.as_ref().unwrap().root == RootState::Uncertain);
            let unconfirmed = inspect();
            let message = unconfirmed
                .assignment
                .conversation
                .iter()
                .find(|e| e.id == partial.id)
                .unwrap();
            assert!(
                message.outcome.is_none(),
                "Stop delivery alone does not confirm interrupted content"
            );
            assert!(!unconfirmed.assignment.abort_acknowledged);
        }
        match terminal {
            "abort" | "unexpected_abort" => agent.emit(message(
                MessagePhase::End,
                MessageRole::Assistant,
                vec![],
                Some(MessageStop::Aborted),
            )),
            "settled" => agent.emit(SessionEvent::TurnEnded {
                aborted: true,
                reason: None,
            }),
            "eof" => agent.script(Script::OutputClosed(OUTPUT_CLOSED.into())),
            "exit" => agent.exit(),
            _ => agent.emit(message(
                MessagePhase::End,
                MessageRole::Assistant,
                vec![text("shorter failed snapshot")],
                Some(MessageStop::Error),
            )),
        }
        f.until(|_| {
            inspect()
                .assignment
                .conversation
                .iter()
                .any(|e| e.id == partial.id && e.outcome.is_some())
        });
        let after = inspect();
        let message = after
            .assignment
            .conversation
            .iter()
            .find(|e| e.id == partial.id)
            .unwrap();
        assert_eq!(message.text, "Useful partial\n 猫", "{terminal}");
        assert!(!message.completed);
        assert_eq!(
            serde_json::to_value(message).unwrap()["outcome"],
            if matches!(terminal, "abort" | "settled") {
                "stopped"
            } else {
                "interrupted"
            }
        );
        let completed = after
            .assignment
            .conversation
            .iter()
            .find(|e| e.text == "Finished earlier")
            .unwrap();
        assert!(completed.completed);
        assert!(completed.outcome.is_none());
        assert_eq!(
            after
                .assignment
                .conversation
                .iter()
                .filter(|e| e.kind == "assistant")
                .count(),
            2
        );
        assert!(after.revision > before.revision);
        assert!(after.assignment.result.is_none());
        if terminal != "exit" {
            assert_ne!(
                after.assignment.root,
                RootState::Exited,
                "message outcome does not claim root exit"
            );
            agent.exit();
        }
        f.until(|s| s.assignment.as_ref().unwrap().root == RootState::Exited);
        assert!(!inspect().assignment.input_open);
    }
}

#[test]
fn normal_completion_after_stop_request_still_reconciles_without_a_stopped_label() {
    let (f, agent, group, _) = running();
    let target = target(&f, &group);
    let inspect = || page(&f, &target);
    agent.emit(assistant_start());
    agent.emit(delta(0, BlockDelta::Text(Some("Draft".into()))));
    f.until(|_| inspect().assignment.conversation.iter().any(|e| e.text == "Draft"));
    let before = inspect();
    let id = before
        .assignment
        .conversation
        .iter()
        .find(|e| e.kind == "assistant")
        .unwrap()
        .id
        .clone();
    f.runtime
        .stop_group(GroupTarget {
            group_id: target.group_id.clone(),
        })
        .unwrap();
    assert!(matches!(agent.command(), SessionCommand::CancelQueued { .. }));
    let SessionCommand::Interrupt { request } = agent.command() else {
        panic!("Stop must interrupt")
    };
    let SessionEvent::Acknowledged(mut rejected) = events::ack(&request, Disposition::Unsupported) else {
        unreachable!()
    };
    rejected.success = Some(false);
    agent.emit(SessionEvent::Acknowledged(rejected));
    agent.emit(events::assistant("Corrected final answer"));
    f.until(|_| {
        inspect()
            .assignment
            .conversation
            .iter()
            .any(|e| e.text == "Corrected final answer")
    });
    agent.exit();
    f.until(|s| s.status == GroupStatus::Stopped);
    let after = inspect();
    let messages: Vec<_> = after
        .assignment
        .conversation
        .iter()
        .filter(|e| e.kind == "assistant")
        .collect();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].id, id);
    assert!(messages[0].completed);
    assert!(messages[0].outcome.is_none());
    assert!(!after.assignment.abort_acknowledged);
    assert!(!after.assignment.settled);
    assert!(after.assignment.result.is_none());
}

#[test]
#[expect(clippy::too_many_lines)]
fn tool_execution_is_correlated_by_call_id_without_duplicate_results() {
    let (f, agent, group, _) = running();
    let target = target(&f, &group);
    let inspect = || page(&f, &target);
    let content = vec![
        text("Before"),
        ConversationBlock::Thinking {
            thinking: "Supplied 猫".into(),
        },
        tool_call("one", "a"),
        tool_call("two", "b"),
        text("After"),
    ];
    let started = |call: &str, path: &str| {
        SessionEvent::ToolStarted(ToolActivity {
            arguments: Some(json!({"path":path})),
            ..read(call, None, None)
        })
    };
    agent.emit(message(
        MessagePhase::Start,
        MessageRole::Assistant,
        content.clone(),
        None,
    ));
    agent.emit(started("one", "a"));
    agent.emit(started("two", "b"));
    agent.emit(SessionEvent::ToolUpdated(read(
        "one",
        Some(json!({"content":[{"type":"text","text":"Reading a 猫"}],"details":{"bytes":3}})),
        None,
    )));
    f.until(|s| s.assignment.as_ref().is_some_and(|a| a.activity == "tool_updated"));
    let partial = inspect();
    let message_entry = partial
        .assignment
        .conversation
        .iter()
        .find(|e| e.kind == "assistant")
        .unwrap();
    let blocks = serde_json::to_value(&message_entry.blocks).unwrap();
    assert_eq!(blocks[2]["status"], "running");
    assert!(blocks[2]["output"].as_str().unwrap().contains("Reading a 猫"));
    assert_eq!(blocks[3]["output"], "");
    agent.emit(SessionEvent::Message(Message {
        prose: Some("BeforeAfter".into()),
        ..msg(MessagePhase::End, MessageRole::Assistant, content, None)
    }));
    f.until(|_| {
        inspect()
            .assignment
            .conversation
            .iter()
            .any(|e| e.kind == "assistant" && e.completed)
    });
    let reconciled = inspect();
    let reconciled_message = reconciled
        .assignment
        .conversation
        .iter()
        .find(|e| e.kind == "assistant")
        .unwrap();
    assert_eq!(reconciled_message.id, message_entry.id);
    assert_eq!(
        serde_json::to_value(&reconciled_message.blocks).unwrap()[2]["output"],
        blocks[2]["output"]
    );
    let read_a = json!({"content":[{"type":"text","text":"Read a"}],"details":{"bytes":3}});
    agent.emit(SessionEvent::ToolEnded(read(
        "two",
        Some(json!({"content":[{"type":"text","text":"Missing b\nFull diagnostic"}],"details":{"path":"b"}})),
        Some("Missing b"),
    )));
    agent.emit(SessionEvent::ToolEnded(read("one", Some(read_a.clone()), None)));
    agent.emit(message(
        MessagePhase::Start,
        MessageRole::ToolResult,
        vec![text("Read a")],
        None,
    ));
    // The runtime echoes the finished call's result as a tool-result message.
    agent.emit(SessionEvent::Message(Message {
        tool: Some(ToolActivity {
            output: Some(read_a.to_string()),
            ..read("one", None, None)
        }),
        ..msg(MessagePhase::End, MessageRole::ToolResult, vec![text("Read a")], None)
    }));
    f.until(|_| {
        inspect()
            .assignment
            .conversation
            .iter()
            .any(|e| serde_json::to_value(&e.blocks).unwrap()[2]["status"] == "success")
    });
    let final_page = inspect();
    let messages: Vec<_> = final_page
        .assignment
        .conversation
        .iter()
        .filter(|e| e.kind == "assistant")
        .collect();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].id, message_entry.id);
    let blocks = serde_json::to_value(&messages[0].blocks).unwrap();
    assert_eq!(blocks[0]["text"], "Before");
    assert_eq!(blocks[1]["thinking"], "Supplied 猫");
    assert_eq!(blocks[2]["status"], "success");
    assert!(blocks[2]["output"].as_str().unwrap().contains("Read a"));
    assert!(
        blocks[2]["output"].as_str().unwrap().contains("bytes"),
        "result echo must not discard execution details"
    );
    assert_eq!(blocks[3]["status"], "error");
    assert_eq!(blocks[3]["error"], "Missing b");
    assert!(blocks[3]["output"].as_str().unwrap().contains("Full diagnostic"));
    assert_eq!(blocks[4]["text"], "After");
    assert!(final_page.assignment.result.is_none());
    assert!(
        final_page
            .assignment
            .conversation
            .iter()
            .any(|e| e.kind == "tool_ended")
    );
    stop_and_exit(&f, &agent, &target);
}

#[test]
fn progress_updates_show_the_newest_output_and_leave_one_start_and_one_result_in_the_log() {
    let (f, agent, started, _) = running();
    let output = |text: String| Some(json!({"content":[{"type":"text","text":text}]}));
    agent.emit(events::assistant("Visible before progress"));
    agent.emit(SessionEvent::ToolStarted(read("busy", None, None)));
    for i in 0..60 {
        agent.emit(SessionEvent::ToolUpdated(read(
            "busy",
            output(format!("progress {i}")),
            None,
        )));
    }
    let target = target(&f, &started);
    let inspect = |conversation_only| {
        let request = InspectAssignment {
            conversation_only: Some(conversation_only),
            target: target.clone(),
            offset: None,
            limit: 50,
        };
        f.runtime.inspect_assignment(request).unwrap()
    };
    let shows = |text: &str, wanted: ToolStatus| {
        inspect(true).assignment.conversation.iter().flat_map(|e| &e.blocks).any(
            |b| matches!(b, ConversationBlock::ToolCall { output, status, .. } if *status == wanted && output.contains(text)),
        )
    };
    f.until(|_| shows("progress 59", ToolStatus::Running));
    agent.emit(SessionEvent::ToolEnded(read(
        "busy",
        output("finished progress".into()),
        None,
    )));
    f.until(|_| shows("finished progress", ToolStatus::Success));

    let logs = inspect(false).assignment.conversation;
    let of_tool: Vec<_> = logs
        .iter()
        .map(|e| e.kind.as_str())
        .filter(|kind| kind.starts_with("tool_"))
        .collect();
    assert_eq!(of_tool, ["tool_started", "tool_ended"]);
    let conversation = inspect(true);
    let messages = &conversation.assignment.conversation;
    assert!(messages.iter().any(|e| e.text.contains("Visible before progress")));
    assert!(
        messages
            .iter()
            .all(|e| matches!(e.kind.as_str(), "assistant" | "user" | "submitted_input"))
    );
    assert_eq!((conversation.offset, conversation.total), (0, messages.len()));
    stop_and_exit(&f, &agent, &target);
}

#[test]
fn group_summaries_carry_no_conversation_while_live_or_ended() {
    let (f, agent, group, _) = running();
    let target = target(&f, &group);
    let entries = || {
        let groups = f.runtime.current_groups();
        assert_eq!(groups.len(), 1);
        groups[0].assignment.as_ref().unwrap().conversation.len()
    };
    agent.emit(events::assistant("Only an inspection reads this"));
    f.until(|_| page(&f, &target).assignment.conversation.len() > 1);
    assert_eq!(entries(), 0);
    stop_and_exit(&f, &agent, &target);
    assert_eq!(entries(), 0);
    assert!(page(&f, &target).assignment.conversation.len() > 1);
}
