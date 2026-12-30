//! Workflow engine: steering, Agent pause and Resume, Stop, the conversation view and the copyable resume command
//! work for step assignments on Pi and Claude Code.
use super::super::claude_code_tests::{Fixture, ready};
use super::super::scripted_session::{ScriptedWire, events};
use super::super::session_protocol::*;
use super::workflow::{Engine, input, released, step};
use super::*;
use forge_core::{AgentRuntime, StepRole};

/// A one-step ticket workflow on `runtime`; Claude Code preparation checks a fake `claude`.
fn engine(runtime: AgentRuntime) -> (Engine, Fixture) {
    engine_with_mcp(runtime, json!([]))
}

fn engine_with_mcp(runtime: AgentRuntime, servers: Value) -> (Engine, Fixture) {
    let mut implement = step(
        "Implement",
        StepRole::Implementer,
        "Implement the ticket.",
        &[("done", None)],
    );
    implement.runtime = runtime;
    let mut f = Engine::new(vec![implement]);
    let claude = Fixture::new();
    let mut scenario = ready(&claude.root.path().join("bin"));
    scenario["mcp_status"] = json!([{ "mcpServers": servers }]);
    scenario["settings"]["applied"] = json!({"model": "claude-opus-5-5", "effort": "xhigh"});
    let bin = claude.claude("bin", scenario);
    f.0.runtime.claude_code = Arc::new(claude.claude_code(&[&bin], vec![]));
    f.0.runtime.claude_sessions = f.agents.clone();
    (f, claude)
}

fn current(f: &Engine) -> AssignmentSnapshot {
    f.runtime.snapshot().unwrap().assignment.unwrap()
}

fn target(f: &Engine) -> AssignmentTarget {
    AssignmentTarget {
        group_id: f.runtime.snapshot().unwrap().id,
        assignment_id: current(f).id,
    }
}

/// The conversation view's messages to the agent, with who sent each.
pub(super) fn messages(f: &Engine, target: AssignmentTarget) -> Vec<(String, Option<MessageOrigin>)> {
    let page = f.runtime.inspect_assignment(InspectAssignment {
        target,
        offset: Some(0),
        limit: 50,
        conversation_only: Some(true),
    });
    let conversation = page.unwrap().assignment.conversation.into_iter();
    conversation
        .filter(|e| e.kind != "assistant")
        .map(|e| (e.text, e.origin))
        .collect()
}

/// The agent starts the turn it was given and receives `text`.
fn started(agent: &ScriptedWire, (input, text): (String, String)) -> String {
    agent.emit(events::ack(&input, Disposition::Started));
    agent.emit(SessionEvent::TurnStarted);
    agent.emit(events::user_input(&text));
    text
}

#[test]
#[expect(clippy::too_many_lines)]
fn steering_pause_resume_stop_and_the_conversation_work_for_a_step_on_pi_and_claude_code() {
    for (runtime, resume) in [(AgentRuntime::Pi, "--session"), (AgentRuntime::ClaudeCode, "--resume")] {
        let (f, _claude) = engine(runtime);
        let agent = f.agents.wire(Some("RT-2:Implement"));
        f.start();
        let briefing = started(&agent, input(&agent));
        f.until(|s| s.assignment.as_ref().is_some_and(|a| a.input == InputState::Accepted));

        let page = f
            .runtime
            .inspect_assignment(InspectAssignment {
                target: target(&f),
                offset: Some(0),
                limit: 50,
                conversation_only: Some(true),
            })
            .unwrap();
        assert!(
            page.assignment.conversation.iter().any(|e| e.text == briefing),
            "the conversation view shows the briefing: {:?}",
            page.assignment.conversation
        );

        f.runtime
            .send_message(SendMessage {
                target: target(&f),
                expected_input_revision: current(&f).input_revision,
                message: "Use the new helper.".into(),
            })
            .unwrap();
        let SessionCommand::Steer { input: steered, text } = agent.command() else {
            panic!("steering must reach the step's session")
        };
        assert_eq!(text, "Use the new helper.");
        agent.emit(events::ack(&steered, Disposition::Queued));
        agent.emit(events::user_input(&text));
        f.until(|s| {
            s.assignment
                .as_ref()
                .unwrap()
                .steering_messages
                .iter()
                .any(|m| m.consumed)
        });

        f.runtime
            .pause_assignment(PauseAssignment {
                target: target(&f),
                expected_input_revision: current(&f).input_revision,
            })
            .unwrap();
        let SessionCommand::InterruptCancellingQueue { request } = agent.command() else {
            panic!("pause must interrupt the step's session")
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
        let paused = f.until(|s| s.assignment.as_ref().unwrap().pause == Some(PauseState::Paused));
        assert!(
            paused.assignment.unwrap().result.is_none(),
            "a paused step is not settled"
        );

        f.runtime
            .resume_assignment(SendMessage {
                target: target(&f),
                expected_input_revision: current(&f).input_revision,
                message: "Carry on.".into(),
            })
            .unwrap();
        let SessionCommand::QueryState { request } = agent.command() else {
            panic!("Resume must reconcile idle state")
        };
        agent.emit(events::idle(&request));
        assert_eq!(
            started(&agent, input(&agent)),
            "Carry on.",
            "Resume continues the same session"
        );
        f.until(|s| s.assignment.as_ref().unwrap().pause.is_none());
        agent.emit(SessionEvent::SessionIdentity {
            session_id: "step-session".into(),
        });
        let deadline = std::time::Instant::now() + super::scripted_session::HANG_GUARD;
        while f
            .runtime
            .live
            .lock()
            .unwrap()
            .current()
            .unwrap()
            .snapshot
            .assignment
            .as_ref()
            .unwrap()
            .session_id
            .is_none()
        {
            assert!(std::time::Instant::now() < deadline, "the session identity is recorded");
            std::thread::yield_now();
        }
        assert_eq!(
            messages(&f, target(&f)),
            [
                (briefing, Some(MessageOrigin::Forge)),
                ("Use the new helper.".into(), Some(MessageOrigin::Operator)),
                ("Carry on.".into(), Some(MessageOrigin::Operator)),
            ],
            "each message keeps its origin once the runtime repeats it"
        );

        let group_id = f.runtime.snapshot().unwrap().id;
        f.runtime.stop_group(GroupTarget { group_id }).unwrap();
        released(&agent);
        f.until(|s| s.status == GroupStatus::Stopped);
        let stopped = current(&f);
        let path = stopped.workspace.unwrap().path;
        let command = stopped.resume_command.unwrap_or_default();
        assert!(
            command.starts_with(&format!("cd '{path}' && ")) && command.ends_with(&format!("{resume} 'step-session'")),
            "{runtime:?}: {command}"
        );
        let launched = f.agents.claude_code_launches();
        assert_eq!(
            launched.len(),
            usize::from(runtime == AgentRuntime::ClaudeCode),
            "{launched:?}"
        );
    }
}

#[test]
fn preparation_reports_claude_code_problems_against_the_step_that_would_inherit_them() {
    let (f, _claude) = engine_with_mcp(
        AgentRuntime::ClaudeCode,
        json!([{"name": "broken", "status": "failed", "error": "spawn ENOENT"}]),
    );
    let prepared = f.runtime.prepare_launch(f.request.clone()).unwrap();
    let roles = &prepared.native.claude_code.unwrap().steps;
    let implement = roles.iter().find(|r| r.label == "Ticket · Implement").unwrap();
    assert!(
        implement
            .problems
            .iter()
            .any(|p| p.contains("MCP server broken failed to start")),
        "{roles:?}"
    );
    assert!(
        prepared.problems.iter().any(|p| p.contains("MCP server broken")),
        "{:?}",
        prepared.problems
    );
}
