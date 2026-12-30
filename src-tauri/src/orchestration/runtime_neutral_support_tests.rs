//! Shared fixture and agent-side helpers for loop tests driven through the neutral session protocol.
//! `Loop` owns a default scripted agent plus preflight and launch hooks; keyed agents come from `wire`. Helpers
//! take `&NeutralFixture`, so they accept a `Loop` too, and speak only `SessionCommand`/`SessionEvent`.
use super::super::pi_translation::{PiAgentRuntime, PiPreflight};
pub(super) use super::super::scripted_session::{Script, ScriptedRuntime, ScriptedWire, events};
pub(super) use super::super::session_protocol::*;
pub(super) use super::neutral::NeutralFixture;
use super::*;
use std::{
    result::Result,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};

pub(super) use events::{ack, assistant, idle, user_input};

type Gate = Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>;

/// Hold the next pass through `gate`; returns `(entered, release)`.
pub(super) fn arm(gate: &Gate) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (entered, enter) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    *gate.lock().unwrap() = Some((entered, resume));
    (enter, release)
}
fn pass(gate: Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>) {
    if let Some((entered, release)) = gate {
        entered.send(()).unwrap();
        release.recv().unwrap();
    }
}

/// Preflight and launch hooks around the scripted runtime.
#[derive(Default)]
pub(super) struct Hooks {
    agents: Arc<ScriptedRuntime>,
    pub preflight_gate: Gate,
    pub launch_gate: Gate,
    pub initialize_gate: Gate,
    /// Fails the next session's startup, as a runtime that no longer has the session to reopen.
    pub initialize_error: Mutex<Option<String>>,
    /// Fails every later profile preflight.
    pub preflight_error: Mutex<Option<String>>,
    /// Installation reported by later discovery.
    pub tuple: Mutex<Option<NativeTuple>>,
    /// Profile preflights opened so far.
    pub preflights: Mutex<usize>,
}

impl PiPreflight for Hooks {
    fn discover(&self) -> Result<NativeTuple, String> {
        pass(self.preflight_gate.lock().unwrap().take());
        match self.tuple.lock().unwrap().clone() {
            Some(tuple) => Ok(tuple),
            None => self.agents.discover(),
        }
    }
    fn runtime_settings(&self) -> Result<NativeRuntimeSettings, String> {
        self.agents.runtime_settings()
    }
    fn select_runtime(&self, _: Option<NativeInstallation>) -> Result<(), String> {
        Ok(())
    }
    fn resolve_profile(
        &self,
        tuple: &NativeTuple,
        repository: &str,
        effective: &mut EffectiveProfile,
        stop: Option<&Arc<AtomicBool>>,
    ) -> Result<(), String> {
        *self.preflights.lock().unwrap() += 1;
        if let Some(error) = self.preflight_error.lock().unwrap().clone() {
            return Err(error);
        }
        self.agents.resolve_profile(tuple, repository, effective, stop)
    }
    fn execution_choices(&self, model: Option<String>) -> Result<execution_choices::ExecutionChoices, String> {
        self.agents.execution_choices(model)
    }
}

impl PiAgentRuntime for Hooks {
    fn launch(
        &self,
        tuple: &NativeTuple,
        worktree: &str,
        group: &str,
        profile: &EffectiveProfile,
        session: Option<&str>,
        stop: Arc<AtomicBool>,
    ) -> Result<Box<dyn AgentSession>, runtime::LaunchFailure> {
        pass(self.launch_gate.lock().unwrap().take());
        let session = self.agents.launch(tuple, worktree, group, profile, session, stop)?;
        Ok(Box::new(Initializing {
            session,
            gate: self.initialize_gate.lock().unwrap().take(),
            error: self.initialize_error.lock().unwrap().take(),
        }))
    }
}

/// Holds worktree validation at the armed initialize gate.
struct Initializing {
    session: Box<dyn AgentSession>,
    gate: Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>,
    error: Option<String>,
}
impl AgentSession for Initializing {
    fn initialize(&mut self) -> Result<(), String> {
        pass(self.gate.take());
        self.error.take().map_or_else(|| self.session.initialize(), Err)
    }
    fn send(&mut self, command: SessionCommand) -> Result<(), String> {
        self.session.send(command)
    }
    fn poll(&mut self) -> Result<Option<SessionEvent>, String> {
        self.session.poll()
    }
    fn root_exited(&mut self) -> Result<bool, String> {
        self.session.root_exited()
    }
}

/// Scripted sessions, except launch failures and real installed-Pi launches for listed tickets.
#[derive(Default)]
pub(super) struct Mixed {
    pub agents: Arc<ScriptedRuntime>,
    /// Launches for these tickets fail with the message.
    pub failures: Mutex<std::collections::BTreeMap<String, String>>,
    /// Installed Pi, its discovered tuple and the tickets it launches.
    pub native: Mutex<Option<(native_process::InstalledPi, NativeTuple, Vec<String>)>>,
    /// Resolve profiles through the Pi fixture preflight (the configured Pi model) instead of the scripted one.
    pub pi_preflight: AtomicBool,
}
impl Mixed {
    pub fn fixture() -> (NeutralFixture, Arc<Self>) {
        let mixed = Arc::new(Self::default());
        (
            NeutralFixture::with_pi_runtime(mixed.agents.clone(), mixed.clone()),
            mixed,
        )
    }
}
impl PiPreflight for Mixed {
    fn pending_cleanup(&self) -> bool {
        self.native
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|(installed, ..)| PiPreflight::pending_cleanup(installed))
    }
    fn has_roots(&self) -> bool {
        self.native
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|(installed, ..)| PiPreflight::has_roots(installed))
    }
    fn discover(&self) -> Result<NativeTuple, String> {
        match self.native.lock().unwrap().as_ref() {
            Some((_, tuple, _)) => Ok(tuple.clone()),
            None => self.agents.discover(),
        }
    }
    fn runtime_settings(&self) -> Result<NativeRuntimeSettings, String> {
        self.agents.runtime_settings()
    }
    fn select_runtime(&self, selected: Option<NativeInstallation>) -> Result<(), String> {
        self.agents.select_runtime(selected)
    }
    fn resolve_profile(
        &self,
        tuple: &NativeTuple,
        repository: &str,
        effective: &mut EffectiveProfile,
        stop: Option<&Arc<AtomicBool>>,
    ) -> Result<(), String> {
        if self.pi_preflight.load(Ordering::SeqCst) {
            return PiPreflight::resolve_profile(
                &native_tests::FixturePi { failure: "" },
                tuple,
                repository,
                effective,
                stop,
            );
        }
        self.agents.resolve_profile(tuple, repository, effective, stop)
    }
    fn execution_choices(&self, model: Option<String>) -> Result<execution_choices::ExecutionChoices, String> {
        self.agents.execution_choices(model)
    }
}
impl PiAgentRuntime for Mixed {
    fn launch(
        &self,
        tuple: &NativeTuple,
        worktree: &str,
        group: &str,
        profile: &EffectiveProfile,
        session: Option<&str>,
        stop: Arc<AtomicBool>,
    ) -> Result<Box<dyn AgentSession>, runtime::LaunchFailure> {
        let ticket = |ticket: &String| worktree.ends_with(&format!("-{ticket}"));
        let failed = self
            .failures
            .lock()
            .unwrap()
            .iter()
            .find(|(t, _)| ticket(t))
            .map(|(_, message)| message.clone());
        if let Some(message) = failed {
            return Err(message.into());
        }
        if let Some((installed, ..)) = self
            .native
            .lock()
            .unwrap()
            .as_ref()
            .filter(|(.., tickets)| tickets.iter().any(ticket))
        {
            return PiAgentRuntime::launch(installed, tuple, worktree, group, profile, session, stop);
        }
        self.agents.launch(tuple, worktree, group, profile, session, stop)
    }
}

/// Neutral loop fixture: one unkeyed scripted agent plus preflight and launch hooks.
pub(super) struct Loop {
    f: NeutralFixture,
    pub hooks: Arc<Hooks>,
    /// Agent for the first launch no keyed wire claims.
    pub agent: ScriptedWire,
}
impl std::ops::Deref for Loop {
    type Target = NeutralFixture;
    fn deref(&self) -> &NeutralFixture {
        &self.f
    }
}
impl std::ops::DerefMut for Loop {
    fn deref_mut(&mut self) -> &mut NeutralFixture {
        &mut self.f
    }
}
impl Loop {
    pub fn new() -> Self {
        Self::with_agent(None)
    }
    /// No launch finds a scripted session, so every launch is a verified no-spawn.
    pub fn unscripted() -> Self {
        // Worktrees end in their ticket reference; no ticket is named "unlaunched".
        Self::with_agent(Some("unlaunched"))
    }
    fn with_agent(key: Option<&str>) -> Self {
        let mut hooks = None;
        let f = NeutralFixture::wrapping(|agents| {
            let built = Arc::new(Hooks {
                agents,
                ..Default::default()
            });
            hooks = Some(built.clone());
            built
        });
        let agent = f.agents.wire(key);
        Self {
            f,
            hooks: hooks.unwrap(),
            agent,
        }
    }
    /// The child RT-2 becomes a labelled standalone root.
    pub fn standalone() -> Self {
        let mut f = Self::new();
        make_standalone(&mut f);
        f
    }
    /// Workspace parent and scratch directory of this fixture, holding `repo` and `store.sqlite`.
    pub fn dir(&self) -> std::path::PathBuf {
        self.request.workspace_parent.clone().into()
    }
    #[track_caller]
    pub fn command(&self) -> SessionCommand {
        self.agent.command()
    }
    /// The default agent's next turn start.
    #[track_caller]
    pub fn prompt(&self) -> Prompt {
        let prompt = prompt(&self.agent);
        assert!(!prompt.steer, "expected a started turn, got steering {prompt:?}");
        prompt
    }
    /// The default agent has received nothing further.
    pub fn quiet(&self) -> bool {
        self.agent.try_command().is_none()
    }
    pub fn emit(&self, event: SessionEvent) {
        self.agent.emit(event);
    }
    pub fn script(&self, script: Script) {
        self.agent.script(script);
    }
    /// Stop the group, let the default agent exit and wait for a terminal group.
    pub fn stop(&self) {
        let group_id = self.runtime.snapshot().unwrap().id;
        self.runtime.stop_group(GroupTarget { group_id }).unwrap();
        self.agent.exit();
        self.until(|s| matches!(s.status, GroupStatus::Stopped | GroupStatus::Completed));
    }
}
impl Drop for Loop {
    fn drop(&mut self) {
        let hints = self.runtime.subscribe();
        self.runtime.begin_shutdown();
        self.agent.exit();
        let deadline = std::time::Instant::now() + super::scripted_session::HANG_GUARD;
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

fn make_standalone(f: &mut NeutralFixture) {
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
}

/// Script the next launch for `key`; a bare ticket key means its implementer.
pub(super) fn wire(f: &NeutralFixture, key: &str) -> ScriptedWire {
    let key = if key.contains(':') {
        key.to_owned()
    } else {
        format!("{key}:implementer")
    };
    f.agents.wire(Some(&key))
}
/// User text the loop delivered to an agent, with the input ID its acknowledgement must echo.
#[derive(Debug, Clone)]
pub(super) struct Prompt {
    pub input: String,
    pub text: String,
    /// Delivered as boundary steering rather than a turn start.
    pub steer: bool,
}

/// Next input: a turn start or a steering message.
#[track_caller]
pub(super) fn prompt(agent: &ScriptedWire) -> Prompt {
    match agent.command() {
        SessionCommand::StartTurn { input, text } => Prompt {
            input,
            text,
            steer: false,
        },
        SessionCommand::Steer { input, text } => Prompt {
            input,
            text,
            steer: true,
        },
        other => panic!("expected agent input, got {other:?}"),
    }
}

/// Reads the loop's `SessionCommand`s and scripts the agent's `SessionEvent`s.
pub(super) trait Agent {
    fn prompt(&self) -> Prompt;
    fn query(&self) -> String;
    /// Answer the next state query as idle.
    fn idle(&self);
    /// Expect disposal: cancel queued input, interrupt, then close input.
    fn dispose(&self);
    fn ack(&self, input: &str, disposition: Disposition);
    fn settled(&self);
    fn user(&self, text: &str);
    fn say(&self, text: &str);
    /// The agent consumes `consumed` and submits a verified report.
    fn report(&self, consumed: &str, payload: Value);
    fn report_start(&self, call: &str, payload: &Value);
    /// A failed report call is an ordinary failed tool, never a submission.
    fn report_end(&self, call: &str, payload: &Value, failed: bool);
    fn tool_start(&self, call: &str, name: &str);
    fn tool_end(&self, call: &str, name: &str, failed: bool);
}

impl Agent for ScriptedWire {
    #[track_caller]
    fn prompt(&self) -> Prompt {
        prompt(self)
    }
    #[track_caller]
    fn query(&self) -> String {
        query(self)
    }
    #[track_caller]
    fn idle(&self) {
        answer_idle(self)
    }
    #[track_caller]
    fn dispose(&self) {
        disposal(self)
    }
    fn ack(&self, input: &str, disposition: Disposition) {
        self.emit(events::ack(input, disposition));
    }
    fn settled(&self) {
        self.emit(settled());
    }
    fn user(&self, text: &str) {
        self.emit(events::user_input(text));
    }
    fn say(&self, text: &str) {
        self.emit(events::assistant(text));
    }
    fn report(&self, consumed: &str, payload: Value) {
        emit_report(self, consumed, payload)
    }
    fn report_start(&self, call: &str, payload: &Value) {
        self.emit(SessionEvent::ToolStarted(events::tool(
            call,
            REPORT_TOOL,
            payload.clone(),
        )));
    }
    fn report_end(&self, call: &str, payload: &Value, failed: bool) {
        let mut tool = events::tool(call, REPORT_TOOL, payload.clone());
        tool.failed = failed;
        self.emit(if failed {
            SessionEvent::ToolEnded(tool)
        } else {
            SessionEvent::ReportSubmitted {
                tool,
                payload: payload.clone(),
            }
        });
    }
    fn tool_start(&self, call: &str, name: &str) {
        self.emit(SessionEvent::ToolStarted(events::tool(call, name, json!({}))));
    }
    fn tool_end(&self, call: &str, name: &str, failed: bool) {
        self.emit(tool_end(call, name, failed));
    }
}

#[track_caller]
pub(super) fn query(agent: &ScriptedWire) -> String {
    match agent.command() {
        SessionCommand::QueryState { request } => request,
        other => panic!("expected a state query, got {other:?}"),
    }
}
/// Answer the next state query as idle.
#[track_caller]
pub(super) fn answer_idle(agent: &ScriptedWire) {
    let request = query(agent);
    agent.emit(idle(&request));
}
/// The pause request: interrupt the turn and cancel queued input.
#[track_caller]
pub(super) fn interrupt_cancelling_queue(agent: &ScriptedWire) -> String {
    match agent.command() {
        SessionCommand::InterruptCancellingQueue { request } => request,
        other => panic!("expected an interrupt cancelling queued input, got {other:?}"),
    }
}
/// The loop disposes of a session: cancel queued input, interrupt, close input.
#[track_caller]
pub(super) fn disposal(agent: &ScriptedWire) {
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
}
/// A refused acknowledgement of `request`.
pub(super) fn refused(request: &str) -> SessionEvent {
    let SessionEvent::Acknowledged(mut ack) = ack(request, Disposition::Unsupported) else {
        unreachable!()
    };
    ack.success = Some(false);
    SessionEvent::Acknowledged(ack)
}
/// A state answer that still has queued input.
pub(super) fn busy(request: &str) -> SessionEvent {
    ack(request, Disposition::Unsupported)
}
pub(super) fn settled() -> SessionEvent {
    SessionEvent::TurnEnded {
        aborted: false,
        reason: None,
    }
}
pub(super) fn assistant_start() -> SessionEvent {
    SessionEvent::Message(Message {
        phase: MessagePhase::Start,
        role: MessageRole::Assistant,
        content: vec![],
        stop: None,
        prose: None,
        tool: None,
        log: String::new(),
    })
}
pub(super) fn text_delta(text: &str) -> SessionEvent {
    SessionEvent::AssistantDelta {
        index: Some(0),
        delta: BlockDelta::Text(Some(text.into())),
    }
}
/// The agent starts an assistant message and streams `text` into its first block.
pub(super) fn assistant_partial(agent: &ScriptedWire, text: &str) {
    agent.emit(assistant_start());
    agent.emit(text_delta(text));
}
fn tool_end(call: &str, name: &str, failed: bool) -> SessionEvent {
    SessionEvent::ToolEnded(ToolActivity {
        call: call.into(),
        name: Some(name.into()),
        failed,
        log: format!("scripted tool {call}"),
        ..Default::default()
    })
}

pub(super) fn started(agent: &ScriptedWire, prompt: &Prompt) {
    agent.emit(ack(&prompt.input, Disposition::Started));
}
/// The turn settles and the agent answers the loop's reconciliation query as idle.
#[track_caller]
pub(super) fn settle(agent: &ScriptedWire) {
    agent.emit(settled());
    answer_idle(agent);
}
pub(super) fn exit(agents: &[&ScriptedWire]) {
    for agent in agents {
        agent.exit();
    }
}
/// Stop the group and let every given agent exit.
pub(super) fn stop(f: &NeutralFixture, agents: &[&ScriptedWire]) {
    let s = f.runtime.snapshot().unwrap();
    f.runtime.stop_group(GroupTarget { group_id: s.id }).unwrap();
    exit(agents);
    f.until(|s| matches!(s.status, GroupStatus::Stopped | GroupStatus::Completed));
}

pub(super) fn child(f: &NeutralFixture, name: &str) -> String {
    f.store
        .create_ticket(CreateTicket {
            request_key: name.into(),
            project_prefix: "RT".into(),
            title: name.into(),
            description: None,
            stage: Some(Stage::Backlog),
            parent_ref: Some("RT-1".into()),
            label_ids: None,
        })
        .unwrap()
        .ticket
        .reference
}
pub(super) fn block(f: &NeutralFixture, blocker: &str, dependent: &str) {
    f.store
        .add_dependency(forge_core::ChangeDependency {
            request_key: None,
            blocker_ref: blocker.into(),
            dependent_ref: dependent.into(),
            expected_blocker_revision: f.store.get_ticket(blocker).unwrap().ticket.revision,
            expected_dependent_revision: f.store.get_ticket(dependent).unwrap().ticket.revision,
        })
        .unwrap();
}
/// The assignment `id`, with up to 50 conversation entries.
pub(super) fn inspect(f: &NeutralFixture, id: &str) -> AssignmentSnapshot {
    let target = AssignmentTarget {
        group_id: f.runtime.snapshot().unwrap().id,
        assignment_id: id.into(),
    };
    f.runtime
        .inspect_assignment(InspectAssignment {
            conversation_only: None,
            target,
            offset: Some(0),
            limit: 50,
        })
        .unwrap()
        .assignment
}
/// The first assignment for `ticket`.
pub(super) fn ticket(f: &NeutralFixture, ticket: &str) -> AssignmentSnapshot {
    let s = f.runtime.snapshot().unwrap();
    inspect(f, &s.assignments.iter().find(|a| a.ticket_ref == ticket).unwrap().id)
}
/// The current assignment's step report: `done`, the default ticket workflow's outcome, and a summary.
pub(super) fn envelope(f: &NeutralFixture) -> Value {
    let a = f.runtime.snapshot().unwrap().assignment.unwrap();
    json!({"assignment_id": a.id, "tool_payload": {"outcome": "done", "summary": "Implemented the ticket."}})
}

/// The agent consumes `consumed_input` and submits a verified report.
pub(super) fn emit_report(agent: &ScriptedWire, consumed_input: &str, payload: Value) {
    static CALL: AtomicU64 = AtomicU64::new(1);
    let call = format!("scripted-report-{}", CALL.fetch_add(1, Ordering::Relaxed));
    agent.emit(events::user_input(consumed_input));
    for event in events::report(&call, payload) {
        agent.emit(event);
    }
}

/// Submits a step report described as `{assignment_id, tool_payload}` for that assignment's current input.
pub(super) fn submit_descriptor(f: &NeutralFixture, agent: &ScriptedWire, descriptor: &Value) {
    let a = inspect(f, descriptor["assignment_id"].as_str().unwrap());
    emit_report(agent, &a.context, descriptor["tool_payload"].clone());
}

/// Start the prompted turn, settle it idle, and wait until the current assignment settles.
pub(super) fn reconcile(f: &NeutralFixture, agent: &ScriptedWire, prompt: &Prompt) -> GroupSnapshot {
    started(agent, prompt);
    settle(agent);
    f.until(|s| s.assignment.as_ref().unwrap().settled)
}
