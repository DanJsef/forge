use super::support::*;
use super::*;

fn target(f: &Loop) -> AssignmentTarget {
    AssignmentTarget {
        group_id: f.runtime.snapshot().unwrap().id,
        assignment_id: ticket(f, "RT-2").id,
    }
}
fn request_pause(f: &Loop) -> String {
    f.runtime
        .pause_assignment(PauseAssignment {
            target: target(f),
            expected_input_revision: ticket(f, "RT-2").input_revision,
        })
        .unwrap();
    assert_eq!(ticket(f, "RT-2").pause, Some(PauseState::Pausing));
    interrupt_cancelling_queue(&f.agent)
}
fn pause(f: &Loop) {
    let request = request_pause(f);
    f.emit(SessionEvent::TurnEnded {
        aborted: true,
        reason: None,
    });
    f.emit(ack(&request, Disposition::Unsupported));
    let state = query(&f.agent);
    assert_ne!(ticket(f, "RT-2").activity, "paused");
    f.emit(idle(&state));
    f.until(|s| s.assignments[0].activity == "paused");
}
fn stop(f: &Loop) {
    f.runtime
        .stop_group(GroupTarget {
            group_id: f.runtime.snapshot().unwrap().id,
        })
        .unwrap();
    disposal(&f.agent);
    f.agent.exit();
    f.until(|s| s.assignments[0].root == RootState::Exited);
}
fn start(f: &Loop) {
    f.start();
    let prompt = f.prompt();
    f.emit(ack(&prompt.input, Disposition::Started));
    f.emit(user_input(&prompt.text));
    f.until(|_| ticket(f, "RT-2").input == InputState::Accepted);
}
fn resume(f: &Loop, message: &str) {
    f.runtime
        .resume_assignment(SendMessage {
            target: target(f),
            expected_input_revision: ticket(f, "RT-2").input_revision,
            message: message.into(),
        })
        .unwrap();
    answer_idle(&f.agent);
}
/// The operator's message the loop steered into the running turn.
#[track_caller]
fn steered(f: &Loop) -> (String, String) {
    match f.command() {
        SessionCommand::Steer { input, text } => (input, text),
        other => panic!("expected steering, got {other:?}"),
    }
}
#[test]
fn pause_retains_the_session_until_explicit_same_conversation_resume() {
    let f = Loop::new();
    start(&f);
    let a = ticket(&f, "RT-2");
    pause(&f);
    assert_eq!(ticket(&f, "RT-2").root, RootState::Owned);
    assert!(!ticket(&f, "RT-2").settled);
    assert!(!ticket(&f, "RT-2").attention.is_empty());
    let revision = ticket(&f, "RT-2").input_revision;
    resume(&f, "");
    assert!(
        f.runtime
            .resume_assignment(SendMessage {
                target: target(&f),
                expected_input_revision: revision,
                message: String::new()
            })
            .is_err()
    );
    let resumed = f.prompt();
    assert!(resumed.text.contains("Continue"));
    assert_eq!(ticket(&f, "RT-2").pause, Some(PauseState::Resuming));
    f.emit(ack(&resumed.input, Disposition::Started));
    assert_eq!(ticket(&f, "RT-2").pause, Some(PauseState::Resuming));
    f.emit(SessionEvent::TurnStarted);
    f.until(|_| ticket(&f, "RT-2").pause.is_none());
    assert_eq!(ticket(&f, "RT-2").id, a.id);
    stop(&f);
}

#[test]
fn pause_cancels_unreceived_native_messages_without_queue_correlation_and_resume_sends_only_new_input() {
    for (texts, consumed, optional) in [
        (["A", "B"], false, "C"),
        (["same", "same"], false, ""),
        (["consumed", "B"], true, "C"),
    ] {
        let f = Loop::new();
        start(&f);
        // Admit steering only after the initial prompt's echo is projected.
        f.until(|_| {
            ticket(&f, "RT-2")
                .conversation
                .iter()
                .any(|e| e.kind == "message_started")
        });
        for (index, text) in texts.iter().enumerate() {
            f.runtime
                .send_message(SendMessage {
                    target: target(&f),
                    expected_input_revision: ticket(&f, "RT-2").input_revision,
                    message: (*text).into(),
                })
                .unwrap();
            let (input, _) = steered(&f);
            f.emit(ack(&input, Disposition::Queued));
            if index == 0 && consumed {
                f.emit(user_input(text));
            }
        }
        f.until(|_| {
            ticket(&f, "RT-2")
                .steering_messages
                .iter()
                .all(|m| m.state == SteeringState::Accepted)
        });
        // The neutral interrupt acknowledgement reports no cancelled queue to correlate.
        pause(&f);
        let a = ticket(&f, "RT-2");
        assert_eq!(
            a.steering_messages
                .iter()
                .map(|m| m.consumed || m.state == SteeringState::Cleared)
                .collect::<Vec<_>>(),
            [true, true]
        );
        assert_eq!(
            a.steering_messages[0].consumed, consumed,
            "received steering remains delivered"
        );
        assert_ne!(a.steering_messages[0].id, a.steering_messages[1].id);
        assert!(f.quiet(), "Paused input must not start inference");
        resume(&f, optional);
        let prompt = f.prompt();
        assert!(optional.is_empty() || prompt.text == optional, "{prompt:?}");
        f.emit(ack(&prompt.input, Disposition::Started));
        f.emit(SessionEvent::TurnStarted);
        f.emit(user_input(&prompt.text));
        f.until(|_| ticket(&f, "RT-2").pause.is_none());
        assert!(f.quiet(), "not-delivered steering is never replayed");
        let a = ticket(&f, "RT-2");
        assert_eq!(
            a.conversation
                .iter()
                .filter(|e| matches!(e.kind.as_str(), "submitted_input" | "user") && texts.contains(&e.text.as_str()))
                .count(),
            2,
            "Retained instructions must not gain duplicate transcript entries"
        );
        submit_descriptor(&f, &f.agent, &envelope(&f));
        f.emit(settled());
        answer_idle(&f.agent);
        f.until(|_| ticket(&f, "RT-2").settled);
        assert_eq!(
            ticket(&f, "RT-2").input,
            InputState::Accounted,
            "Fresh report after Resume is attributable despite not-delivered steering"
        );
        stop(&f);
    }
}

#[test]
fn pause_uncertainty_never_replays_messages_or_releases_ownership() {
    // A runtime that cancels queued input separately reports either failure as this interrupt's refusal.
    for scenario in ["interrupt-rejected", "idle-busy", "idle-tool", "late-activity"] {
        let f = Loop::new();
        start(&f);
        if scenario == "idle-tool" {
            f.emit(SessionEvent::ToolStarted(events::tool(
                "running",
                "bash",
                json!({"command":"work"}),
            )));
        }
        let request = request_pause(&f);
        if scenario == "interrupt-rejected" {
            f.emit(refused(&request));
        } else {
            f.emit(ack(&request, Disposition::Unsupported));
            let state = query(&f.agent);
            f.emit(if scenario == "idle-busy" {
                ack(&state, Disposition::Unsupported)
            } else {
                idle(&state)
            });
            if scenario == "late-activity" {
                f.until(|s| s.assignments[0].pause == Some(PauseState::Paused));
                f.emit(SessionEvent::TurnStarted);
            }
        }
        f.until(|s| s.assignments[0].pause == Some(PauseState::Uncertain));
        assert_eq!(ticket(&f, "RT-2").root, RootState::Owned);
        assert!(
            f.runtime
                .resume_assignment(SendMessage {
                    target: target(&f),
                    expected_input_revision: ticket(&f, "RT-2").input_revision,
                    message: "Do not duplicate".into()
                })
                .is_err()
        );
        assert!(f.quiet());
        stop(&f);
    }
}

#[test]
fn stop_group_racing_resume_never_dispatches_held_input() {
    let f = Loop::new();
    start(&f);
    pause(&f);
    f.runtime
        .resume_assignment(SendMessage {
            target: target(&f),
            expected_input_revision: ticket(&f, "RT-2").input_revision,
            message: "C".into(),
        })
        .unwrap();
    let state = query(&f.agent);
    f.runtime
        .stop_group(GroupTarget {
            group_id: f.runtime.snapshot().unwrap().id,
        })
        .unwrap();
    f.emit(idle(&state));
    disposal(&f.agent);
    f.agent.exit();
    f.until(|s| s.assignments[0].root == RootState::Exited);
    assert!(f.quiet());
    assert!(
        f.runtime
            .resume_assignment(SendMessage {
                target: target(&f),
                expected_input_revision: ticket(&f, "RT-2").input_revision,
                message: "C".into()
            })
            .is_err()
    );
}

#[test]
fn pause_retains_completed_and_partial_output_without_acceptance_or_dependent_launch() {
    let f = Loop::new();
    let independent = child(&f, "Independent");
    let dependent = child(&f, "Dependent");
    block(&f, "RT-2", &dependent);
    let other = f.agents.wire(Some(&independent));
    start(&f);
    let other_prompt = prompt(&other);
    other.emit(ack(&other_prompt.input, Disposition::Started));
    f.emit(assistant_start());
    f.emit(assistant("Finished earlier"));
    f.emit(assistant_start());
    f.emit(text_delta("Useful partial 猫"));
    f.until(|_| {
        ticket(&f, "RT-2")
            .conversation
            .iter()
            .any(|e| e.text == "Useful partial 猫")
    });
    pause(&f);
    let a = ticket(&f, "RT-2");
    assert!(
        a.conversation
            .iter()
            .any(|e| e.text == "Finished earlier" && e.completed && e.outcome.is_none())
    );
    assert!(
        a.conversation
            .iter()
            .any(|e| e.text == "Useful partial 猫" && matches!(e.outcome, Some(ConversationOutcome::Interrupted)))
    );
    assert!(a.result.is_none());
    assert!(f.runtime.snapshot().unwrap().integrated.is_empty());
    other.emit(assistant_start());
    f.until(|s| {
        s.assignments
            .iter()
            .any(|a| a.ticket_ref == independent && a.activity == "message_started")
    });
    assert!(
        !f.runtime
            .snapshot()
            .unwrap()
            .assignments
            .iter()
            .any(|a| a.ticket_ref == dependent)
    );
    stop(&f);
    disposal(&other);
    other.exit();
    f.until(|s| s.status == GroupStatus::Stopped);
}

#[test]
fn pause_cancels_unacknowledged_input_and_resume_never_sends_it() {
    let f = Loop::new();
    start(&f);
    f.runtime
        .send_message(SendMessage {
            target: target(&f),
            expected_input_revision: 0,
            message: "Deferred".into(),
        })
        .unwrap();
    steered(&f);
    let request = request_pause(&f);
    f.emit(ack(&request, Disposition::Unsupported));
    answer_idle(&f.agent);
    f.until(|s| s.assignments[0].pause == Some(PauseState::Paused));
    assert_eq!(ticket(&f, "RT-2").steering_messages[0].state, SteeringState::Cleared);
    resume(&f, "");
    assert_ne!(f.prompt().text, "Deferred");
    stop(&f);
}

#[test]
fn lost_pause_receipts_keep_ownership_and_late_receipts_cannot_manufacture_paused() {
    let f = Loop::new();
    f.runtime.live.lock().unwrap().session_timeout = Some(Duration::from_secs(4));
    start(&f);
    let receipt = ack(&request_pause(&f), Disposition::Unsupported);
    f.until(|s| s.assignments[0].pause == Some(PauseState::Uncertain));
    f.emit(receipt);
    f.emit(SessionEvent::TurnEnded {
        aborted: true,
        reason: None,
    });
    f.until(|_| ticket(&f, "RT-2").conversation.iter().any(|e| e.kind == "turn_ended"));
    assert_eq!(ticket(&f, "RT-2").pause, Some(PauseState::Uncertain));
    assert_eq!(ticket(&f, "RT-2").root, RootState::Owned);
    assert!(f.quiet());
    stop(&f);
}

#[test]
fn pause_during_tool_activity_waits_for_correlated_completion_and_preserves_partial_result() {
    let f = Loop::new();
    start(&f);
    f.emit(assistant_start());
    f.emit(SessionEvent::ToolStarted(events::tool(
        "tool-1",
        "bash",
        json!({"command":"inspect"}),
    )));
    let mut partial = events::tool("tool-1", "bash", json!({"command":"inspect"}));
    partial.arguments = None;
    partial.output = Some("Useful partial result".into());
    f.emit(SessionEvent::ToolUpdated(partial.clone()));
    let request = request_pause(&f);
    assert_ne!(ticket(&f, "RT-2").pause, Some(PauseState::Paused));
    partial.output = Some("Useful partial result\nInterrupted".into());
    partial.error = Some("Useful partial result".into());
    partial.failed = true;
    f.emit(SessionEvent::ToolEnded(partial));
    f.emit(SessionEvent::TurnEnded {
        aborted: true,
        reason: None,
    });
    f.emit(ack(&request, Disposition::Unsupported));
    answer_idle(&f.agent);
    f.until(|s| s.assignments[0].pause == Some(PauseState::Paused));
    let a = ticket(&f, "RT-2");
    assert!(a.conversation.iter().flat_map(|e| &e.blocks).any(|block| matches!(block, ConversationBlock::ToolCall { id, output, status: ToolStatus::Error, .. } if id == "tool-1" && output.contains("Useful partial result"))));
    assert_eq!(a.root, RootState::Owned);
    assert!(!a.settled);
    stop(&f);
}
