use std::{
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, ExitStatus, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};

use super::installations::{
    CandidatePairs, InstallationSearch, NativeInstallation, NativeRuntimeSettings, executable_file,
};
use super::native::{Inspection, NativePi, NativeSession, NativeTuple};
use forge_core::AgentSelection;
use serde_json::{Value, json};

type Result<T> = std::result::Result<T, String>;
pub(super) const DEADLINE: Duration = Duration::from_secs(20);
const MAX_RECORD: usize = 16 * 1024 * 1024;
const PIPE_RECORDS: usize = 16;
static NEXT: AtomicU64 = AtomicU64::new(1);
// The desktop retains this direct-root owner through can_quit; no detached reaper or descendant registry.
pub(super) struct InstalledPi {
    search: InstallationSearch,
    data_dir: Option<PathBuf>,
    agent_cli: super::agent_cli::AgentCli,
    roots: Arc<Mutex<Roots>>,
    root_factory: Box<dyn Fn(Child) -> Box<dyn ManagedRoot> + Send + Sync>,
}
impl Default for InstalledPi {
    fn default() -> Self {
        Self {
            search: InstallationSearch::default(),
            data_dir: None,
            agent_cli: Default::default(),
            roots: Arc::default(),
            root_factory: Box::new(|child| Box::new(child)),
        }
    }
}
// Direct-root operations are nonblocking; an unavailable observation must return, not wait.
pub(super) trait ManagedRoot: Send {
    fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>>;
    fn kill(&mut self) -> std::io::Result<()>;
}
impl ManagedRoot for Child {
    fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
        Child::try_wait(self)
    }
    fn kill(&mut self) -> std::io::Result<()> {
        Child::kill(self)
    }
}
#[derive(Default)]
struct Roots {
    /// The work group of each active root; `None` for probes outside any group.
    active: Vec<Option<String>>,
    pending: Vec<PendingRoot>,
}
impl Roots {
    fn release(&mut self, group: &Option<String>) {
        let index = self.active.iter().position(|g| g == group).unwrap();
        self.active.swap_remove(index);
    }
    /// Only an exiting root outside any group blocks new launches; a group's never blocks another's.
    fn probe_blocked(&self) -> bool {
        self.pending.iter().any(|r| r.group.is_none())
    }
}
struct PendingRoot {
    group: Option<String>,
    exit_observed: Arc<AtomicBool>,
    child: Box<dyn ManagedRoot>,
    extension: Option<PathBuf>,
}
impl PendingRoot {
    fn observed_exit(&mut self) -> bool {
        if matches!(self.child.try_wait(), Ok(Some(_))) {
            self.exit_observed.store(true, Ordering::SeqCst);
            if let Some(path) = &self.extension {
                let _ = fs::remove_file(path);
            }
            true
        } else {
            false
        }
    }
}
pub(super) struct StartupRoot {
    roots: Arc<Mutex<Roots>>,
    exit_observed: Arc<AtomicBool>,
}
impl StartupRoot {
    pub(super) fn exited(&self) -> bool {
        self.roots
            .lock()
            .unwrap()
            .pending
            .retain_mut(|root| !root.observed_exit());
        self.exit_observed.load(Ordering::SeqCst)
    }
}
pub(super) struct ProbeError {
    pub message: String,
    pub spawned: bool,
    pub startup_root: Option<StartupRoot>,
}
/// How a Pi probe session is launched.
#[derive(Default)]
pub(super) struct ProbeOptions {
    pub stop: Option<Arc<AtomicBool>>,
    pub independent_assignment: bool,
    pub global_configuration: bool,
    /// The work group whose assignment owns this root.
    pub group: Option<String>,
    /// The Pi session to reopen.
    pub session: Option<String>,
}
impl InstalledPi {
    pub(super) fn with_settings(path: PathBuf, desktop_path: std::ffi::OsString) -> Self {
        let mut pi = Self::default();
        pi.search.settings_path = Some(path);
        pi.search.desktop_path = desktop_path;
        pi
    }

    pub(super) fn with_data_dir(mut self, data_dir: Option<PathBuf>) -> Self {
        self.data_dir = data_dir;
        self
    }

    #[cfg(test)]
    pub(super) fn with_environment(
        settings_path: Option<PathBuf>,
        desktop_path: std::ffi::OsString,
        common_bins: Vec<PathBuf>,
        nvm_root: Option<PathBuf>,
    ) -> Self {
        Self {
            search: InstallationSearch {
                settings_path,
                desktop_path,
                common_bins,
                nvm_root,
            },
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(super) fn with_root_factory(factory: impl Fn(Child) -> Box<dyn ManagedRoot> + Send + Sync + 'static) -> Self {
        Self {
            root_factory: Box::new(factory),
            ..Self::default()
        }
    }
    fn observe_cleanup(&self) -> std::sync::MutexGuard<'_, Roots> {
        let mut roots = self.roots.lock().unwrap();
        roots.pending.retain_mut(|root| !root.observed_exit());
        roots
    }
    fn spawn(
        &self,
        mut command: Command,
        extension: Option<PathBuf>,
        independent_assignment: bool,
        group: Option<&str>,
    ) -> Result<Probe> {
        let group = group.map(str::to_owned);
        {
            let mut roots = self.observe_cleanup();
            if !independent_assignment && roots.probe_blocked() {
                return Err("Managed native root cleanup is still unconfirmed; no new process was launched.".into());
            }
            // A runtime-assigned independent worktree is not blocked by another assignment's pending root.
            // Reserve before spawn so even standalone inspection cannot race normal quit.
            roots.active.push(group.clone());
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| {
                self.roots.lock().unwrap().release(&group);
                "Pi/Node could not start. Check executable permissions and the desktop runtime PATH.".to_owned()
            })?;
        let input = child.stdin.take();
        let output = read_pipe(child.stdout.take().unwrap(), true);
        let errors = read_pipe(child.stderr.take().unwrap(), false);
        let process_id = child.id();
        let child = (self.root_factory)(child);
        Ok(Probe {
            process_id,
            exit_observed: Arc::new(AtomicBool::new(false)),
            child: Some(child),
            roots: self.roots.clone(),
            group,
            input,
            output,
            errors,
            extension,
            next: 0,
            inspection: None,
            stop: None,
        })
    }
}

// Both pipes are drained immediately; bounds apply before JSON decoding or desktop display.
fn read_pipe(reader: impl Read + Send + 'static, rpc_output: bool) -> Receiver<Result<String>> {
    let (send, receive) = mpsc::sync_channel(PIPE_RECORDS);
    thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        loop {
            let mut record = Vec::new();
            let read = reader
                .by_ref()
                .take((MAX_RECORD + 1) as u64)
                .read_until(b'\n', &mut record);
            let value = match read {
                Ok(0) => break,
                Ok(_) if record.len() > MAX_RECORD => {
                    let compacted = rpc_output
                        .then(|| super::native_output::compact_agent_end(record, &mut reader))
                        .flatten();
                    compacted.ok_or_else(|| {
                        "A result was too large: Pi sent more than 16 MiB at once, and Forge cannot read past it."
                            .into()
                    })
                }
                Ok(_) => {
                    String::from_utf8(record).map_err(|_| "Pi emitted invalid UTF-8. Check RPC compatibility.".into())
                }
                Err(_) => Err("Pi output could not be read. Check native runtime compatibility.".into()),
            };
            let failed = value.is_err();
            if send.send(value).is_err() {
                break;
            }
            if failed {
                // Closing the pipe early makes Pi report a broken pipe, which would hide this reason.
                let _ = std::io::copy(&mut reader, &mut std::io::sink());
                break;
            }
        }
    });
    receive
}

pub(super) struct Probe {
    pub(super) process_id: u32,
    exit_observed: Arc<AtomicBool>,
    child: Option<Box<dyn ManagedRoot>>,
    roots: Arc<Mutex<Roots>>,
    group: Option<String>,
    pub(super) input: Option<ChildStdin>,
    pub(super) output: Receiver<Result<String>>,
    errors: Receiver<Result<String>>,
    pub(super) extension: Option<PathBuf>,
    next: u64,
    inspection: Option<Inspection>,
    pub(super) stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

impl Probe {
    pub(super) fn root_exited(&mut self) -> Result<bool> {
        self.child
            .as_mut()
            .unwrap()
            .try_wait()
            .map(|s| s.is_some())
            .map_err(|_| "Managed Pi root exit could not be observed.".into())
    }
    pub(super) fn kill(&mut self) -> Result<()> {
        self.child
            .as_mut()
            .unwrap()
            .kill()
            .map_err(|_| "Managed Pi root cleanup failed; ownership retained.".into())
    }

    pub(super) fn write_record(&mut self, command: &Value) -> Result<()> {
        let input = self.input.as_mut().ok_or("Pi RPC input is closed.")?;
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            // SAFETY: input owns the live fd; only its owner changes pipe flags.
            unsafe {
                let flags = libc::fcntl(input.as_raw_fd(), libc::F_GETFL);
                if flags < 0 || libc::fcntl(input.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) < 0 {
                    return Err("Cannot make Pi input bounded; delivery not attempted.".into());
                }
            }
        }
        #[cfg(not(unix))]
        return Err("Bounded Pi pipe writes require the qualified Unix host.".into());
        let bytes = format!("{command}\n").into_bytes();
        let mut remaining = bytes.as_slice();
        let until = Instant::now() + Duration::from_millis(100);
        while !remaining.is_empty() && Instant::now() < until {
            match input.write(remaining) {
                Ok(0) => break,
                Ok(n) => remaining = &remaining[n..],
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < until => {
                    thread::sleep(Duration::from_millis(2))
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        if !remaining.is_empty() {
            // A partial JSONL frame cannot safely be followed by another command.
            self.input.take();
            return Err(
                "Pi input failed or exceeded its write deadline; delivery is uncertain. Input closed without replay."
                    .into(),
            );
        }
        Ok(())
    }

    pub(super) fn diagnostics(&self) -> Result<()> {
        // Never relay arbitrary native diagnostics: they can contain provider headers or secrets.
        let mut reported = false;
        let mut trust_write_blocked = false;
        let mut report_capability_required = false;
        // A producer can refill the bounded channel while we drain it; yield after one batch.
        for line in self.errors.try_iter().take(PIPE_RECORDS) {
            reported = true;
            report_capability_required |= line
                .as_ref()
                .is_ok_and(|line| line.contains("FORGE_REPORT_CAPABILITY_REQUIRED"));
            trust_write_blocked |= line
                .as_ref()
                .is_ok_and(|line| line.contains("FORGE_PREFLIGHT_TRUST_WRITE_BLOCKED"));
        }
        if trust_write_blocked {
            return Err("A native project_trust hook attempted to remember its decision. Forge blocked the write before it happened. Configure the hook for remember:false and manage saved trust separately in native Pi, then retry.".into());
        }
        if report_capability_required {
            return Err("Installed Pi lacks required Forge report-tool registration/inventory APIs. Native registerTool, getAllTools with provenance, getActiveTools and setActiveTools are required; no terminal-JSON or result-file fallback is available.".into());
        }
        if reported {
            Err("Native Pi reported startup/authentication/trust/resource diagnostics. Inspect and resolve them by running Pi in this directory, then retry; Forge will not accept silently omitted resources.".into())
        } else {
            Ok(())
        }
    }

    fn wait_exit(&mut self) -> Result<()> {
        self.input.take();
        let until = Instant::now() + DEADLINE;
        loop {
            if self.stop.as_ref().is_some_and(|s| s.load(Ordering::SeqCst)) {
                return Err("Native inspection canceled; managed probe cleanup required.".into());
            }
            match self.child.as_mut().unwrap().try_wait() {
                Ok(Some(status)) => return if status.success() {
                    match self.errors.recv_timeout(Duration::from_secs(1)) {
                        Err(mpsc::RecvTimeoutError::Disconnected) => Ok(()),
                        _ => Err("Native Pi reported diagnostics or retained its diagnostic pipe after exit. Resolve native startup/resource/shutdown compatibility before retrying.".into()),
                    }
                } else { Err("Native Pi exited unsuccessfully. Check native authentication, resources and runtime compatibility in this directory.".into()) },
                Ok(None) if Instant::now() < until => thread::sleep(Duration::from_millis(10)),
                _ => return Err("Pi did not exit within the preflight deadline. Resolve native extension shutdown compatibility before retrying.".into()),
            }
        }
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        self.input.take();
        let mut root = PendingRoot {
            group: self.group.clone(),
            exit_observed: self.exit_observed.clone(),
            child: self.child.take().unwrap(),
            extension: self.extension.take(),
        };
        if !root.observed_exit() {
            // One safely targeted attempt; ongoing observation belongs to the retained owner.
            let _ = root.child.kill();
            let mut roots = self.roots.lock().unwrap();
            if !root.observed_exit() {
                roots.pending.push(root);
            }
            roots.release(&self.group);
        } else {
            self.roots.lock().unwrap().release(&self.group);
        }
    }
}

impl NativePi for InstalledPi {
    fn pending_cleanup(&self) -> bool {
        self.observe_cleanup().probe_blocked()
    }
    fn has_roots(&self) -> bool {
        let roots = self.observe_cleanup();
        !roots.active.is_empty() || !roots.pending.is_empty()
    }
    fn group_has_roots(&self, group: &str) -> bool {
        let roots = self.observe_cleanup();
        let ours = |g: &Option<String>| g.as_deref() == Some(group);
        roots.active.iter().any(ours) || roots.pending.iter().any(|root| ours(&root.group))
    }
    fn runtime_settings(&self) -> Result<NativeRuntimeSettings> {
        let mut settings = NativeRuntimeSettings {
            selected: None,
            selection_error: None,
            detected: vec![],
            problems: vec![],
        };
        match self.search.selected() {
            Ok(selected) => settings.selected = selected,
            Err(error) => settings.selection_error = Some(error),
        }
        let mut candidates = self.search.candidates();
        for pair in self
            .search
            .path_installation()
            .into_iter()
            .chain(settings.selected.clone())
        {
            candidates.insert(
                0,
                CandidatePairs {
                    preferred: Some(pair),
                    alternatives: vec![],
                },
            );
        }
        for result in self.inspect_candidates(candidates) {
            match result {
                Ok((pair, _)) => settings.detected.push(pair),
                Err(error) => {
                    if !settings.problems.contains(&error) {
                        settings.problems.push(error);
                    }
                }
            }
        }
        Ok(settings)
    }

    fn select_runtime(&self, selected: Option<NativeInstallation>) -> Result<()> {
        if let Some(pair) = &selected {
            self.inspect_installation(pair)?;
        }
        self.search.save(selected.as_ref())
    }

    fn discover(&self) -> Result<NativeTuple> {
        if let Some(pair) = self.search.selected()? {
            return self.inspect_installation(&pair).map_err(|error| {
                format!("The saved native runtime is unavailable: {error} No automatic fallback was used.")
            });
        }
        if let Some(pair) = self.search.path_installation() {
            return self.inspect_installation(&pair).map_err(|error| format!("The desktop PATH Pi/Node pair is unusable: {error} Select an installation in Agent runtimes → Native runtime; no automatic fallback was used."));
        }
        let mut valid: Vec<_> = self
            .inspect_candidates(self.search.candidates())
            .into_iter()
            .filter_map(|result| result.ok().map(|(_, tuple)| tuple))
            .collect();
        match valid.len() {
            1 => Ok(valid.remove(0)),
            0 => Err("No compatible Pi/Node installation found on the desktop PATH or in common install locations. Open Agent runtimes → Native runtime to inspect installations or configure executable paths.".into()),
            _ => Err("Multiple compatible Pi/Node installations found. Select one in Agent runtimes → Native runtime; Forge will not choose the newest automatically.".into()),
        }
    }

    fn open_global(&self, tuple: &NativeTuple) -> Result<Box<dyn NativeSession>> {
        let directory = std::env::temp_dir();
        let directory = directory.to_str().ok_or("The native catalog directory is not UTF-8.")?;
        let profile = AgentSelection {
            runtime: Default::default(),
            model: None,
            reasoning: None,
        };
        Ok(Box::new(
            self.open_probe(
                tuple,
                directory,
                &profile,
                ProbeOptions {
                    global_configuration: true,
                    ..Default::default()
                },
            )
            .map_err(|error| error.message)?,
        ))
    }

    fn open(&self, tuple: &NativeTuple, repository: &str, profile: &AgentSelection) -> Result<Box<dyn NativeSession>> {
        Ok(Box::new(
            self.open_probe(tuple, repository, profile, ProbeOptions::default())
                .map_err(|error| error.message)?,
        ))
    }
}
impl InstalledPi {
    fn inspect_candidates(&self, candidates: Vec<CandidatePairs>) -> Vec<Result<(NativeInstallation, NativeTuple)>> {
        let inspect = |pair: NativeInstallation| {
            self.inspect_installation(&pair)
                .map_err(|error| format!("{}: {error}", pair.executable))
                .map(|tuple| (pair, tuple))
        };
        let mut inspected = vec![];
        for group in candidates {
            if let Some(preferred) = group.preferred {
                let result = inspect(preferred);
                let compatible = result.is_ok();
                inspected.push(result);
                if compatible {
                    continue;
                }
            }
            // Preference only wins when compatible; all other valid pairings remain visible as choices.
            inspected.extend(group.alternatives.into_iter().map(inspect));
        }
        let mut identities = std::collections::BTreeSet::new();
        inspected.retain(|result| match result {
            Ok((_, tuple)) => identities.insert((tuple.executable.clone(), tuple.runtime.clone())),
            Err(_) => true,
        });
        inspected
    }

    fn inspect_installation(&self, pair: &NativeInstallation) -> Result<NativeTuple> {
        for (name, path) in [("Pi", &pair.executable), ("Node", &pair.runtime)] {
            if !executable_file(Path::new(path)) {
                return Err(format!(
                    "{name} must be an absolute path to an executable file. Update Agent runtimes → Native runtime."
                ));
            }
        }
        let pi = fs::canonicalize(&pair.executable).map_err(|_| "Pi executable could not be resolved.")?;
        let node = fs::canonicalize(&pair.runtime).map_err(|_| "Node executable could not be resolved.")?;
        let mut command = Command::new(&node);
        command.arg("--version");
        let mut runtime = self.spawn(command, None, false, None)?;
        let runtime_version = runtime
            .output
            .recv_timeout(DEADLINE)
            .map_err(|_| "Node did not report its version within the deadline.")??
            .trim()
            .to_owned();
        runtime.wait_exit()?;
        let mut command = Command::new(&node);
        // Read metadata and runtime requirements without executing any installed Pi code.
        command
            .args(["-e", include_str!("pi-startup-check.mjs")])
            .arg(&pi)
            .arg("--metadata");
        let mut version = self.spawn(command, None, false, None)?;
        let report = version
            .output
            .recv_timeout(DEADLINE)
            .map_err(|_| "Native package metadata inspection timed out; the Pi CLI was not launched.")??;
        version.wait_exit()?;
        let report: Value = serde_json::from_str(&report)
            .map_err(|_| "Native package metadata inspection returned an invalid report.")?;
        let problems: Vec<String> = serde_json::from_value(report["problems"].clone())
            .map_err(|_| "Native package metadata inspection returned invalid problems.")?;
        if !problems.is_empty() {
            return Err(problems.join("; "));
        }
        let pi_version = report["pi_version"]
            .as_str()
            .filter(|v| !v.trim().is_empty())
            .ok_or("Native package metadata did not report its version identity.")?
            .to_owned();
        if !runtime_version.starts_with('v') {
            return Err("The discovered Pi/Node tuple returned an unsupported version response. Check native installation and runtime compatibility.".into());
        }
        let desktop_bins = self.search.desktop_bins();
        let resolves = |name: &str, expected: &Path| {
            super::installations::find(&desktop_bins, name)
                .and_then(|found| fs::canonicalize(found).ok())
                .is_some_and(|found| found == expected)
        };
        let mut prepend = vec![];
        if !resolves("node", &node) {
            prepend.extend([Path::new(&pair.runtime).parent(), node.parent()].into_iter().flatten());
        }
        if !resolves("pi", &pi) {
            prepend.extend(Path::new(&pair.executable).parent());
        }
        let mut path_entries = vec![];
        for dir in prepend.into_iter().map(Path::to_path_buf).chain(desktop_bins) {
            let dir = dir
                .to_str()
                .ok_or("Native runtime PATH must be valid UTF-8.")?
                .to_owned();
            if !path_entries.contains(&dir) {
                path_entries.push(dir);
            }
        }
        std::env::join_paths(&path_entries).map_err(
            |_| "Native executable directories cannot be represented in PATH. Choose paths without the PATH separator.",
        )?;
        Ok(NativeTuple {
            executable: pi.to_str().ok_or("Pi executable path must be valid UTF-8.")?.into(),
            runtime: node.to_str().ok_or("Node executable path must be valid UTF-8.")?.into(),
            pi_version,
            runtime_version,
            path_entries,
        })
    }

    #[expect(clippy::too_many_lines)]
    pub(super) fn open_probe(
        &self,
        tuple: &NativeTuple,
        repository: &str,
        profile: &AgentSelection,
        options: ProbeOptions,
    ) -> std::result::Result<Probe, ProbeError> {
        let ProbeOptions {
            stop,
            independent_assignment,
            global_configuration,
            group,
            session,
        } = options;
        // Added at launch: the frozen tuple outlives this app's location when a saved group resumes.
        let runtime_path = std::env::join_paths(&tuple.path_entries)
            .map_err(|_| "The prepared native runtime PATH is invalid. Prepare again.".to_owned())
            .and_then(|path| self.agent_cli.search_path(&path))
            .map_err(|message| ProbeError {
                message,
                spawned: false,
                startup_root: None,
            })?;
        let mut guard = Command::new(&tuple.runtime);
        guard.env("PATH", &runtime_path);
        guard
            .args(["-e", include_str!("pi-startup-check.mjs"), &tuple.executable])
            .current_dir(repository);
        let mut guard = self
            .spawn(guard, None, independent_assignment, group.as_deref())
            .map_err(|message| ProbeError {
                message,
                spawned: false,
                startup_root: None,
            })?;
        let result = (|| -> Result<Probe> {
            guard.stop = stop.clone();
            let line = guard
                .output
                .recv_timeout(DEADLINE)
                .map_err(|_| "Native read-only startup inspection timed out; the Pi CLI was not launched.")??;
            guard.wait_exit()?;
            let report: Value = serde_json::from_str(&line)
                .map_err(|_| "Native read-only startup inspection failed; the Pi CLI was not launched.")?;
            let problems: Vec<String> = serde_json::from_value(report["problems"].clone())
                .map_err(|_| "Native migration inspection returned an invalid report.")?;
            if !problems.is_empty() {
                return Err(format!(
                    "{}. Run native Pi separately to review/complete setup or migration, then retry. Forge preserved native files and did not launch the Pi CLI.",
                    problems.join("; ")
                ));
            }
            if stop.as_ref().is_some_and(|s| s.load(Ordering::SeqCst)) {
                return Err("Start canceled before live Pi spawn.".into());
            }
            let explicit = profile
                .model
                .as_deref()
                .map(|model| {
                    model
                        .split_once('/')
                        .filter(|(provider, id)| !provider.is_empty() && !id.is_empty())
                        .ok_or("Use an exact provider/model ID in Execution settings, not a fuzzy model name.")
                })
                .transpose()?;
            let path = write_inspection_extension()?;
            let mut command = Command::new(&tuple.runtime);
            command.env("PATH", &runtime_path);
            command
                .arg(&tuple.executable)
                .args(["--mode", "rpc", "--offline", "--extension"])
                .arg(&path)
                .env("PI_OFFLINE", "1")
                .env("PI_SKIP_VERSION_CHECK", "1")
                .current_dir(Path::new(repository));
            if let Some(data_dir) = &self.data_dir {
                command
                    .env("FORGE_DATA_DIR", data_dir)
                    .env(super::agent_cli::SETUP_VARIABLE, self.agent_cli.write_setup(data_dir)?)
                    .env(super::agent_cli::CLI_VARIABLE, &self.agent_cli.path);
            }
            if global_configuration {
                command.arg("--no-approve");
            }
            // Only an assignment's live root keeps a session file the operator can resume; probes stay ephemeral.
            if !independent_assignment {
                command.arg("--no-session");
            }
            if let Some(session) = &session {
                command.args(["--session", session]);
            }
            if let Some((provider, id)) = explicit {
                command.args(["--provider", provider, "--model", id]);
            }
            if stop.as_ref().is_some_and(|s| s.load(Ordering::SeqCst)) {
                let _ = fs::remove_file(&path);
                return Err("Start canceled before live Pi spawn.".into());
            }
            match self.spawn(command, Some(path.clone()), independent_assignment, group.as_deref()) {
                Ok(probe) => Ok(probe),
                Err(error) => {
                    let _ = fs::remove_file(path);
                    Err(error)
                }
            }
        })();
        let startup_root = StartupRoot {
            roots: self.roots.clone(),
            exit_observed: guard.exit_observed.clone(),
        };
        // Disposal makes its one cleanup attempt; the runtime observes this root independently.
        drop(guard);
        result.map_err(|message| ProbeError {
            message,
            spawned: true,
            startup_root: Some(startup_root),
        })
    }
}

fn write_inspection_extension() -> Result<PathBuf> {
    // Pi resolves import.meta.url through symlinks; provenance and receipts must use that same path.
    let temporary = fs::canonicalize(std::env::temp_dir())
        .map_err(|_| "Forge could not resolve its native inspection temporary directory.".to_owned())?;
    let path = temporary.join(format!(
        "forge-pi-inspection-{}-{}-{}.mjs",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&path).map_err(|_| {
        "Forge could not create its private native inspection extension in the temporary directory.".to_owned()
    })?;
    if file.write_all(include_bytes!("pi-inspection.mjs")).is_err() {
        let _ = fs::remove_file(&path);
        return Err("Forge could not write its temporary native inspection extension.".into());
    }
    Ok(path)
}

// RPC fire-and-forget UI methods require no client response; diagnostics still fail closed.
pub(super) fn informational_ui(record: &Value) -> bool {
    record["type"] == "extension_ui_request"
        && match record["method"].as_str() {
            Some("notify") => record["notifyType"].is_null() || record["notifyType"] == "info",
            Some("setStatus" | "setWidget" | "setTitle" | "set_editor_text") => true,
            _ => false,
        }
}

impl NativeSession for Probe {
    fn set_stop(&mut self, stop: std::sync::Arc<std::sync::atomic::AtomicBool>) {
        self.stop = Some(stop);
    }
    fn rpc(&mut self, mut command: Value) -> Result<Value> {
        self.next += 1;
        let id = format!("forge-preflight-{}", self.next);
        command["id"] = json!(id);
        self.write_record(&command)?;
        let until = Instant::now() + DEADLINE;
        loop {
            if self.stop.as_ref().is_some_and(|s| s.load(Ordering::SeqCst)) {
                return Err("Native inspection canceled by Stop.".into());
            }
            self.diagnostics()?;
            if Instant::now() >= until {
                return Err("Pi exceeded the preflight response deadline. Resolve native extension/RPC compatibility before retrying.".into());
            }
            let remaining = until.saturating_duration_since(Instant::now());
            let line = match self.output.recv_timeout(remaining.min(Duration::from_millis(20))) {
                Ok(line) => line?,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => {
                    return Err("Pi preflight exited before responding. Inspect native setup.".into());
                }
            };
            let record: Value = serde_json::from_str(&line).map_err(|_| {
                "Pi emitted malformed JSONL. Resolve the incompatible native extension or RPC version.".to_owned()
            })?;
            if record["type"] == "extension_error" {
                return Err(
                    "A native extension failed during inspection. Resolve its native diagnostics and retry.".into(),
                );
            }
            if record["type"] == "extension_ui_request" {
                if record["method"] == "notify"
                    && let Some(message) = record["message"].as_str()
                    && let Ok(report) = serde_json::from_str::<Value>(message)
                    && report["forge_native_preflight"] == "inspection-v1"
                {
                    self.inspection =
                        Some(serde_json::from_value(report).map_err(|_| {
                            "The native inspection extension returned an incompatible report.".to_owned()
                        })?);
                    continue;
                }
                if informational_ui(&record) {
                    continue;
                }
                if record["method"] == "notify" {
                    return Err("A native extension reported a warning/error or unsupported notification during preflight (content withheld). Inspect native resource/startup diagnostics and resolve them before retrying.".into());
                }
                return Err("A native extension requested interaction/UI during preflight. Configure it for noninteractive RPC inspection in native Pi, then retry; Forge does not auto-confirm dialogs.".into());
            }
            if record["type"] == "agent_start" || record["type"] == "tool_execution_start" {
                return Err("A native extension started model/tool work during inspection. Resolve that extension's startup behavior before retrying.".into());
            }
            if record["type"] == "response" && record["id"] == id {
                if record["success"] != true {
                    return Err(format!(
                        "Pi rejected required preflight RPC '{}'. Check native authentication and installed Pi RPC compatibility; no fallback was used.",
                        command["type"].as_str().unwrap_or("unknown")
                    ));
                }
                return Ok(record.get("data").cloned().unwrap_or(Value::Null));
            }
        }
    }

    fn inspect(&mut self) -> Result<Inspection> {
        let response = self.rpc(json!({"type":"prompt", "message":"/forge-native-preflight inspection-v1"}))?;
        if response["disposition"] != "handled" {
            return Err("Native Pi did not handle the Forge inspection command without inference. Check extension loading compatibility.".into());
        }
        self.inspection.take().ok_or_else(|| "Native Pi did not supply the required trust/resource/control inspection. Resolve extension compatibility and retry.".into())
    }

    fn close(&mut self) -> Result<()> {
        self.wait_exit()
    }
}

#[cfg(test)]
mod group_attribution_tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    /// Reports no exit until released, so a dropped root stays pending cleanup.
    struct Held(Child, Arc<AtomicBool>);
    impl ManagedRoot for Held {
        fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
            if self.1.load(Ordering::SeqCst) {
                self.0.wait().map(Some)
            } else {
                Ok(None)
            }
        }
        fn kill(&mut self) -> std::io::Result<()> {
            self.0.kill()
        }
    }

    #[test]
    fn a_groups_roots_count_to_that_group_until_their_exit_is_observed() {
        let released = Arc::new(AtomicBool::new(false));
        let installed = InstalledPi::with_root_factory({
            let released = released.clone();
            move |child| Box::new(Held(child, released.clone()))
        });
        let probe = installed.spawn(Command::new("cat"), None, true, Some("a")).unwrap();
        assert!(installed.group_has_roots("a"));
        assert!(!installed.group_has_roots("b"));
        assert!(installed.has_roots());
        drop(probe);
        assert!(installed.group_has_roots("a"), "pending cleanup stays with its group");
        assert!(
            !installed.pending_cleanup(),
            "a group's exiting root never blocks other launches"
        );
        assert!(installed.spawn(Command::new("true"), None, false, None).is_ok());
        assert!(!installed.group_has_roots("b"));
        assert!(installed.has_roots());
        released.store(true, Ordering::SeqCst);
        assert!(!installed.group_has_roots("a"));
        assert!(!installed.has_roots());
    }
}
