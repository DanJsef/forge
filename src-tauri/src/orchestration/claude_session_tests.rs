//! Claude Code sessions against the fake `claude` (`fake-claude-session.mjs`) and the recorded
//! FG-153 wire fixtures: launch, event translation, Forge's tools, reviewer permissions and Stop.
use super::{
    EffectiveProfile,
    claude_code::ClaudeCode,
    claude_session::ClaudeCodeLauncher,
    claude_translation::{ClaudeTranslation, uuid},
    process::Process,
    session_protocol::*,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

struct Fake {
    root: tempfile::TempDir,
    executable: PathBuf,
}

impl Fake {
    fn new(scenario: Value) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let node = super::claude_code_tests::fake_node();
        let mut scenario = scenario;
        for file in ["args", "env", "log"] {
            scenario[format!("{file}_file")] = json!(root.path().join(format!("{file}.jsonl")));
        }
        let scenario_path = root.path().join("scenario.json");
        fs::write(&scenario_path, scenario.to_string()).unwrap();
        let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/orchestration/fake-claude-session.mjs");
        let executable = root.path().join("claude");
        fs::write(
            &executable,
            format!(
                "#!/bin/sh\nexec '{}' '{}' '{}' \"$@\"\n",
                node.display(),
                fake.display(),
                scenario_path.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
        Self { root, executable }
    }
    fn launch(&self, profile: &EffectiveProfile) -> Box<dyn AgentSession> {
        self.reopen(profile, None)
    }
    fn reopen(&self, profile: &EffectiveProfile, session_id: Option<&str>) -> Box<dyn AgentSession> {
        let mut session = self.spawn(profile, session_id);
        session.initialize().unwrap();
        session
    }
    fn spawn(&self, profile: &EffectiveProfile, session_id: Option<&str>) -> Box<dyn AgentSession> {
        let worktree = self.root.path().join("worktree");
        fs::create_dir_all(&worktree).unwrap();
        ClaudeCode::default()
            .launch(
                self.executable.to_str().unwrap(),
                worktree.to_str().unwrap(),
                profile,
                session_id,
                Arc::new(AtomicBool::new(false)),
            )
            .unwrap_or_else(|e| panic!("{}", e.message))
    }
    fn lines(&self, file: &str) -> Vec<Value> {
        fs::read_to_string(self.root.path().join(file))
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }
}

fn profile(role: &str, model: Option<&str>, reasoning: Option<&str>) -> EffectiveProfile {
    EffectiveProfile {
        label: role.into(),
        configured: forge_core::AgentSelection {
            runtime: forge_core::AgentRuntime::ClaudeCode,
            model: None,
            reasoning: None,
        },
        model: model.map(Into::into),
        reasoning: reasoning.map(Into::into),
        supported_reasoning: vec![],
        problems: vec![],
    }
}

/// Polls until `done` matches an event, returning everything observed.
#[track_caller]
fn until(session: &mut Box<dyn AgentSession>, done: impl Fn(&SessionEvent) -> bool) -> Vec<SessionEvent> {
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut events = vec![];
    while Instant::now() < deadline {
        if let Some(event) = session.poll().unwrap() {
            let finished = done(&event);
            events.push(event);
            if finished {
                return events;
            }
        } else {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    panic!("event not observed; saw {events:#?}");
}

fn start(session: &mut Box<dyn AgentSession>, context: Value) {
    session.send(SessionCommand::ConfigureReport(context)).unwrap();
    session
        .send(SessionCommand::StartTurn {
            input: "initial".into(),
            text: "Do the work.".into(),
        })
        .unwrap();
}

#[test]
fn a_writer_runs_headless_in_its_worktree_with_the_frozen_profile_and_bypass_permissions() {
    let fake = Fake::new(json!({"turns": []}));
    let session = fake.launch(&profile("implementer", Some("claude-haiku-5-5"), Some("high")));
    drop(session);
    let args: Vec<String> = serde_json::from_value(fake.lines("args.jsonl")[0].clone()).unwrap();
    for expected in [
        ["--input-format", "stream-json"],
        ["--output-format", "stream-json"],
        ["--model", "claude-haiku-5-5"],
        ["--effort", "high"],
        ["--permission-mode", "bypassPermissions"],
    ] {
        assert!(
            args.windows(2).any(|pair| pair == expected),
            "{expected:?} missing from {args:?}"
        );
    }
    for flag in [
        "-p",
        "--verbose",
        "--replay-user-messages",
        "--include-partial-messages",
    ] {
        assert!(args.iter().any(|a| a == flag), "{flag} missing");
    }
    assert!(
        !args.iter().any(|a| a == "--bare"
            || a == "--tools"
            || a == "--no-session-persistence"
            || a == "--append-system-prompt")
    );
    // Forge's MCP server was registered and its handshake answered before initialize returned.
    let log = fake.lines("log.jsonl");
    assert_eq!(log[0]["request"]["sdkMcpServers"], json!(["forge"]));
    assert_eq!(
        log[1]["response"]["response"]["mcp_response"]["result"]["serverInfo"]["name"],
        "forge"
    );
}

#[test]
fn reopening_a_session_resumes_it_by_id_with_the_same_profile_and_report_tool() {
    let fake = Fake::new(json!({"turns": []}));
    let profile = profile("implementer", Some("claude-haiku-5-5"), Some("high"));
    drop(fake.launch(&profile));
    drop(fake.reopen(&profile, Some("session-1")));
    let args: Vec<Vec<String>> = fake
        .lines("args.jsonl")
        .into_iter()
        .map(|line| serde_json::from_value(line).unwrap())
        .collect();
    let (same, resumed) = args[1].split_at(args[0].len());
    assert_eq!(same, args[0], "the same launch otherwise");
    assert_eq!(resumed, ["--resume", "session-1"]);
    let registered = fake
        .lines("log.jsonl")
        .iter()
        .filter(|l| l["request"]["sdkMcpServers"] == json!(["forge"]))
        .count();
    assert_eq!(registered, 2, "both sessions offer Forge's tools");
}

#[test]
fn a_session_claude_code_no_longer_has_fails_to_open() {
    let fake = Fake::new(json!({"turns": [], "sessions_gone": true}));
    let mut session = fake.spawn(&profile("implementer", None, None), Some("session-1"));
    let error = session.initialize().unwrap_err();
    assert!(error.contains("exited during startup"), "{error}");
}

#[test]
fn implementer_and_reviewer_steps_launch_alike_unable_to_wait_on_background_work() {
    for role in ["Implement", "Review"] {
        let fake = Fake::new(json!({"turns": []}));
        drop(fake.launch(&profile(role, None, None)));
        let args: Vec<String> = serde_json::from_value(fake.lines("args.jsonl")[0].clone()).unwrap();
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--disallowedTools", "Monitor,ScheduleWakeup,CronCreate"]),
            "{role}: {args:?}"
        );
        // Settings files can override the process environment, but not `--settings` (managed settings aside).
        let settings = args
            .windows(2)
            .find(|pair| pair[0] == "--settings")
            .map(|pair| serde_json::from_str::<Value>(&pair[1]).unwrap());
        let expected_settings =
            json!({"env": {"CLAUDE_CODE_DISABLE_BACKGROUND_TASKS": "1", "BASH_MAX_TIMEOUT_MS": "2700000"}});
        assert_eq!(settings, Some(expected_settings), "{role}: {args:?}");
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--permission-mode", "bypassPermissions"]),
            "{role}: {args:?}"
        );
        assert_eq!(args.iter().filter(|a| *a == "--settings").count(), 1, "{role}");
        let env = &fake.lines("env.jsonl")[0];
        assert_eq!(env["CLAUDE_CODE_DISABLE_BACKGROUND_TASKS"], "1", "{role}");
        assert_eq!(env["BASH_MAX_TIMEOUT_MS"], "2700000", "{role}");
        assert!(env.get("BASH_DEFAULT_TIMEOUT_MS").is_none(), "{role}");
    }
}

#[test]
fn an_inherited_effort_is_not_passed_and_a_turn_translates_to_the_neutral_conversation() {
    let fake = Fake::new(json!({"turns": [[{"text": "All done."}]]}));
    let mut session = fake.launch(&profile("Explore", Some("claude-haiku-5-5"), None));
    start(&mut session, step_context());
    let events = until(&mut session, |e| matches!(e, SessionEvent::TurnEnded { .. }));
    let args: Vec<String> = serde_json::from_value(fake.lines("args.jsonl")[0].clone()).unwrap();
    assert!(!args.iter().any(|a| a == "--effort"));
    assert!(events.iter().any(|e| matches!(e, SessionEvent::Acknowledged(a) if a.request == "initial" && a.success == Some(true) && a.disposition == Disposition::Started)));
    assert!(events.iter().any(|e| matches!(e, SessionEvent::SessionIdentity { session_id } if session_id == "00000000-0000-4000-8000-0000000000aa")));
    assert!(events.iter().any(
        |e| matches!(e, SessionEvent::Message(m) if m.role == MessageRole::User && m.phase == MessagePhase::Start
        && m.content == vec![super::ConversationBlock::Text { text: "Do the work.".into() }])
    ));
    assert!(events.iter().any(|e| matches!(e, SessionEvent::AssistantDelta { index: Some(0), delta: BlockDelta::Text(Some(t)) } if t == "All done.")));
    assert!(events.iter().any(|e| matches!(e, SessionEvent::Message(m) if m.role == MessageRole::Assistant && m.prose.as_deref() == Some("All done."))));
    assert_eq!(
        events.last(),
        Some(&SessionEvent::TurnEnded {
            aborted: false,
            reason: Some("completed".into())
        })
    );
    session
        .send(SessionCommand::QueryState {
            request: "state-1".into(),
        })
        .unwrap();
    let idle = until(
        &mut session,
        |e| matches!(e, SessionEvent::Acknowledged(a) if a.request == "state-1"),
    );
    assert!(matches!(idle.last(), Some(SessionEvent::Acknowledged(a)) if a.idle));
}

fn step_context() -> Value {
    json!({"outcomes": ["approved", "changes_required", "needs_attention"]})
}

#[test]
fn a_reviewer_step_launches_as_a_writer_and_reports_only_a_declared_outcome_and_a_summary() {
    let accepted = json!({"outcome": "changes_required", "summary": "Rename the helper."});
    let fake = Fake::new(json!({"turns": [[
        {"tool": "mcp__forge__forge_report_result", "input": {"outcome": "ship", "summary": "Fine."}},
        {"tool": "mcp__forge__forge_report_result", "input": {"outcome": "approved", "summary": " "}},
        {"tool": "mcp__forge__forge_report_result", "input": {"outcome": "approved"}},
        {"tool": "mcp__forge__forge_report_result", "input": accepted},
    ]]}));
    let mut session = fake.launch(&profile("Review", None, None));
    start(&mut session, step_context());
    let events = until(&mut session, |e| matches!(e, SessionEvent::TurnEnded { .. }));
    let rejections: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::ToolEnded(t) if t.failed => t.output.clone(),
            _ => None,
        })
        .collect();
    assert_eq!(rejections.len(), 3, "{rejections:?}");
    assert!(rejections[0].contains("report.outcome: expected approved|changes_required|needs_attention"));
    assert!(rejections[1].contains("report.summary: expected nonblank string"));
    assert!(rejections[2].contains("report.summary: required"));
    let submitted: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::ReportSubmitted { payload, .. } => Some(payload),
            _ => None,
        })
        .collect();
    assert_eq!(submitted, [&accepted]);
    let args: Vec<String> = serde_json::from_value(fake.lines("args.jsonl")[0].clone()).unwrap();
    assert!(
        args.windows(2).any(|w| w == ["--permission-mode", "bypassPermissions"]),
        "{args:?}"
    );
    assert!(
        !args.iter().any(|a| a == "--tools" || a == "--append-system-prompt"),
        "{args:?}"
    );
}

#[test]
fn a_changed_report_context_after_listing_tells_claude_code_to_list_tools_again() {
    let mut translation = ClaudeTranslation::default();
    let list = |id: u64| {
        json!({"type": "control_request", "request_id": format!("cli-{id}"), "request": {"subtype": "mcp_message", "server_name": "forge",
        "message": {"jsonrpc": "2.0", "id": id, "method": "tools/list"}}})
    };
    let first = json!({"outcomes": ["done", "needs_attention"]});
    assert_eq!(
        translation
            .command(SessionCommand::ConfigureReport(first.clone()))
            .unwrap(),
        Vec::<Value>::new(),
        "nothing was listed yet"
    );
    translation.record(&list(1)).unwrap();
    assert_eq!(
        translation.command(SessionCommand::ConfigureReport(first)).unwrap(),
        Vec::<Value>::new(),
        "an unchanged context needs no relisting"
    );

    let second = json!({"outcomes": ["approved", "needs_attention"]});
    let records = translation
        .command(SessionCommand::ConfigureReport(second.clone()))
        .unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["type"], "control_request");
    assert_eq!(
        records[0]["request"],
        json!({"subtype": "mcp_message", "server_name": "forge", "message": {"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}})
    );
    // Claude Code's reply to the notification is not an acknowledgement the loop awaits.
    translation.record(&json!({"type": "control_response", "response": {"subtype": "success", "request_id": records[0]["request_id"], "response": {"mcp_response": {"jsonrpc": "2.0", "result": {}, "id": 0}}}})).unwrap();
    assert_eq!(translation.next_event(false), None);
    let relisted = translation.record(&list(2)).unwrap();
    let description = relisted[0]["response"]["response"]["mcp_response"]["result"]["tools"][0]["description"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(description.ends_with(&second.to_string()), "{description}");
}

#[test]
fn a_reached_usage_limit_is_reported_with_its_reset_time() {
    let text = "You've hit your limit · resets 5pm (Europe/Prague)";
    let fake = Fake::new(json!({"turns": [[{"usage_limit": {"text": text, "resetsAt": 1_796_400_000}}]]}));
    let mut session = fake.launch(&profile("implementer", None, None));
    start(&mut session, step_context());
    let events = until(&mut session, |e| matches!(e, SessionEvent::TurnEnded { .. }));
    let limit = events.iter().position(|e| {
        *e == SessionEvent::UsageLimit {
            resets_at: Some(1_796_400_000),
            message: text.into(),
        }
    });
    let failed = events
        .iter()
        .position(|e| matches!(e, SessionEvent::Message(m) if m.stop.is_some()));
    assert!(
        limit.is_some() && limit < failed,
        "the usage limit precedes the failed message: {events:#?}"
    );
    assert_eq!(
        events.last(),
        Some(&SessionEvent::TurnEnded {
            aborted: true,
            reason: Some("api_error".into())
        })
    );
}

#[test]
fn user_messages_sent_back_to_back_get_distinct_uuids() {
    let tick = 1_796_400_000_123_456_789;
    assert_ne!(
        uuid(1, tick),
        uuid(2, tick),
        "messages within one clock tick must not share a uuid"
    );
}

#[test]
fn a_rejected_rate_limit_event_feeds_one_usage_limit_attention() {
    let mut translation = ClaudeTranslation::default();
    let info = |status: &str| json!({"type": "rate_limit_event", "rate_limit_info": {"status": status, "resetsAt": 1_767_243_600, "rateLimitType": "five_hour", "overageStatus": "rejected"}});
    translation.record(&info("allowed")).unwrap();
    assert_eq!(
        translation.next_event(false),
        None,
        "an allowed limit, even with overage rejected, is not a reached limit"
    );
    translation.record(&info("rejected")).unwrap();
    assert_eq!(
        translation.next_event(false),
        Some(SessionEvent::UsageLimit {
            resets_at: Some(1_767_243_600),
            message: String::new()
        })
    );
    translation.record(&json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "You've hit your limit"}]}, "parent_tool_use_id": null,
        "error": "rate_limit", "api_error": "usage_limit_reached", "api_error_params": {"rate_limit_info": {"resetsAt": 1_767_243_600}}})).unwrap();
    let mut later = vec![];
    while let Some(event) = translation.next_event(false) {
        later.push(event);
    }
    assert!(
        !later.iter().any(|e| matches!(e, SessionEvent::UsageLimit { .. })),
        "the same limit is reported once: {later:#?}"
    );
}

#[test]
fn stop_interrupts_the_turn_closes_input_and_observes_root_exit() {
    let fake = Fake::new(json!({"turns": [[{"text": "Working."}, {"hang": true}]]}));
    let mut session = fake.launch(&profile("implementer", None, None));
    start(&mut session, step_context());
    until(
        &mut session,
        |e| matches!(e, SessionEvent::Message(m) if m.prose.is_some()),
    );
    session
        .send(SessionCommand::CancelQueued {
            request: "clear".into(),
        })
        .unwrap();
    session
        .send(SessionCommand::Interrupt {
            request: "abort".into(),
        })
        .unwrap();
    // The first interrupt may end the turn before the second is acknowledged.
    let mut events = until(&mut session, |e| matches!(e, SessionEvent::TurnEnded { .. }));
    if !events
        .iter()
        .any(|e| matches!(e, SessionEvent::Acknowledged(a) if a.request == "abort"))
    {
        events.extend(until(
            &mut session,
            |e| matches!(e, SessionEvent::Acknowledged(a) if a.request == "abort"),
        ));
    }
    for request in ["clear", "abort"] {
        assert!(
            events
                .iter()
                .any(|e| matches!(e, SessionEvent::Acknowledged(a) if a.request == request && a.success == Some(true))),
            "{request}"
        );
    }
    assert!(events.contains(&SessionEvent::TurnEnded {
        aborted: true,
        reason: Some("aborted_streaming".into())
    }));
    assert!(
        session.process_id().and_then(Process::running).is_some(),
        "its process can be recognized again"
    );
    session.send(SessionCommand::CloseInput).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !session.root_exited().unwrap() {
        assert!(Instant::now() < deadline, "claude did not exit after input closed");
        std::thread::sleep(Duration::from_millis(10));
    }
    let sent = fake.lines("log.jsonl");
    assert!(
        sent.iter()
            .any(|l| l["request"] == json!({"subtype": "interrupt", "cancel_queued": true}))
    );
    assert!(sent.iter().any(|l| l["request"] == json!({"subtype": "interrupt"})));
}

#[test]
fn steering_reaches_a_busy_agent_after_its_tool_call_in_send_order_and_starts_an_idle_agents_turn() {
    let fake = Fake::new(json!({"turns": [
        [{"tool": "Bash", "input": {"command": "sleep 6"}, "await_input": 2}],
        [{"text": "first seen"}],
        [{"text": "second seen"}],
        [{"text": "next turn"}],
    ]}));
    let mut session = fake.launch(&profile("implementer", None, None));
    start(&mut session, step_context());
    until(&mut session, |e| matches!(e, SessionEvent::ToolStarted(_)));
    for (input, text) in [("input-1", "first"), ("input-2", "second")] {
        session
            .send(SessionCommand::Steer {
                input: input.into(),
                text: text.into(),
            })
            .unwrap();
    }
    let events = until(&mut session, |e| matches!(e, SessionEvent::TurnEnded { .. }));
    for input in ["input-1", "input-2"] {
        assert!(
            matches!(acknowledged(&events, input)[..], [a] if a.success == Some(true)),
            "{input}: {events:#?}"
        );
    }
    let tool_ended = events
        .iter()
        .position(|e| matches!(e, SessionEvent::ToolEnded(_)))
        .unwrap();
    let (first, second) = (
        user_text_position(&events, "first").unwrap(),
        user_text_position(&events, "second").unwrap(),
    );
    assert!(
        tool_ended < first && first < second,
        "delivered after the running tool call, in send order"
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, SessionEvent::TurnEnded { .. }))
            .count(),
        1,
        "folded into the busy turn"
    );
    session
        .send(SessionCommand::QueryState {
            request: "state-1".into(),
        })
        .unwrap();
    assert!(
        matches!(until(&mut session, |e| matches!(e, SessionEvent::Acknowledged(a) if a.request == "state-1")).last(), Some(SessionEvent::Acknowledged(a)) if a.idle)
    );

    session
        .send(SessionCommand::Steer {
            input: "input-3".into(),
            text: "continue".into(),
        })
        .unwrap();
    let events = until(&mut session, |e| matches!(e, SessionEvent::TurnEnded { .. }));
    assert!(matches!(acknowledged(&events, "input-3")[..], [a] if a.success == Some(true)));
    assert!(events.contains(&SessionEvent::TurnStarted) && user_text_position(&events, "continue").is_some());
    assert!(
        events
            .iter()
            .any(|e| matches!(e, SessionEvent::Message(m) if m.prose.as_deref() == Some("next turn")))
    );
}

#[test]
fn pause_interrupts_cancels_unreceived_steering_and_reports_idle_after_the_turn_ends() {
    let fake = Fake::new(json!({"turns": [[{"text": "Working."}, {"hang": true}], [{"text": "never"}]]}));
    let mut session = fake.launch(&profile("implementer", None, None));
    start(&mut session, step_context());
    until(
        &mut session,
        |e| matches!(e, SessionEvent::Message(m) if m.prose.is_some()),
    );
    session
        .send(SessionCommand::Steer {
            input: "input-1".into(),
            text: "later".into(),
        })
        .unwrap();
    until(
        &mut session,
        |e| matches!(e, SessionEvent::Acknowledged(a) if a.request == "input-1" && a.success == Some(true)),
    );
    session
        .send(SessionCommand::InterruptCancellingQueue {
            request: "pause-abort-1".into(),
        })
        .unwrap();
    let mut events = until(
        &mut session,
        |e| matches!(e, SessionEvent::Acknowledged(a) if a.request == "pause-abort-1"),
    );
    assert!(matches!(acknowledged(&events, "pause-abort-1")[..], [a] if a.success == Some(true)));
    session
        .send(SessionCommand::QueryState {
            request: "pause-state-1".into(),
        })
        .unwrap();
    events.extend(until(
        &mut session,
        |e| matches!(e, SessionEvent::Acknowledged(a) if a.request == "pause-state-1"),
    ));
    assert!(
        matches!(events.last(), Some(SessionEvent::Acknowledged(a)) if a.idle),
        "{events:#?}"
    );
    assert!(events.contains(&SessionEvent::TurnEnded {
        aborted: true,
        reason: Some("aborted_streaming".into())
    }));
    assert!(
        user_text_position(&events, "later").is_none(),
        "the cancelled message never reached the agent"
    );
    assert!(
        fake.lines("log.jsonl")
            .iter()
            .any(|l| l["request"] == json!({"subtype": "interrupt", "cancel_queued": true}))
    );
}

#[test]
fn a_first_turn_without_message_lifecycle_fails_closed() {
    let fake = Fake::new(
        json!({"capabilities": ["interrupt_receipt_v1", "interrupt_cancel_queued_v1"], "turns": [[{"text": "hi"}]]}),
    );
    let mut session = fake.launch(&profile("implementer", None, None));
    start(&mut session, step_context());
    let deadline = Instant::now() + Duration::from_secs(10);
    let error = loop {
        match session.poll() {
            Err(error) => break error,
            Ok(_) => assert!(Instant::now() < deadline, "missing capability was accepted"),
        }
    };
    assert!(error.contains("msg_lifecycle_v1"), "{error}");
}

#[test]
fn an_mcp_server_failing_in_this_worktree_fails_closed_on_the_first_turn() {
    let fake = Fake::new(
        json!({"mcp_servers": [{"name": "forge", "status": "connected", "source": "sdk"}, {"name": "broken", "status": "failed", "source": "project"}], "turns": [[{"text": "hi"}]]}),
    );
    let mut session = fake.launch(&profile("implementer", None, None));
    start(&mut session, step_context());
    let deadline = Instant::now() + Duration::from_secs(10);
    let error = loop {
        match session.poll() {
            Err(error) => break error,
            Ok(_) => assert!(Instant::now() < deadline, "a failed MCP server was accepted"),
        }
    };
    assert!(error.contains("MCP server broken failed to start"), "{error}");
}

fn mcp_rejection(server: Value) -> String {
    let fake = Fake::new(json!({"mcp_servers": [server], "turns": [[{"text": "hi"}]]}));
    let mut session = fake.launch(&profile("implementer", None, None));
    start(&mut session, step_context());
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match session.poll() {
            Err(error) => return error,
            Ok(_) => assert!(Instant::now() < deadline, "a failed MCP server was accepted"),
        }
    }
}

#[test]
fn a_failed_project_mcp_server_suggests_a_command_step_before_the_first_agent_step() {
    let error = mcp_rejection(json!({"name": "boost", "status": "failed", "source": "project"}));
    assert!(
        error.contains("MCP server boost failed to start in this worktree"),
        "{error}"
    );
    assert!(error.contains(".mcp.json"), "{error}");
    assert!(
        error.contains("command step") && error.contains("before the first agent step"),
        "{error}"
    );
    assert!(error.ends_with("no result was accepted."), "{error}");
}

#[test]
fn a_failed_user_or_local_mcp_server_points_at_that_configuration() {
    for source in ["user", "local"] {
        let error = mcp_rejection(json!({"name": "broken", "status": "failed", "source": source}));
        assert!(
            error.contains(&format!("your {source} Claude Code settings")),
            "{error}"
        );
        assert!(!error.contains("command step"), "{error}");
    }
}

#[test]
fn a_failed_mcp_server_without_a_source_keeps_the_generic_message() {
    let error = mcp_rejection(json!({"name": "broken", "status": "failed"}));
    assert_eq!(
        error,
        "Claude Code MCP server broken failed to start in this worktree. Fix or disable it in Claude Code, then retry; no result was accepted."
    );
}

#[test]
fn an_installation_without_the_interrupt_capabilities_runs_but_reports_pause_unavailable() {
    let fake = Fake::new(json!({"capabilities": ["msg_lifecycle_v1"], "turns": [[{"text": "hi"}]]}));
    let mut session = fake.launch(&profile("implementer", None, None));
    start(&mut session, step_context());
    let events = until(&mut session, |e| matches!(e, SessionEvent::TurnEnded { .. }));
    let reasons: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::PauseUnavailable { reason } => Some(reason),
            _ => None,
        })
        .collect();
    assert!(
        matches!(reasons[..], [r] if r.contains("interrupt") && r.contains("Stop")),
        "{reasons:?}"
    );
    assert_eq!(
        events.last(),
        Some(&SessionEvent::TurnEnded {
            aborted: false,
            reason: Some("completed".into())
        })
    );
}

fn recorded(name: &str) -> Vec<Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/orchestration/claude-wire-fixtures")
        .join(name);
    fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .filter(|l| l["dir"] == "out")
        .map(|l| l["msg"].clone())
        .collect()
}

fn translate_recorded(name: &str) -> Vec<SessionEvent> {
    let mut translation = ClaudeTranslation::default();
    let mut events = vec![];
    for record in recorded(name) {
        translation.record(&record).unwrap();
        while let Some(event) = translation.next_event(false) {
            events.push(event);
        }
    }
    events
}

#[test]
fn a_recorded_turn_translates_to_conversation_and_settlement() {
    let events = translate_recorded("idle-user-message.jsonl");
    assert!(events.iter().any(|e| matches!(e, SessionEvent::SessionIdentity { session_id } if session_id == "00000000-0000-4000-8000-000000000001")));
    assert!(events.iter().any(|e| matches!(e, SessionEvent::Message(m) if m.role == MessageRole::User && m.content == vec![super::ConversationBlock::Text { text: "Reply with exactly: ok".into() }])));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, SessionEvent::Message(m) if m.prose.as_deref() == Some("ok")))
    );
    assert_eq!(
        events.last(),
        Some(&SessionEvent::TurnEnded {
            aborted: false,
            reason: Some("completed".into())
        })
    );
}

#[test]
fn recorded_tool_calls_and_interrupts_translate() {
    let events = translate_recorded("mcp-tool.jsonl");
    let tools: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::ToolEnded(t) => Some((t.name.clone().unwrap(), t.failed)),
            _ => None,
        })
        .collect();
    assert_eq!(tools, [("echo".into(), false), ("fail".into(), true)]);
    let events = translate_recorded("interrupt-cancel-queued.jsonl");
    assert_eq!(
        events.last(),
        Some(&SessionEvent::TurnEnded {
            aborted: true,
            reason: Some("aborted_tools".into())
        })
    );
}

#[test]
fn tool_output_that_is_not_text_is_named() {
    let mut translation = ClaudeTranslation::default();
    translation
        .record(
            &json!({"type":"user","parent_tool_use_id":null,"message":{"role":"user","content":[
            {"type":"tool_result","tool_use_id":"read-1","content":[
                {"type":"text","text":"before"},
                {"type":"image","source":{"type":"base64","media_type":"image/png","data":"private"}}]}]}}),
        )
        .unwrap();
    let output = std::iter::from_fn(|| translation.next_event(true)).find_map(|e| match e {
        SessionEvent::ToolEnded(tool) => tool.output,
        _ => None,
    });
    assert_eq!(output.as_deref(), Some("before\n[Nontext content: image]"));
}

/// Replays a recorded session through a translation driven by `commands`, one per recorded input
/// (user message or interrupt), mapping recorded ids to the translation's own. Polls as if output
/// were drained after every record; `react` may send further commands in response to an event.
fn replay_recorded(
    name: &str,
    commands: Vec<SessionCommand>,
    react: impl Fn(&SessionEvent) -> Option<SessionCommand>,
) -> Vec<SessionEvent> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/orchestration/claude-wire-fixtures")
        .join(name);
    let mut translation = ClaudeTranslation::default();
    let mut commands = commands.into_iter();
    let mut ids: Vec<(String, String)> = vec![];
    let mut events = vec![];
    for line in fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
    {
        let msg = &line["msg"];
        if line["dir"] == "in" && (msg["type"] == "user" || msg["request"]["subtype"] == "interrupt") {
            let written = translation
                .command(commands.next().expect("a command per recorded input"))
                .unwrap();
            let (recorded, ours) = if msg["type"] == "user" {
                (&msg["uuid"], &written[0]["uuid"])
            } else {
                (&msg["request_id"], &written[0]["request_id"])
            };
            ids.push((recorded.as_str().unwrap().into(), ours.as_str().unwrap().into()));
        }
        if line["dir"] != "out" {
            continue;
        }
        let mut text = msg.to_string();
        for (recorded, ours) in &ids {
            text = text.replace(recorded.as_str(), ours);
        }
        translation.record(&serde_json::from_str(&text).unwrap()).unwrap();
        while let Some(event) = translation.next_event(true) {
            if let Some(command) = react(&event) {
                translation.command(command).unwrap();
            }
            events.push(event);
        }
    }
    events
}

fn acknowledged<'a>(events: &'a [SessionEvent], request: &str) -> Vec<&'a Acknowledgement> {
    events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::Acknowledged(a) if a.request == request => Some(a),
            _ => None,
        })
        .collect()
}

fn user_text_position(events: &[SessionEvent], text: &str) -> Option<usize> {
    events.iter().position(|e| {
        matches!(e, SessionEvent::Message(m) if m.role == MessageRole::User && m.phase == MessagePhase::Start
        && m.content == vec![super::ConversationBlock::Text { text: text.into() }])
    })
}

#[test]
fn a_recorded_steering_message_is_acknowledged_then_received_after_the_running_tool() {
    let steer = "Also reply with exactly: second seen";
    let events = replay_recorded(
        "queued-during-turn.jsonl",
        vec![
            SessionCommand::StartTurn {
                input: "initial".into(),
                text: "Run the shell command `sleep 6` with the Bash tool, then reply with exactly: first done".into(),
            },
            SessionCommand::Steer {
                input: "input-1".into(),
                text: steer.into(),
            },
        ],
        |_| None,
    );
    let ack = acknowledged(&events, "input-1");
    assert!(
        matches!(ack[..], [a] if a.success == Some(true) && a.disposition != Disposition::Unsupported),
        "{ack:?}"
    );
    let tool_ended = events
        .iter()
        .position(|e| matches!(e, SessionEvent::ToolEnded(_)))
        .unwrap();
    let received = user_text_position(&events, steer).expect("the steering message is observed as received");
    assert!(received > tool_ended, "received only after the running tool call");
    assert_eq!(
        events.last(),
        Some(&SessionEvent::TurnEnded {
            aborted: false,
            reason: Some("completed".into())
        })
    );
}

#[test]
fn a_recorded_pause_cancels_the_queued_message_and_reports_idle_only_after_the_interrupted_turn_ends() {
    let steer = "Reply with exactly: queued ran";
    let events = replay_recorded(
        "interrupt-cancel-queued.jsonl",
        vec![
            SessionCommand::StartTurn {
                input: "initial".into(),
                text: "Run the shell command `sleep 20` with the Bash tool, then reply with exactly: done".into(),
            },
            SessionCommand::Steer {
                input: "input-1".into(),
                text: steer.into(),
            },
            SessionCommand::InterruptCancellingQueue {
                request: "pause-abort-1".into(),
            },
        ],
        |event| {
            matches!(event, SessionEvent::Acknowledged(a) if a.request == "pause-abort-1" && a.success == Some(true))
                .then(|| SessionCommand::QueryState {
                    request: "pause-state-1".into(),
                })
        },
    );
    assert!(
        user_text_position(&events, steer).is_none(),
        "the cancelled message never reached the agent"
    );
    let state = acknowledged(&events, "pause-state-1");
    assert!(matches!(state[..], [a] if a.idle), "{state:?}");
    let answered = events
        .iter()
        .position(|e| matches!(e, SessionEvent::Acknowledged(a) if a.request == "pause-state-1"))
        .unwrap();
    let ended = events
        .iter()
        .position(|e| matches!(e, SessionEvent::TurnEnded { aborted: true, .. }))
        .unwrap();
    assert!(
        answered > ended,
        "idle is reported only once the interrupted turn is observed ending"
    );
}

/// Loads `pi-inspection.mjs` with Pi stubbed and prints the report and capacity tools it registers per context.
const PI_TOOLS_SCRIPT: &str = r#"
import { readFileSync } from 'node:fs';
import { SourceTextModule, SyntheticModule, createContext } from 'node:vm';
const [file, contexts] = [process.argv[2], JSON.parse(process.argv[3])];
const context = createContext({ URL, process: { stderr: { write() {} }, env: {} } });
const dependencies = {
  'node:fs': { existsSync: () => true }, 'node:path': { resolve: () => '/', join: () => '/' }, 'node:os': { homedir: () => '/' },
  '@earendil-works/pi-coding-agent': { ProjectTrustStore: class { set() {} setMany() {} }, SettingsManager: class { getSteeringMode() {} setSteeringMode() {} },
    DefaultPackageManager: class {}, getAgentDir: () => '/', loadSkills: () => ({}), createLocalBashOperations: () => ({}) },
};
const module = new SourceTextModule(readFileSync(file, 'utf8'), { context, initializeImportMeta: (meta) => { meta.url = 'file:///forge-inspection.mjs'; } });
await module.link((name) => new SyntheticModule(Object.keys(dependencies[name]), function () {
  for (const [key, value] of Object.entries(dependencies[name])) this.setExport(key, value);
}, { context }));
await module.evaluate();
const tools = new Map();
const commands = new Map();
module.namespace.default({ on() {}, registerCommand: (name, command) => commands.set(name, command), getAllTools: () => [...tools.values()],
  registerTool: (tool) => { tools.set(tool.name, tool); } });
const reports = [];
for (const value of contexts) {
  await commands.get('forge-report-context').handler(JSON.stringify(value));
  const tool = tools.get('forge_report_result');
  reports.push({ name: tool.name, description: tool.description, inputSchema: tool.parameters });
}
console.log(JSON.stringify({ reports }));
"#;

/// Required-field order is not meaningful; JSON Schema treats `required` as a set.
fn without_required_order(value: &mut Value) {
    match value {
        Value::Object(map) => {
            if let Some(Value::Array(required)) = map.get_mut("required") {
                required.sort_by_key(Value::to_string);
            }
            map.values_mut().for_each(without_required_order);
        }
        Value::Array(items) => items.iter_mut().for_each(without_required_order),
        _ => {}
    }
}

#[test]
fn claude_codes_report_tool_matches_pis() {
    let contexts = vec![step_context(), json!({"outcomes": ["merged", "needs_attention"]})];
    let root = tempfile::tempdir().unwrap();
    let script = root.path().join("pi-tools.mjs");
    fs::write(&script, PI_TOOLS_SCRIPT).unwrap();
    let inspection = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/orchestration/pi-inspection.mjs");
    let output = std::process::Command::new("node")
        .arg("--experimental-vm-modules")
        .arg("--no-warnings")
        .arg(&script)
        .arg(&inspection)
        .arg(Value::from(contexts.clone()).to_string())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let pi: Value = serde_json::from_slice(&output.stdout).unwrap();
    // Contexts end each report description; compare them as JSON, since key order differs between the two.
    let split = |description: &str| {
        let (text, context) = description.rsplit_once('\n').unwrap();
        (text.to_owned(), serde_json::from_str::<Value>(context).unwrap())
    };
    for (index, context) in contexts.iter().enumerate() {
        let mut claude = super::claude_report_tool::tools(context);
        let mut pi_report = pi["reports"][index].clone();
        assert_eq!(claude.as_array().unwrap().len(), 1, "the report tool alone");
        assert_eq!(
            split(claude[0]["description"].as_str().unwrap()),
            split(pi_report["description"].as_str().unwrap()),
            "{context}"
        );
        without_required_order(&mut claude[0]["inputSchema"]);
        without_required_order(&mut pi_report["inputSchema"]);
        assert_eq!(claude[0]["inputSchema"], pi_report["inputSchema"], "{context}");
        assert_eq!(claude[0]["name"], pi_report["name"]);
    }
}

#[test]
fn the_inheritance_panel_lists_every_setting_forge_forces_on_claude_code() {
    let panel = include_str!("../../../src/ClaudeCodeInheritance.tsx");
    for (name, value) in super::claude_session::LAUNCH_ENVIRONMENT {
        assert!(
            panel.contains(&format!("<code>{name}={value}</code>")),
            "{name}={value}"
        );
    }
    let tools = super::claude_session::DISALLOWED_TOOLS.join(", ");
    assert!(panel.contains(&format!("Disallowed tools: {tools}<")), "{tools}");
    assert!(panel.contains("<code>FORGE_DATA_DIR</code>"));
    assert!(panel.contains("<code>CLAUDE_ENV_FILE</code>"));
    assert!(panel.contains("<code>permissions.ask</code>"));
}

#[cfg(unix)]
#[test]
fn claude_launch_fails_closed_on_non_utf8_forge_data_dir() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::path::PathBuf;

    let fake = Fake::new(json!({ "turns": [] }));
    let worktree = fake.root.path().join("worktree");
    fs::create_dir_all(&worktree).unwrap();
    let non_utf8 = PathBuf::from(OsStr::from_bytes(b"/tmp/forge-\xff-data"));
    let err = ClaudeCode::default()
        .with_data_dir(Some(non_utf8))
        .launch(
            fake.executable.to_str().unwrap(),
            worktree.to_str().unwrap(),
            &profile("implementer", None, None),
            None,
            Arc::new(AtomicBool::new(false)),
        )
        .err()
        .expect("non-UTF-8 data_dir must fail closed");
    assert!(
        err.message.contains("UTF-8"),
        "expected UTF-8 failure message, got: {}",
        err.message
    );
}

#[test]
fn claude_session_receives_forge_data_dir_in_process_env_and_inline_settings() {
    let fake = Fake::new(json!({ "turns": [] }));
    let data_dir = fake.root.path().join("custom-forge-data");
    fs::create_dir(&data_dir).unwrap();
    let worktree = fake.root.path().join("worktree");
    fs::create_dir_all(&worktree).unwrap();
    let mut session = ClaudeCode::default()
        .with_data_dir(Some(data_dir.clone()))
        .launch(
            fake.executable.to_str().unwrap(),
            worktree.to_str().unwrap(),
            &profile("implementer", None, None),
            None,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap_or_else(|e| panic!("{}", e.message));
    session.initialize().unwrap();
    drop(session);

    let expected = data_dir.to_str().unwrap();
    let envs = fake.lines("env.jsonl");
    assert_eq!(envs[0]["FORGE_DATA_DIR"], expected);

    let args = fake.lines("args.jsonl");
    let argv: Vec<&str> = args[0]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    let settings_pos = argv.iter().position(|a| *a == "--settings").expect("--settings arg");
    let settings: Value = serde_json::from_str(argv[settings_pos + 1]).unwrap();
    assert_eq!(settings["env"]["FORGE_DATA_DIR"], expected);
}
