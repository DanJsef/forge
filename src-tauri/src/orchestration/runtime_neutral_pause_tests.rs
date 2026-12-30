//! Agent pause cancels steering the agent has not received; Resume never replays it.
use super::super::scripted_session::{ScriptedWire, events};
use super::super::session_protocol::*;
use super::neutral::{NeutralFixture, writer_report};
use super::*;

const CONTINUE: &str = "Continue the interrupted work.";

fn assignment(f: &NeutralFixture) -> AssignmentSnapshot {
    f.runtime.snapshot().unwrap().assignment.unwrap()
}
fn target(f: &NeutralFixture) -> AssignmentTarget {
    AssignmentTarget {
        group_id: f.runtime.snapshot().unwrap().id,
        assignment_id: assignment(f).id,
    }
}
fn start(f: &NeutralFixture, agent: &ScriptedWire) {
    f.start();
    let SessionCommand::StartTurn { input, text } = agent.command() else {
        panic!("assignment must start a turn")
    };
    agent.emit(events::ack(&input, Disposition::Started));
    agent.emit(SessionEvent::TurnStarted);
    agent.emit(events::user_input(&text));
    f.until(|s| s.assignment.as_ref().is_some_and(|a| a.input == InputState::Accepted));
}
fn steer(f: &NeutralFixture, agent: &ScriptedWire, text: &str) {
    f.runtime
        .send_message(SendMessage {
            target: target(f),
            expected_input_revision: assignment(f).input_revision,
            message: text.into(),
        })
        .unwrap();
    let SessionCommand::Steer { input, text: sent } = agent.command() else {
        panic!("steering must be sent")
    };
    assert_eq!(sent, text);
    agent.emit(events::ack(&input, Disposition::Queued));
    f.until(|s| s.assignment.as_ref().unwrap().steering_messages.last().unwrap().state == SteeringState::Accepted);
}
/// One interrupt that also cancels queued input, then idle reconciliation; no queue correlation.
fn pause(f: &NeutralFixture, agent: &ScriptedWire) {
    f.runtime
        .pause_assignment(PauseAssignment {
            target: target(f),
            expected_input_revision: assignment(f).input_revision,
        })
        .unwrap();
    let SessionCommand::InterruptCancellingQueue { request } = agent.command() else {
        panic!("pause must interrupt and cancel queued input")
    };
    agent.emit(events::ack(&request, Disposition::Handled));
    agent.emit(SessionEvent::TurnEnded {
        aborted: true,
        reason: None,
    });
    let SessionCommand::QueryState { request } = agent.command() else {
        panic!("pause must reconcile idle state")
    };
    agent.emit(events::idle(&request));
    f.until(|s| s.assignment.as_ref().unwrap().pause == Some(PauseState::Paused));
}
/// Resume reconciles idle state, then starts exactly one turn beginning with `expected`.
fn resume(f: &NeutralFixture, agent: &ScriptedWire, message: &str, expected: &str) {
    f.runtime
        .resume_assignment(SendMessage {
            target: target(f),
            expected_input_revision: assignment(f).input_revision,
            message: message.into(),
        })
        .unwrap();
    let SessionCommand::QueryState { request } = agent.command() else {
        panic!("Resume must reconcile idle state")
    };
    agent.emit(events::idle(&request));
    let SessionCommand::StartTurn { input, text } = agent.command() else {
        panic!("Resume must start one turn")
    };
    assert!(text.starts_with(expected), "{text}");
    agent.emit(events::ack(&input, Disposition::Started));
    agent.emit(SessionEvent::TurnStarted);
    agent.emit(events::user_input(&text));
    f.until(|s| s.assignment.as_ref().unwrap().pause.is_none());
}
fn settle(f: &NeutralFixture, agent: &ScriptedWire) {
    for event in events::report("report-1", writer_report()) {
        agent.emit(event);
    }
    agent.emit(SessionEvent::TurnEnded {
        aborted: false,
        reason: None,
    });
    let SessionCommand::QueryState { request } = agent.command() else {
        panic!("settlement must be reconciled")
    };
    agent.emit(events::idle(&request));
    let settled = f.until(|s| s.assignment.as_ref().unwrap().settled);
    assert_eq!(
        serde_json::to_value(&settled).unwrap()["assignment"]["result"]["candidate_ready"],
        true
    );
}

#[test]
fn pause_cancels_unreceived_steering_and_resume_never_replays_it() {
    for (received, optional) in [(0, "C"), (1, ""), (2, "C")] {
        let f = NeutralFixture::new();
        let agent = f.agents.wire(None);
        start(&f, &agent);
        for text in ["A", "B"] {
            steer(&f, &agent, text);
        }
        for text in ["A", "B"].into_iter().take(received) {
            agent.emit(events::user_input(text));
        }
        f.until(|s| {
            s.assignment
                .as_ref()
                .unwrap()
                .steering_messages
                .iter()
                .filter(|m| m.consumed)
                .count()
                == received
        });

        pause(&f, &agent);
        let paused = assignment(&f);
        let states: Vec<_> = paused
            .steering_messages
            .iter()
            .map(|m| (m.consumed, m.state.clone()))
            .collect();
        let expected: Vec<_> = (0..2)
            .map(|i| {
                if i < received {
                    (true, SteeringState::Accepted)
                } else {
                    (false, SteeringState::Cleared)
                }
            })
            .collect();
        assert_eq!(
            states, expected,
            "received steering stays delivered; the rest is not delivered"
        );
        assert_eq!(paused.root, RootState::Owned);
        assert!(paused.result.is_none(), "pause is not acceptance");
        assert!(agent.try_command().is_none(), "Paused sends nothing");

        resume(
            &f,
            &agent,
            optional,
            if optional.is_empty() { CONTINUE } else { optional },
        );
        assert!(
            agent.try_command().is_none(),
            "not-delivered steering is never replayed"
        );
        assert_eq!(assignment(&f).id, paused.id, "same live conversation");
        settle(&f, &agent);
        if optional.is_empty() {
            let conversation = support::inspect(&f, &paused.id).conversation;
            let resumed = conversation.iter().find(|e| e.text.starts_with(CONTINUE)).unwrap();
            assert_eq!(
                resumed.origin,
                Some(MessageOrigin::Forge),
                "Forge words a Resume without a message"
            );
        }
        assert!(
            assignment(&f)
                .steering_messages
                .iter()
                .filter(|m| !m.consumed)
                .all(|m| m.state == SteeringState::Cleared)
        );
        f.stop(&agent);
    }
}
