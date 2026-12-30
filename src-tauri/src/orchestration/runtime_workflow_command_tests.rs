//! Command steps (ADR 0015): `/bin/sh -c` in the step's worktree root, routed on exit and the Git rule.
use super::workflow::{Engine, commit, inspect_attention, released, report, step, turn, worktree};
use super::workflow_parts::engine;
use super::*;
use forge_core::{StepRole, WorkflowStep};

fn implement() -> WorkflowStep {
    step(
        "Implement",
        StepRole::Implementer,
        "Implement the ticket.",
        &[("done", None)],
    )
}

/// A ticket workflow of the command step `Setup` running `command`, then Implement.
fn setup_then_implement(command: &str) -> Engine {
    Engine::new(vec![
        WorkflowStep::command("Setup", command, Some("Implement")),
        implement(),
    ])
}

/// The command step run needing attention, at its current input revision.
fn command_at_attention(f: &Engine) -> (AssignmentTarget, u32) {
    let group = f.until(|s| s.status == GroupStatus::Attention);
    f.runtime.current_worker().read_group(|g| {
        let a = g.iter_assignments().find(|a| !a.attention.is_empty()).unwrap();
        assert_eq!(a.step.as_ref().unwrap().role, StepRole::Command);
        (
            AssignmentTarget {
                group_id: group.id.clone(),
                assignment_id: a.id.clone(),
            },
            a.input_revision,
        )
    })
}

fn command_end(f: &Engine, id: &str) -> Option<CommandEnd> {
    f.runtime.current_worker().read_assignment(id, |a| a.command_end)
}

fn command_output(f: &Engine, id: &str) -> String {
    f.runtime
        .current_worker()
        .read_assignment(id, |a| a.conversation.iter().map(|e| e.text.clone()).collect())
}

#[test]
fn a_command_step_runs_in_the_ticket_worktree_with_forge_ticket_and_the_agents_path_then_routes_on() {
    let out = tempfile::tempdir().unwrap();
    let file = out.path().join("env.txt");
    let f = setup_then_implement(&format!(
        "printf '%s\\n%s\\n%s' \"$FORGE_TICKET\" \"$PWD\" \"$PATH\" > '{}'; echo prepared",
        file.display()
    ));
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    f.start();
    let briefing = turn(&implementer, "", Some(report("done", "Done.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    let recorded = std::fs::read_to_string(&file).unwrap();
    let lines: Vec<_> = recorded.lines().collect();
    assert_eq!(lines[0], "RT-2");
    assert_eq!(
        std::fs::canonicalize(lines[1]).unwrap(),
        std::fs::canonicalize(worktree(&briefing)).unwrap(),
        "the command runs from the ticket's worktree root"
    );
    let cli = f.runtime.agent_cli.path.parent().unwrap().to_str().unwrap();
    assert!(
        lines[2].starts_with(&format!("{cli}:")),
        "the app's own CLI comes first: {}",
        lines[2]
    );
    assert_eq!(
        lines[2],
        f.runtime
            .agent_cli
            .search_path(&f.runtime.desktop_path)
            .unwrap()
            .to_str()
            .unwrap()
    );
    released(&implementer);
    let done = f.until(|s| s.status == GroupStatus::Completed);
    let setup = done.assignments.iter().find(|a| a.label == "Setup").unwrap();
    assert!(command_output(&f, &setup.id).contains("prepared"));
    assert_eq!(command_end(&f, &setup.id), Some(CommandEnd::Success));
    assert_eq!(f.agents.launches().len(), 1, "a command step launches no agent");
}

#[test]
fn a_failing_command_needs_attention_with_its_status_and_output_and_an_additional_attempt_reruns_it() {
    let flag = tempfile::tempdir().unwrap();
    let flag = flag.path().join("fixed");
    let f = setup_then_implement(&format!(
        "echo checking; test -f '{}' || {{ echo boom; exit 3; }}",
        flag.display()
    ));
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    f.start();
    let (target, revision) = command_at_attention(&f);
    let attention = inspect_attention(&f).join("\n");
    assert!(attention.contains("exited with status 3"), "{attention}");
    assert!(attention.contains("boom"), "{attention}");
    assert!(
        f.runtime
            .send_message(SendMessage {
                target: target.clone(),
                expected_input_revision: revision,
                message: "try again".into()
            })
            .is_err(),
        "Send message is not offered"
    );
    assert!(
        f.runtime
            .pause_assignment(PauseAssignment {
                target: target.clone(),
                expected_input_revision: revision
            })
            .is_err(),
        "Pause is not offered"
    );
    std::fs::write(&flag, "").unwrap();
    f.runtime
        .authorize_attempt(AuthorizeAttempt {
            target: target.clone(),
            expected_input_revision: revision,
        })
        .unwrap();
    turn(&implementer, "", Some(report("done", "Done.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    released(&implementer);
    f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(
        command_end(&f, &target.assignment_id),
        Some(CommandEnd::Error),
        "the replaced run still says how it ended"
    );
}

#[test]
fn choose_outcome_on_a_failed_command_continues_to_its_next_step_with_the_note() {
    let f = setup_then_implement("exit 1");
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    f.start();
    let (target, revision) = command_at_attention(&f);
    f.runtime
        .choose_outcome(ChooseOutcome {
            target,
            expected_input_revision: revision,
            outcome: forge_core::COMMAND_SUCCEEDED.into(),
            note: Some("Set it up by hand.".into()),
        })
        .unwrap();
    let briefing = turn(&implementer, "", Some(report("done", "Done.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    assert!(briefing.contains("Set it up by hand."), "{briefing}");
    released(&implementer);
    f.until(|s| s.status == GroupStatus::Completed);
}

#[test]
fn a_failing_command_holds_only_its_ticket_back() {
    let f = setup_then_implement("[ \"$FORGE_TICKET\" != RT-2 ] || exit 1");
    let other = f.add_child("Sibling");
    let sibling = f.agents.wire(Some(&format!("{other}:Implement")));
    f.start();
    turn(&sibling, "", Some(report("done", "Done.")), |w| {
        commit(w, "sibling.txt", "s\n")
    });
    f.until(|s| s.integrated.iter().any(|o| o.ticket_ref == other));
    released(&sibling);
    let attention = inspect_attention(&f).join("\n");
    assert!(attention.contains("RT-2 · Setup"), "{attention}");
    assert_eq!(f.agents.launches().len(), 1);
}

#[test]
fn a_command_may_commit_but_must_leave_the_worktree_clean_and_keep_its_start() {
    // A commit is the next step's start.
    let f = setup_then_implement("echo setup > setup.txt && git add setup.txt && git commit -qm setup");
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    f.start();
    turn(&implementer, "", Some(report("done", "Done.")), |w| {
        assert_eq!(std::fs::read_to_string(w.join("setup.txt")).unwrap(), "setup\n");
    });
    released(&implementer);
    f.until(|s| s.status == GroupStatus::Completed);

    for (command, named) in [
        ("echo stray > stray.txt", "stray.txt"),
        ("echo changed >> tracked", "tracked"),
        ("git commit -q --amend -m moved", "started from"),
    ] {
        let f = setup_then_implement(command);
        f.start();
        let (target, _) = command_at_attention(&f);
        assert_eq!(
            command_end(&f, &target.assignment_id),
            Some(CommandEnd::Error),
            "{command}"
        );
        let attention = inspect_attention(&f).join("\n");
        assert!(
            attention.contains("Git rule") && attention.contains(named),
            "{command}: {attention}"
        );
        assert!(f.agents.launches().is_empty(), "{command}");
    }

    // Ignored files are not checked.
    let f = setup_then_implement(
        "echo ignored.flag >> \"$(git rev-parse --git-common-dir)/info/exclude\" && touch ignored.flag",
    );
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    f.start();
    turn(&implementer, "", Some(report("done", "Done.")), |w| {
        assert!(w.join("ignored.flag").exists())
    });
    released(&implementer);
    f.until(|s| s.status == GroupStatus::Completed);
}

#[test]
fn a_failing_preparation_command_holds_the_group_and_no_ticket_starts() {
    let f = engine(
        vec![WorkflowStep::command("Install", "echo no network; exit 2", None)],
        vec![],
    );
    f.start();
    command_at_attention(&f);
    let attention = inspect_attention(&f).join("\n");
    assert!(
        attention.contains("RT-1 · Install") && attention.contains("no network"),
        "{attention}"
    );
    std::thread::sleep(Duration::from_millis(100));
    assert!(f.agents.launches().is_empty());
    assert!(f.runtime.snapshot().unwrap().integrated.is_empty());
}

#[test]
fn a_combined_command_runs_in_the_feature_worktree_with_the_top_level_ticket() {
    let out = tempfile::tempdir().unwrap();
    let file = out.path().join("env.txt");
    let f = engine(
        vec![],
        vec![WorkflowStep::command(
            "Format",
            &format!("printf '%s %s' \"$FORGE_TICKET\" \"$PWD\" > '{}'", file.display()),
            None,
        )],
    );
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    f.start();
    turn(&implementer, "", Some(report("done", "Done.")), |w| {
        commit(w, "feature.txt", "f\n")
    });
    released(&implementer);
    let done = f.until(|s| s.status == GroupStatus::Completed);
    // The feature worktree may already be disposed; compare through its surviving parent.
    let real = |p: &Path| {
        std::fs::canonicalize(p.parent().unwrap())
            .unwrap()
            .join(p.file_name().unwrap())
    };
    let recorded = std::fs::read_to_string(&file).unwrap();
    let (ticket, path) = recorded.split_once(' ').unwrap();
    assert_eq!(ticket, "RT-1");
    assert_eq!(real(Path::new(path)), real(Path::new(&done.feature.unwrap().path)));
}

#[test]
fn stop_ends_the_command_and_every_process_it_started() {
    let out = tempfile::tempdir().unwrap();
    let pid = out.path().join("pid");
    let f = setup_then_implement(&format!("sleep 600 & echo $! > '{}'; wait", pid.display()));
    f.start();
    let deadline = std::time::Instant::now() + super::scripted_session::HANG_GUARD;
    while std::fs::read_to_string(&pid).map_or(true, |p| p.trim().is_empty()) {
        assert!(std::time::Instant::now() < deadline, "the command started");
        std::thread::sleep(Duration::from_millis(10));
    }
    let child: i32 = std::fs::read_to_string(&pid).unwrap().trim().parse().unwrap();
    let group_id = f.runtime.snapshot().unwrap().id;
    f.runtime.stop_group(GroupTarget { group_id }).unwrap();
    let stopped = f.until(|s| s.status == GroupStatus::Stopped);
    let setup = stopped.assignments.iter().find(|a| a.label == "Setup").unwrap();
    assert_eq!(command_end(&f, &setup.id), Some(CommandEnd::Stopped));
    // SAFETY: signal 0 only probes whether the process exists.
    assert_ne!(unsafe { libc::kill(child, 0) }, 0, "the command's child was ended");
}

/// Launches every Claude Code step on the fake session `claude` at `executable`, whatever preparation found.
struct FakeSessions(String);

impl super::super::claude_session::ClaudeCodeLauncher for FakeSessions {
    fn launch(
        &self,
        _: &str,
        worktree: &str,
        profile: &EffectiveProfile,
        session: Option<&str>,
        stop: Arc<std::sync::atomic::AtomicBool>,
    ) -> std::result::Result<Box<dyn super::super::session_protocol::AgentSession>, super::super::runtime::LaunchFailure>
    {
        super::super::claude_code::ClaudeCode::default().launch(&self.0, worktree, profile, session, stop)
    }
}

/// A group whose Claude Code Implement step runs the fake session, after `setup` when given. The worktree's
/// project MCP server `boost` fails unless `vendor.flag` exists, as Laravel Boost does without `vendor/`.
fn claude_code_group(setup: Option<&str>) -> (Engine, tempfile::TempDir, super::super::claude_code_tests::Fixture) {
    use std::os::unix::fs::PermissionsExt;
    let mut implement = implement();
    implement.runtime = forge_core::AgentRuntime::ClaudeCode;
    let steps = match setup {
        Some(command) => vec![WorkflowStep::command("Setup", command, Some("Implement")), implement],
        None => vec![implement],
    };
    let mut f = Engine::new(steps);
    let preflight = super::super::claude_code_tests::Fixture::new();
    let mut scenario = super::super::claude_code_tests::ready(&preflight.root.path().join("bin"));
    scenario["mcp_status"] = json!([{ "mcpServers": [] }]);
    scenario["settings"]["applied"] = json!({"model": "claude-opus-5-5", "effort": "xhigh"});
    let bin = preflight.claude("bin", scenario);
    f.0.runtime.claude_code = Arc::new(preflight.claude_code(&[&bin], vec![]));
    let root = tempfile::tempdir().unwrap();
    let scenario = root.path().join("scenario.json");
    std::fs::write(
        &scenario,
        json!({
            "mcp_requires_file": {"name": "boost", "file": "vendor.flag"},
            "turns": [[{"tool": "mcp__forge__forge_report_result", "input": {"outcome": "done", "summary": "Used Boost."}}]],
        })
        .to_string(),
    )
    .unwrap();
    let executable = root.path().join("claude");
    std::fs::write(
        &executable,
        format!(
            "#!/bin/sh\nexec '{}' '{}' '{}' \"$@\"\n",
            super::super::claude_code_tests::fake_node().display(),
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("src/orchestration/fake-claude-session.mjs")
                .display(),
            scenario.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
    f.0.runtime.claude_sessions = Arc::new(FakeSessions(executable.to_str().unwrap().into()));
    (f, root, preflight)
}

#[test]
fn a_command_step_preparing_the_worktree_lets_a_claude_code_step_start_its_project_mcp_server() {
    let (f, _root, _preflight) = claude_code_group(Some(
        "echo vendor.flag >> \"$(git rev-parse --git-common-dir)/info/exclude\" && touch vendor.flag",
    ));
    f.start();
    let done = f.until(|s| s.status == GroupStatus::Completed || s.status == GroupStatus::Attention);
    assert_eq!(done.status, GroupStatus::Completed, "{:?}", inspect_attention(&f));

    let (f, _root, _preflight) = claude_code_group(None);
    f.start();
    f.until(|s| s.status == GroupStatus::Attention);
    let attention = inspect_attention(&f).join("\n");
    assert!(
        attention.contains("MCP server boost failed to start"),
        "ADR 0007 still fails closed: {attention}"
    );
    let group_id = f.runtime.snapshot().unwrap().id;
    f.runtime.stop_group(GroupTarget { group_id }).unwrap();
    f.until(|s| s.status == GroupStatus::Stopped);
}

#[test]
fn additional_attempt_after_a_command_routed_past_max_runs_runs_the_step_it_led_to() {
    let mut implement = step(
        "Implement",
        StepRole::Implementer,
        "Implement the ticket.",
        &[("again", Some("Format")), ("done", None)],
    );
    implement.max_runs = 1;
    let f = Engine::new(vec![
        implement,
        WorkflowStep::command("Format", "true", Some("Implement")),
    ]);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let retry = f.agents.wire(Some("RT-2:Implement"));
    f.start();
    turn(&implementer, "", Some(report("again", "Format it.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    let (target, revision) = command_at_attention(&f);
    f.runtime
        .authorize_attempt(AuthorizeAttempt {
            target,
            expected_input_revision: revision,
        })
        .unwrap();
    released(&implementer);
    turn(&retry, "", Some(report("done", "Done.")), |_| {});
    released(&retry);
    f.until(|s| s.status == GroupStatus::Completed);
}
