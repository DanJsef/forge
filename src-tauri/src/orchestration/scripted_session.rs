//! Scripted agent runtime speaking only the neutral session protocol, for work-group loop tests.
//! A test registers one `ScriptedWire` per expected launch, then reads the `SessionCommand`s the
//! loop sends and scripts the `SessionEvent`s the agent emits.
use super::{
    EffectiveProfile, NativeTuple,
    execution_choices::ExecutionChoices,
    pi_translation::{PiAgentRuntime, PiPreflight},
    runtime::LaunchFailure,
    runtime_contracts::ConversationBlock,
    session_protocol::*,
};
use serde_json::Value;
use std::{
    sync::{Arc, Mutex, atomic::AtomicBool, mpsc},
    time::Duration,
};

/// What the scripted agent does next, observed by the loop on its following poll.
// Test-only and short-lived; boxing every scripted event buys nothing.
#[allow(clippy::large_enum_variant)]
pub(super) enum Script {
    Event(SessionEvent),
    /// The managed root exits; output may already be closed.
    Exit,
    /// Output closes with this error while the root is still unobserved.
    OutputClosed(String),
    /// Root observation becomes uncertain until `Exit`.
    RootUncertain,
}

/// Longest a test waits for an expected command or notification; only a hang reaches it, so it allows for a loaded machine.
pub(super) const HANG_GUARD: Duration = Duration::from_secs(60);

/// Test side of one scripted session.
pub(super) struct ScriptedWire {
    commands: mpsc::Receiver<SessionCommand>,
    events: mpsc::Sender<Script>,
    /// Report contexts configured on this session, in order.
    pub reports: Arc<Mutex<Vec<Value>>>,
}

impl ScriptedWire {
    /// Next command the loop sent, skipping nothing; panics after the hang guard.
    #[track_caller]
    pub fn command(&self) -> SessionCommand {
        self.commands
            .recv_timeout(HANG_GUARD)
            .expect("scripted session command")
    }
    pub fn try_command(&self) -> Option<SessionCommand> {
        self.commands.try_recv().ok()
    }
    pub fn emit(&self, event: SessionEvent) {
        self.events.send(Script::Event(event)).unwrap();
    }
    pub fn script(&self, script: Script) {
        self.events.send(script).unwrap();
    }
    pub fn exit(&self) {
        let _ = self.events.send(Script::Exit);
    }
}

struct Pending {
    /// `ticket` or `ticket:role`; `None` matches any launch.
    key: Option<String>,
    session: ScriptedSession,
}

/// Scripted agent runtime for both Pi and Claude Code roles: fixed installation, deterministic preflight, scripted launches.
#[derive(Default)]
pub(super) struct ScriptedRuntime {
    pending: Mutex<Vec<Pending>>,
    launches: Mutex<Vec<(String, String)>>,
    sessions: Mutex<Vec<Option<String>>>,
    claude_code_launches: Mutex<Vec<String>>,
    /// How many profiles Start checks resolved; a test holds this to keep them running.
    pub checks: Mutex<usize>,
    /// The process ID sessions launched from now on report.
    pub process: Mutex<Option<u32>>,
    /// A test holds this to keep an installation being saved.
    pub saving: Mutex<()>,
}

impl ScriptedRuntime {
    /// Script the next launch matching `key` (`"RT-2"` or `"RT-2:Implement"`, the step name).
    pub fn wire(&self, key: Option<&str>) -> ScriptedWire {
        let (send, commands) = mpsc::channel();
        let (events, receive) = mpsc::channel();
        let reports = Arc::new(Mutex::new(vec![]));
        let mut pending = self.pending.lock().unwrap();
        let index = pending.len();
        pending.insert(
            index,
            Pending {
                key: key.map(str::to_owned),
                session: ScriptedSession {
                    commands: send,
                    events: receive,
                    reports: reports.clone(),
                    exited: false,
                    uncertain: false,
                    process: None,
                },
            },
        );
        ScriptedWire {
            commands,
            events,
            reports,
        }
    }
    /// `(worktree, role)` of every launch so far.
    pub fn launches(&self) -> Vec<(String, String)> {
        self.launches.lock().unwrap().clone()
    }
    /// The session ID each launch so far was asked to reopen, in the order of `launches`.
    pub fn sessions(&self) -> Vec<Option<String>> {
        self.sessions.lock().unwrap().clone()
    }
    /// Roles launched through Claude Code, in order; they also appear in `launches`.
    pub fn claude_code_launches(&self) -> Vec<String> {
        self.claude_code_launches.lock().unwrap().clone()
    }
}

impl PiPreflight for ScriptedRuntime {
    fn discover(&self) -> Result<NativeTuple, String> {
        Ok(NativeTuple {
            executable: "/scripted/agent".into(),
            runtime: "scripted".into(),
            pi_version: "scripted".into(),
            runtime_version: "scripted".into(),
            path_entries: vec![],
        })
    }
    fn runtime_settings(&self) -> Result<super::NativeRuntimeSettings, String> {
        Err("The scripted runtime has no installation settings.".into())
    }
    fn select_runtime(&self, _: Option<super::NativeInstallation>) -> Result<(), String> {
        drop(self.saving.lock().unwrap());
        Err("The scripted runtime has no installation settings.".into())
    }
    fn resolve_profile(
        &self,
        _: &NativeTuple,
        _: &str,
        effective: &mut EffectiveProfile,
        _: Option<&Arc<AtomicBool>>,
    ) -> Result<(), String> {
        *self.checks.lock().unwrap() += 1;
        effective.supported_reasoning = vec!["off".into(), "low".into(), "high".into()];
        if let Some(reasoning) = &effective.configured.reasoning
            && !effective.supported_reasoning.contains(reasoning)
        {
            return Err(format!("Explicit reasoning '{reasoning}' is unsupported."));
        }
        effective.model = Some("scripted/model".into());
        effective.reasoning = Some(effective.configured.reasoning.clone().unwrap_or_else(|| "low".into()));
        Ok(())
    }
    fn execution_choices(&self, _: Option<String>) -> Result<ExecutionChoices, String> {
        Err("The scripted runtime has no model catalog.".into())
    }
}

impl PiAgentRuntime for ScriptedRuntime {
    fn launch(
        &self,
        _: &NativeTuple,
        worktree: &str,
        _: &str,
        profile: &EffectiveProfile,
        session: Option<&str>,
        _: Arc<AtomicBool>,
    ) -> Result<Box<dyn AgentSession>, LaunchFailure> {
        self.launches
            .lock()
            .unwrap()
            .push((worktree.into(), profile.label.clone()));
        self.sessions.lock().unwrap().push(session.map(Into::into));
        let matches = |key: &str| {
            let mut parts = key.split(':');
            worktree.ends_with(&format!("-{}", parts.next().unwrap()))
                && parts.next().is_none_or(|role| role == profile.label)
        };
        let mut pending = self.pending.lock().unwrap();
        let index = pending
            .iter()
            .position(|p| p.key.as_deref().is_some_and(matches))
            .or_else(|| pending.iter().position(|p| p.key.is_none()))
            .ok_or("No scripted session for this launch.")?;
        let mut session = pending.remove(index).session;
        session.process = *self.process.lock().unwrap();
        Ok(Box::new(session))
    }
}

impl super::claude_session::ClaudeCodeLauncher for ScriptedRuntime {
    fn launch(
        &self,
        _: &str,
        worktree: &str,
        profile: &EffectiveProfile,
        session: Option<&str>,
        stop: Arc<AtomicBool>,
    ) -> Result<Box<dyn AgentSession>, LaunchFailure> {
        self.claude_code_launches.lock().unwrap().push(profile.label.clone());
        PiAgentRuntime::launch(
            self,
            &PiPreflight::discover(self)?,
            worktree,
            "",
            profile,
            session,
            stop,
        )
    }
}

struct ScriptedSession {
    commands: mpsc::Sender<SessionCommand>,
    events: mpsc::Receiver<Script>,
    reports: Arc<Mutex<Vec<Value>>>,
    exited: bool,
    uncertain: bool,
    process: Option<u32>,
}

impl AgentSession for ScriptedSession {
    fn initialize(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn send(&mut self, command: SessionCommand) -> Result<(), String> {
        if let SessionCommand::ConfigureReport(context) = command {
            self.reports.lock().unwrap().push(context);
            return Ok(());
        }
        self.commands.send(command).map_err(|e| e.to_string())
    }
    fn poll(&mut self) -> Result<Option<SessionEvent>, String> {
        match self.events.try_recv() {
            Ok(Script::Event(event)) => Ok(Some(event)),
            Ok(Script::Exit) => {
                self.exited = true;
                self.uncertain = false;
                Ok(None)
            }
            Ok(Script::OutputClosed(error)) => Err(error),
            Ok(Script::RootUncertain) => {
                self.uncertain = true;
                Ok(None)
            }
            Err(_) => Ok(None),
        }
    }
    fn process_id(&self) -> Option<u32> {
        self.process
    }
    fn root_exited(&mut self) -> Result<bool, String> {
        if self.uncertain {
            Err("scripted root observation uncertain".into())
        } else {
            Ok(self.exited)
        }
    }
}

/// Event builders for common agent behaviour.
pub(super) mod events {
    use super::*;

    pub fn ack(request: &str, disposition: Disposition) -> SessionEvent {
        SessionEvent::Acknowledged(Acknowledgement {
            request: request.into(),
            success: Some(true),
            disposition,
            idle: false,
            log: format!("scripted ack {request}"),
        })
    }
    /// Answer a `QueryState` as idle.
    pub fn idle(request: &str) -> SessionEvent {
        let SessionEvent::Acknowledged(mut ack) = ack(request, Disposition::Unsupported) else {
            unreachable!()
        };
        ack.idle = true;
        SessionEvent::Acknowledged(ack)
    }
    /// The agent received this user text.
    pub fn user_input(text: &str) -> SessionEvent {
        SessionEvent::Message(Message {
            phase: MessagePhase::Start,
            role: MessageRole::User,
            content: vec![ConversationBlock::Text { text: text.into() }],
            stop: None,
            prose: None,
            tool: None,
            log: String::new(),
        })
    }
    /// Final assistant prose.
    pub fn assistant(text: &str) -> SessionEvent {
        SessionEvent::Message(Message {
            phase: MessagePhase::End,
            role: MessageRole::Assistant,
            content: vec![ConversationBlock::Text { text: text.into() }],
            stop: None,
            prose: Some(text.into()),
            tool: None,
            log: String::new(),
        })
    }
    pub fn tool(call: &str, name: &str, arguments: Value) -> ToolActivity {
        ToolActivity {
            call: call.into(),
            name: Some(name.into()),
            arguments: Some(arguments),
            log: format!("scripted tool {call}"),
            ..Default::default()
        }
    }
    /// A verified report tool call: start then submission.
    pub fn report(call: &str, payload: Value) -> [SessionEvent; 2] {
        let tool = tool(call, REPORT_TOOL, payload.clone());
        [
            SessionEvent::ToolStarted(tool.clone()),
            SessionEvent::ReportSubmitted { tool, payload },
        ]
    }
}
