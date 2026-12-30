//! Exercise result policy through Start, neutral agent-session observations, snapshots and real Git.
use super::support::{
    self as n, Agent, BlockDelta, Disposition, Loop, Message, MessagePhase, MessageRole, REPORT_TOOL, SessionCommand,
    SessionEvent, ToolActivity, events,
};
use super::*;

fn steer(f: &Loop, group_id: &str, revision: u32, message: &str) {
    let assignment_id = f.runtime.snapshot().unwrap().assignment.unwrap().id;
    f.runtime
        .send_message(SendMessage {
            target: AssignmentTarget {
                group_id: group_id.into(),
                assignment_id,
            },
            expected_input_revision: revision,
            message: message.into(),
        })
        .unwrap();
}

#[test]
fn consecutive_steering_is_admitted_before_native_receipts_or_consumption() {
    let f = Loop::new();
    let group = f.start();
    let initial = f.agent.prompt();
    let initial_assignment = f.runtime.snapshot().unwrap().assignment.unwrap();
    assert!(
        f.runtime
            .send_message(SendMessage {
                target: AssignmentTarget {
                    group_id: group.id.clone(),
                    assignment_id: initial_assignment.id
                },
                expected_input_revision: 0,
                message: "Do not obscure uncertain initial delivery".into()
            })
            .is_err()
    );
    f.agent.ack(&initial.input, Disposition::Started);
    let s = f.until(|s| s.assignment.as_ref().unwrap().input == InputState::Accepted);
    let target = AssignmentTarget {
        group_id: group.id,
        assignment_id: s.assignment.unwrap().id,
    };
    for revision in 0..2 {
        f.runtime
            .send_message(SendMessage {
                target: target.clone(),
                expected_input_revision: revision,
                message: "Check the edge case".into(),
            })
            .unwrap();
    }
    let first = f.agent.prompt();
    let second = f.agent.prompt();
    assert_ne!(first.input, second.input);
    assert_eq!(first.text, "Check the edge case");
    assert_eq!(second.text, "Check the edge case");
    let a = f.runtime.snapshot().unwrap().assignment.unwrap();
    assert_eq!(a.input_revision, 2);
    assert_eq!(
        a.steering_messages.iter().map(|m| m.revision).collect::<Vec<_>>(),
        [1, 2]
    );
    assert_ne!(a.steering_messages[0].id, a.steering_messages[1].id);
    // The latest receipt cannot stand in for the earlier one; both consumed messages retain identity.
    f.agent.ack(&second.input, Disposition::Queued);
    for _ in 0..2 {
        f.agent.user("Check the edge case");
    }
    n::submit_descriptor(&f, &f.agent, &n::envelope(&f));
    f.agent.settled();
    let a = f
        .until(|s| s.assignment.as_ref().unwrap().activity == "turn_ended")
        .assignment
        .unwrap();
    assert!(!a.settled);
    assert!(a.result.is_none());
    assert!(a.steering_messages.iter().all(|m| m.consumed));
    assert!(
        f.agent.try_command().is_none(),
        "No reconciliation substitutes for a missing message receipt"
    );
    f.agent.ack(&first.input, Disposition::Queued);
    f.agent.idle();
    let s = f.until(|s| s.assignment.as_ref().unwrap().settled);
    let a = s.assignment.unwrap();
    assert!(a.steering_messages.iter().all(|m| m.consumed));
    assert_eq!(
        support::inspect(&f, &a.id)
            .conversation
            .iter()
            .filter(|entry| matches!(entry.kind.as_str(), "submitted_input" | "user")
                && entry.text == "Check the edge case")
            .count(),
        2,
        "Consumption updates each admitted message, never adds a duplicate transcript card"
    );
    f.stop();
}

#[test]
fn steering_admission_invalidates_an_inflight_settlement_and_deduplicates_stale_actions() {
    let f = Loop::new();
    let group = f.start();
    let initial = f.agent.prompt();
    f.agent.ack(&initial.input, Disposition::Started);
    n::submit_descriptor(&f, &f.agent, &n::envelope(&f));
    f.agent.settled();
    let old_query = f.agent.query();
    let a = f.runtime.snapshot().unwrap().assignment.unwrap();
    let request = SendMessage {
        target: AssignmentTarget {
            group_id: group.id,
            assignment_id: a.id,
        },
        expected_input_revision: 0,
        message: "Please check the edge case".into(),
    };
    f.runtime.send_message(request.clone()).unwrap();
    assert!(
        f.runtime.snapshot().unwrap().assignment.unwrap().report_history[0]
            .invalidated
            .is_some(),
        "Input admission revokes receipt authority before native delivery"
    );
    assert!(f.runtime.send_message(request).is_err());
    let prompt = f.agent.prompt();
    assert!(prompt.steer);
    f.agent.emit(events::idle(&old_query));
    f.agent.ack(&prompt.input, Disposition::Queued);
    f.until(|s| s.assignment.as_ref().unwrap().input == InputState::Accepted);
    assert!(result(&f.runtime.snapshot().unwrap()).is_null());
    f.agent.emit(SessionEvent::TurnStarted);
    f.agent.user("Please check the edge case");
    n::submit_descriptor(&f, &f.agent, &n::envelope(&f));
    f.agent.settled();
    f.agent.idle();
    let s = f.until(|s| s.assignment.as_ref().unwrap().settled);
    assert_eq!(result(&s)["candidate_ready"], true);
    assert!(
        f.runtime
            .send_message(SendMessage {
                target: AssignmentTarget {
                    group_id: s.id,
                    assignment_id: s.assignment.unwrap().id
                },
                expected_input_revision: 1,
                message: "Do not restart".into(),
            })
            .is_err()
    );
    f.stop();
}

#[test]
fn handled_steering_without_a_run_does_not_reuse_the_older_inflight_result_and_can_continue() {
    let f = Loop::new();
    let group = f.start();
    let initial = f.agent.prompt();
    f.agent.ack(&initial.input, Disposition::Started);
    let s = f.until(|s| s.assignment.as_ref().unwrap().input == InputState::Accepted);
    let target = AssignmentTarget {
        group_id: group.id,
        assignment_id: s.assignment.unwrap().id,
    };
    f.runtime
        .send_message(SendMessage {
            target: target.clone(),
            expected_input_revision: 0,
            message: "Handled by extension".into(),
        })
        .unwrap();
    let prompt = f.agent.prompt();
    // Buffered initial input and the old result cannot establish consumption of this message.
    f.agent.user("Handled by extension");
    // The old run can finish after the later input was admitted but handled without a run.
    n::submit_descriptor(&f, &f.agent, &n::envelope(&f));
    f.agent.settled();
    f.agent.ack(&prompt.input, Disposition::Handled);
    f.agent.idle();
    let s = f.until(|s| s.assignment.as_ref().unwrap().settled);
    assert_eq!(result(&s)["candidate_ready"], false);
    assert!(s.assignment.unwrap().input_open);
    f.runtime
        .send_message(SendMessage {
            target: target.clone(),
            expected_input_revision: 1,
            message: "Continue with clarification".into(),
        })
        .unwrap();
    let prompt = f.agent.prompt();
    f.agent.ack(&prompt.input, Disposition::Started);
    f.agent.user("Continue with clarification");
    n::submit_descriptor(&f, &f.agent, &n::envelope(&f));
    f.agent.settled();
    f.agent.idle();
    let s = f.until(|s| s.assignment.as_ref().unwrap().settled);
    assert_eq!(result(&s)["candidate_ready"], true);
    f.runtime.stop_assignment(target.clone()).unwrap();
    assert!(
        f.runtime
            .send_message(SendMessage {
                target,
                expected_input_revision: 2,
                message: "Too late".into()
            })
            .is_err()
    );
    f.stop();
}

#[test]
fn unanswered_message_is_uncertain_and_never_resent_or_accepted() {
    let f = Loop::new();
    f.runtime.live.lock().unwrap().session_timeout = Some(Duration::from_secs(4));
    let group = f.start();
    let initial = f.agent.prompt();
    f.agent.ack(&initial.input, Disposition::Started);
    let s = f.until(|s| s.assignment.as_ref().unwrap().input == InputState::Accepted);
    let target = AssignmentTarget {
        group_id: group.id,
        assignment_id: s.assignment.unwrap().id,
    };
    for (target, message) in [
        (target.clone(), "   "),
        (
            AssignmentTarget {
                group_id: "stale".into(),
                ..target.clone()
            },
            "Hello",
        ),
        (
            AssignmentTarget {
                assignment_id: "previous".into(),
                ..target.clone()
            },
            "Hello",
        ),
    ] {
        assert!(
            f.runtime
                .send_message(SendMessage {
                    target,
                    expected_input_revision: 0,
                    message: message.into()
                })
                .is_err()
        );
    }
    let request = SendMessage {
        target,
        expected_input_revision: 0,
        message: "Unacknowledged".into(),
    };
    f.runtime.send_message(request.clone()).unwrap();
    f.agent.prompt();
    f.runtime
        .send_message(SendMessage {
            target: request.target.clone(),
            expected_input_revision: 1,
            message: "Later receipt cannot resolve earlier uncertainty".into(),
        })
        .unwrap();
    let later = f.agent.prompt();
    f.agent.ack(&later.input, Disposition::Queued);
    n::submit_descriptor(&f, &f.agent, &n::envelope(&f));
    f.agent.settled();
    let command = f.agent.command();
    assert!(
        matches!(command, SessionCommand::CancelQueued { .. }),
        "timeout must stop, not resend: {command:?}"
    );
    assert!(matches!(f.agent.command(), SessionCommand::Interrupt { .. }));
    assert_eq!(f.agent.command(), SessionCommand::CloseInput);
    let s = f.runtime.snapshot().unwrap();
    assert_eq!(s.assignment.as_ref().unwrap().input, InputState::Uncertain);
    assert_eq!(
        s.assignment.as_ref().unwrap().steering_messages[0].state,
        SteeringState::Uncertain
    );
    assert_eq!(
        s.assignment.as_ref().unwrap().steering_messages[1].state,
        SteeringState::Accepted
    );
    assert!(result(&s).is_null());
    assert!(f.runtime.send_message(request).is_err());
    f.agent.exit();
    f.until(|s| s.assignment.as_ref().unwrap().root == RootState::Exited);
    f.runtime.stop_group(GroupTarget { group_id: s.id }).unwrap();
}

fn result(s: &GroupSnapshot) -> Value {
    serde_json::to_value(s).unwrap()["assignment"]["result"].clone()
}

#[test]
fn exact_changes_use_observed_pass_commits_not_later_workspace_contents() {
    let f = Loop::new();
    let group = f.start();
    let prompt = f.agent.prompt();
    let a = f.runtime.snapshot().unwrap().assignment.unwrap();
    let target = AssignmentTarget {
        group_id: group.id,
        assignment_id: a.id,
    };
    assert!(f.runtime.assignment_changes(target.clone()).is_err());
    let path = Path::new(&a.workspace.as_ref().unwrap().path);
    std::fs::write(path.join("tracked"), "exact change\n\n").unwrap();
    git(path, &["add", "."]);
    git(path, &["commit", "-qm", "candidate"]);
    let head = git(path, &["rev-parse", "HEAD"]);
    n::submit_descriptor(&f, &f.agent, &n::envelope(&f));
    n::reconcile(&f, &f.agent, &prompt);
    let changes = f.runtime.assignment_changes(target.clone()).unwrap();
    assert_eq!(changes.head, head);
    assert!(changes.patch.contains("+exact change\n+\n"));
    assert!(changes.patch.ends_with('\n'));
    std::fs::write(path.join("tracked"), "later edits\n").unwrap();
    let again = f.runtime.assignment_changes(target).unwrap();
    assert_eq!(again.patch, changes.patch);
    assert!(!again.patch.contains("later edits"));
    f.stop();
}

#[test]
fn malformed_step_reports_require_attention_without_a_retry() {
    for payload in [
        json!({"outcome":"done", "summary":""}),
        json!({"outcome":"ship", "summary":"An outcome the step does not declare"}),
        json!({"outcome":"done", "summary":"done", "group_id":"spoof"}),
        json!({"outcome":"done"}),
    ] {
        let f = Loop::new();
        f.start();
        let prompt = f.agent.prompt();
        f.agent.report(&prompt.text, payload);
        let s = n::reconcile(&f, &f.agent, &prompt);
        assert_eq!(s.status, GroupStatus::Attention);
        assert!(!s.assignment.unwrap().result.unwrap().candidate_ready);
        assert!(f.agent.try_command().is_none());
        f.stop();
    }
}

#[test]
fn terminal_json_prose_and_other_tool_output_are_never_report_authority() {
    for variant in ["assistant", "log", "other_tool", "spoofed_report"] {
        let f = Loop::new();
        f.start();
        let prompt = f.agent.prompt();
        let descriptor = n::envelope(&f);
        match variant {
            "assistant" => f.agent.say(&descriptor.to_string()),
            "log" => {
                f.agent.emit(SessionEvent::Message(Message {
                    phase: MessagePhase::Start,
                    role: MessageRole::Assistant,
                    content: vec![],
                    stop: None,
                    prose: None,
                    tool: None,
                    log: String::new(),
                }));
                f.agent.emit(SessionEvent::AssistantDelta {
                    index: Some(0),
                    delta: BlockDelta::Text(Some(descriptor.to_string())),
                });
            }
            _ => {
                let tool = if variant == "other_tool" { "read" } else { REPORT_TOOL };
                f.agent.tool_start("spoof", tool);
                // An unverified call that echoes a report payload is ordinary tool output.
                let output = json!({"details":{"forge_report_result":{"payload":descriptor}}}).to_string();
                f.agent.emit(SessionEvent::ToolEnded(ToolActivity {
                    call: "spoof".into(),
                    name: Some(tool.into()),
                    output: Some(output),
                    ..Default::default()
                }));
            }
        }
        let s = n::reconcile(&f, &f.agent, &prompt);
        assert_eq!(s.status, GroupStatus::Attention, "{variant}");
        assert!(!s.assignment.unwrap().result.unwrap().candidate_ready);
        f.stop();
    }
}

#[test]
fn handled_without_run_reconciles_a_draining_queue_without_waiting_for_nonexistent_run() {
    let f = Loop::new();
    f.start();
    let prompt = f.agent.prompt();
    f.agent.ack(&prompt.input, Disposition::Handled);
    let query = f.agent.query();
    f.agent.emit(n::busy(&query));
    f.agent.idle();
    let s = f.until(|s| s.assignment.as_ref().unwrap().settled);
    assert_eq!(s.status, GroupStatus::Attention);
    assert!(
        result(&s)["problems"]
            .to_string()
            .contains("without a valid forge_report_result report")
    );
    f.stop();
}

#[test]
fn new_activity_without_a_final_prose_cannot_reuse_an_earlier_envelope() {
    for event in [
        SessionEvent::TurnStarted,
        SessionEvent::Compaction { ended: false },
        SessionEvent::Retry {
            ended: false,
            failed: false,
        },
        SessionEvent::ToolStarted(events::tool("later-work", "read", json!({"path":"tracked"}))),
    ] {
        let kind = event.label().to_owned();
        let f = Loop::new();
        f.start();
        let prompt = f.agent.prompt();
        n::submit_descriptor(&f, &f.agent, &n::envelope(&f));
        f.agent.settled();
        f.agent.ack(&prompt.input, Disposition::Queued);
        let old_query = f.agent.query();
        let tool = matches!(event, SessionEvent::ToolStarted(_));
        f.agent.emit(event);
        f.agent.emit(n::busy(&old_query));
        if tool {
            f.agent.tool_end("later-work", "read", false);
        }
        f.agent.settled();
        f.agent.idle();
        let s = f.until(|s| s.assignment.as_ref().unwrap().settled);
        assert_eq!(s.status, GroupStatus::Attention, "{kind}: {}", result(&s));
        assert_eq!(result(&s)["candidate_ready"], false);
        f.stop();
    }
}

#[test]
fn queued_ack_agent_end_and_pending_input_cannot_finalize_an_earlier_report() {
    let f = Loop::new();
    f.start();
    let prompt = f.agent.prompt();
    n::submit_descriptor(&f, &f.agent, &n::envelope(&f));
    f.agent.emit(SessionEvent::RunEnded);
    f.agent.settled();
    f.until(|s| s.assignment.as_ref().unwrap().activity == "turn_ended");
    assert!(
        result(&f.runtime.snapshot().unwrap()).is_null(),
        "unacknowledged submitted input"
    );
    f.agent.ack(&prompt.input, Disposition::Queued);
    let query = f.agent.query();
    f.agent.emit(n::busy(&query));
    f.agent.emit(SessionEvent::TurnStarted);
    f.until(|s| s.assignment.as_ref().unwrap().activity == "turn_started");
    assert!(result(&f.runtime.snapshot().unwrap()).is_null());
    f.agent
        .say("Later submitted input needs clarification, not the earlier result");
    f.agent.settled();
    f.agent.idle();
    let s = f.until(|s| s.assignment.as_ref().unwrap().settled);
    assert_eq!(s.status, GroupStatus::Attention);
    assert_eq!(result(&s)["candidate_ready"], false);
    f.stop();
}

#[test]
fn authentic_report_receipt_survives_normal_prose_but_does_not_bypass_fresh_settlement() {
    let f = Loop::new();
    f.start();
    let prompt = f.agent.prompt();
    f.agent.ack(&prompt.input, Disposition::Started);
    f.agent.user(&prompt.text);
    let payload = json!({"outcome":"done", "summary":"Fulfilled and checked"});
    f.agent.report_start("report-1", &payload);
    f.agent.report_end("report-1", &payload, false);
    f.until(|s| !s.assignment.as_ref().unwrap().report_history.is_empty());
    assert!(f.runtime.snapshot().unwrap().assignment.unwrap().result.is_none());
    f.agent.settled();
    let stale_query = f.agent.query();
    f.agent.emit(SessionEvent::Message(Message {
        phase: MessagePhase::Start,
        role: MessageRole::Assistant,
        content: vec![],
        stop: None,
        prose: None,
        tool: None,
        log: String::new(),
    }));
    f.agent
        .say("Implemented the requirement. Checks passed; awaiting Forge acceptance.");
    f.agent.emit(events::idle(&stale_query));
    f.until(|s| s.assignment.as_ref().unwrap().activity == "message_ended");
    assert!(f.runtime.snapshot().unwrap().assignment.unwrap().result.is_none());
    f.agent.settled();
    f.agent.idle();
    let s = f.until(|s| s.assignment.as_ref().unwrap().settled);
    let a = s.assignment.unwrap();
    assert!(a.result.unwrap().candidate_ready);
    assert!(
        support::inspect(&f, &a.id)
            .conversation
            .iter()
            .any(|entry| entry.kind == "assistant"
                && entry.text == "Implemented the requirement. Checks passed; awaiting Forge acceptance.")
    );
    f.stop();
}

fn minimal_writer_report() -> Value {
    json!({"outcome":"done","summary":"Fulfilled the requirement"})
}

/// Start the turn for `prompt`: the agent acknowledges it and consumes its text.
fn begin(f: &Loop, prompt: &n::Prompt) {
    f.agent.ack(&prompt.input, Disposition::Started);
    f.agent.user(&prompt.text);
}

#[test]
fn report_duplicates_corrections_conflicts_and_parallel_tools_obey_work_generations() {
    for scenario in [
        "event-duplicate",
        "semantic-duplicate",
        "conflict",
        "correction",
        "parallel-before",
        "parallel-after",
        "later-work",
    ] {
        let f = Loop::new();
        f.start();
        let prompt = f.agent.prompt();
        begin(&f, &prompt);
        let payload = minimal_writer_report();
        if scenario == "parallel-before" {
            f.agent.tool_start("work", "read");
        }
        f.agent.report_start("first", &payload);
        if scenario == "parallel-after" {
            f.agent.tool_start("work", "read");
        }
        f.agent.report_end("first", &payload, scenario == "correction");
        match scenario {
            "event-duplicate" => {
                f.agent.report_start("first", &payload);
                f.agent.report_end("first", &payload, false);
            }
            "semantic-duplicate" | "correction" => {
                let reordered: Value =
                    serde_json::from_str(r#"{"summary":"Fulfilled the requirement","outcome":"done"}"#).unwrap();
                f.agent.report_start("second", &reordered);
                f.agent.report_end("second", &reordered, false);
            }
            "conflict" => {
                let mut conflict = payload.clone();
                conflict["summary"] = json!("A different successful claim");
                f.agent.report_start("second", &conflict);
                f.agent.report_end("second", &conflict, false);
            }
            _ => {
                if scenario == "later-work" {
                    f.agent.tool_start("work", "read");
                }
                f.agent.tool_end("work", "read", false);
                f.agent.report_start("fresh", &payload);
                f.agent.report_end("fresh", &payload, false);
            }
        }
        f.agent.settled();
        f.agent.idle();
        let s = f.until(|s| s.assignment.as_ref().unwrap().settled);
        let a = s.assignment.unwrap();
        assert_eq!(a.result.unwrap().candidate_ready, scenario != "conflict", "{scenario}");
        assert_eq!(
            a.report_history.len(),
            if matches!(
                scenario,
                "parallel-before" | "parallel-after" | "later-work" | "conflict"
            ) {
                2
            } else {
                1
            },
            "{scenario}"
        );
        if scenario == "conflict" {
            assert!(a.attention.iter().any(|p| p.contains("Conflicting successful")));
        }
        f.stop();
    }
}

#[test]
fn report_completion_keeps_its_invocations_consumed_input_generation() {
    let f = Loop::new();
    let group = f.start();
    let prompt = f.agent.prompt();
    begin(&f, &prompt);
    let payload = minimal_writer_report();
    f.agent.report_start("old-input", &payload);
    f.until(|s| s.assignment.as_ref().unwrap().activity == "tool_started");
    steer(&f, &group.id, 0, "Check the new requirement");
    let steering = f.agent.prompt();
    f.agent.ack(&steering.input, Disposition::Queued);
    f.agent.user(&steering.text);
    f.agent.report_end("old-input", &payload, false);
    f.agent.report_start("current-input", &payload);
    f.agent.report_end("current-input", &payload, false);
    f.agent.settled();
    f.agent.idle();
    let s = f.until(|s| s.assignment.as_ref().unwrap().settled);
    let a = s.assignment.unwrap();
    assert!(a.result.unwrap().candidate_ready);
    assert_eq!(a.report_history[0].input_revision, 0);
    assert!(a.report_history[0].invalidated.is_some());
    assert_eq!(a.report_history[1].input_revision, 1);
    assert!(a.report_history[1].invalidated.is_none());
    f.stop();
}

#[test]
fn native_idle_cannot_hide_an_inflight_report_or_release_its_root_ownership() {
    let f = Loop::new();
    f.start();
    let prompt = f.agent.prompt();
    f.agent.ack(&prompt.input, Disposition::Started);
    let payload = minimal_writer_report();
    f.agent.report_start("not-completed", &payload);
    f.agent.settled();
    f.agent.idle();
    let s = f.until(|s| {
        s.assignment
            .as_ref()
            .unwrap()
            .attention
            .iter()
            .any(|p| p.contains("in-flight tool"))
    });
    let a = s.assignment.unwrap();
    assert!(!a.settled);
    assert_eq!(a.root, RootState::Owned);
    assert!(!f.runtime.can_quit());
    assert!(a.result.is_none());
    f.stop();
}

#[test]
fn stop_revokes_report_authority_before_a_late_completion_without_releasing_the_root() {
    let f = Loop::new();
    let group = f.start();
    let prompt = f.agent.prompt();
    begin(&f, &prompt);
    let payload = minimal_writer_report();
    f.agent.report_start("before-stop", &payload);
    f.until(|s| s.assignment.as_ref().unwrap().activity == "tool_started");
    let a = f.runtime.snapshot().unwrap().assignment.unwrap();
    f.runtime
        .stop_assignment(AssignmentTarget {
            group_id: group.id,
            assignment_id: a.id,
        })
        .unwrap();
    f.agent.report_end("before-stop", &payload, false);
    let s = f.until(|s| !s.assignment.as_ref().unwrap().report_history.is_empty());
    let a = s.assignment.unwrap();
    assert!(a.report_history[0].invalidated.is_some());
    assert!(!a.result.is_some_and(|r| r.candidate_ready));
    assert_eq!(a.root, RootState::Owned);
    assert!(!f.runtime.can_quit());
    f.stop();
}
