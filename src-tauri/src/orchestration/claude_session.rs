//! One long-lived headless `claude` per assignment, owned until its root exit is observed.
use super::{
    EffectiveProfile, agent_cli,
    claude_code::{ClaudeCode, StreamOutput, spawn_stream_json},
    claude_translation::ClaudeTranslation,
    runtime::LaunchFailure,
    session_protocol::*,
};
use serde_json::Value;
use std::{
    io::Write,
    process::{Child, ChildStdin},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

const STARTUP_DEADLINE: Duration = Duration::from_secs(20);

/// Launches Claude Code sessions with the installation preparation froze.
/// `session` is the ID of a session to reopen; without one a new session starts.
pub(super) trait ClaudeCodeLauncher: Send + Sync {
    fn launch(
        &self,
        executable: &str,
        worktree: &str,
        profile: &EffectiveProfile,
        session: Option<&str>,
        stop: Arc<AtomicBool>,
    ) -> Result<Box<dyn AgentSession>, LaunchFailure>;
}

/// Forge treats the end of a turn as the agent's result, so no agent may leave work running past it (ADR 0007).
pub(super) const LAUNCH_ENVIRONMENT: [(&str, &str); 2] = [
    ("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "1"),
    ("BASH_MAX_TIMEOUT_MS", "2700000"),
];
pub(super) const DISALLOWED_TOOLS: [&str; 3] = ["Monitor", "ScheduleWakeup", "CronCreate"];

/// Every step skips permission prompts; Git observation holds Reviewers read-only (ADR 0013).
pub(super) fn arguments(profile: &EffectiveProfile, session: Option<&str>, env: &[(&str, &str)]) -> Vec<String> {
    let mut args: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--replay-user-messages",
        "--include-partial-messages",
    ]
    .map(Into::into)
    .into();
    if let Some(model) = &profile.model {
        args.extend(["--model".into(), model.clone()]);
    }
    if let Some(effort) = &profile.reasoning {
        args.extend(["--effort".into(), effort.clone()]);
    }
    args.extend(["--disallowedTools".into(), DISALLOWED_TOOLS.join(",")]);
    // Settings-file `env` overrides the process environment; `--settings` outranks all but managed settings.
    let env: serde_json::Map<String, Value> = env.iter().map(|(k, v)| (k.to_string(), Value::from(*v))).collect();
    let mut settings = serde_json::Map::new();
    settings.insert("env".to_string(), Value::Object(env));
    args.extend(["--settings".into(), Value::Object(settings).to_string()]);
    args.extend(["--permission-mode".into(), "bypassPermissions".into()]);
    if let Some(session) = session {
        args.extend(["--resume".into(), session.into()]);
    }
    args
}

impl ClaudeCodeLauncher for ClaudeCode {
    fn launch(
        &self,
        executable: &str,
        worktree: &str,
        profile: &EffectiveProfile,
        session: Option<&str>,
        stop: Arc<AtomicBool>,
    ) -> Result<Box<dyn AgentSession>, LaunchFailure> {
        let data_dir = self
            .data_dir
            .as_deref()
            .map(|dir| {
                dir.to_str()
                    .ok_or_else(|| LaunchFailure::from("The Forge data directory path must be valid UTF-8."))
            })
            .transpose()?;
        let mut env: Vec<(&str, &str)> = LAUNCH_ENVIRONMENT.to_vec();
        let setup = self
            .data_dir
            .as_deref()
            .map(|dir| self.agent_cli.write_setup(dir))
            .transpose()?;
        let operator_env_file = agent_cli::operator_env_file(worktree.as_ref()).unwrap_or_default();
        if let (Some(dir), Some(setup)) = (data_dir, &setup) {
            env.extend([
                ("FORGE_DATA_DIR", dir),
                (agent_cli::CLAUDE_ENV_FILE, setup),
                (agent_cli::OPERATOR_ENV_FILE, &operator_env_file),
            ]);
        }
        let (child, input, output) = spawn_stream_json(
            executable,
            &arguments(profile, session, &env),
            &env,
            worktree,
            &self.agent_cli.search_path(&self.search.desktop_path)?,
        )?;
        Ok(Box::new(ClaudeSession {
            child,
            input,
            output,
            translation: ClaudeTranslation::default(),
            stop,
        }))
    }
}

struct ClaudeSession {
    child: Child,
    input: Option<ChildStdin>,
    output: StreamOutput,
    translation: ClaudeTranslation,
    stop: Arc<AtomicBool>,
}

impl ClaudeSession {
    fn write(&mut self, records: Vec<Value>) -> Result<(), String> {
        for record in records {
            let input = self.input.as_mut().ok_or("Claude Code input is closed.")?;
            if input
                .write_all(format!("{record}\n").as_bytes())
                .and_then(|()| input.flush())
                .is_err()
            {
                self.input.take();
                return Err("Claude Code input failed; delivery is uncertain. Input closed without replay.".into());
            }
        }
        Ok(())
    }

    fn handle(&mut self, line: Result<String, String>) -> Result<(), String> {
        let record: Value =
            serde_json::from_str(&line?).map_err(|_| "Claude Code emitted malformed stream-json output.")?;
        let replies = self.translation.record(&record)?;
        self.write(replies)
    }
}

impl AgentSession for ClaudeSession {
    /// Answers Forge's MCP server handshake while waiting, which Claude Code sends before replying.
    fn initialize(&mut self) -> Result<(), String> {
        let request = self.translation.initialize();
        self.write(vec![request])?;
        let deadline = Instant::now() + STARTUP_DEADLINE;
        while self.translation.initialized.is_none() {
            if self.stop.load(Ordering::SeqCst) {
                return Err("Start canceled during Claude Code startup.".into());
            }
            match self.output.recv_timeout(Duration::from_millis(50)) {
                Ok(line) => self.handle(line)?,
                Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() < deadline => {}
                Err(mpsc::RecvTimeoutError::Timeout) => return Err("Claude Code did not finish starting within the deadline. Run `claude` in this worktree to see why.".into()),
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err("Claude Code exited during startup. Run `claude` in this worktree to see why.".into()),
            }
        }
        self.translation.initialized.clone().unwrap()
    }

    fn send(&mut self, command: SessionCommand) -> Result<(), String> {
        match command {
            SessionCommand::CloseInput => {
                self.input.take();
                Ok(())
            }
            SessionCommand::Kill => self
                .child
                .kill()
                .map_err(|_| "Managed Claude Code root cleanup failed; ownership retained.".into()),
            command => {
                let records = self.translation.command(command)?;
                self.write(records)
            }
        }
    }

    fn poll(&mut self) -> Result<Option<SessionEvent>, String> {
        loop {
            if let Some(event) = self.translation.next_event(false) {
                return Ok(Some(event));
            }
            match self.output.try_recv() {
                Ok(line) => self.handle(line)?,
                Err(mpsc::TryRecvError::Empty) => return Ok(self.translation.next_event(true)),
                // EOF is not root exit; the owned child is observed separately.
                Err(mpsc::TryRecvError::Disconnected) => return Err(OUTPUT_CLOSED.into()),
            }
        }
    }

    fn process_id(&self) -> Option<u32> {
        Some(self.child.id())
    }

    fn root_exited(&mut self) -> Result<bool, String> {
        self.child
            .try_wait()
            .map(|status| status.is_some())
            .map_err(|_| "Managed Claude Code root exit could not be observed.".into())
    }
}

impl Drop for ClaudeSession {
    fn drop(&mut self) {
        // The loop drops a session only after observing exit; never leave a root behind otherwise.
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
