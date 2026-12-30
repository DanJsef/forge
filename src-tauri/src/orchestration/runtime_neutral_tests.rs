//! Work-group loop driven through the runtime-neutral session protocol.
use super::super::pi_translation::PiAgentRuntime;
use super::super::scripted_session::{ScriptedRuntime, ScriptedWire, events};
use super::super::session_protocol::*;
use super::*;

pub(super) struct NeutralFixture {
    _dir: tempfile::TempDir,
    _forge_cli: super::super::installations::ForgeCliStub,
    pub store: ForgeStore,
    pub runtime: Orchestration,
    pub request: PrepareLaunch,
    pub agents: Arc<ScriptedRuntime>,
}

impl NeutralFixture {
    pub fn new() -> Self {
        let agents = Arc::new(ScriptedRuntime::default());
        Self::with_pi_runtime(agents.clone(), agents)
    }
    /// The loop launches through `pi`, which wraps `agents` for scripted sessions.
    pub fn with_pi_runtime(agents: Arc<ScriptedRuntime>, pi: Arc<dyn PiAgentRuntime>) -> Self {
        let (dir, store, request) = project();
        let forge_cli = super::super::installations::forge_cli_stub();
        let mut runtime = Orchestration::with_pi_runtime(store.clone(), pi);
        runtime.desktop_path = forge_cli.path.clone();
        runtime.agent_cli = forge_cli.cli.clone();
        // Existing scenarios model the operator path once automatic continuations are exhausted.
        runtime.live.lock().unwrap().automatic_continuation_limit = Some(0);
        Self {
            _dir: dir,
            _forge_cli: forge_cli,
            store,
            runtime,
            request,
            agents,
        }
    }
    /// Like `new`, but the loop launches through `pi`, which wraps `agents` with test hooks.
    pub fn wrapping(pi: impl FnOnce(Arc<ScriptedRuntime>) -> Arc<dyn PiAgentRuntime>) -> Self {
        let (dir, store, request) = project();
        let forge_cli = super::super::installations::forge_cli_stub();
        let agents = Arc::new(ScriptedRuntime::default());
        let mut runtime = Orchestration::with_pi_runtime(store.clone(), pi(agents.clone()));
        runtime.desktop_path = forge_cli.path.clone();
        runtime.agent_cli = forge_cli.cli.clone();
        runtime.live.lock().unwrap().automatic_continuation_limit = Some(0);
        Self {
            _dir: dir,
            _forge_cli: forge_cli,
            store,
            runtime,
            request,
            agents,
        }
    }
    pub fn start(&self) -> GroupSnapshot {
        let prepared = self.runtime.prepare_launch(self.request.clone()).unwrap();
        assert!(prepared.problems.is_empty(), "{:?}", prepared.problems);
        self.runtime
            .start(StartGroup {
                preparation_id: prepared.id,
            })
            .unwrap()
    }
    #[track_caller]
    pub fn until(&self, predicate: impl Fn(&GroupSnapshot) -> bool) -> GroupSnapshot {
        let hints = self.runtime.subscribe();
        loop {
            let snapshot = self.runtime.snapshot().unwrap();
            if predicate(&snapshot) {
                return snapshot;
            }
            hints
                .recv_timeout(super::scripted_session::HANG_GUARD)
                .unwrap_or_else(|error| panic!("runtime notification {error:?}; snapshot {snapshot:?}"));
        }
    }
    /// Stop the group and let the agent exit as the loop asks.
    pub fn stop(&self, agent: &ScriptedWire) {
        let group_id = self.runtime.snapshot().unwrap().id;
        self.runtime.stop_group(GroupTarget { group_id }).unwrap();
        assert_eq!(
            agent.command(),
            SessionCommand::CancelQueued {
                request: "clear".into()
            }
        );
        assert_eq!(
            agent.command(),
            SessionCommand::Interrupt {
                request: "abort".into()
            }
        );
        assert_eq!(agent.command(), SessionCommand::CloseInput);
        agent.exit();
        self.until(|s| s.status == GroupStatus::Stopped);
    }
}

/// The default ticket workflow's Implement report.
pub(super) fn writer_report() -> Value {
    json!({"outcome":"done","summary":"Fulfilled the requirement"})
}

#[test]
fn neutral_session_delivers_assignment_and_settles_an_authentic_report() {
    let f = NeutralFixture::new();
    let agent = f.agents.wire(None);
    f.start();
    let SessionCommand::StartTurn { input, text } = agent.command() else {
        panic!("assignment must start a turn")
    };
    assert_eq!(
        agent.reports.lock().unwrap().len(),
        1,
        "report context precedes the first turn"
    );
    let running = f.until(|s| s.assignment.as_ref().is_some_and(|a| a.input == InputState::Submitted));
    let workspace = running.assignment.unwrap().workspace.unwrap().path;
    let head = git(Path::new(&workspace), &["rev-parse", "HEAD"]);

    agent.emit(events::ack(&input, Disposition::Started));
    agent.emit(SessionEvent::TurnStarted);
    agent.emit(events::user_input(&text));
    for event in events::report("report-1", writer_report()) {
        agent.emit(event);
    }
    agent.emit(events::assistant("Implemented and checked."));
    agent.emit(SessionEvent::TurnEnded {
        aborted: false,
        reason: Some("completed".into()),
    });
    let SessionCommand::QueryState { request } = agent.command() else {
        panic!("settlement must be reconciled")
    };
    agent.emit(events::idle(&request));

    let settled = f.until(|s| s.assignment.as_ref().unwrap().settled);
    let result = serde_json::to_value(&settled).unwrap()["assignment"]["result"].clone();
    assert_eq!(result["candidate_ready"], true, "{result}");
    assert_eq!(result["observed_git"]["head"], json!(head));
    let logs = &support::inspect(&f, &settled.assignment.as_ref().unwrap().id).conversation;
    assert!(
        logs.iter()
            .any(|e| e.kind == "turn_ended" && e.text == "turn_ended: completed"),
        "the terminal reason reaches Logs"
    );
    assert!(agent.try_command().is_none(), "no retry or further input");
    f.stop(&agent);
    assert_eq!(
        f.runtime.snapshot().unwrap().assignment.unwrap().root,
        RootState::Exited
    );
}

#[test]
fn session_identity_is_informational_and_never_unsettles_an_assignment() {
    let f = NeutralFixture::new();
    let agent = f.agents.wire(None);
    f.start();
    let SessionCommand::StartTurn { input, text } = agent.command() else {
        panic!("assignment must start a turn")
    };
    agent.emit(events::ack(&input, Disposition::Started));
    agent.emit(events::user_input(&text));
    agent.emit(SessionEvent::TurnEnded {
        aborted: false,
        reason: None,
    });
    let SessionCommand::QueryState { request } = agent.command() else {
        panic!("settlement must be reconciled")
    };
    agent.emit(events::idle(&request));
    let settled = f.until(|s| s.assignment.as_ref().unwrap().settled).assignment.unwrap();

    agent.emit(SessionEvent::SessionIdentity {
        session_id: "session-1".into(),
    });
    // Informational output is observed after the identity, so the loop has processed both.
    agent.emit(SessionEvent::Informational);
    let notified = |a: &AssignmentSnapshot| {
        support::inspect(&f, &a.id)
            .conversation
            .iter()
            .any(|e| e.kind == "native_notification")
    };
    let after = f
        .until(|s| notified(s.assignment.as_ref().unwrap()))
        .assignment
        .unwrap();
    assert!(after.settled, "identity is not activity");
    assert_eq!(after.activity, settled.activity);
    assert!(agent.try_command().is_none(), "no reconciliation is restarted");
    f.stop(&agent);
}

#[test]
fn resume_command_is_offered_only_after_release_while_the_worktree_is_retained() {
    let f = NeutralFixture::new();
    let agent = f.agents.wire(None);
    let group = f.start();
    let SessionCommand::StartTurn { input, .. } = agent.command() else {
        panic!("assignment must start a turn")
    };
    agent.emit(events::ack(&input, Disposition::Started));
    agent.emit(SessionEvent::SessionIdentity {
        session_id: "session-1".into(),
    });
    agent.emit(SessionEvent::Informational);
    let notified = |a: &AssignmentSnapshot| {
        support::inspect(&f, &a.id)
            .conversation
            .iter()
            .any(|e| e.kind == "native_notification")
    };
    let owned = f
        .until(|s| notified(s.assignment.as_ref().unwrap()))
        .assignment
        .unwrap();
    assert_eq!(owned.resume_command, None, "never offered while Forge owns the session");

    f.stop(&agent);
    let inspect = || {
        let assignment_id = f.runtime.snapshot().unwrap().assignment.unwrap().id;
        let target = AssignmentTarget {
            group_id: group.id.clone(),
            assignment_id,
        };
        f.runtime
            .inspect_assignment(InspectAssignment {
                conversation_only: None,
                target,
                offset: Some(0),
                limit: 1,
            })
            .unwrap()
            .assignment
    };
    let released = inspect();
    assert_eq!(released.root, RootState::Exited);
    let path = released.workspace.unwrap().path;
    // The frozen Pi and Node, shell-quoted, not bare names resolved on the operator's PATH.
    assert_eq!(
        released.resume_command.as_deref(),
        Some(format!("cd '{path}' && 'scripted' '/scripted/agent' --session 'session-1'").as_str())
    );

    std::fs::remove_dir_all(&path).unwrap();
    assert_eq!(
        inspect().resume_command,
        None,
        "never offered after the worktree is removed"
    );
}
