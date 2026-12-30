//! Command step runs (ADR 0015): `/bin/sh -c` in the step's worktree root, in its own process group, with the
//! environment agents get plus `FORGE_TICKET`. Exit 0 on a worktree passing the Implementer's Git rule routes to
//! the next step; anything else needs attention. Only a bounded tail of the output is kept.
use super::super::git;
use super::*;
use std::{
    io::Read,
    os::unix::process::{CommandExt, ExitStatusExt},
    process::{Child, Command, ExitStatus, Stdio},
    sync::Mutex,
};

/// Bytes of combined output kept; the tail wins.
const OUTPUT_LIMIT: usize = 64 * 1024;
/// Output lines an attention message quotes.
const ATTENTION_LINES: usize = 20;
pub(in crate::orchestration) const OUTPUT_KIND: &str = "command_output";
/// The running command, its output tail, and the thread reading it.
type Spawned = (Child, Arc<Mutex<Vec<u8>>>, thread::JoinHandle<()>);
const POLL: Duration = Duration::from_millis(20);

struct CommandRun {
    command: String,
    ticket: String,
    step: String,
}

/// Why Forge ended a running command.
#[derive(Clone, Copy, PartialEq, Eq)]
enum EndedBy {
    Stop,
    Pause,
}

/// Adds the assignment of a command step's run; its context is the command line.
pub(super) fn add_command_run(
    state: &mut runtime::Group,
    part: Part,
    ticket_ref: &str,
    step: &WorkflowStep,
) -> (String, Arc<AtomicBool>, workspaces::Workspace) {
    let id = identity();
    let stop = Arc::new(AtomicBool::new(false));
    let group = &mut state.snapshot;
    let instance = group.instance_mut(part, ticket_ref);
    instance.run_id = Some(id.clone());
    let workspace = instance.workspace.clone();
    let run = StepRun {
        part,
        step: step.name.clone(),
        role: StepRole::Command,
        target: None,
        run: instance.runs.get(&step.name).copied().unwrap_or(1),
        merger: false,
        replaced: false,
    };
    let command = step.command.clone().unwrap_or_default();
    let mut assignment = step_assignment(&id, ticket_ref, run, &workspace, &Err(String::new()), &command);
    assignment.pause_unavailable =
        Some("A command step cannot pause on its own; pause or stop the group to end it.".into());
    assignment.command = Some(command);
    group.add_assignment(assignment);
    state.assignment_stops.insert(id.clone(), stop.clone());
    (id, stop, (&workspace).into())
}

/// Signals the command's process group; signal 0 only checks whether any member is still alive.
fn signal_group(pid: u32, signal: i32) -> bool {
    // SAFETY: the child leads its own process group; a negative pid signals only that group.
    unsafe { libc::kill(-(pid as i32), signal) == 0 }
}

fn describe(status: ExitStatus) -> String {
    match (status.code(), status.signal()) {
        (Some(code), _) => format!("exited with status {code}"),
        (_, Some(signal)) => format!("was ended by signal {signal}"),
        _ => "ended".into(),
    }
}

fn tail_lines(output: &str) -> String {
    let lines: Vec<_> = output.lines().collect();
    lines[lines.len().saturating_sub(ATTENTION_LINES)..].join("\n")
}

/// Starts the command with the environment agents get and collects a bounded tail of its combined output.
fn spawn_command(
    run: &CommandRun,
    workspace: &workspaces::Workspace,
    search_path: &std::ffi::OsStr,
) -> std::io::Result<Spawned> {
    let (mut reader, writer) = std::io::pipe()?;
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", &run.command])
        .current_dir(&workspace.path)
        .env("FORGE_TICKET", &run.ticket)
        .stdin(Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer)
        .process_group(0);
    super::super::claude_code::agent_environment(&mut command, search_path);
    // `command` holds the write ends; dropping it lets the reader see EOF once the command's processes close theirs.
    let child = command.spawn()?;
    drop(command);
    let output = Arc::new(Mutex::new(Vec::<u8>::new()));
    let collected = output.clone();
    // Never joined: a descendant left running may hold the pipe open past the command's exit.
    let reader = thread::spawn(move || {
        let mut chunk = [0; 8192];
        while let Ok(read @ 1..) = reader.read(&mut chunk) {
            let mut output = collected.lock().unwrap();
            output.extend_from_slice(&chunk[..read]);
            let excess = output.len().saturating_sub(OUTPUT_LIMIT);
            output.drain(..excess);
        }
    });
    Ok((child, output, reader))
}

/// The worktree's observation after a successful exit, or why it fails the Implementer's Git rule.
fn git_rule(
    repository: &workspaces::Repository,
    workspace: &workspaces::Workspace,
) -> Result<ObservedCandidate, String> {
    repository.observe_step(workspace, false).map_err(|e| {
        let status =
            git::read(&workspace.path, &["status", "--porcelain=v1", "--untracked-files=all"]).unwrap_or_default();
        let head = git::read(&workspace.path, &["rev-parse", "HEAD"]).unwrap_or_default();
        format!(
            "the command broke the Git rule: {e}\n{status}\nHEAD: {head}, started from {}",
            workspace.commit
        )
    })
}

impl Orchestration {
    /// Runs one command step run to its exit, then settles it, unless its group's pause ended it. Never holds the
    /// live lock or Git-effects lock while the command runs.
    pub(in crate::orchestration) fn run_command(
        &self,
        id: &str,
        stop: Arc<AtomicBool>,
        repository: &workspaces::Repository,
        workspace: workspaces::Workspace,
    ) {
        if stop.load(Ordering::SeqCst) || self.is_pausing() {
            self.end_for_pause(id, RootState::NoSpawn);
            return;
        }
        let run = self.read_assignment(id, |a| CommandRun {
            command: a.command.clone().unwrap(),
            ticket: a.ticket_ref.clone(),
            step: a.step.as_ref().unwrap().step.clone(),
        });
        let spawned = self
            .agent_cli
            .search_path(&self.desktop_path)
            .and_then(|path| spawn_command(&run, &workspace, &path).map_err(|e| e.to_string()));
        let (child, output, reader) = match spawned {
            Ok(spawned) => spawned,
            Err(e) => {
                return self.launch_failed(
                    id,
                    format!("{} · {}: the command could not start: {e}", run.ticket, run.step),
                );
            }
        };
        let (status, ended, output) = self.wait_command(id, child, &stop, &output, reader);
        #[cfg(test)]
        {
            let probe = self.live.lock().unwrap().command_exited.take();
            if let Some(probe) = probe {
                probe();
            }
        }
        if ended == Some(EndedBy::Pause) {
            // A stop since then ends the group instead.
            self.end_for_pause(id, RootState::Exited);
            return;
        }
        if ended.is_some()
            || matches!(
                self.read_group(|g| g.status.clone()),
                GroupStatus::Stopping | GroupStatus::Stopped | GroupStatus::Rejected
            )
        {
            return;
        }
        let observed = match status {
            Err(e) => Err(format!("the command could not be observed: {e}")),
            Ok(status) if !status.success() => Err(format!("the command {}", describe(status))),
            Ok(_) => git_rule(repository, &workspace),
        };
        match observed {
            Ok(observed) => self.settle_command_succeeded(id, &run.ticket, observed),
            Err(failure) => {
                self.update(|s| s.assignment_mut(id).command_end = Some(CommandEnd::Error));
                let tail = tail_lines(&output);
                let message = format!("{} · {}: {failure}\nLast output:\n{tail}", run.ticket, run.step);
                self.attention_for(id, message)
            }
        }
    }

    /// Shows the output while the command runs, kills its process group on stop or when the work group pauses, and
    /// records its exit and survivors. Returns the exit, what ended the command if Forge did, and the final output.
    fn wait_command(
        &self,
        id: &str,
        mut child: Child,
        stop: &AtomicBool,
        output: &Mutex<Vec<u8>>,
        reader: thread::JoinHandle<()>,
    ) -> (std::io::Result<ExitStatus>, Option<EndedBy>, String) {
        let process = super::super::process::Process::running(child.id());
        let entry = {
            let mut state = self.live.lock().unwrap();
            let group = &mut state.group_mut(self.worker_id()).snapshot;
            if group.status == GroupStatus::Starting {
                group.status = GroupStatus::Running;
            }
            let a = group.assignment_mut(id);
            a.root = RootState::Owned;
            a.process = process;
            a.activity = "running command".into();
            let entry = a.push_conversation(OUTPUT_KIND, String::new());
            state.changed(self.worker_id());
            entry
        };
        let text = || String::from_utf8_lossy(&output.lock().unwrap()).into_owned();
        let mut shown = String::new();
        let mut refresh = |text: String| {
            if text != shown {
                shown = text.clone();
                self.update(|s| s.assignment_mut(id).conversation[entry].text = text);
            }
        };
        let mut ended = None;
        let status = loop {
            if ended.is_none() {
                ended = if stop.load(Ordering::SeqCst) {
                    Some(EndedBy::Stop)
                } else {
                    self.is_pausing().then_some(EndedBy::Pause)
                };
                if ended.is_some() {
                    signal_group(child.id(), libc::SIGKILL);
                }
            }
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) => thread::sleep(POLL),
                Err(e) => break Err(e),
            }
            refresh(text());
        };
        // It finished before the pause could end it, so its result stands.
        if ended == Some(EndedBy::Pause) && status.as_ref().is_ok_and(ExitStatus::success) {
            ended = None;
        }
        // Output written just before exit may still be in the pipe; a survivor holding it open bounds the wait.
        let deadline = std::time::Instant::now() + POLL * 50;
        // Killed processes may take a moment to go.
        while (!reader.is_finished() || ended.is_some() && signal_group(child.id(), 0))
            && std::time::Instant::now() < deadline
        {
            thread::sleep(POLL);
        }
        let final_output = text();
        refresh(final_output.clone());
        let survivors = signal_group(child.id(), 0);
        self.update(|s| {
            let a = s.assignment_mut(id);
            a.root = RootState::Exited;
            a.activity = "command exited".into();
            a.command_end = Some(match &status {
                Ok(status) if status.success() => CommandEnd::Success,
                _ if ended.is_some() => CommandEnd::Stopped,
                _ => CommandEnd::Error,
            });
            if survivors {
                a.warnings
                    .push("The command exited; processes it started are still running.".into());
            }
        });
        (status, ended, final_output)
    }

    /// Settles a successful run and routes it, forwarding the summary it received.
    fn settle_command_succeeded(&self, id: &str, ticket: &str, observed: ObservedCandidate) {
        let mut state = self.live.lock().unwrap();
        let group = &mut state.group_mut(self.worker_id()).snapshot;
        group.retain_writer_head(id, &observed);
        let a = group.assignment_mut(id);
        a.settled = true;
        a.input = InputState::Accounted;
        a.result = Some(AssignmentResult {
            final_prose: None,
            observed_git: Some(observed),
            problems: vec![],
            missing_report: false,
            candidate_ready: true,
        });
        let part = a.step.as_ref().unwrap().part;
        let summary = group
            .instance(part, ticket)
            .and_then(|w| w.summary.clone())
            .unwrap_or_default();
        group.route_step(id, forge_core::COMMAND_SUCCEEDED, summary);
        state.changed(self.worker_id());
    }
}
