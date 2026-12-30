use super::pi_translation::{PiRpcSession as Session, RuntimePi};
use super::scripted_session::HANG_GUARD;
use super::test_git::git_trimmed as git;
use super::*;
/// Bounds a call that must return without waiting out native_process::DEADLINE.
const UNDER_NATIVE_DEADLINE: Duration = Duration::from_secs(super::native_process::DEADLINE.as_secs() / 2);
use forge_core::{CreateProject, CreateTicket};
use serde_json::{Value, json};
use std::{
    path::Path,
    process::Command,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

#[path = "runtime_completion_tests.rs"]
mod completion;
#[path = "runtime_inspection_tests.rs"]
mod inspection;
#[path = "runtime_parallel_tests.rs"]
mod parallel;
#[path = "runtime_result_tests.rs"]
mod results;
#[cfg(unix)]
#[path = "runtime_startup_order_tests.rs"]
mod startup_order;
#[path = "runtime_timing_tests.rs"]
mod timing;

#[cfg(unix)]
#[path = "runtime_claude_code_tests.rs"]
mod claude_code;
#[path = "runtime_concurrent_groups_tests.rs"]
mod concurrent_groups;
#[path = "runtime_group_pause_tests.rs"]
mod group_pause;
#[path = "runtime_idle_groups_tests.rs"]
mod idle_groups;
#[path = "runtime_neutral_tests.rs"]
mod neutral;
#[path = "runtime_neutral_pause_tests.rs"]
mod neutral_pause;
#[path = "runtime_operator_git_tests.rs"]
mod operator_git;
#[path = "runtime_pause_tests.rs"]
mod pause;
#[path = "runtime_queue_tests.rs"]
mod queue;
#[path = "runtime_queue_places_tests.rs"]
mod queue_places;
#[path = "runtime_queue_workflow_tests.rs"]
mod queue_workflow;
#[path = "runtime_resume_checks_tests.rs"]
mod resume_checks;
#[path = "runtime_saved_groups_tests.rs"]
mod saved_groups;
#[path = "runtime_stopped_groups_tests.rs"]
mod stopped_groups;
#[path = "runtime_neutral_support_tests.rs"]
mod support;
#[path = "runtime_workflow_tests.rs"]
mod workflow;
#[path = "runtime_workflow_command_tests.rs"]
mod workflow_command;
#[path = "runtime_workflow_controls_tests.rs"]
mod workflow_controls;
#[path = "runtime_workflow_identity_tests.rs"]
mod workflow_identity;
#[path = "runtime_workflow_merger_tests.rs"]
mod workflow_merger;
#[path = "runtime_workflow_operator_tests.rs"]
mod workflow_operator;
#[path = "runtime_workflow_parallel_tests.rs"]
mod workflow_parallel;
#[path = "runtime_workflow_parts_tests.rs"]
mod workflow_parts;
#[path = "runtime_workflow_restart_tests.rs"]
mod workflow_restart;
#[path = "runtime_workflow_session_tests.rs"]
mod workflow_sessions;
#[path = "runtime_workflow_start_tests.rs"]
mod workflow_start;
use support::{
    Disposition, Loop, OUTPUT_CLOSED, Script, SessionCommand, SessionEvent, ack, answer_idle, arm, assistant, disposal,
    query, settled,
};

type Wire = (mpsc::Sender<Value>, mpsc::Receiver<Value>);

/// Pi runtime for the real Pi process and launch tests; the loop itself is tested on `support::Loop`.
struct Pi {
    installed: native_process::InstalledPi,
    desktop_path: std::ffi::OsString,
    real_preflight: std::sync::atomic::AtomicBool,
    real_tuple: Mutex<Option<NativeTuple>>,
    /// Tickets launched as real Pi roots once `real_tuple` is set; `None` means all.
    native_tickets: Mutex<Option<Vec<String>>>,
    /// Raw Pi records for the one launch that is not a real root.
    wire: Mutex<Option<Wire>>,
}
impl native::NativePi for Pi {
    fn pending_cleanup(&self) -> bool {
        native::NativePi::pending_cleanup(&self.installed)
    }
    fn has_roots(&self) -> bool {
        native::NativePi::has_roots(&self.installed)
    }
    fn group_has_roots(&self, group: &str) -> bool {
        native::NativePi::group_has_roots(&self.installed, group)
    }
    fn select_runtime(&self, selected: Option<NativeInstallation>) -> std::result::Result<(), String> {
        native::NativePi::select_runtime(&self.installed, selected)
    }
    fn discover(&self) -> std::result::Result<NativeTuple, String> {
        let mut tuple = if let Some(tuple) = self.real_tuple.lock().unwrap().clone() {
            tuple
        } else {
            native::NativePi::discover(&native_tests::FixturePi { failure: "" })?
        };
        if let Some(forge_bin) = std::env::split_paths(&self.desktop_path)
            .next()
            .and_then(|p| p.to_str().map(str::to_owned))
            && !tuple.path_entries.contains(&forge_bin)
        {
            tuple.path_entries.insert(0, forge_bin);
        }
        Ok(tuple)
    }
    fn open(
        &self,
        t: &NativeTuple,
        p: &str,
        r: &forge_core::AgentSelection,
    ) -> std::result::Result<Box<dyn native::NativeSession>, String> {
        if self.real_preflight.load(std::sync::atomic::Ordering::SeqCst) {
            return native::NativePi::open(&self.installed, t, p, r);
        }
        native::NativePi::open(&native_tests::FixturePi { failure: "" }, t, p, r)
    }
}
impl RuntimePi for Pi {
    fn launch(
        &self,
        tuple: &NativeTuple,
        worktree: &str,
        group: &str,
        profile: &EffectiveProfile,
        session: Option<&str>,
        stop: Arc<std::sync::atomic::AtomicBool>,
    ) -> std::result::Result<Box<dyn Session>, runtime::LaunchFailure> {
        let native = self
            .native_tickets
            .lock()
            .unwrap()
            .as_ref()
            .is_none_or(|tickets| tickets.iter().any(|ticket| worktree.ends_with(&format!("-{ticket}"))));
        if self.real_tuple.lock().unwrap().is_some() && native {
            return RuntimePi::launch(&self.installed, tuple, worktree, group, profile, session, stop);
        }
        let (send, receive) = self.wire.lock().unwrap().take().ok_or("no spawn")?;
        Ok(Box::new(PiSession {
            send,
            receive,
            exited: false,
        }))
    }
}
struct PiSession {
    send: mpsc::Sender<Value>,
    receive: mpsc::Receiver<Value>,
    exited: bool,
}
impl Session for PiSession {
    fn session_id(&self) -> Option<&str> {
        None
    }
    fn configure_report(&mut self, _context: Value) -> std::result::Result<(), String> {
        Ok(())
    }
    fn initialize(&mut self) -> std::result::Result<(), String> {
        Ok(())
    }
    fn send(&mut self, command: Value) -> std::result::Result<(), String> {
        self.send.send(command).map_err(|e| e.to_string())
    }
    fn poll(&mut self) -> std::result::Result<Option<Value>, String> {
        match self.receive.try_recv() {
            Ok(v) if v["type"] == "fixture_exit" => {
                self.exited = true;
                Ok(None)
            }
            Ok(v) => Ok(Some(v)),
            _ => Ok(None),
        }
    }
    fn close_input(&mut self) {
        self.send.send(json!({"type":"stdin_closed"})).unwrap();
    }
    fn kill(&mut self) -> std::result::Result<(), String> {
        self.send.send(json!({"type":"kill"})).unwrap();
        Ok(())
    }
    fn root_exited(&mut self) -> std::result::Result<bool, String> {
        Ok(self.exited)
    }
}
/// Project, repository and launch request shared by the Pi-shaped and neutral fixtures.
fn project() -> (tempfile::TempDir, ForgeStore, PrepareLaunch) {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.email", "fixture@example.test"]);
    git(&repo, &["config", "user.name", "Fixture"]);
    std::fs::write(repo.join("tracked"), "committed\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "initial"]);
    std::fs::write(repo.join("tracked"), "operator dirty\n").unwrap();
    let store = ForgeStore::initialize(dir.path().join("store.sqlite")).unwrap();
    store
        .create_project(CreateProject {
            request_key: "project".into(),
            prefix: "RT".into(),
            name: "Runtime".into(),
        })
        .unwrap();
    store
        .set_project_repository(forge_core::SetProjectRepository {
            prefix: "RT".into(),
            expected_revision: store.get_project("RT").unwrap().revision,
            request_key: "repository".into(),
            repository: Some(repo.display().to_string()),
        })
        .unwrap();
    let create = |key: &str, parent: Option<String>| {
        store
            .create_ticket(CreateTicket {
                request_key: key.into(),
                project_prefix: "RT".into(),
                title: key.into(),
                description: Some(format!("{key} requirements")),
                stage: Some(Stage::Todo),
                parent_ref: parent,
                label_ids: None,
            })
            .unwrap()
            .ticket
            .reference
    };
    let parent = create("Parent", None);
    create("Child", Some(parent.clone()));
    let label = store
        .create_label(forge_core::CreateLabel {
            request_key: "agent-label".into(),
            project_prefix: "RT".into(),
            input: forge_core::LabelInput {
                name: "ready-for-agent".into(),
            },
        })
        .unwrap()
        .label;
    store
        .update_ticket(forge_core::UpdateTicket {
            request_key: None,
            reference: parent.clone(),
            expected_revision: store.get_ticket(&parent).unwrap().ticket.revision,
            input: forge_core::UpdateTicketInput {
                label_ids: Some(vec![label.id.clone()]),
                title: None,
                description: None,
                parent_ref: None,
                stage: None,
            },
        })
        .unwrap();
    super::tests::require_label(&store, "RT", Some(&label.id));
    let request = PrepareLaunch {
        binding: None,
        scope: PrepareScope {
            parent_ref: parent,
            git: Some(GitSelection {
                repository: store.get_project("RT").unwrap().repository.unwrap(),
                starting_ref: "HEAD".into(),
                feature_branch: "feature/runtime".into(),
            }),
        },
        workspace_parent: dir.path().display().to_string(),
        workflow_id: store.default_workflow("RT").unwrap().id,
    };
    (dir, store, request)
}
struct Fixture {
    _dir: tempfile::TempDir,
    _forge_cli: super::installations::ForgeCliStub,
    store: ForgeStore,
    runtime: Orchestration,
    request: PrepareLaunch,
    pi: Arc<Pi>,
    commands: mpsc::Receiver<Value>,
    events: mpsc::Sender<Value>,
}
impl Fixture {
    fn new() -> Self {
        Self::with_installed(native_process::InstalledPi::default())
    }
    fn with_installed(installed: native_process::InstalledPi) -> Self {
        let (dir, store, request) = project();
        let forge_cli = super::installations::forge_cli_stub();
        let (send, commands) = mpsc::channel();
        let (events, receive) = mpsc::channel();
        let pi = Arc::new(Pi {
            installed,
            desktop_path: forge_cli.path.clone(),
            real_preflight: std::sync::atomic::AtomicBool::new(false),
            real_tuple: Mutex::new(None),
            native_tickets: Mutex::new(None),
            wire: Mutex::new(Some((send, receive))),
        });
        let mut runtime = Orchestration::with_pi(store.clone(), pi.clone());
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
            pi,
            commands,
            events,
        }
    }
    fn standalone() -> Self {
        let mut f = Self::new();
        f.store
            .update_ticket(forge_core::UpdateTicket {
                request_key: None,
                reference: "RT-2".into(),
                expected_revision: f.store.get_ticket("RT-2").unwrap().ticket.revision,
                input: forge_core::UpdateTicketInput {
                    parent_ref: Some(None),
                    label_ids: Some(vec![f.store.list_labels("RT").unwrap()[0].id.clone()]),
                    title: None,
                    description: None,
                    stage: None,
                },
            })
            .unwrap();
        f.request.scope.parent_ref = "RT-2".into();
        f
    }
    fn start(&self) -> GroupSnapshot {
        let prepared = self.runtime.prepare_launch(self.request.clone()).unwrap();
        assert!(prepared.problems.is_empty(), "{:?}", prepared.problems);
        self.runtime
            .start(StartGroup {
                preparation_id: prepared.id,
            })
            .unwrap()
    }
    #[track_caller]
    fn command(&self, kind: &str) -> Value {
        let caller = std::panic::Location::caller();
        let c = self.commands.recv_timeout(HANG_GUARD).unwrap_or_else(|error| {
            let s = self.runtime.snapshot().unwrap();
            panic!(
                "fixture command {kind} {error:?} at {caller}; status {:?}; attention count {}; assignments {:?}",
                s.status,
                s.attention.len(),
                s.assignments
                    .iter()
                    .map(|summary| {
                        let a = self
                            .runtime
                            .inspect_assignment(InspectAssignment {
                                conversation_only: None,
                                target: AssignmentTarget {
                                    group_id: s.id.clone(),
                                    assignment_id: summary.id.clone(),
                                },
                                offset: Some(0),
                                limit: 1,
                            })
                            .unwrap()
                            .assignment;
                        (
                            a.id,
                            a.profile.label,
                            a.root,
                            a.activity,
                            a.input,
                            a.settled,
                            a.attention.len(),
                        )
                    })
                    .collect::<Vec<_>>()
            );
        });
        assert_eq!(c["type"], kind);
        c
    }
    #[track_caller]
    fn until(&self, predicate: impl Fn(&GroupSnapshot) -> bool) -> GroupSnapshot {
        let caller = std::panic::Location::caller();
        let hints = self.runtime.subscribe();
        loop {
            let snapshot = self.runtime.snapshot().unwrap();
            if predicate(&snapshot) {
                return snapshot;
            }
            hints.recv_timeout(HANG_GUARD).unwrap_or_else(|error| {
                let s = self.runtime.snapshot().unwrap();
                panic!(
                    "runtime notification {error:?} at {caller}; status {:?}; assignments {:?}",
                    s.status,
                    s.assignments
                        .iter()
                        .map(|a| (&a.id, &a.root, &a.activity, &a.attention))
                        .collect::<Vec<_>>()
                );
            });
        }
    }
}
#[test]
fn stop_waits_for_observed_root_exit_preserving_git() {
    let f = Loop::new();
    f.start();
    f.prompt();
    let running = f.until(|s| s.assignment.as_ref().is_some_and(|a| a.input == InputState::Submitted));
    assert_eq!(f.store.get_ticket("RT-1").unwrap().ticket.stage, Stage::InProgress);
    assert_eq!(f.store.get_ticket("RT-2").unwrap().ticket.stage, Stage::InProgress);
    assert_eq!(
        std::fs::read_to_string(Path::new(&f.request.scope.git.as_ref().unwrap().repository).join("tracked")).unwrap(),
        "operator dirty\n"
    );
    let child_path = &running.assignment.as_ref().unwrap().workspace.as_ref().unwrap().path;
    assert_eq!(
        std::fs::read_to_string(Path::new(child_path).join("tracked")).unwrap(),
        "committed\n"
    );
    let stopped = f
        .runtime
        .stop_group(GroupTarget {
            group_id: running.id.clone(),
        })
        .unwrap();
    assert_eq!(stopped.status, GroupStatus::Stopping);
    disposal(&f.agent);
    assert!(!f.runtime.can_quit());
    f.agent.exit();
    let ended = f.until(|s| s.status == GroupStatus::Stopped);
    assert_eq!(ended.assignment.unwrap().root, RootState::Exited);
    assert!(f.runtime.can_quit());
}

#[test]
fn agent_stop_leaves_attention_then_group_stop_releases_an_already_exited_root() {
    let f = Loop::new();
    let started = f.start();
    f.prompt();
    let running = f.runtime.snapshot().unwrap();
    f.runtime
        .stop_assignment(AssignmentTarget {
            group_id: started.id.clone(),
            assignment_id: running.assignment.unwrap().id,
        })
        .unwrap();
    disposal(&f.agent);
    f.agent.exit();
    let attention = f.until(|s| s.assignment.as_ref().is_some_and(|a| a.root == RootState::Exited));
    assert_eq!(attention.status, GroupStatus::Attention);
    assert!(!attention.assignment.unwrap().warnings.is_empty());
    f.runtime.stop_group(GroupTarget { group_id: started.id }).unwrap();
    f.until(|s| s.status == GroupStatus::Stopped);
    assert!(f.runtime.can_quit());
}

#[test]
fn rpc_eof_attention_becomes_historical_only_after_observed_root_exit() {
    let f = Loop::new();
    let started = f.start();
    f.prompt();
    let running = f.until(|s| s.assignment.as_ref().is_some_and(|a| a.input == InputState::Submitted));
    let assignment_id = running.assignment.unwrap().id;
    let id = f.runtime.snapshot().unwrap().assignment.unwrap().id;
    f.runtime
        .current_worker()
        .attention_for(&id, "unrelated attention".into());
    f.runtime
        .current_worker()
        .update(|s| s.assignment.as_mut().unwrap().warnings.push("unrelated warning".into()));
    f.script(Script::OutputClosed(OUTPUT_CLOSED.into()));
    let pending = f.until(|s| {
        s.assignment
            .as_ref()
            .unwrap()
            .attention
            .iter()
            .any(|a| a == OUTPUT_CLOSED)
    });
    assert_eq!(pending.assignment.unwrap().root, RootState::Owned);
    disposal(&f.agent);
    assert!(!f.runtime.can_quit());
    f.agent.exit();
    let exited = f.until(|s| s.assignment.as_ref().unwrap().root == RootState::Exited);
    let assignment = exited.assignment.unwrap();
    assert_eq!(exited.id, started.id);
    assert_eq!(assignment.id, assignment_id);
    assert_eq!(exited.status, GroupStatus::Attention);
    assert!(!assignment.settled);
    assert_ne!(assignment.input, InputState::Accounted);
    assert!(!assignment.input_open);
    assert_eq!(
        assignment.attention,
        vec![
            "unrelated attention",
            "Agent output closed before managed root exit was confirmed; root exit was subsequently observed.",
        ]
    );
    assert!(assignment.warnings.iter().any(|w| w == "unrelated warning"));
    assert!(
        assignment
            .warnings
            .iter()
            .any(|w| w.contains("descendant cleanup is not verified"))
    );
    f.stop();
}

#[test]
fn handled_ack_does_not_override_intervening_activity_or_agent_end() {
    let f = Loop::new();
    f.start();
    let prompt = f.prompt();
    f.emit(SessionEvent::TurnStarted);
    f.emit(ack(&prompt.input, Disposition::Handled));
    f.emit(SessionEvent::RunEnded);
    f.until(|s| s.assignment.as_ref().unwrap().activity == "run_ended");
    assert!(f.quiet(), "handled is not settlement of independent activity");
    f.emit(settled());
    answer_idle(&f.agent);
    let settled = f.until(|s| s.assignment.as_ref().unwrap().settled);
    assert_eq!(settled.assignment.unwrap().input, InputState::Accounted);
    assert!(!f.runtime.can_quit(), "settlement does not release a live root");
    f.stop();
}

#[test]
fn initial_ack_agent_end_and_settled_before_ack_are_distinct_and_stale_state_is_rejected() {
    let f = Loop::new();
    f.start();
    let prompt = f.prompt();
    f.emit(SessionEvent::TurnStarted);
    f.emit(assistant("not an accepted result"));
    f.emit(SessionEvent::RunEnded);
    f.emit(settled());
    f.until(|s| s.assignment.as_ref().unwrap().activity == "turn_ended");
    assert!(
        !f.runtime.snapshot().unwrap().assignment.unwrap().settled,
        "unacknowledged input cannot settle"
    );
    f.emit(ack(&prompt.input, Disposition::Started));
    let old = query(&f.agent);
    f.emit(SessionEvent::TurnStarted);
    f.emit(support::idle(&old));
    f.until(|s| s.assignment.as_ref().unwrap().activity == "turn_started");
    assert!(!f.runtime.snapshot().unwrap().assignment.unwrap().settled);
    f.emit(settled());
    let fresh = query(&f.agent);
    assert_ne!(old, fresh);
    f.emit(support::idle(&fresh));
    let snapshot = f.until(|s| s.assignment.as_ref().unwrap().settled);
    let assignment = snapshot.assignment.unwrap();
    assert_eq!(assignment.input, InputState::Accounted);
    assert!(
        support::inspect(&f, &assignment.id)
            .conversation
            .iter()
            .any(|e| e.text.contains("not an accepted result"))
    );
    assert_eq!(
        snapshot.status,
        GroupStatus::Attention,
        "malformed report cannot become a candidate"
    );
    f.stop();
}

#[test]
fn handled_without_a_run_reconciles_and_pending_compaction_or_messages_cannot_settle() {
    // The neutral acknowledgement carries one idle flag; how each runtime derives it is translation-tested.
    let f = Loop::new();
    f.start();
    let prompt = f.prompt();
    f.emit(ack(&prompt.input, Disposition::Handled));
    let busy = query(&f.agent);
    f.emit(ack(&busy, Disposition::Unsupported));
    f.emit(SessionEvent::TurnStarted);
    f.until(|s| s.assignment.as_ref().unwrap().activity == "turn_started");
    assert!(!f.runtime.snapshot().unwrap().assignment.unwrap().settled);
    f.emit(settled());
    answer_idle(&f.agent);
    f.until(|s| s.assignment.as_ref().unwrap().settled);
    f.stop();

    let f = Loop::new();
    f.start();
    let prompt = f.prompt();
    f.emit(ack(&prompt.input, Disposition::Handled));
    answer_idle(&f.agent);
    f.until(|s| s.assignment.as_ref().unwrap().settled);
    f.stop();
}

fn edit_title(store: &ForgeStore, reference: &str) {
    store
        .update_ticket(forge_core::UpdateTicket {
            request_key: None,
            reference: reference.into(),
            expected_revision: store.get_ticket(reference).unwrap().ticket.revision,
            input: forge_core::UpdateTicketInput {
                title: Some("Changed requirements".into()),
                stage: None,
                description: None,
                parent_ref: None,
                label_ids: None,
            },
        })
        .unwrap();
}
#[test]
fn stale_scope_is_rejected_without_workspace_stage_or_session_effects() {
    let f = Loop::new();
    let prepared = f.runtime.prepare_launch(f.request.clone()).unwrap();
    edit_title(&f.store, "RT-2");
    f.runtime
        .start(StartGroup {
            preparation_id: prepared.id,
        })
        .unwrap();
    let rejected = f.until(|s| s.status == GroupStatus::Rejected);
    assert!(rejected.feature.is_none());
    assert!(rejected.assignment.is_none());
    assert_eq!(f.store.get_ticket("RT-1").unwrap().ticket.stage, Stage::Todo);
    assert!(f.agents.launches().is_empty());
    assert_eq!(
        git(
            Path::new(&f.request.scope.git.as_ref().unwrap().repository),
            &["branch", "--list", "feature/runtime"]
        ),
        ""
    );
}

#[test]
fn standalone_preview_cannot_launch_after_label_stage_hierarchy_or_scope_changes() {
    for change in ["label", "done", "canceled", "reparent", "child"] {
        let f = Loop::standalone();
        let prepared = f.runtime.prepare_launch(f.request.clone()).unwrap();
        assert!(prepared.problems.is_empty());
        if change == "child" {
            f.store
                .create_ticket(CreateTicket {
                    request_key: "new-scope".into(),
                    project_prefix: "RT".into(),
                    title: "New child".into(),
                    description: None,
                    stage: Some(Stage::Todo),
                    parent_ref: Some("RT-2".into()),
                    label_ids: None,
                })
                .unwrap();
        } else {
            f.store
                .update_ticket(forge_core::UpdateTicket {
                    request_key: None,
                    reference: "RT-2".into(),
                    expected_revision: f.store.get_ticket("RT-2").unwrap().ticket.revision,
                    input: forge_core::UpdateTicketInput {
                        label_ids: (change == "label").then(Vec::new),
                        stage: match change {
                            "done" => Some(Stage::Done),
                            "canceled" => Some(Stage::Canceled),
                            _ => None,
                        },
                        parent_ref: (change == "reparent").then(|| Some("RT-1".into())),
                        title: None,
                        description: None,
                    },
                })
                .unwrap();
        }
        f.runtime
            .start(StartGroup {
                preparation_id: prepared.id,
            })
            .unwrap();
        let rejected = f.until(|s| s.status == GroupStatus::Rejected);
        assert!(rejected.feature.is_none(), "{change}");
        assert!(rejected.assignments.is_empty());
        assert!(f.quiet());
        assert_eq!(
            git(
                Path::new(&f.request.scope.git.as_ref().unwrap().repository),
                &["branch", "--list", "feature/runtime"]
            ),
            ""
        );
    }
}

fn other_project_launch(store: &ForgeStore, request: &PrepareLaunch) -> PrepareLaunch {
    let other = store
        .create_project(CreateProject {
            request_key: "other".into(),
            name: "Other".into(),
            prefix: "OT".into(),
        })
        .unwrap()
        .project;
    store
        .set_project_repository(forge_core::SetProjectRepository {
            request_key: "other-repo".into(),
            prefix: other.prefix.clone(),
            expected_revision: other.revision,
            repository: store.get_project("RT").unwrap().repository,
        })
        .unwrap();
    let label = store
        .create_label(forge_core::CreateLabel {
            request_key: "other-label".into(),
            project_prefix: other.prefix.clone(),
            input: forge_core::LabelInput {
                name: "ready-for-agent".into(),
            },
        })
        .unwrap()
        .label;
    let root = store
        .create_ticket(CreateTicket {
            request_key: "other-ticket".into(),
            project_prefix: other.prefix,
            title: "Other specification".into(),
            stage: Some(Stage::Todo),
            description: None,
            parent_ref: None,
            label_ids: Some(vec![label.id]),
        })
        .unwrap();
    let mut second = request.clone();
    second.scope.parent_ref = root.ticket.reference.clone();
    second.workflow_id = store.default_workflow("OT").unwrap().id;
    second.scope.git.as_mut().unwrap().feature_branch = "feature/another".into();
    second
}

#[test]
fn groups_of_two_tickets_run_independently_and_a_ticket_admits_one_live_group() {
    let f = Loop::new();
    let second = other_project_launch(&f.store, &f.request);
    let other_agent = support::wire(&f, &format!("{}:Implement", second.scope.parent_ref));
    let first = f.start();
    f.prompt();
    let duplicate = f.runtime.prepare_launch(f.request.clone()).unwrap_err().message;
    assert!(
        duplicate.contains("RT-1 already owns the live work group"),
        "{duplicate}"
    );
    let prepared = f.runtime.prepare_launch(second).unwrap();
    assert!(prepared.problems.is_empty(), "{:?}", prepared.problems);
    let other = f
        .runtime
        .start(StartGroup {
            preparation_id: prepared.id,
        })
        .unwrap();
    assert_ne!(other.id, first.id);
    support::prompt(&other_agent);
    let live: Vec<_> = f.runtime.current_groups().into_iter().map(|g| g.id).collect();
    assert_eq!(live, [first.id.clone(), other.id.clone()]);
    f.runtime
        .stop_group(GroupTarget {
            group_id: first.id.clone(),
        })
        .unwrap();
    f.agent.exit();
    let target = GroupTarget {
        group_id: first.id.clone(),
    };
    f.until(|_| f.runtime.snapshot_for_group(target.clone()).unwrap().status == GroupStatus::Stopped);
    let untouched = f
        .runtime
        .snapshot_for_group(GroupTarget {
            group_id: other.id.clone(),
        })
        .unwrap();
    assert_eq!(untouched.status, GroupStatus::Running);
    f.until(|_| f.runtime.live_groups().len() == 1);
    let live: Vec<_> = f.runtime.live_groups().into_iter().map(|g| g.id).collect();
    assert_eq!(
        live,
        std::slice::from_ref(&other.id),
        "a stopped, cleaned-up group is no longer live"
    );
    assert_eq!(f.runtime.current_groups().len(), 2);
    assert!(!f.runtime.can_quit());
    let named = f.runtime.groups_to_pause();
    assert_eq!(named, ["OT: OT-1 Other specification"]);
    f.runtime.begin_shutdown();
    assert!(f.runtime.groups_to_pause().is_empty());
    assert_eq!(
        f.runtime
            .snapshot_for_group(GroupTarget {
                group_id: other.id.clone()
            })
            .unwrap()
            .status,
        GroupStatus::Pausing
    );
    assert!(!f.runtime.can_quit());
    other_agent.exit();
    f.until(|_| f.runtime.can_quit());
}

#[test]
fn two_starts_for_one_ticket_admit_one_live_group() {
    let f = Loop::new();
    let a = f.runtime.prepare_launch(f.request.clone()).unwrap();
    let b = f.runtime.prepare_launch(f.request.clone()).unwrap();
    let outcomes = [a.id, b.id].map(|preparation_id| {
        let runtime = f.runtime.clone();
        std::thread::spawn(move || runtime.start(StartGroup { preparation_id }))
    });
    let outcomes = outcomes.map(|o| o.join().unwrap());
    assert_eq!(outcomes.iter().filter(|r| r.is_ok()).count(), 1);
    let refused = outcomes.iter().find_map(|r| r.as_ref().err()).unwrap();
    assert!(refused.message.contains("RT-1 already owns"), "{}", refused.message);
    assert_eq!(f.runtime.current_groups().len(), 1);
    f.prompt();
    f.stop();
}

#[test]
fn stop_during_startup_closes_admission_and_waits_for_the_admitted_spawn() {
    let f = Loop::new();
    let (enter, release) = arm(&f.hooks.launch_gate);
    let first = f.start();
    enter.recv_timeout(HANG_GUARD).unwrap();
    let stopped = f.runtime.stop_group(GroupTarget { group_id: first.id }).unwrap();
    assert_eq!(stopped.status, GroupStatus::Stopping);
    assert!(!f.runtime.can_quit());
    assert!(!stopped.assignment.unwrap().input_open);
    release.send(()).unwrap();
    disposal(&f.agent);
    assert!(f.quiet(), "no initial prompt after Stop");
    f.agent.exit();
    f.until(|s| s.status == GroupStatus::Stopped);
}

#[test]
fn verified_no_spawn_releases_on_group_stop_but_uncertain_root_does_not() {
    let f = Loop::unscripted();
    f.start();
    let failed = f.until(|s| s.status == GroupStatus::Attention);
    assert_eq!(failed.assignment.unwrap().root, RootState::NoSpawn);
    f.runtime.stop_group(GroupTarget { group_id: failed.id }).unwrap();
    f.until(|s| s.status == GroupStatus::Stopped);

    let f = Loop::new();
    let started = f.start();
    f.prompt();
    f.script(Script::RootUncertain);
    f.until(|s| s.assignment.as_ref().unwrap().root == RootState::Uncertain);
    f.runtime.stop_group(GroupTarget { group_id: started.id }).unwrap();
    disposal(&f.agent);
    assert_eq!(f.command(), SessionCommand::Kill);
    assert!(!f.runtime.can_quit());
    assert_eq!(f.runtime.snapshot().unwrap().status, GroupStatus::Stopping);
    let uncertain = f.runtime.snapshot().unwrap();
    assert!(
        f.runtime
            .dismiss_result(GroupTarget { group_id: uncertain.id })
            .is_err()
    );
    assert!(Path::new(&uncertain.assignment.unwrap().workspace.unwrap().path).exists());
    f.agent.exit();
    let ended = f.until(|s| s.status == GroupStatus::Stopped);
    assert_eq!(ended.assignment.as_ref().unwrap().root, RootState::Exited);
    assert!(
        !ended.assignment.unwrap().warnings.is_empty(),
        "descendant warning must not hold the slot"
    );
}

fn change_profile(store: &ForgeStore) {
    let settings = store.project_execution_settings("RT").unwrap();
    let mut workflow = settings.workflow;
    for step in workflow.ticket.iter_mut().chain(&mut workflow.combined) {
        step.targets
            .iter_mut()
            .for_each(|t| t.target = "Changed future role prompt".into());
        step.model = Some("future/model".into());
        step.reasoning = Some("high".into());
    }
    workflow.merger.target = "Changed future role prompt".into();
    workflow.merger.model = Some("future/model".into());
    workflow.merger.reasoning = Some("high".into());
    store
        .update_project_execution_settings(forge_core::UpdateProjectExecutionSettings {
            project_prefix: "RT".into(),
            workflow_id: store.default_workflow("RT").unwrap().id,
            request_key: "profile-edit".into(),
            expected_revision: settings.revision,
            workflow,
        })
        .unwrap();
}
#[test]
fn runtime_selection_cannot_change_during_preparation_or_active_work() {
    let f = Loop::new();
    let admission = f.runtime.admit_preparation().unwrap();
    assert!(
        f.runtime
            .select_native_runtime(None)
            .unwrap_err()
            .to_string()
            .contains("preparation")
    );
    drop(admission);
    f.start();
    f.prompt();
    assert!(
        f.runtime
            .select_native_runtime(None)
            .unwrap_err()
            .to_string()
            .contains("active")
    );
    f.stop();
    f.runtime.begin_shutdown();
    assert!(f.runtime.select_native_runtime(None).is_err());
}

#[test]
fn saving_runtime_invalidates_the_launch_reservation() {
    let f = Loop::new();
    let prepared = f.runtime.prepare_launch(f.request.clone()).unwrap();
    f.runtime.select_native_runtime(None).unwrap();
    assert!(
        f.runtime
            .start(StartGroup {
                preparation_id: prepared.id
            })
            .is_err()
    );
    assert!(f.runtime.snapshot().is_none());
    assert!(f.runtime.can_quit());
    let again = f.runtime.prepare_launch(f.request.clone()).unwrap();
    assert!(again.problems.is_empty());
}

#[test]
fn start_reuses_prepared_profiles_without_reopening_preflight_sessions() {
    let f = Loop::new();
    let prepared = f.runtime.prepare_launch(f.request.clone()).unwrap();
    assert!(prepared.problems.is_empty());
    *f.hooks.preflight_error.lock().unwrap() = Some("Preparation-only Pi probes are unavailable".into());
    f.runtime
        .start(StartGroup {
            preparation_id: prepared.id,
        })
        .unwrap();
    let started = f.until(|s| matches!(s.status, GroupStatus::Running | GroupStatus::Rejected));
    assert_eq!(
        started.status,
        GroupStatus::Running,
        "Prepared profiles should reach the first working agent without opening more preparation-only sessions: {:?}",
        started.attention
    );
    assert_eq!(f.prompt().text, started.assignment.unwrap().context);
    f.stop();
}

#[test]
fn changed_runtime_is_rejected_before_git_effects() {
    let f = Loop::new();
    let prepared = f.runtime.prepare_launch(f.request.clone()).unwrap();
    let before = *f.hooks.preflights.lock().unwrap();
    let mut changed = prepared.native.tuple.clone().unwrap();
    changed.executable = "/a/different/pi".into();
    *f.hooks.tuple.lock().unwrap() = Some(changed);
    f.runtime
        .start(StartGroup {
            preparation_id: prepared.id,
        })
        .unwrap();
    let rejected = f.until(|s| s.status == GroupStatus::Rejected);
    assert!(rejected.feature.is_none());
    assert!(rejected.ended_at.is_some());
    assert!(
        rejected
            .attention
            .iter()
            .any(|p| p.contains("changed since preparation"))
    );
    assert_eq!(
        *f.hooks.preflights.lock().unwrap(),
        before,
        "Start must not open a replacement Pi even for preflight"
    );
    assert!(f.quiet());
}

#[test]
fn settings_are_revalidated_before_effects_and_frozen_after_start() {
    let f = Loop::new();
    let prepared = f.runtime.prepare_launch(f.request.clone()).unwrap();
    change_profile(&f.store);
    f.runtime
        .start(StartGroup {
            preparation_id: prepared.id,
        })
        .unwrap();
    let stale = f.until(|s| s.status == GroupStatus::Rejected);
    assert!(stale.feature.is_none());
    assert!(f.quiet());
    let f = Loop::new();
    f.start();
    let prompt = f.prompt();
    let before = f.runtime.snapshot().unwrap();
    change_profile(&f.store);
    let after = f.runtime.snapshot().unwrap();
    assert_eq!(after.native.settings_revision, before.native.settings_revision);
    assert_eq!(
        serde_json::to_value(&after.native.profiles).unwrap(),
        serde_json::to_value(&before.native.profiles).unwrap()
    );
    assert!(
        !after
            .assignment
            .as_ref()
            .unwrap()
            .context
            .contains("Changed future role prompt")
    );
    assert_eq!(prompt.text, after.assignment.unwrap().context);
    // The scripted preflight resolves every profile to `scripted/model`.
    assert_eq!(after.native.profiles[0].model.as_deref(), Some("scripted/model"));
    f.stop();
}

/// Hold the first checkout of `tracked` until a line is written to the returned release pipe.
#[cfg(unix)]
fn checkout_gate_at(dir: &Path, request: &PrepareLaunch) -> (mpsc::Receiver<()>, std::path::PathBuf) {
    use std::{io::Read, os::unix::fs::PermissionsExt};
    let entered = dir.join("checkout-entered");
    let release = dir.join("checkout-release");
    assert!(
        Command::new("mkfifo")
            .arg(&entered)
            .arg(&release)
            .status()
            .unwrap()
            .success()
    );
    let repo = Path::new(&request.scope.git.as_ref().unwrap().repository);
    let hook = dir.join("smudge-gate");
    std::fs::write(&hook,format!("#!/bin/sh\nif [ ! -e '{}/checkout-once' ]; then\n touch '{}/checkout-once'\n echo entered > '{}'\n read release < '{}'\nfi\ncat\n",dir.display(),dir.display(),entered.display(),release.display())).unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    git(repo, &["config", "filter.forge-gate.smudge", hook.to_str().unwrap()]);
    git(repo, &["config", "filter.forge-gate.clean", "cat"]);
    std::fs::write(repo.join(".gitattributes"), "tracked filter=forge-gate\n").unwrap();
    git(repo, &["add", ".gitattributes"]);
    git(repo, &["commit", "-qm", "fixture filter"]);
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        std::fs::File::open(entered).unwrap().read_to_string(&mut text).unwrap();
        send.send(()).unwrap();
    });
    (receive, release)
}
#[cfg(unix)]
#[test]
fn startup_reports_the_current_step_before_the_first_agent_receives_input() {
    let f = Loop::new();
    let (checkout_entered, checkout_release) = checkout_gate_at(&f.dir(), &f.request);
    let prepared = f.runtime.prepare_launch(f.request.clone()).unwrap();
    let (wait, release) = arm(&f.hooks.preflight_gate);
    let (launch_wait, launch_release) = arm(&f.hooks.launch_gate);
    let initial = f
        .runtime
        .start(StartGroup {
            preparation_id: prepared.id,
        })
        .unwrap();
    wait.recv_timeout(HANG_GUARD).unwrap();
    let discovering = f.runtime.snapshot().unwrap();
    release.send(()).unwrap();
    checkout_entered.recv_timeout(HANG_GUARD).unwrap();
    let creating = f.runtime.snapshot().unwrap();
    std::fs::write(checkout_release, "continue\n").unwrap();
    launch_wait.recv_timeout(HANG_GUARD).unwrap();
    let launching = f.runtime.snapshot().unwrap();
    let no_early_input = f.quiet();
    launch_release.send(()).unwrap();
    f.prompt();
    f.stop();

    assert_eq!(
        serde_json::to_value(initial).unwrap()["startup_activity"],
        "Checking prepared launch"
    );
    assert_eq!(
        serde_json::to_value(&discovering).unwrap()["startup_activity"],
        "Checking agent runtime installation"
    );
    assert_eq!(
        serde_json::to_value(&creating).unwrap()["startup_activity"],
        "Creating feature workspace"
    );
    assert!(discovering.assignment.is_none() && creating.assignment.is_none());
    assert!(creating.revision > discovering.revision);
    assert_eq!(launching.assignment.unwrap().activity, "Starting agent");
    assert!(no_early_input, "Startup must not send work before the agent is ready");
}

#[test]
fn startup_identifies_worktree_validation_before_sending_the_first_prompt() {
    let f = Loop::new();
    let (wait, release) = arm(&f.hooks.initialize_gate);
    f.start();
    wait.recv_timeout(HANG_GUARD).unwrap();
    let validating = f.runtime.snapshot().unwrap();
    let no_early_input = f.quiet();
    release.send(()).unwrap();
    f.prompt();
    let submitted = f.runtime.snapshot().unwrap();
    f.stop();
    assert_eq!(submitted.assignment.unwrap().activity, "Waiting for agent response");
    assert_eq!(validating.startup_activity, "Creating feature workspace");
    let assignment = validating.assignment.unwrap();
    assert_eq!(assignment.activity, "Checking agent in its workspace");
    assert_eq!(assignment.root, RootState::Owned);
    assert_eq!(assignment.input, InputState::NotSubmitted);
    assert!(no_early_input);
}

#[cfg(unix)]
#[test]
fn guarded_stage_failure_is_visible_without_rolling_back_workspaces_or_assignment_context() {
    let f = Loop::new();
    let (entered, release) = checkout_gate_at(&f.dir(), &f.request);
    f.start();
    entered.recv_timeout(HANG_GUARD).unwrap();
    edit_title(&f.store, "RT-1");
    std::fs::write(release, "continue\n").unwrap();
    f.prompt();
    let running = f.runtime.snapshot().unwrap();
    assert!(
        running
            .warnings
            .iter()
            .any(|w| w.contains("Stage synchronization failed for RT-1"))
    );
    assert_eq!(running.scope.parent.ticket.title, "Parent");
    assert_eq!(f.store.get_ticket("RT-1").unwrap().ticket.stage, Stage::Todo);
    assert_eq!(f.store.get_ticket("RT-2").unwrap().ticket.stage, Stage::InProgress);
    assert!(Path::new(&running.feature.unwrap().path).is_dir());
    f.stop();
}
#[cfg(unix)]
#[test]
fn stop_during_admitted_git_creation_preserves_feature_and_prevents_child_or_pi_launch() {
    let f = Loop::new();
    let (entered, release) = checkout_gate_at(&f.dir(), &f.request);
    let started = f.start();
    entered.recv_timeout(HANG_GUARD).unwrap();
    f.runtime.stop_group(GroupTarget { group_id: started.id }).unwrap();
    assert!(!f.runtime.can_quit());
    std::fs::write(release, "continue\n").unwrap();
    let ended = f.until(|s| s.status == GroupStatus::Stopped);
    assert!(Path::new(&ended.feature.unwrap().path).is_dir());
    assert!(ended.assignment.is_none());
    assert!(f.agents.launches().is_empty());
    assert_eq!(f.store.get_ticket("RT-1").unwrap().ticket.stage, Stage::Todo);
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let hints = self.runtime.subscribe();
        self.runtime.begin_shutdown();
        let _ = self.events.send(json!({"type":"fixture_exit"}));
        let deadline = std::time::Instant::now() + HANG_GUARD;
        while !self.runtime.can_quit() && std::time::Instant::now() < deadline {
            let _ = hints.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()));
        }
        if self.runtime.can_quit()
            && let Err(error) = self.runtime.finish_shutdown()
        {
            eprintln!("Fixture shutdown preserved unavailable or unsafe notes: {error}");
        }
    }
}

#[cfg(unix)]
#[test]
fn guarded_live_root_streams_while_idle_and_bounded_cleanup_leaves_an_unrelated_process_alone() {
    guarded_project_launch(false);
    guarded_project_launch(true);
}

#[cfg(unix)]
fn controlled_pi(f: &Fixture) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    use super::native::NativePi;
    let package = f._dir.path().join("package");
    let agent = f._dir.path().join("agent");
    std::fs::create_dir_all(package.join("dist")).unwrap();
    std::fs::create_dir(&agent).unwrap();
    std::fs::write(agent.join("auth.json"), "{}").unwrap();
    std::fs::write(package.join("package.json"),r#"{"name":"@earendil-works/pi-coding-agent","version":"1.4.0","type":"module","engines":{"node":">=22.19.0"}}"#).unwrap();
    std::fs::write(
        package.join("dist/config.js"),
        format!(
            "export const CONFIG_DIR_NAME='.pi'; export const getAgentDir=()=>{};",
            json!(agent)
        ),
    )
    .unwrap();
    let startup = f._dir.path().join("startup.json");
    let commands = f._dir.path().join("commands.jsonl");
    let cli = package.join("dist/cli.js");
    std::fs::write(&cli, include_str!("controlled-work-group-fixture.mjs")).unwrap();
    let tuple = f.pi.installed.discover().unwrap();
    *f.pi.real_tuple.lock().unwrap() = Some(NativeTuple {
        executable: cli.display().to_string(),
        ..tuple
    });
    (agent, startup, commands)
}

#[cfg(unix)]
#[test]
fn competing_starts_for_one_ticket_create_one_feature_and_dispatch_one_controlled_pi() {
    let f = Fixture::standalone();
    let (_, _, commands) = controlled_pi(&f);
    let repo = Path::new(&f.request.scope.git.as_ref().unwrap().repository);
    let head = git(repo, &["rev-parse", "HEAD"]);
    let gate = Arc::new(std::sync::Barrier::new(2));
    let workers = [f.request.clone(), f.request.clone()].map(|request| {
        let runtime = f.runtime.clone();
        let gate = gate.clone();
        std::thread::spawn(move || {
            gate.wait();
            let prepared = runtime.prepare_launch(request)?;
            runtime.start(StartGroup {
                preparation_id: prepared.id,
            })
        })
    });
    let outcomes = workers.map(|worker| worker.join().unwrap());
    assert_eq!(outcomes.iter().filter(|r| r.is_ok()).count(), 1);
    assert!(
        outcomes
            .iter()
            .find_map(|r| r.as_ref().err())
            .unwrap()
            .message
            .contains("RT-2")
    );
    let winner = outcomes.into_iter().find_map(Result::ok).unwrap();
    let settled = f.until(|s| s.assignment.as_ref().is_some_and(|a| a.settled));
    assert_eq!(settled.id, winner.id);
    f.runtime.stop_group(GroupTarget { group_id: winner.id }).unwrap();
    f.until(|s| s.status == GroupStatus::Stopped);
    let log = std::fs::read_to_string(commands).unwrap();
    let records: Vec<Value> = log.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert!(records.iter().all(|r| r["pid"] == records[0]["pid"]));
    assert_eq!(
        records
            .iter()
            .filter(|r| r["type"] == "prompt"
                && r["message"]
                    .as_str()
                    .is_some_and(|m| m.starts_with("Step: Implement")))
            .count(),
        1
    );
    assert_eq!(git(repo, &["rev-parse", "feature/runtime"]), head);
    assert_eq!(git(repo, &["rev-parse", "HEAD"]), head);
    assert_eq!(
        std::fs::read_to_string(repo.join("tracked")).unwrap(),
        "operator dirty\n"
    );
}

#[cfg(unix)]
#[expect(clippy::too_many_lines)]
fn guarded_project_launch(exact: bool) {
    let mut f = if exact { Fixture::standalone() } else { Fixture::new() };
    let repo = std::path::PathBuf::from(&f.request.scope.git.as_ref().unwrap().repository);
    let head = git(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["update-ref", "refs/remotes/origin/local-only", &head]);
    f.request.scope.git.as_mut().unwrap().starting_ref = if exact {
        head.clone()
    } else {
        "refs/remotes/origin/local-only".into()
    };
    let opened = f.runtime.prepare_scope(f.request.scope.clone()).unwrap();
    assert_eq!(opened.starting_point.unwrap().commit, head);
    let tree = git(&repo, &["rev-parse", "HEAD^{tree}"]);
    let advanced = git(
        &repo,
        &["commit-tree", &tree, "-p", &head, "-m", "advance tracking ref locally"],
    );
    git(
        &repo,
        &["update-ref", "refs/remotes/origin/local-only", &advanced, &head],
    );
    let expected = if exact { &head } else { &advanced };
    let (agent, startup, commands) = controlled_pi(&f);
    struct Sentinel(std::process::Child);
    impl Drop for Sentinel {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let settings = f.store.project_execution_settings("RT").unwrap();
    let mut workflow = settings.workflow;
    workflow.ticket[0].targets[0].target = "Controlled project instructions".into();
    let launched = f
        .store
        .update_project_execution_settings(forge_core::UpdateProjectExecutionSettings {
            project_prefix: "RT".into(),
            workflow_id: f.store.default_workflow("RT").unwrap().id,
            request_key: "controlled-profile".into(),
            expected_revision: settings.revision,
            workflow,
        })
        .unwrap()
        .settings;
    let mut sentinel = Sentinel(Command::new("/bin/sleep").arg("30").spawn().unwrap());
    let prepared = f.runtime.prepare_launch(f.request.clone()).unwrap();
    assert_eq!(&prepared.scope.starting_point.as_ref().unwrap().commit, expected);
    let attempt = prepared.id;
    drop(
        f.runtime
            .start(StartGroup {
                preparation_id: attempt.clone(),
            })
            .unwrap(),
    ); // acknowledgement lost
    assert_eq!(f.runtime.snapshot().unwrap().preparation_id, attempt);
    let settled = f.until(|s| s.assignment.as_ref().is_some_and(|a| a.settled));
    assert!(
        f.runtime
            .current_worker()
            .read_assignment(&settled.assignment.unwrap().id, |a| a
                .conversation
                .iter()
                .any(|e| e.text.contains("fixture conversation")))
    );
    assert_eq!(git(&repo, &["rev-parse", "refs/heads/feature/runtime"]), *expected);
    assert_eq!(git(&repo, &["rev-parse", "HEAD"]), head);
    assert_eq!(
        std::fs::read_to_string(repo.join("tracked")).unwrap(),
        "operator dirty\n"
    );
    assert!(!repo.join(".git/FETCH_HEAD").exists());
    change_profile(&f.store);
    let frozen = f.runtime.snapshot().unwrap();
    assert_eq!(frozen.native.settings_revision, launched.revision);
    assert!(
        frozen
            .assignment
            .unwrap()
            .context
            .contains("Target:\nControlled project instructions")
    );
    assert!(
        std::fs::read_to_string(&commands)
            .unwrap()
            .contains("Controlled project instructions")
    );
    let start: Value = serde_json::from_str(&std::fs::read_to_string(startup).unwrap()).unwrap();
    assert_eq!(start["offline"], "1");
    assert_eq!(start["skip"], "1");
    assert!(start["args"].as_array().unwrap().iter().any(|v| v == "--offline"));
    let args = start["args"].as_array().unwrap();
    assert!(
        !args.iter().any(|v| v == "--no-session"),
        "the live root keeps Pi's own session file"
    );
    let extension = args[args.iter().position(|v| v == "--extension").unwrap() + 1]
        .as_str()
        .unwrap();
    assert!(
        Path::new(extension).is_file(),
        "inspection gate remains with the live root"
    );
    f.runtime.stop_group(GroupTarget { group_id: settled.id }).unwrap();
    let stopped = f.until(|s| s.status == GroupStatus::Stopped);
    assert_eq!(stopped.assignment.as_ref().unwrap().root, RootState::Exited);
    assert!(
        stopped
            .assignment
            .unwrap()
            .attention
            .iter()
            .any(|a| a.contains("shutdown deadline"))
    );
    assert!(sentinel.0.try_wait().unwrap().is_none());
    let records: Vec<Value> = std::fs::read_to_string(commands)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert!(
        records.iter().all(|r| r["pid"] == start["pid"]),
        "the inspected and running roots are identical"
    );
    assert_eq!(
        records
            .iter()
            .filter(|r| r["type"] == "prompt"
                && r["message"]
                    .as_str()
                    .is_some_and(|m| m.starts_with("Step: Implement")))
            .count(),
        1
    );
    assert_eq!(records[records.len() - 2]["type"], "clear_queue");
    assert_eq!(records.last().unwrap()["type"], "abort");
    assert_eq!(std::fs::read_to_string(agent.join("auth.json")).unwrap(), "{}");
}

#[test]
fn frozen_scope_keeps_multiple_children_and_dispatches_the_first_dependency_eligible_one() {
    let f = Loop::new();
    f.store
        .create_ticket(CreateTicket {
            request_key: "prerequisite".into(),
            project_prefix: "RT".into(),
            title: "Prerequisite".into(),
            description: Some("Prerequisite requirements".into()),
            stage: Some(Stage::Backlog),
            parent_ref: Some("RT-1".into()),
            label_ids: None,
        })
        .unwrap();
    f.store
        .add_dependency(forge_core::ChangeDependency {
            request_key: None,
            blocker_ref: "RT-3".into(),
            dependent_ref: "RT-2".into(),
            expected_blocker_revision: f.store.get_ticket("RT-3").unwrap().ticket.revision,
            expected_dependent_revision: f.store.get_ticket("RT-2").unwrap().ticket.revision,
        })
        .unwrap();
    let preview = f.runtime.prepare_launch(f.request.clone()).unwrap();
    assert!(preview.problems.is_empty());
    assert_eq!(preview.scope.included.len(), 2);
    f.runtime
        .start(StartGroup {
            preparation_id: preview.id,
        })
        .unwrap();
    f.prompt();
    let s = f.runtime.snapshot().unwrap();
    assert_eq!(s.assignment.unwrap().ticket_ref, "RT-3");
    assert_eq!(s.scope.included.len(), 2);
    assert_eq!(s.scope.prerequisites[0].dependent_refs, ["RT-2"]);
    assert_eq!(f.store.get_ticket("RT-2").unwrap().ticket.stage, Stage::Todo);
    f.stop();
}

#[test]
fn informational_extension_updates_preserve_settlement_but_interactions_and_diagnostics_need_attention() {
    // Which runtime output is informational, and that its private content is withheld, is translation-tested.
    for label in ["unsupported_interaction", "runtime_error"] {
        let f = Loop::new();
        f.start();
        let prompt = f.prompt();
        f.emit(ack(&prompt.input, Disposition::Handled));
        answer_idle(&f.agent);
        let settled = f.until(|s| s.assignment.as_ref().unwrap().settled);
        f.emit(SessionEvent::Informational);
        let updated = f.until(|s| s.revision > settled.revision);
        assert!(updated.assignment.unwrap().settled);
        assert_eq!(
            updated.status,
            GroupStatus::Attention,
            "handled without an assistant result needs attention"
        );
        f.emit(SessionEvent::Failure { label: label.into() });
        f.until(|s| s.status == GroupStatus::Attention);
        disposal(&f.agent);
        f.stop();
    }
}

#[test]
fn native_retry_exhaustion_is_attention_not_completion_or_an_automatic_relaunch() {
    let f = Loop::new();
    f.start();
    let prompt = f.prompt();
    f.emit(ack(&prompt.input, Disposition::Started));
    f.emit(SessionEvent::Retry {
        ended: true,
        failed: true,
    });
    f.until(|s| s.status == GroupStatus::Attention);
    disposal(&f.agent);
    f.agent.exit();
    let failed = f.until(|s| s.assignment.as_ref().unwrap().root == RootState::Exited);
    assert_eq!(failed.status, GroupStatus::Attention);
    assert!(!failed.assignment.unwrap().settled);
    f.stop();
}

#[cfg(unix)]
#[test]
fn stop_interrupts_native_inspection_without_discarding_the_spawned_root() {
    use super::native::NativePi;
    let f = Fixture::new();
    let package = f._dir.path().join("blocked-package");
    let agent = f._dir.path().join("blocked-agent");
    std::fs::create_dir_all(package.join("dist")).unwrap();
    std::fs::create_dir(&agent).unwrap();
    std::fs::write(agent.join("auth.json"), "{}").unwrap();
    std::fs::write(package.join("package.json"), r#"{"name":"@earendil-works/pi-coding-agent","version":"1.4.0","type":"module","engines":{"node":">=22.19.0"}}"#).unwrap();
    std::fs::write(
        package.join("dist/config.js"),
        format!(
            "export const CONFIG_DIR_NAME='.pi'; export const getAgentDir=()=>{};",
            json!(agent)
        ),
    )
    .unwrap();
    let cli = package.join("dist/cli.js");
    let pending = f._dir.path().join("inspection-pending");
    assert!(Command::new("mkfifo").arg(&pending).status().unwrap().success());
    let (entered, receive) = mpsc::channel();
    let pipe = pending.clone();
    std::thread::spawn(move || {
        let _ = std::fs::read(pipe).unwrap();
        entered.send(()).unwrap();
    });
    std::fs::write(&cli, format!("import fs from 'node:fs'; let seen=false; process.stdin.on('data',()=>{{if(!seen){{seen=true;fs.writeFileSync({},'waiting');}}}}); setInterval(()=>{{}},1000);", json!(pending))).unwrap();
    let tuple = f.pi.installed.discover().unwrap();
    *f.pi.real_tuple.lock().unwrap() = Some(NativeTuple {
        executable: cli.display().to_string(),
        ..tuple
    });
    f.start();
    let starting = f.until(|s| s.assignment.as_ref().is_some_and(|a| a.root == RootState::Owned));
    receive.recv_timeout(HANG_GUARD).unwrap();
    // The fake CLI never answers its RPC; the inspection gives up after native_process::DEADLINE,
    // so acknowledging well before that proves Stop did not wait on the RPC.
    let (acknowledged, acknowledgement) = mpsc::channel();
    let runtime = f.runtime.clone();
    std::thread::spawn(move || {
        let _ = acknowledged.send(runtime.stop_group(GroupTarget { group_id: starting.id }));
    });
    let stopping = acknowledgement
        .recv_timeout(UNDER_NATIVE_DEADLINE)
        .expect("Stop acknowledgement must not wait for an RPC response")
        .unwrap();
    assert_eq!(stopping.status, GroupStatus::Stopping);
    let stopped = f.until(|s| s.status == GroupStatus::Stopped);
    assert_eq!(stopped.assignment.as_ref().unwrap().root, RootState::Exited);
    assert_eq!(stopped.assignment.unwrap().input, InputState::NotSubmitted);
}

#[test]
fn a_new_group_preserves_ended_conversation_and_context_without_reopening_old_controls() {
    let mut f = Loop::new();
    f.start();
    let prompt = f.prompt();
    f.emit(ack(&prompt.input, Disposition::Started));
    f.emit(assistant("retained first conversation"));
    f.emit(settled());
    answer_idle(&f.agent);
    let first = f.until(|s| s.assignment.as_ref().unwrap().settled);
    f.stop();
    let hints = f.runtime.subscribe();
    while !f.runtime.can_quit() {
        hints.recv_timeout(HANG_GUARD).unwrap();
    }
    // A later Start of the same ticket supersedes its stopped group.
    for reference in ["RT-2", "RT-1"] {
        f.store
            .update_ticket(forge_core::UpdateTicket {
                request_key: None,
                reference: reference.into(),
                expected_revision: f.store.get_ticket(reference).unwrap().ticket.revision,
                input: forge_core::UpdateTicketInput {
                    stage: Some(Stage::Todo),
                    title: None,
                    description: None,
                    parent_ref: None,
                    label_ids: None,
                },
            })
            .unwrap();
    }
    f.request.scope.git.as_mut().unwrap().feature_branch = "feature/second".into();
    let next = f.agents.wire(None);
    f.agent = next;
    let second = f.start();
    f.prompt();
    assert_ne!(first.id, second.id);
    let archived = f
        .runtime
        .snapshot_for_group(GroupTarget {
            group_id: first.id.clone(),
        })
        .unwrap();
    assert_eq!(archived.status, GroupStatus::Stopped);
    assert_eq!(
        archived.assignment.as_ref().unwrap().context,
        first.assignment.as_ref().unwrap().context
    );
    assert!(
        f.runtime
            .inspect_assignment(InspectAssignment {
                conversation_only: Some(true),
                target: AssignmentTarget {
                    group_id: archived.id,
                    assignment_id: archived.assignment.unwrap().id,
                },
                offset: Some(0),
                limit: 50,
            })
            .unwrap()
            .assignment
            .conversation
            .iter()
            .any(|e| e.text.contains("retained first conversation"))
    );
    assert!(
        f.runtime
            .stop_group(GroupTarget {
                group_id: first.id.clone()
            })
            .is_err()
    );
    assert!(
        f.runtime
            .stop_assignment(AssignmentTarget {
                group_id: first.id.clone(),
                assignment_id: first.assignment.unwrap().id
            })
            .is_err()
    );
    assert!(
        f.runtime
            .snapshot_for_group(GroupTarget {
                group_id: "missing".into()
            })
            .is_err()
    );
    assert_eq!(f.runtime.snapshot().unwrap().id, second.id);
    f.stop();
}

#[cfg(unix)]
#[test]
fn continuous_native_stderr_cannot_starve_stop_or_expose_diagnostics() {
    use super::native::NativePi;
    let f = Fixture::new();
    let package = f._dir.path().join("noisy-package");
    let agent = f._dir.path().join("noisy-agent");
    std::fs::create_dir_all(package.join("dist")).unwrap();
    std::fs::create_dir(&agent).unwrap();
    std::fs::write(agent.join("auth.json"), "{}").unwrap();
    std::fs::write(package.join("package.json"), r#"{"name":"@earendil-works/pi-coding-agent","version":"1.4.0","type":"module","engines":{"node":">=22.19.0"}}"#).unwrap();
    std::fs::write(
        package.join("dist/config.js"),
        format!(
            "export const CONFIG_DIR_NAME='.pi'; export const getAgentDir=()=>{};",
            json!(agent)
        ),
    )
    .unwrap();
    let cli = package.join("dist/cli.js");
    std::fs::write(
        &cli,
        r#"
import fs from 'node:fs';
process.stdin.once('data', () => {
  fs.writeSync(2, 'FORGE_PREFLIGHT_TRUST_WRITE_BLOCKED\n');
  const lines = 'secret-provider-header\n'.repeat(4096);
  for (;;) fs.writeSync(2, lines);
});
process.stdin.resume();
"#,
    )
    .unwrap();
    let tuple = f.pi.installed.discover().unwrap();
    *f.pi.real_tuple.lock().unwrap() = Some(NativeTuple {
        executable: cli.display().to_string(),
        ..tuple
    });
    let started = f.start();
    f.until(|s| {
        s.assignment
            .as_ref()
            .is_some_and(|a| a.attention.iter().any(|e| e.contains("remember its decision")))
    });
    f.runtime.stop_group(GroupTarget { group_id: started.id }).unwrap();
    let stopped = f.until(|s| s.status == GroupStatus::Stopped);
    assert_eq!(stopped.assignment.as_ref().unwrap().root, RootState::Exited);
    assert!(
        !serde_json::to_string(&stopped)
            .unwrap()
            .contains("secret-provider-header")
    );
    assert!(f.runtime.can_quit());
}

#[cfg(unix)]
#[test]
#[expect(clippy::too_many_lines)]
fn startup_error_and_cancellation_retain_unconfirmed_roots_until_later_observed_exit() {
    use std::{
        io,
        os::unix::fs::PermissionsExt,
        process::{Child, ExitStatus},
        sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    };
    struct HiddenExit {
        child: Child,
        reveal: Arc<AtomicBool>,
        dropped: Arc<AtomicUsize>,
        cleanup_requested: mpsc::Sender<()>,
        observation_error: bool,
    }
    impl native_process::ManagedRoot for HiddenExit {
        fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
            if self.reveal.load(Ordering::SeqCst) {
                self.child.try_wait()
            } else if self.observation_error {
                Err(io::Error::other("fixture exit observation unavailable"))
            } else {
                Ok(None)
            }
        }
        fn kill(&mut self) -> io::Result<()> {
            self.cleanup_requested.send(()).unwrap();
            self.child.kill()
        }
    }
    impl Drop for HiddenExit {
        fn drop(&mut self) {
            self.dropped.fetch_add(1, Ordering::SeqCst);
        }
    }
    struct RevealOnDrop(Arc<AtomicBool>);
    impl Drop for RevealOnDrop {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }
    for (cancel, standalone) in [(false, false), (true, false), (false, true)] {
        let reveal = Arc::new(AtomicBool::new(false));
        let _release = RevealOnDrop(reveal.clone());
        let dropped = Arc::new(AtomicUsize::new(0));
        let (cleanup_requested, cleanup) = mpsc::channel();
        let (spawned, spawn) = mpsc::channel();
        let installed = native_process::InstalledPi::with_root_factory({
            let reveal = reveal.clone();
            let dropped = dropped.clone();
            move |child| {
                spawned.send(()).unwrap();
                Box::new(HiddenExit {
                    child,
                    reveal: reveal.clone(),
                    dropped: dropped.clone(),
                    cleanup_requested: cleanup_requested.clone(),
                    observation_error: !cancel,
                })
            }
        });
        let f = Fixture::with_installed(installed);
        let runtime = f._dir.path().join("guard-runtime");
        std::fs::write(
            &runtime,
            if cancel {
                "#!/bin/sh\nprintf '{}\\n'\nexec /bin/sleep 30\n"
            } else {
                "#!/bin/sh\nprintf '\\377\\n'\nexec /bin/sleep 30\n"
            },
        )
        .unwrap();
        std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o755)).unwrap();
        *f.pi.real_tuple.lock().unwrap() = Some(NativeTuple {
            runtime: runtime.display().to_string(),
            executable: "fixture-cli".into(),
            pi_version: "fixture".into(),
            runtime_version: "fixture".into(),
            path_entries: super::native_tests::desktop_path(),
        });
        let prepared = f.runtime.prepare_launch(f.request.clone()).unwrap();
        f.pi.real_preflight.store(standalone, Ordering::SeqCst);
        if standalone {
            let before = std::time::Instant::now();
            let report = f.runtime.prepare_launch(f.request.clone()).unwrap();
            assert!(before.elapsed() < UNDER_NATIVE_DEADLINE);
            cleanup.recv_timeout(HANG_GUARD).unwrap();
            assert!(report.problems.iter().any(|p| p.contains("root exit is unconfirmed")));
            assert!(f.runtime.snapshot().is_none());
            f.runtime.begin_shutdown();
            assert!(f.runtime.native_cleanup_pending());
            assert!(!f.runtime.can_quit());
            assert!(
                f.runtime
                    .start(StartGroup {
                        preparation_id: prepared.id
                    })
                    .is_err()
            );
            assert_eq!(dropped.load(Ordering::SeqCst), 0);
            reveal.store(true, Ordering::SeqCst);
            while !f.runtime.can_quit() {
                assert!(before.elapsed() < HANG_GUARD);
                std::thread::yield_now();
            }
            assert!(!f.runtime.native_cleanup_pending());
            assert_eq!(dropped.load(Ordering::SeqCst), 1);
            continue;
        }
        let started = f
            .runtime
            .start(StartGroup {
                preparation_id: prepared.id,
            })
            .unwrap();
        spawn.recv_timeout(HANG_GUARD).unwrap();
        if cancel {
            f.runtime
                .stop_group(GroupTarget {
                    group_id: started.id.clone(),
                })
                .unwrap();
        }
        cleanup.recv_timeout(HANG_GUARD).unwrap();
        let uncertain = f.until(|s| s.native_cleanup_pending);
        assert_eq!(uncertain.assignment.as_ref().unwrap().root, RootState::Uncertain);
        assert!(
            uncertain
                .assignment
                .as_ref()
                .unwrap()
                .attention
                .iter()
                .any(|a| a.contains(if cancel { "canceled" } else { "invalid UTF-8" }))
        );
        assert_eq!(dropped.load(Ordering::SeqCst), 0, "the actual Child must stay owned");
        f.runtime.stop_group(GroupTarget { group_id: started.id }).unwrap();
        assert!(!f.runtime.can_quit());
        assert!(
            f.runtime
                .start(StartGroup {
                    preparation_id: "another".into()
                })
                .is_err()
        );
        assert!(
            cleanup.try_recv().is_err(),
            "ongoing observation must not retry cleanup forever"
        );
        assert!(
            spawn.try_recv().is_err(),
            "unconfirmed cleanup must prevent further startup roots"
        );
        reveal.store(true, Ordering::SeqCst);
        let stopped = f.until(|s| s.status == GroupStatus::Stopped);
        assert!(!stopped.native_cleanup_pending);
        assert_eq!(stopped.assignment.unwrap().root, RootState::Exited);
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
        assert!(f.runtime.can_quit());
    }
}

#[cfg(unix)]
#[test]
fn failed_startup_guard_with_observed_exit_is_not_reported_as_no_spawn() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    let runtime = f._dir.path().join("exiting-guard");
    std::fs::write(&runtime, "#!/bin/sh\nprintf '\\377\\n'\nexit 0\n").unwrap();
    std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o755)).unwrap();
    *f.pi.real_tuple.lock().unwrap() = Some(NativeTuple {
        runtime: runtime.display().to_string(),
        executable: "fixture-cli".into(),
        pi_version: "fixture".into(),
        runtime_version: "fixture".into(),
        path_entries: super::native_tests::desktop_path(),
    });
    f.start();
    let failed = f.until(|s| s.assignment.as_ref().is_some_and(|a| a.root == RootState::Exited));
    assert_eq!(failed.assignment.unwrap().input, InputState::NotSubmitted);
    assert!(!f.runtime.native_cleanup_pending());
    f.runtime.stop_group(GroupTarget { group_id: failed.id }).unwrap();
    f.until(|s| s.status == GroupStatus::Stopped);
    assert!(f.runtime.can_quit());
}

#[test]
fn confirmed_shutdown_closes_effectful_admission_until_kept_open() {
    let f = Loop::new();
    let prepared = f.runtime.prepare_launch(f.request.clone()).unwrap();
    f.runtime.begin_shutdown();
    assert!(f.runtime.can_quit());
    assert!(f.runtime.prepare_launch(f.request.clone()).is_err());
    assert!(
        f.runtime
            .start(StartGroup {
                preparation_id: prepared.id.clone()
            })
            .is_err()
    );
    assert!(f.runtime.snapshot().is_none());
    f.runtime.cancel_shutdown();
    assert!(f.runtime.prepare_launch(f.request.clone()).is_ok());
}

#[test]
fn shutdown_waits_for_launch_preflight_before_any_root_exists() {
    let f = Loop::new();
    let (wait, release) = arm(&f.hooks.preflight_gate);
    let runtime = f.runtime.clone();
    let request = f.request.clone();
    let worker = std::thread::spawn(move || runtime.prepare_launch(request));
    wait.recv_timeout(HANG_GUARD).unwrap();
    assert!(f.runtime.snapshot().is_none());
    f.runtime.begin_shutdown();
    assert!(!f.runtime.can_quit());
    release.send(()).unwrap();
    worker.join().unwrap().unwrap();
    assert!(f.runtime.can_quit());
}

#[test]
fn repeated_confirmed_quit_retains_unknown_root_and_keep_open_does_not_resume() {
    let f = Loop::new();
    f.start();
    f.prompt();
    f.script(Script::RootUncertain);
    f.until(|s| s.assignment.as_ref().unwrap().root == RootState::Uncertain);
    f.runtime.begin_shutdown();
    f.runtime.begin_shutdown();
    disposal(&f.agent);
    assert_eq!(f.command(), SessionCommand::Kill);
    assert!(!f.runtime.can_quit());
    let blockers = f.runtime.quit_blockers();
    assert!(blockers[0].contains("exit is not confirmed"), "{blockers:?}");
    assert_eq!(f.runtime.snapshot().unwrap().status, GroupStatus::Pausing);
    f.runtime.cancel_shutdown();
    assert!(!f.runtime.can_quit());
    assert_eq!(f.runtime.snapshot().unwrap().status, GroupStatus::Pausing);
    f.runtime.begin_shutdown();
    f.agent.exit();
    let paused = f.until(|s| s.status == GroupStatus::Paused);
    assert_eq!(paused.assignment.as_ref().unwrap().root, RootState::Exited);
    assert!(!paused.assignment.unwrap().warnings.is_empty());
    assert!(f.runtime.can_quit(), "descendant warning alone must not block quit");
}

#[test]
fn frozen_draft_approval_cannot_exit_after_owner_change_while_real_root_exit_is_delayed() {
    use crate::lifecycle::{DraftState, LifecycleState, QuitDraftAction, QuitDraftReply};
    let f = Loop::new();
    f.start();
    f.prompt();
    let lifecycle = LifecycleState::default();
    let attempt = lifecycle.begin_attempt().unwrap();
    let observe = |generation: u32, uncertain: bool, action| {
        lifecycle
            .check_drafts(attempt, action, |request| {
                let mut reply = serde_json::to_value(request).unwrap();
                let object = reply.as_object_mut().unwrap();
                object.remove("action");
                object.insert("frozen".into(), json!(true));
                object.insert(
                    "state".into(),
                    json!({"hasDraft":true,"uncertain":uncertain,"generation":generation}),
                );
                lifecycle.acknowledge(serde_json::from_value::<QuitDraftReply>(reply).unwrap())
            })
            .unwrap()
    };
    let confirmed: DraftState = observe(1, false, QuitDraftAction::Freeze);
    f.runtime.begin_shutdown();
    assert!(matches!(f.command(), SessionCommand::InterruptCancellingQueue { .. }));
    assert!(lifecycle.approve(
        attempt,
        confirmed,
        confirmed,
        std::time::Instant::now() + Duration::from_secs(3)
    ));
    assert!(!lifecycle.can_exit(&f.runtime), "approval is not managed-root exit");
    // A pending operation adds another guarded owner; aggregate flags stay true/false.
    let changed = observe(2, false, QuitDraftAction::Reconcile);
    assert!(!lifecycle.approve(
        attempt,
        confirmed,
        changed,
        std::time::Instant::now() + Duration::from_secs(3)
    ));
    f.agent.exit();
    f.until(|s| s.status == GroupStatus::Paused);
    assert!(f.runtime.can_quit());
    assert!(
        !lifecycle.can_exit(&f.runtime),
        "root release cannot revive stale draft approval"
    );
    assert!(lifecycle.approve(
        attempt,
        changed,
        changed,
        std::time::Instant::now() + Duration::from_secs(3)
    ));
    assert!(
        lifecycle.can_exit(&f.runtime),
        "current frozen approval and observed exit permit quit"
    );
    let uncertain = observe(3, true, QuitDraftAction::Reconcile);
    assert!(!lifecycle.can_exit(&f.runtime));
    assert!(!lifecycle.approve(
        attempt,
        changed,
        uncertain,
        std::time::Instant::now() + Duration::from_secs(3)
    ));
    f.runtime.cancel_shutdown();
    assert_eq!(f.runtime.snapshot().unwrap().status, GroupStatus::Paused);
}

#[test]
fn project_repository_replacement_blocks_launch_before_native_preflight() {
    let f = Loop::new();
    let project = f.store.get_project("RT").unwrap();
    f.store
        .set_project_repository(forge_core::SetProjectRepository {
            prefix: project.prefix,
            expected_revision: project.revision,
            request_key: "clear".into(),
            repository: None,
        })
        .unwrap();
    assert!(f.runtime.prepare_launch(f.request.clone()).is_err());
    assert_eq!(*f.hooks.preflights.lock().unwrap(), 0);
    assert!(f.runtime.snapshot().is_none());
}

#[cfg(unix)]
#[test]
fn a_group_starts_from_the_commit_it_checked_while_its_starting_ref_moves_or_goes() {
    for case in ["plain", "packed refs", "tracked symlink", "deleted branch"] {
        let mut f = Loop::new();
        let deleted = case == "deleted branch";
        if deleted {
            f.request.scope.git.as_mut().unwrap().starting_ref = "refs/heads/base".into();
        }
        let repo = Path::new(&f.request.scope.git.as_ref().unwrap().repository);
        if case == "tracked symlink" {
            std::os::unix::fs::symlink("tracked", repo.join("link")).unwrap();
            git(repo, &["add", "link"]);
        }
        let (entered, release) = checkout_gate_at(&f.dir(), &f.request);
        if deleted {
            git(repo, &["branch", "base"]);
        }
        if case == "packed refs" {
            git(repo, &["pack-refs", "--all"]);
        }
        let checked = git(repo, &["rev-parse", "HEAD"]);
        f.start();
        entered.recv_timeout(HANG_GUARD).unwrap();
        if deleted {
            git(repo, &["branch", "-D", "base"]);
        } else {
            git(repo, &["commit", "--allow-empty", "-qm", "landed during creation"]);
        }
        std::fs::write(release, "continue\n").unwrap();
        let running =
            f.until(|s| s.assignment.is_some() || !s.attention.is_empty() || s.status == GroupStatus::Rejected);
        assert!(running.attention.is_empty(), "{case}: {:?}", running.attention);
        let feature = running.feature.unwrap();
        assert_eq!(feature.commit, checked, "{case}");
        assert_eq!(git(Path::new(&feature.path), &["rev-parse", "HEAD"]), checked, "{case}");
        f.prompt();
        f.stop();
    }
}

#[cfg(unix)]
#[test]
fn a_file_added_to_the_new_worktree_during_creation_stops_the_start_and_is_kept() {
    let f = Loop::new();
    let repo = Path::new(&f.request.scope.git.as_ref().unwrap().repository);
    let (entered, release) = checkout_gate_at(&f.dir(), &f.request);
    let started = f.start();
    entered.recv_timeout(HANG_GUARD).unwrap();
    let feature = f.dir().join(format!("forge-{}-feature", started.id));
    std::fs::write(feature.join("operator.txt"), "preserve").unwrap();
    git(repo, &["commit", "--allow-empty", "-qm", "landed during creation"]);
    std::fs::write(release, "continue\n").unwrap();
    let failed = f.until(|s| !s.attention.is_empty());
    assert_eq!(failed.status, GroupStatus::Attention, "{:?}", failed.attention);
    assert!(failed.attention.join(" ").contains(feature.to_str().unwrap()));
    assert!(failed.feature.is_none());
    assert!(failed.assignments.is_empty());
    assert!(f.quiet());
    assert_eq!(f.store.get_ticket("RT-1").unwrap().ticket.stage, Stage::Todo);
    assert_eq!(
        std::fs::read_to_string(feature.join("operator.txt")).unwrap(),
        "preserve"
    );
    assert!(!git(repo, &["branch", "--list", "feature/runtime"]).is_empty());
}

#[test]
fn confirmation_rejects_replaced_git_directory_at_same_root_before_preflight() {
    let f = Loop::new();
    let repository = &f.request.scope.git.as_ref().unwrap().repository;
    let (_, id) = f
        .runtime
        .open_confirmation(
            f.runtime.begin_confirmation(),
            f.request.scope.parent_ref.clone(),
            repository.clone(),
        )
        .unwrap();
    let original = f.dir().join("original");
    std::fs::rename(repository, &original).unwrap();
    git(&f.dir(), &["clone", "--local", original.to_str().unwrap(), repository]);
    let failure = f
        .runtime
        .prepare_confirmation(
            f.request.scope.clone(),
            f.request.workflow_id.clone(),
            f.request.workspace_parent.clone(),
            id,
        )
        .unwrap_err();
    assert!(failure.message.contains("identity changed"), "{failure:?}");
    assert_eq!(*f.hooks.preflights.lock().unwrap(), 0);
    assert!(f.runtime.snapshot().is_none());
}

#[cfg(unix)]
#[test]
fn controlled_processes_complete_standalone_and_parent_on_the_exact_reviewed_head() {
    for standalone in [true, false] {
        let f = if standalone {
            Fixture::standalone()
        } else {
            Fixture::new()
        };
        let (_, _, commands) = controlled_pi(&f);
        std::fs::write(f._dir.path().join("complete-process-flow"), "").unwrap();
        let repo = Path::new(&f.request.scope.git.as_ref().unwrap().repository);
        let base = git(repo, &["rev-parse", "HEAD"]);
        let (_, confirmation) = f
            .runtime
            .open_confirmation(
                f.runtime.begin_confirmation(),
                f.request.scope.parent_ref.clone(),
                repo.to_str().unwrap().into(),
            )
            .unwrap();
        let prepared = f
            .runtime
            .prepare_confirmation(
                f.request.scope.clone(),
                f.request.workflow_id.clone(),
                f.request.workspace_parent.clone(),
                confirmation,
            )
            .unwrap();
        f.runtime
            .start(StartGroup {
                preparation_id: prepared.id,
            })
            .unwrap();
        let done = f.until(|s| s.status == GroupStatus::Completed);
        let head = git(repo, &["rev-parse", "feature/runtime"]);
        assert_ne!(head, base);
        assert_eq!(done.integrated.len(), 1);
        assert_eq!(done.integrated[0].head, head);
        assert_eq!(
            done.feature.as_ref().unwrap().commit,
            head,
            "combined steps reviewed the published head"
        );
        assert_eq!(f.store.get_ticket("RT-2").unwrap().ticket.stage, Stage::Done);
        assert_eq!(
            f.store.get_ticket("RT-1").unwrap().ticket.stage,
            if standalone { Stage::Todo } else { Stage::Done }
        );
        assert_eq!(git(repo, &["rev-parse", "HEAD"]), base);
        assert_eq!(
            std::fs::read_to_string(repo.join("tracked")).unwrap(),
            "operator dirty\n"
        );
        let log = std::fs::read_to_string(commands).unwrap();
        // The default workflow: Implement, Integration, then Verify, the parallel Review targets and Ponytail.
        for step in ["Implement", "Verify", "Review", "Ponytail"] {
            assert!(log.contains(&format!("Step: {step}\\n")), "{step}");
        }
        // The candidate already contains the tip, so Forge publishes it without a merger.
        assert!(!log.contains("Step: Merger"));
    }
}

#[test]
fn releasing_a_confirmation_invalidates_only_its_preflight_and_never_the_active_worker() {
    let f = Loop::new();
    let open = || {
        f.runtime
            .open_confirmation(
                f.runtime.begin_confirmation(),
                f.request.scope.parent_ref.clone(),
                f.request.scope.git.as_ref().unwrap().repository.clone(),
            )
            .unwrap()
            .1
    };
    let prepare = |id: &str| {
        f.runtime.prepare_confirmation(
            f.request.scope.clone(),
            f.request.workflow_id.clone(),
            f.request.workspace_parent.clone(),
            id.into(),
        )
    };
    let first = open();
    let stale = prepare(&first).unwrap();
    f.runtime.release_confirmation(&first);
    assert!(prepare(&first).is_err());
    assert!(
        f.runtime
            .start(StartGroup {
                preparation_id: stale.id
            })
            .is_err()
    );
    let current = open();
    let ready = prepare(&current).unwrap();
    f.runtime.release_confirmation(&first);
    f.runtime
        .start(StartGroup {
            preparation_id: ready.id,
        })
        .unwrap();
    f.runtime.release_confirmation(&current);
    f.prompt();
    assert!(!f.runtime.can_quit());
    f.stop();
}

#[test]
fn older_scope_read_finishing_last_cannot_replace_the_visible_confirmation() {
    let f = Loop::new();
    let visible = other_project_launch(&f.store, &f.request);
    let repository = f.request.scope.git.as_ref().unwrap().repository.clone();
    let older = f.runtime.begin_confirmation();
    let newer = f.runtime.begin_confirmation();
    let (_, id) = f
        .runtime
        .open_confirmation(newer, visible.scope.parent_ref.clone(), repository.clone())
        .unwrap();
    assert!(
        f.runtime
            .open_confirmation(older, f.request.scope.parent_ref.clone(), repository)
            .is_err()
    );
    assert!(
        f.runtime
            .prepare_confirmation(visible.scope, visible.workflow_id, visible.workspace_parent, id)
            .is_ok()
    );
}

#[test]
fn occupied_feature_directory_is_preserved_and_releases_the_reservation() {
    let f = Loop::new();
    let runtime = f.runtime.clone();
    let parent = f.dir().to_owned();
    f.runtime.live.lock().unwrap().before_feature_creation = Some(Arc::new(move || {
        let path = parent.join(format!("forge-{}-feature", runtime.snapshot().unwrap().id));
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("keep"), "existing").unwrap();
    }));
    let reservation = f.start();
    let path = f.dir().join(format!("forge-{}-feature", reservation.id));
    let failed = f.until(|s| !s.attention.is_empty());
    assert_eq!(failed.status, GroupStatus::Rejected);
    assert!(failed.attention.iter().any(|e| e.contains(path.to_str().unwrap())));
    assert_eq!(std::fs::read(path.join("keep")).unwrap(), b"existing");
    assert!(failed.feature.is_none() && failed.assignments.is_empty());
    f.until(|_| f.runtime.can_quit());
    assert!(f.runtime.prepare_launch(f.request.clone()).is_ok());
}

#[test]
fn stale_branch_lock_rejects_before_checkout_and_releases_the_reservation() {
    let f = Loop::new();
    let repo = std::path::PathBuf::from(&f.request.scope.git.as_ref().unwrap().repository);
    let lock = repo.join(".git/refs/heads/feature/runtime.lock");
    let occupied = lock.clone();
    f.runtime.live.lock().unwrap().before_feature_creation = Some(Arc::new(move || {
        std::fs::create_dir_all(occupied.parent().unwrap()).unwrap();
        std::fs::write(&occupied, b"operator lock").unwrap();
    }));
    let reservation = f.start();
    let failed = f.until(|s| !s.attention.is_empty());
    assert_eq!(failed.status, GroupStatus::Rejected);
    assert!(failed.attention.iter().any(|e| e.contains(lock.to_str().unwrap())));
    assert_eq!(std::fs::read(lock).unwrap(), b"operator lock");
    assert!(failed.feature.is_none() && failed.assignments.is_empty());
    assert!(!f.dir().join(format!("forge-{}-feature", reservation.id)).exists());
    assert!(git(&repo, &["branch", "--list", "feature/runtime"]).is_empty());
    assert_eq!(f.store.get_ticket("RT-1").unwrap().ticket.stage, Stage::Todo);
    f.until(|_| f.runtime.can_quit());
    let mut retry = f.request.clone();
    retry.scope.git.as_mut().unwrap().feature_branch = "feature/retry".into();
    assert!(f.runtime.prepare_launch(retry).is_ok());
}

#[test]
fn moved_source_before_first_workspace_write_rejects_and_releases_the_reservation() {
    let f = Loop::new();
    let repo = std::path::PathBuf::from(&f.request.scope.git.as_ref().unwrap().repository);
    let checkout = repo.clone();
    f.runtime.live.lock().unwrap().before_feature_creation = Some(Arc::new(move || {
        git(
            &checkout,
            &["commit", "--allow-empty", "-qm", "source changed before checkout"],
        );
    }));
    let reservation = f.start();
    let failed = f.until(|s| !s.attention.is_empty());
    assert_eq!(failed.status, GroupStatus::Rejected);
    assert!(failed.feature.is_none() && failed.assignments.is_empty());
    assert_eq!(f.store.get_ticket("RT-1").unwrap().ticket.stage, Stage::Todo);
    assert!(!f.dir().join(format!("forge-{}-feature", reservation.id)).exists());
    assert!(git(&repo, &["branch", "--list", "feature/runtime"]).is_empty());
    f.until(|_| f.runtime.can_quit());
    assert!(f.runtime.prepare_launch(f.request.clone()).is_ok());
}

#[test]
fn reconciliation_retires_only_an_unused_start_or_returns_its_group() {
    let f = Loop::new();
    let id = f.runtime.prepare_launch(f.request.clone()).unwrap().id;
    assert!(f.runtime.reconcile_start(&id).is_none());
    assert!(f.runtime.start(StartGroup { preparation_id: id }).is_err());
    let started = f.start();
    assert_eq!(
        f.runtime.reconcile_start(&started.preparation_id).unwrap().id,
        started.id
    );
}

#[test]
fn feature_branch_path_uses_the_repository_ref_storage_before_reservation() {
    let f = Loop::new();
    let mut request = f.request.clone();
    let selection = request.scope.git.as_mut().unwrap();
    let repo = std::path::PathBuf::from(&selection.repository);
    git(&repo, &["branch", "-M", "main"]);
    selection.feature_branch = "MAIN/topic".into();
    let prepared = f.runtime.prepare_launch(request);
    if repo.join(".git/refs/heads/MAIN").is_file() {
        assert!(prepared.unwrap_err().message.contains("branch path"));
    } else {
        assert!(prepared.is_ok());
    }
    assert!(f.runtime.snapshot().is_none());
    assert!(
        !std::fs::read_dir(f.dir())
            .unwrap()
            .any(|entry| { entry.unwrap().file_name().to_string_lossy().starts_with("forge-") })
    );
}

#[test]
fn managed_namespace_uses_ref_store_casing_even_with_packed_refs() {
    let f = Loop::new();
    let repo = Path::new(&f.request.scope.git.as_ref().unwrap().repository);
    git(repo, &["branch", "Forge"]);
    let aliases = repo.join(".git/refs/heads/forge").is_file();
    for packed in [false, true] {
        if packed {
            git(repo, &["pack-refs", "--all"]);
        }
        assert_eq!(f.runtime.prepare_launch(f.request.clone()).is_err(), aliases);
    }
    git(repo, &["branch", "-D", "Forge"]);
    git(repo, &["branch", "FG-12/Improve"]);
    for packed in [false, true] {
        if packed {
            git(repo, &["pack-refs", "--all"]);
        }
        for branch in ["fg-12", "fg-12/improve", "fg-12/improve/topic"] {
            let mut request = f.request.clone();
            request.scope.git.as_mut().unwrap().feature_branch = branch.into();
            assert_eq!(
                f.runtime.prepare_launch(request).is_err(),
                aliases,
                "{branch} packed={packed}"
            );
        }
    }
    git(repo, &["branch", "forge"]);
    git(repo, &["pack-refs", "--all"]);
    assert!(f.runtime.prepare_launch(f.request.clone()).is_err());
}

#[test]
fn two_groups_in_one_project_take_messages_and_stops_independently() {
    let f = Loop::new();
    let label = f.store.list_labels("RT").unwrap()[0].id.clone();
    let root = f
        .store
        .create_ticket(CreateTicket {
            request_key: "same-project-ticket".into(),
            project_prefix: "RT".into(),
            title: "Second specification".into(),
            stage: Some(Stage::Todo),
            description: None,
            parent_ref: None,
            label_ids: Some(vec![label]),
        })
        .unwrap();
    let mut second = f.request.clone();
    second.scope.parent_ref = root.ticket.reference.clone();
    second.scope.git.as_mut().unwrap().feature_branch = "feature/same-project".into();
    let other_agent = support::wire(&f, &format!("{}:Implement", second.scope.parent_ref));
    let first = f.start();
    let prompt = f.prompt();
    f.emit(ack(&prompt.input, Disposition::Started));
    let prepared = f.runtime.prepare_launch(second).unwrap();
    assert!(prepared.problems.is_empty(), "{:?}", prepared.problems);
    let other = f
        .runtime
        .start(StartGroup {
            preparation_id: prepared.id,
        })
        .unwrap();
    support::prompt(&other_agent);
    let target = |id: &str| GroupTarget {
        group_id: id.to_owned(),
    };
    let assignment = f
        .runtime
        .snapshot_for_group(target(&first.id))
        .unwrap()
        .assignment
        .unwrap();
    f.runtime
        .send_message(SendMessage {
            target: AssignmentTarget {
                group_id: first.id.clone(),
                assignment_id: assignment.id,
            },
            expected_input_revision: assignment.input_revision,
            message: "Only the first group receives this".into(),
        })
        .unwrap();
    assert!(
        other_agent.try_command().is_none(),
        "the other group's agent received input"
    );
    f.runtime.stop_group(target(&first.id)).unwrap();
    f.agent.exit();
    f.until(|_| f.runtime.snapshot_for_group(target(&first.id)).unwrap().status == GroupStatus::Stopped);
    let untouched = f.runtime.snapshot_for_group(target(&other.id)).unwrap();
    assert_eq!(untouched.status, GroupStatus::Running);
    other_agent.exit();
}
