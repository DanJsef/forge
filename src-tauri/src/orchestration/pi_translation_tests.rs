//! Pi wire-fixture tests: neutral session commands become Pi RPC records and Pi records become
//! neutral session events. The work-group loop is tested only through the neutral protocol.
use super::pi_translation::{PiRpcSession, PiTranslation, translate};
use super::session_protocol::*;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// Records what the translation writes and replays scripted Pi records.
#[derive(Default)]
struct Wire {
    session_id: Option<String>,
    sent: Arc<Mutex<Vec<Value>>>,
    records: std::collections::VecDeque<Value>,
}
impl PiRpcSession for Wire {
    fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }
    fn initialize(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn configure_report(&mut self, _: Value) -> Result<(), String> {
        Ok(())
    }
    fn send(&mut self, command: Value) -> Result<(), String> {
        self.sent.lock().unwrap().push(command);
        Ok(())
    }
    fn poll(&mut self) -> Result<Option<Value>, String> {
        Ok(self.records.pop_front())
    }
    fn close_input(&mut self) {}
    fn kill(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn root_exited(&mut self) -> Result<bool, String> {
        Ok(false)
    }
}

/// The Pi records `commands` translate to.
fn sent(commands: Vec<SessionCommand>) -> Vec<Value> {
    let wire = Wire::default();
    let sent = wire.sent.clone();
    let mut pi = PiTranslation::new(Box::new(wire));
    for command in commands {
        pi.send(command).unwrap();
    }
    sent.lock().unwrap().clone()
}

/// The neutral events `records` translate to through a live session.
fn polled(records: Vec<Value>) -> Vec<SessionEvent> {
    let mut pi = PiTranslation::new(Box::new(Wire {
        records: records.into(),
        ..Default::default()
    }));
    std::iter::from_fn(|| pi.poll().unwrap()).collect()
}

fn ack(event: &SessionEvent) -> &Acknowledgement {
    match event {
        SessionEvent::Acknowledged(ack) => ack,
        other => panic!("expected an acknowledgement, got {other:?}"),
    }
}

#[test]
fn start_and_steer_are_both_pi_prompts_distinguished_by_streaming_behavior() {
    assert_eq!(
        sent(vec![
            SessionCommand::StartTurn {
                input: "initial".into(),
                text: "Assignment".into()
            },
            SessionCommand::Steer {
                input: "input-1".into(),
                text: "Steering".into()
            },
        ]),
        [
            json!({"id":"initial","type":"prompt","message":"Assignment"}),
            json!({"id":"input-1","type":"prompt","message":"Steering","streamingBehavior":"steer"}),
        ]
    );
    let dispositions: Vec<_> = ["handled", "started", "queued", "future"]
        .iter()
        .map(|d| {
            ack(&translate(
                &json!({"type":"response","id":"initial","success":true,"data":{"disposition":d}}),
            ))
            .disposition
        })
        .collect();
    assert_eq!(
        dispositions,
        [
            Disposition::Handled,
            Disposition::Started,
            Disposition::Queued,
            Disposition::Unsupported
        ]
    );
    let refused = translate(&json!({"type":"response","id":"input-1","success":false}));
    assert_eq!(
        (ack(&refused).request.as_str(), ack(&refused).success),
        ("input-1", Some(false))
    );
}

#[test]
fn disposal_clears_the_queue_then_aborts_and_queue_updates_report_pending_input() {
    assert_eq!(
        sent(vec![
            SessionCommand::CancelQueued {
                request: "clear".into()
            },
            SessionCommand::Interrupt {
                request: "abort".into()
            },
        ]),
        [
            json!({"id":"clear","type":"clear_queue"}),
            json!({"id":"abort","type":"abort"})
        ]
    );
    for (steering, follow_up, pending, empty) in [
        (json!([]), json!([]), false, true),
        (json!(["steer"]), json!([]), true, false),
        (json!([]), json!(["follow"]), true, false),
        (json!(null), json!([]), false, false),
    ] {
        assert_eq!(
            translate(&json!({"type":"queue_update","steering":steering,"followUp":follow_up})),
            SessionEvent::QueueChanged { pending, empty },
            "steering {steering} followUp {follow_up}"
        );
    }
}

/// Pi pauses with clear_queue then abort; a successful clear is swallowed whatever it reports, and
/// only a failed clear surfaces, as the interrupt's refusal.
#[test]
fn pause_clears_then_aborts_and_surfaces_only_a_failed_clear() {
    assert_eq!(
        sent(vec![SessionCommand::InterruptCancellingQueue {
            request: "pause".into()
        }]),
        [
            json!({"id":"pause:clear-queue","type":"clear_queue"}),
            json!({"id":"pause","type":"abort"})
        ]
    );
    let acks: Vec<_> = polled(vec![
        json!({"type":"response","id":"pause:clear-queue","success":true,"data":{"steering":["unattributable"],"followUp":[]}}),
        json!({"type":"response","id":"pause","success":true}),
        json!({"type":"response","id":"pause:clear-queue","success":false}),
    ]).iter().map(|event| (ack(event).request.clone(), ack(event).success)).collect();
    assert_eq!(
        acks,
        [("pause".to_owned(), Some(true)), ("pause".to_owned(), Some(false))]
    );
}

#[test]
fn state_queries_are_idle_only_when_every_pi_activity_field_is_explicitly_idle() {
    assert_eq!(
        sent(vec![SessionCommand::QueryState {
            request: "state-1".into()
        }]),
        [json!({"id":"state-1","type":"get_state"})]
    );
    let idle = json!({"isStreaming":false,"isCompacting":false,"pendingMessageCount":0});
    let state = |data: &Value| {
        ack(&translate(
            &json!({"type":"response","id":"state-1","success":true,"data":data}),
        ))
        .idle
    };
    assert!(state(&idle));
    for (field, busy) in [
        ("isStreaming", json!(true)),
        ("isCompacting", json!(true)),
        ("pendingMessageCount", json!(1)),
        ("isStreaming", json!(null)),
    ] {
        let mut data = idle.clone();
        data[field] = busy.clone();
        assert!(!state(&data), "{field}={busy}");
    }
}

#[test]
fn pi_session_identity_records_are_informational_and_carry_no_content() {
    for record in [
        json!({"type":"session_info_changed","sessionId":"private-session","name":"private native content"}),
        json!({"type":"entry_appended","entry":{"text":"private native content"}}),
    ] {
        assert_eq!(translate(&record), SessionEvent::Informational, "{record}");
    }
}

#[test]
fn the_native_session_id_from_initialization_is_announced_once_as_session_identity() {
    let mut pi = PiTranslation::new(Box::new(Wire {
        session_id: Some("pi-session".into()),
        records: [json!({"type":"agent_start"})].into(),
        ..Default::default()
    }));
    pi.initialize().unwrap();
    assert_eq!(
        std::iter::from_fn(|| pi.poll().unwrap()).collect::<Vec<_>>(),
        [
            SessionEvent::SessionIdentity {
                session_id: "pi-session".into()
            },
            SessionEvent::TurnStarted,
        ]
    );
}

#[test]
fn only_a_verified_successful_report_tool_end_is_a_submitted_report() {
    let payload = json!({"outcome":"complete","explanation":"Done"});
    let end = |error: bool, verified: Value, name: &str| {
        translate(
            &json!({"type":"tool_execution_end","toolCallId":"call-1","toolName":name,
        "isError":error,"forge_report_verified":verified,"result":{"details":{"forge_report_result":{"payload":payload}}}}),
        )
    };
    let SessionEvent::ReportSubmitted {
        tool,
        payload: submitted,
    } = end(false, json!(true), REPORT_TOOL)
    else {
        panic!("verified report")
    };
    assert_eq!(
        (tool.call.as_str(), tool.name.as_deref(), submitted),
        ("call-1", Some(REPORT_TOOL), payload.clone())
    );
    for (error, verified, name) in [
        (true, json!(true), REPORT_TOOL),
        (false, json!(false), REPORT_TOOL),
        (false, json!(null), REPORT_TOOL),
        (false, json!(true), "lookalike"),
    ] {
        assert!(
            matches!(end(error, verified.clone(), name), SessionEvent::ToolEnded(_)),
            "error={error} verified={verified} name={name}"
        );
    }
}

#[test]
fn a_confirm_dialog_is_an_unsupported_interaction_whatever_its_title() {
    for title in ["Forge full-suite capacity", "Other confirm"] {
        let confirm =
            json!({"type":"extension_ui_request","id":"dialog-1","method":"confirm","title":title,"message":"call"});
        assert_eq!(
            translate(&confirm),
            SessionEvent::Failure {
                label: "extension_ui_request".into()
            },
            "{title}"
        );
    }
}

#[test]
fn extension_interactions_and_failed_retries_expose_no_private_native_content() {
    for informational in [
        json!({"type":"extension_ui_request","method":"setStatus","statusText":"private native content"}),
        json!({"type":"extension_ui_request","method":"notify","message":"private native content"}),
        json!({"type":"extension_ui_request","method":"notify","notifyType":"info","message":"private native content"}),
    ] {
        assert_eq!(
            translate(&informational),
            SessionEvent::Informational,
            "{informational}"
        );
    }
    for rejected in [
        json!({"type":"extension_ui_request","method":"confirm","message":"private native content"}),
        json!({"type":"extension_ui_request","method":"future_method","message":"private native content"}),
        json!({"type":"extension_ui_request","method":"notify","notifyType":"error","message":"private native content"}),
        json!({"type":"extension_ui_request","method":"notify","notifyType":"warning","message":"private native content"}),
        json!({"type":"extension_error","error":"private native content"}),
    ] {
        let event = translate(&rejected);
        assert!(matches!(event, SessionEvent::Failure { .. }), "{rejected}");
        assert!(!format!("{event:?}").contains("private native content"), "{event:?}");
    }
    let retry = translate(&json!({"type":"auto_retry_end","success":false,"finalError":"secret diagnostic"}));
    assert_eq!(
        retry,
        SessionEvent::Retry {
            ended: true,
            failed: true
        }
    );
}
