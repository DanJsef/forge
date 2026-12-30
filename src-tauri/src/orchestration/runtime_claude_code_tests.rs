//! Work groups whose roles run on Claude Code beside Pi, through scripted neutral sessions.
use super::super::claude_code_tests::{Fixture, ready};
use super::super::session_protocol::{Disposition, Message, MessagePhase, MessageRole, MessageStop, SessionEvent};
use super::support::{self as n, Agent, Loop, Prompt, inspect, interrupt_cancelling_queue, wire};
use super::*;
use forge_core::AgentRuntime;

/// A loop fixture running `workflow` with the named steps (and "Merger") on Claude Code; preparation checks a
/// fake `claude`, launches are scripted.
fn mixed_workflow(mut workflow: forge_core::Workflow, steps: &[&str]) -> (Loop, Fixture) {
    let mut f = Loop::new();
    let claude = Fixture::new();
    let mut scenario = ready(&claude.root.path().join("bin"));
    scenario["mcp_status"] = json!([{"mcpServers": []}]);
    scenario["settings"]["applied"] = json!({"model": "claude-opus-5-5", "effort": "xhigh"});
    let bin = claude.claude("bin", scenario);
    f.runtime.claude_code = Arc::new(claude.claude_code(&[&bin], vec![]));
    f.runtime.claude_sessions = f.agents.clone();
    let settings = f.store.project_execution_settings("RT").unwrap();
    for step in workflow
        .preparation
        .iter_mut()
        .chain(&mut workflow.ticket)
        .chain(&mut workflow.combined)
        .filter(|step| steps.contains(&step.name.as_str()))
    {
        step.runtime = AgentRuntime::ClaudeCode;
    }
    if steps.contains(&"Merger") {
        workflow.merger.runtime = AgentRuntime::ClaudeCode;
    }
    f.store
        .update_project_execution_settings(forge_core::UpdateProjectExecutionSettings {
            project_prefix: "RT".into(),
            workflow_id: f.store.default_workflow("RT").unwrap().id,
            request_key: super::super::runtime::identity(),
            expected_revision: settings.revision,
            workflow,
        })
        .unwrap();
    (f, claude)
}

/// One Implement step, then a combined Review whose Standards target has its own `agent` and Spec the step's.
fn standards_agent(agent: forge_core::AgentSelection) -> forge_core::Workflow {
    use super::workflow::step;
    use forge_core::{StepRole, StepTarget};
    let mut review = step("Review", StepRole::Reviewer, "", &[("approved", None)]);
    review.targets = [("Standards", Some(agent)), ("Spec", None)]
        .map(|(name, agent)| StepTarget {
            name: name.into(),
            target: format!("Check the {name}."),
            agent,
        })
        .into();
    forge_core::Workflow {
        ticket: vec![step(
            "Implement",
            StepRole::Implementer,
            "Implement it.",
            &[("done", None)],
        )],
        combined: vec![review],
        ..Default::default()
    }
}

#[test]
fn each_parallel_target_launches_with_its_own_agent_or_the_steps() {
    use super::workflow::{input, play, released, report, turn};
    let workflow = standards_agent(forge_core::AgentSelection {
        runtime: AgentRuntime::ClaudeCode,
        ..Default::default()
    });
    let (f, _claude) = mixed_workflow(workflow, &[]);
    let standards = wire(&f, "feature:Review · Standards");
    let spec = wire(&f, "feature:Review · Spec");
    let group = f.start();
    let checked: Vec<_> = group
        .native
        .profiles
        .iter()
        .map(|p| (p.label.as_str(), p.configured.runtime))
        .collect();
    assert_eq!(
        checked,
        [
            ("Ticket · Implement", AgentRuntime::Pi),
            ("Combined · Review · Standards", AgentRuntime::ClaudeCode),
            ("Combined · Review", AgentRuntime::Pi),
            ("Integration · Merger", AgentRuntime::Pi),
        ]
    );
    turn(&f.agent, "", Some(report("done", "Implemented.")), |_| {});
    released(&f.agent);
    for target in [&standards, &spec] {
        play(target, input(target), "", Some(report("approved", "Fine.")), |_| {});
    }
    released(&standards);
    released(&spec);
    f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(f.agents.claude_code_launches(), ["Review · Standards"]);
}

#[test]
fn a_preparation_problem_names_the_step_and_the_target() {
    let workflow = standards_agent(forge_core::AgentSelection {
        reasoning: Some("max".into()),
        ..Default::default()
    });
    let (f, _claude) = mixed_workflow(workflow, &[]);
    let prepared = f.runtime.prepare_launch(f.request.clone()).unwrap();
    assert_eq!(
        prepared.problems,
        ["Combined · Review · Standards: Explicit reasoning 'max' is unsupported."]
    );
}

/// `mixed_workflow` on the default workflow.
fn mixed(steps: &[&str]) -> (Loop, Fixture) {
    mixed_workflow(forge_core::Workflow::default(), steps)
}

#[test]
fn a_mixed_runtime_group_runs_each_step_on_its_own_runtime_to_completion() {
    use super::workflow::{released, report, step, turn};
    use forge_core::StepRole;
    let workflow = forge_core::Workflow {
        ticket: vec![step(
            "Implement",
            StepRole::Implementer,
            "Implement it.",
            &[("done", None)],
        )],
        combined: vec![step("Review", StepRole::Reviewer, "Review it.", &[("approved", None)])],
        ..Default::default()
    };
    let (f, _claude) = mixed_workflow(workflow, &["Implement"]);
    let review = wire(&f, "feature:Review");
    f.start();
    turn(&f.agent, "", Some(report("done", "Implemented.")), |_| {});
    f.until(|s| s.integrated.len() == 1);
    released(&f.agent);
    turn(&review, "", Some(report("approved", "Fine.")), |_| {});
    released(&review);
    let done = f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(f.store.get_ticket("RT-2").unwrap().ticket.stage, Stage::Done);
    assert_eq!(f.agents.claude_code_launches(), ["Implement"], "Review ran on Pi");
    let implementer = done.assignments.iter().find(|a| a.label == "Implement").unwrap();
    let profile = inspect(&f, &implementer.id).profile;
    assert_eq!(
        (
            profile.configured.runtime,
            profile.model.as_deref(),
            profile.reasoning.as_deref()
        ),
        (AgentRuntime::ClaudeCode, Some("claude-opus-5-5"), Some("xhigh"))
    );
}

#[test]
fn an_all_claude_code_group_launches_without_pi_and_steers_pauses_and_resumes_like_pi() {
    let (f, _claude) = mixed(&["Implement", "Verify", "Review", "Ponytail", "Fix", "Repair", "Merger"]);
    let prepared = f.runtime.prepare_launch(f.request.clone()).unwrap();
    assert!(prepared.problems.is_empty(), "{:?}", prepared.problems);
    assert!(
        prepared.native.tuple.is_none(),
        "an all-Claude Code group never needs Pi"
    );
    let (target, _) = running(
        &f,
        f.runtime
            .start(StartGroup {
                preparation_id: prepared.id,
            })
            .unwrap(),
    );
    let current = |f: &Loop| f.runtime.snapshot().unwrap().assignment.unwrap();

    f.runtime
        .send_message(SendMessage {
            target: target.clone(),
            expected_input_revision: current(&f).input_revision,
            message: "received".into(),
        })
        .unwrap();
    let delivered = steer(&f, "received");
    f.agent.user("received");
    f.until(|s| {
        s.assignment
            .as_ref()
            .unwrap()
            .steering_messages
            .iter()
            .any(|m| m.text == "received" && m.consumed)
    });
    f.runtime
        .send_message(SendMessage {
            target: target.clone(),
            expected_input_revision: current(&f).input_revision,
            message: "unreceived".into(),
        })
        .unwrap();
    steer(&f, "unreceived");
    assert!(delivered.steer);

    f.runtime
        .pause_assignment(PauseAssignment {
            target: target.clone(),
            expected_input_revision: current(&f).input_revision,
        })
        .unwrap();
    let request = interrupt_cancelling_queue(&f.agent);
    f.agent.ack(&request, Disposition::Handled);
    f.agent.emit(SessionEvent::TurnEnded {
        aborted: true,
        reason: None,
    });
    f.agent.idle();
    let paused = f
        .until(|s| s.assignment.as_ref().unwrap().pause == Some(PauseState::Paused))
        .assignment
        .unwrap();
    let states: Vec<_> = paused
        .steering_messages
        .iter()
        .map(|m| (m.text.as_str(), m.state.clone()))
        .collect();
    assert_eq!(
        states,
        [
            ("received", SteeringState::Accepted),
            ("unreceived", SteeringState::Cleared)
        ]
    );

    f.runtime
        .resume_assignment(SendMessage {
            target,
            expected_input_revision: paused.input_revision,
            message: "carry on".into(),
        })
        .unwrap();
    f.agent.idle();
    assert_eq!(
        f.prompt().text,
        "carry on",
        "Resume continues the same live session with the new message only"
    );
    assert_eq!(f.agents.claude_code_launches(), ["Implement"]);
    f.stop();
}

#[test]
fn pause_is_unavailable_with_an_explanation_when_claude_code_lacks_the_interrupt_capability() {
    let (f, _claude) = mixed(&["Implement"]);
    let (target, _) = running(&f, f.start());
    let reason = "Pause is unavailable: this Claude Code installation lacks the interrupt_cancel_queued_v1 interrupt capability.";
    f.agent.emit(SessionEvent::PauseUnavailable { reason: reason.into() });
    let a = f
        .until(|s| s.assignment.as_ref().unwrap().pause_unavailable.is_some())
        .assignment
        .unwrap();
    assert_eq!(a.pause_unavailable.as_deref(), Some(reason));
    let refused = f
        .runtime
        .pause_assignment(PauseAssignment {
            target: target.clone(),
            expected_input_revision: a.input_revision,
        })
        .unwrap_err();
    assert_eq!(refused.to_string(), reason);
    f.runtime
        .send_message(SendMessage {
            target,
            expected_input_revision: a.input_revision,
            message: "still steerable".into(),
        })
        .unwrap();
    steer(&f, "still steerable");
    f.stop();
}

#[test]
fn an_unfinished_claude_code_implementer_is_continued_twice_before_attention() {
    let (f, _claude) = mixed(&["Implement"]);
    f.runtime.live.lock().unwrap().automatic_continuation_limit = None;
    f.start();
    let mut prompt = f.prompt();
    // The turn ends without a report.
    let gave_up = |prompt: &Prompt| f.agent.user(&prompt.text);
    for round in 1..=2 {
        gave_up(&prompt);
        f.agent.ack(&prompt.input, Disposition::Started);
        f.agent.settled();
        f.agent.idle();
        prompt = super::support::prompt(&f.agent);
        assert!(
            prompt.steer
                && prompt
                    .text
                    .starts_with(&format!("Forge automatic continuation {round} of 2")),
            "{prompt:?}"
        );
        assert_eq!(f.runtime.snapshot().unwrap().status, GroupStatus::Running);
    }
    gave_up(&prompt);
    let s = super::support::reconcile(&f, &f.agent, &prompt);
    assert_eq!(s.status, GroupStatus::Attention);
    assert!(f.agent.try_command().is_none(), "the operator decides after the bound");
    assert_eq!(
        f.agents.claude_code_launches(),
        ["Implement"],
        "continuation stays in the same live session"
    );
    f.stop();
}

/// Starts the implementer's turn and waits until its input is accepted.
fn running(f: &Loop, s: GroupSnapshot) -> (AssignmentTarget, Prompt) {
    let t = f.prompt();
    f.agent.ack(&t.input, Disposition::Started);
    f.agent.user(&t.text);
    let a = f
        .until(|s| s.assignment.as_ref().is_some_and(|a| a.input == InputState::Accepted))
        .assignment
        .unwrap();
    (
        AssignmentTarget {
            group_id: s.id,
            assignment_id: a.id,
        },
        t,
    )
}

/// The loop sends `text` as steering; the agent acknowledges it as queued.
fn steer(f: &Loop, text: &str) -> Prompt {
    let p = super::support::prompt(&f.agent);
    assert!(p.steer && p.text == text, "{p:?}");
    f.agent.ack(&p.input, Disposition::Queued);
    f.until(|s| {
        s.assignment
            .as_ref()
            .unwrap()
            .steering_messages
            .iter()
            .any(|m| m.text == text && m.state == SteeringState::Accepted)
    });
    p
}

#[test]
fn a_reached_usage_limit_needs_the_operator_with_its_reset_time_and_is_never_retried() {
    let (f, _claude) = mixed(&["Implement"]);
    f.start();
    let p = f.prompt();
    n::started(&f.agent, &p);
    f.agent.emit(n::user_input(&p.text));
    f.agent.emit(SessionEvent::UsageLimit {
        resets_at: Some(1_796_400_000),
        message: "You've hit your limit · resets 5pm (Europe/Prague)".into(),
    });
    for (phase, stop) in [
        (MessagePhase::Start, None),
        (MessagePhase::End, Some(MessageStop::Error)),
    ] {
        f.agent.emit(SessionEvent::Message(Message {
            phase,
            role: MessageRole::Assistant,
            content: vec![],
            stop,
            prose: None,
            tool: None,
            log: "usage limit".into(),
        }));
    }
    f.agent.emit(SessionEvent::TurnEnded {
        aborted: true,
        reason: None,
    });
    let s = f.until(|s| s.assignment.as_ref().is_some_and(|a| !a.attention.is_empty()));
    assert_eq!(s.status, GroupStatus::Attention);
    assert_eq!(
        s.assignment.unwrap().attention,
        [
            "Subscription usage limit reached: You've hit your limit · resets 5pm (Europe/Prague). \
        It resets at 2026-12-04 16:00 UTC. Forge will not wait or retry automatically; no result was accepted."
        ]
    );
    // The session is disposed; nothing is resent or relaunched.
    n::disposal(&f.agent);
    f.agent.exit();
    f.until(|s| s.assignment.as_ref().unwrap().root == RootState::Exited);
    assert_eq!(f.agents.claude_code_launches(), ["Implement"]);
    assert!(f.agent.try_command().is_none());
    f.stop();
}

#[test]
fn a_released_claude_code_session_offers_resume_by_session_id_in_its_worktree() {
    let (f, claude) = mixed(&["Implement"]);
    f.start();
    f.prompt();
    f.agent.emit(SessionEvent::SessionIdentity {
        session_id: "claude-session".into(),
    });
    f.stop();
    let a = inspect(&f, &f.runtime.snapshot().unwrap().assignment.unwrap().id);
    let path = a.workspace.unwrap().path;
    // The frozen installation, not whichever `claude` is first on the operator's PATH.
    let executable = claude.root.path().join("bin/claude");
    assert_eq!(
        a.resume_command.as_deref(),
        Some(format!("cd '{path}' && '{}' --resume 'claude-session'", executable.display()).as_str())
    );
}

#[test]
fn work_group_preflight_and_start_block_without_valid_forge_cli_and_pass_when_present() {
    use std::os::unix::fs::PermissionsExt;

    let mut f = Loop::new();
    let empty_bin = tempfile::tempdir().unwrap();
    // No `forge` is on the operator's PATH at any point: only the app's own counts.
    let operator_bin = tempfile::tempdir().unwrap();
    f.runtime.desktop_path = operator_bin.path().as_os_str().to_os_string();
    f.runtime.agent_cli.path = empty_bin.path().join("forge");

    // 1. Missing `forge` -> prepare_launch records problem and start blocks.
    let prepared = f.runtime.prepare_launch(f.request.clone()).unwrap();
    assert!(
        prepared.problems.iter().any(|p| p.contains("forge")),
        "expected forge problem when missing, got: {:?}",
        prepared.problems
    );
    let err = f
        .runtime
        .start(StartGroup {
            preparation_id: prepared.id,
        })
        .unwrap_err();
    assert!(
        err.to_string().contains("forge") || err.to_string().contains("problem"),
        "{err}"
    );

    // 2. Non-executable `forge` -> prepare_launch records problem and start blocks.
    let forge_path = empty_bin.path().join("forge");
    std::fs::write(&forge_path, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&forge_path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let prepared = f.runtime.prepare_launch(f.request.clone()).unwrap();
    assert!(
        prepared.problems.iter().any(|p| p.contains("forge")),
        "expected forge problem when non-executable, got: {:?}",
        prepared.problems
    );
    assert!(
        f.runtime
            .start(StartGroup {
                preparation_id: prepared.id,
            })
            .is_err()
    );

    // 3. Invalid `forge` (non-Forge output) -> prepare_launch records problem and start blocks.
    std::fs::write(&forge_path, "#!/bin/sh\necho 'not forge'\n").unwrap();
    std::fs::set_permissions(&forge_path, std::fs::Permissions::from_mode(0o755)).unwrap();
    let prepared = f.runtime.prepare_launch(f.request.clone()).unwrap();
    assert!(
        prepared.problems.iter().any(|p| p.contains("forge")),
        "expected forge problem when invalid, got: {:?}",
        prepared.problems
    );
    assert!(
        f.runtime
            .start(StartGroup {
                preparation_id: prepared.id,
            })
            .is_err()
    );

    // 4. Valid `forge` stub -> prepare_launch has no problems and start succeeds.
    super::super::installations::write_forge_cli_stub(empty_bin.path());
    let prepared = f.runtime.prepare_launch(f.request.clone()).unwrap();
    assert!(
        prepared.problems.is_empty(),
        "unexpected problems: {:?}",
        prepared.problems
    );
    f.runtime
        .start(StartGroup {
            preparation_id: prepared.id,
        })
        .unwrap();
    f.stop();
}
