//! Claude Code installation discovery, selection and preflight. Forge runs the operator's
//! unmodified `claude`; it never reads, stores or forwards Claude credentials and never uses `--bare`.
use super::{
    EffectiveProfile,
    claude_translation::mcp_failure,
    installations::{InstallationSearch, executable_file, find},
};
use forge_core::AgentRuntime;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    ffi::OsStr,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};
use ts_rs::TS;

type Result<T> = std::result::Result<T, String>;
/// FG-153 recorded the control protocol from this version; older ones are untested.
pub(super) const MINIMUM_VERSION: (u64, u64, u64) = (2, 1, 335);
const DEADLINE: Duration = Duration::from_secs(20);
const MCP_SETTLE: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ClaudeCodeInstallation {
    pub executable: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct ClaudeCodeSettings {
    pub selected: Option<String>,
    pub selection_error: Option<String>,
    pub detected: Vec<ClaudeCodeInstallation>,
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ClaudeCodeMcpServer {
    pub name: String,
    pub status: String,
    pub source: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ClaudeCodeStep {
    pub label: String,
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ClaudeCodeAuthenticationKind {
    CloudProvider,
    ApiKey,
    /// An API key that `claude` uses although a subscription is signed in.
    ApiKeyOverSubscription,
    Token,
    Subscription,
}

/// The authentication `claude` uses: its kind and the name of its source, never a credential or account detail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ClaudeCodeAuthentication {
    pub kind: ClaudeCodeAuthenticationKind,
    pub source: Option<String>,
}

/// What a Claude Code agent started in `repository` would load; any problem blocks Claude Code work.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ClaudeCodePreflight {
    pub repository: String,
    pub installation: Option<ClaudeCodeInstallation>,
    /// Absent when none is configured and in work groups saved before it was recorded.
    #[serde(default)]
    pub authentication: Option<ClaudeCodeAuthentication>,
    pub hooks: Vec<String>,
    pub mcp_servers: Vec<ClaudeCodeMcpServer>,
    pub skills: Vec<String>,
    pub steps: Vec<ClaudeCodeStep>,
    pub problems: Vec<String>,
}

/// A model Claude Code offers the operator, as its `initialize` reports it.
#[derive(Debug, Clone, Serialize, TS)]
pub struct ClaudeCodeModel {
    /// What `--model` accepts: an alias such as `sonnet` or a full model name.
    pub value: String,
    pub display_name: String,
    pub description: String,
    pub supported_effort_levels: Vec<String>,
}

#[derive(Default)]
pub(super) struct ClaudeCode {
    pub(super) search: InstallationSearch,
    pub(super) data_dir: Option<std::path::PathBuf>,
    pub(super) agent_cli: super::agent_cli::AgentCli,
}

impl ClaudeCode {
    pub(super) fn with_settings(path: std::path::PathBuf, desktop_path: std::ffi::OsString) -> Self {
        let mut claude = Self::default();
        claude.search.settings_path = Some(path);
        claude.search.desktop_path = desktop_path;
        claude
    }

    pub(super) fn with_data_dir(mut self, data_dir: Option<std::path::PathBuf>) -> Self {
        self.data_dir = data_dir;
        self
    }

    pub(super) fn settings(&self) -> ClaudeCodeSettings {
        let mut settings = ClaudeCodeSettings {
            selected: None,
            selection_error: None,
            detected: vec![],
            problems: vec![],
        };
        match self.search.claude_code_selected() {
            Ok(selected) => settings.selected = selected,
            Err(error) => settings.selection_error = Some(error),
        }
        let path = find(&self.search.desktop_bins(), "claude");
        let explicit = settings.selected.clone().map(Into::into);
        for result in self.inspect_all(explicit.into_iter().chain(path).chain(self.installed())) {
            match result {
                Ok(installation) => settings.detected.push(installation),
                Err(error) if !settings.problems.contains(&error) => settings.problems.push(error),
                Err(_) => {}
            }
        }
        settings
    }

    pub(super) fn select(&self, selected: Option<String>) -> Result<()> {
        if let Some(path) = &selected {
            inspect(Path::new(path), &self.search.desktop_path)?;
        }
        self.search.save_claude_code(selected.as_deref())
    }

    pub(super) fn discover(&self) -> Result<ClaudeCodeInstallation> {
        if let Some(path) = self.search.claude_code_selected()? {
            return inspect(Path::new(&path), &self.search.desktop_path).map_err(|error| {
                format!("The saved Claude Code installation is unavailable: {error} No automatic fallback was used.")
            });
        }
        if let Some(path) = find(&self.search.desktop_bins(), "claude") {
            return inspect(&path, &self.search.desktop_path).map_err(|error| format!("The desktop PATH Claude Code is unusable: {error} Select an installation in Agent runtimes → Claude Code; no automatic fallback was used."));
        }
        let mut valid: Vec<_> = self
            .inspect_all(self.installed().into_iter())
            .into_iter()
            .filter_map(Result::ok)
            .collect();
        match valid.len() {
            1 => Ok(valid.remove(0)),
            0 => Err("No Claude Code installation found on the desktop PATH or in common install locations. Install Claude Code or choose its executable in Agent runtimes → Claude Code.".into()),
            _ => Err("Multiple Claude Code installations found. Select one in Agent runtimes → Claude Code; Forge will not choose automatically.".into()),
        }
    }

    /// Checks the installation and what an agent in `repository` inherits, without a model turn.
    pub(super) fn preflight(&self, repository: &str, profiles: &mut [EffectiveProfile]) -> ClaudeCodePreflight {
        let mut report = ClaudeCodePreflight {
            repository: repository.into(),
            installation: None,
            authentication: None,
            hooks: vec![],
            mcp_servers: vec![],
            skills: vec![],
            // The settings-page check has no steps; its problems are the report's own.
            steps: profiles
                .iter()
                .map(|p| ClaudeCodeStep {
                    label: p.label.clone(),
                    problems: vec![],
                })
                .collect(),
            problems: vec![],
        };
        match self.discover() {
            Ok(installation) => {
                let executable = installation.executable.clone();
                report.installation = Some(installation);
                if let Err(error) = inspect_configuration(
                    &executable,
                    repository,
                    &self.search.desktop_path,
                    &mut report,
                    profiles,
                ) {
                    report.problems.push(error);
                }
            }
            Err(error) => report.problems.push(error),
        }
        report
    }

    /// Lists Claude Code's models from a turnless session in a scratch directory.
    pub(super) fn models(&self) -> Result<Vec<ClaudeCodeModel>> {
        let installation = self.discover()?;
        let scratch =
            tempfile::tempdir().map_err(|_| "A scratch directory for Claude Code models could not be created.")?;
        let mut control = Control::open(
            &installation.executable,
            scratch.path().to_str().ok_or("The scratch directory is not UTF-8.")?,
            &self.search.desktop_path,
        )?;
        let initialized = control
            .request(json!({"subtype": "initialize"}))
            .map_err(|_| MISSING_CAPABILITIES)?;
        let models = initialized["models"].as_array().ok_or(MISSING_CAPABILITIES)?;
        Ok(models
            .iter()
            .filter_map(|model| {
                Some(ClaudeCodeModel {
                    value: model["value"].as_str()?.into(),
                    display_name: model["displayName"].as_str().unwrap_or_default().into(),
                    description: model["description"].as_str().unwrap_or_default().into(),
                    supported_effort_levels: serde_json::from_value(model["supportedEffortLevels"].clone())
                        .unwrap_or_default(),
                })
            })
            .collect())
    }

    fn installed(&self) -> Vec<std::path::PathBuf> {
        self.search
            .install_bins()
            .into_iter()
            .map(|bin| bin.join("claude"))
            .filter(|path| executable_file(path))
            .collect()
    }

    fn inspect_all(&self, paths: impl Iterator<Item = std::path::PathBuf>) -> Vec<Result<ClaudeCodeInstallation>> {
        let mut identities = std::collections::BTreeSet::new();
        paths
            .filter(|path| identities.insert(std::fs::canonicalize(path).unwrap_or_else(|_| path.clone())))
            .map(|path| {
                inspect(&path, &self.search.desktop_path).map_err(|error| format!("{}: {error}", path.display()))
            })
            .collect()
    }
}

fn inspect(path: &Path, search_path: &OsStr) -> Result<ClaudeCodeInstallation> {
    if !executable_file(path) {
        return Err(
            "Claude Code must be an absolute path to an executable file. Update Agent runtimes → Claude Code.".into(),
        );
    }
    let mut command = Command::new(path);
    command
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let child = spawn(command, search_path)?;
    let output = wait_output(child)?;
    let version = output
        .split_whitespace()
        .next()
        .filter(|_| output.contains("Claude Code"))
        .unwrap_or_default();
    check_version(version)?;
    Ok(ClaudeCodeInstallation {
        executable: path.to_str().ok_or("The Claude Code path must be valid UTF-8.")?.into(),
        version: version.into(),
    })
}

fn check_version(version: &str) -> Result<()> {
    let parts: Vec<_> = version.split('.').map(|part| part.parse::<u64>()).collect();
    let (major, minor, patch) = MINIMUM_VERSION;
    match parts.as_slice() {
        [Ok(a), Ok(b), Ok(c)] if (*a, *b, *c) >= MINIMUM_VERSION => Ok(()),
        [Ok(_), Ok(_), Ok(_)] => Err(format!(
            "Claude Code {version} is older than the minimum {major}.{minor}.{patch}. Update Claude Code and retry."
        )),
        _ => Err("Claude Code did not report a recognizable version.".into()),
    }
}

/// The environment agents get: Forge's own with the resolved PATH. Claude authentication variables stay, because
/// Anthropic's terms forbid restricting how `claude` authenticates.
pub(super) fn agent_environment(command: &mut Command, search_path: &OsStr) {
    command.env("PATH", search_path);
}

/// Every `claude` runs with the resolved PATH, so it and its tools find the operator's executables.
pub(super) fn spawn(mut command: Command, search_path: &OsStr) -> Result<Child> {
    agent_environment(&mut command, search_path);
    command
        .spawn()
        .map_err(|_| "Claude Code could not start. Check its executable permissions.".into())
}

/// Output lines of a stream-json `claude`; an unreadable line ends the stream after reporting it.
pub(super) type StreamOutput = Receiver<Result<String>>;

/// Starts a headless `claude` speaking stream-json in `directory`, with an unbounded reader thread so a
/// blocked writer never stalls its output.
pub(super) fn spawn_stream_json(
    executable: &str,
    args: &[String],
    env: &[(&str, &str)],
    directory: &str,
    search_path: &OsStr,
) -> Result<(Child, Option<ChildStdin>, StreamOutput)> {
    let mut command = Command::new(executable);
    command
        .args(args)
        .envs(env.iter().copied())
        .current_dir(directory)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = spawn(command, search_path)?;
    let input = child.stdin.take();
    let stdout = child.stdout.take().unwrap();
    let (sender, output) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let failed = line.is_err();
            if sender
                .send(line.map_err(|_| "Claude Code output could not be read.".to_owned()))
                .is_err()
                || failed
            {
                break;
            }
        }
    });
    Ok((child, input, output))
}

fn wait_output(mut child: Child) -> Result<String> {
    let stdout = child.stdout.take().unwrap();
    let (sender, output) = mpsc::channel();
    thread::spawn(move || {
        let mut text = String::new();
        let _ = std::io::Read::read_to_string(&mut std::io::Read::take(stdout, 64 * 1024), &mut text);
        let _ = sender.send(text);
    });
    let text = output.recv_timeout(DEADLINE);
    let _ = child.kill();
    let _ = child.wait();
    text.map_err(|_| "Claude Code did not report its version within the deadline.".into())
}

/// One headless `claude` speaking stream-json, used only for control requests (never a user message).
struct Control {
    child: Child,
    input: Option<ChildStdin>,
    output: StreamOutput,
    next: u64,
}

impl Control {
    fn open(executable: &str, repository: &str, search_path: &OsStr) -> Result<Self> {
        let args = [
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--no-session-persistence",
            "--permission-mode",
            "bypassPermissions",
        ]
        .map(String::from);
        let (child, input, output) = spawn_stream_json(executable, &args, &[], repository, search_path)?;
        Ok(Self {
            child,
            input,
            output,
            next: 0,
        })
    }

    /// Sends one control request; an error response becomes `Err(error_code or message)`.
    fn request(&mut self, request: Value) -> Result<Value> {
        self.next += 1;
        let id = format!("forge-preflight-{}", self.next);
        let line = json!({"type": "control_request", "request_id": id, "request": request}).to_string() + "\n";
        let input = self.input.as_mut().ok_or("Claude Code input is closed.")?;
        input
            .write_all(line.as_bytes())
            .and_then(|_| input.flush())
            .map_err(|_| "Claude Code exited during preflight. Run `claude` in a terminal to see why.")?;
        let deadline = Instant::now() + DEADLINE;
        loop {
            let line = self
                .output
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .ok()
                .and_then(Result::ok)
                .ok_or(
                    "Claude Code did not answer a preflight control request. Run `claude` in a terminal to see why.",
                )?;
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let response = &message["response"];
            // Replayed or unrelated records are ignored; only our own request id answers.
            if message["type"] != "control_response" || response["request_id"] != id.as_str() {
                continue;
            }
            return if response["subtype"] == "success" {
                Ok(response["response"].clone())
            } else {
                Err(response["error_code"]
                    .as_str()
                    .or(response["error"].as_str())
                    .unwrap_or("error")
                    .into())
            };
        }
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        // Closing input ends a turnless session; never leave the root behind.
        self.input.take();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && matches!(self.child.try_wait(), Ok(None)) {
            thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A problem every step inherits; without steps (the settings-page check) it is the report's own.
fn every_step(report: &mut ClaudeCodePreflight, problem: String) {
    for step in &mut report.steps {
        step.problems.push(problem.clone());
    }
    if report.steps.is_empty() {
        report.problems.push(problem);
    }
}

const MISSING_CAPABILITIES: &str =
    "Claude Code lacks the control capabilities Forge requires. Update Claude Code and retry.";

const NOT_SIGNED_IN: &str = "Claude Code is not signed in. Run `claude` in a terminal and sign in, or set an API key or cloud provider in the `env` block of `~/.claude/settings.json`, then retry. Opened from Finder or the Dock, Forge does not see variables your shell exports. Forge never handles Claude credentials.";

/// The method `claude` uses, from the `account` its `initialize` reports; the order agrees with `claude auth status`.
fn active_authentication(account: &Value) -> Option<ClaudeCodeAuthentication> {
    use ClaudeCodeAuthenticationKind::*;
    let field = |name: &str, unset: &str| {
        account[name]
            .as_str()
            .filter(|value| !value.is_empty() && *value != unset)
    };
    let token = field("tokenSource", "none");
    let (kind, source) = if let Some(provider) = field("apiProvider", "firstParty") {
        (CloudProvider, Some(provider))
    } else if token == Some("ANTHROPIC_AUTH_TOKEN") {
        (Token, token)
    } else if let Some(key) = field("apiKeySource", "none") {
        let over_subscription = token == Some("claude.ai");
        (
            if over_subscription {
                ApiKeyOverSubscription
            } else {
                ApiKey
            },
            Some(key),
        )
    } else if token.is_some() {
        (Token, token)
    } else if field("email", "").or(field("subscriptionType", "")).is_some() {
        (Subscription, None)
    } else {
        return None;
    };
    Some(ClaudeCodeAuthentication {
        kind,
        source: source.map(Into::into),
    })
}

fn inspect_configuration(
    executable: &str,
    repository: &str,
    search_path: &OsStr,
    report: &mut ClaudeCodePreflight,
    profiles: &mut [EffectiveProfile],
) -> Result<()> {
    let mut control = Control::open(executable, repository, search_path)?;
    let initialized = control
        .request(json!({"subtype": "initialize"}))
        .map_err(|_| MISSING_CAPABILITIES)?;
    let (Some(version), Some(_), Some(models), Some(commands), Some(mode)) = (
        initialized["claude_code_version"].as_str(),
        initialized["account"].as_object(),
        initialized["models"].as_array(),
        initialized["commands"].as_array(),
        initialized["current_permission_mode"].as_str(),
    ) else {
        return Err(MISSING_CAPABILITIES.into());
    };
    check_version(version)?;
    report.authentication = active_authentication(&initialized["account"]);
    if report.authentication.is_none() {
        report.problems.push(NOT_SIGNED_IN.into());
    }
    report.skills = commands
        .iter()
        .filter_map(|command| command["name"].as_str().map(Into::into))
        .collect();
    report.mcp_servers = settled_mcp_servers(&mut control)?;
    let failed: Vec<_> = report
        .mcp_servers
        .iter()
        .filter(|server| server.status == "failed")
        .map(|server| format!("{}.", mcp_failure(&server.name, server.source.as_deref(), false)))
        .collect();
    for problem in failed {
        every_step(report, problem);
    }
    let settings = control
        .request(json!({"subtype": "get_settings"}))
        .map_err(|_| MISSING_CAPABILITIES)?;
    let effective = &settings["effective"];
    report.hooks = inherited_hooks(effective);
    if mode != "bypassPermissions" || effective["permissions"]["disableBypassPermissionsMode"] == "disable" {
        every_step(report, "Claude Code managed settings disable bypass permissions mode, which Forge steps require. Ask your administrator to allow it, or choose Pi for this step.".into());
    }
    let inherited = settings["applied"].clone();
    for profile in profiles
        .iter_mut()
        .filter(|p| p.configured.runtime == AgentRuntime::ClaudeCode)
    {
        if let Err(problem) = resolve_profile(&mut control, models, &inherited, profile) {
            profile.problems.push(problem);
        }
    }
    Ok(())
}

/// Resolves the model and effort a role's agent would use; explicit values are checked, never substituted.
fn resolve_profile(
    control: &mut Control,
    models: &[Value],
    inherited: &Value,
    profile: &mut EffectiveProfile,
) -> Result<()> {
    let (model, effort) = match &profile.configured.model {
        Some(explicit) => {
            let selected = control.request(json!({"subtype": "set_model", "model": explicit})).map_err(|code| {
                format!("Claude Code has no model '{explicit}' ({code}). Choose a Claude Code model name or alias in Execution settings, or inherit.")
            })?;
            let settings = control
                .request(json!({"subtype": "get_settings"}))
                .map_err(|_| MISSING_CAPABILITIES)?;
            (selected["model"].clone(), settings["applied"]["effort"].clone())
        }
        None => (inherited["model"].clone(), inherited["effort"].clone()),
    };
    let model = model
        .as_str()
        .ok_or("Claude Code did not report the model it would use. Update Claude Code and retry.")?
        .to_owned();
    let supported: Vec<String> = models
        .iter()
        .find(|m| m["resolvedModel"] == model.as_str() || m["value"] == model.as_str())
        .and_then(|m| serde_json::from_value(m["supportedEffortLevels"].clone()).ok())
        .unwrap_or_default();
    let reasoning = match &profile.configured.reasoning {
        Some(explicit) if !supported.contains(explicit) => {
            let choices = if supported.is_empty() {
                "inherit (this model has no effort levels)".into()
            } else {
                supported.join(", ")
            };
            return Err(format!(
                "Explicit effort '{explicit}' is unsupported by {model}. Choose one of: {choices}. No clamping was accepted."
            ));
        }
        Some(explicit) => Some(explicit.clone()),
        None => effort.as_str().map(Into::into),
    };
    profile.model = Some(model);
    profile.reasoning = reasoning;
    profile.supported_reasoning = supported;
    Ok(())
}

/// MCP servers connect after `initialize`; poll until none is pending or the settle time passes.
fn settled_mcp_servers(control: &mut Control) -> Result<Vec<ClaudeCodeMcpServer>> {
    let deadline = Instant::now() + MCP_SETTLE;
    loop {
        let status = control
            .request(json!({"subtype": "mcp_status"}))
            .map_err(|_| MISSING_CAPABILITIES)?;
        let servers: Vec<_> = status["mcpServers"]
            .as_array()
            .ok_or(MISSING_CAPABILITIES)?
            .iter()
            .map(|server| ClaudeCodeMcpServer {
                name: server["name"].as_str().unwrap_or_default().into(),
                status: server["status"].as_str().unwrap_or("unknown").into(),
                source: server["source"].as_str().map(Into::into),
            })
            .collect();
        let pending = status["connectorsPending"] == true || servers.iter().any(|server| server.status == "pending");
        if !pending || Instant::now() >= deadline {
            return Ok(servers);
        }
        thread::sleep(Duration::from_millis(250));
    }
}

fn inherited_hooks(effective: &Value) -> Vec<String> {
    let mut hooks = vec![];
    for (event, groups) in effective["hooks"].as_object().into_iter().flatten() {
        for group in groups.as_array().into_iter().flatten() {
            let matcher = group["matcher"]
                .as_str()
                .filter(|m| !m.is_empty())
                .map(|m| format!(" ({m})"))
                .unwrap_or_default();
            for hook in group["hooks"].as_array().into_iter().flatten() {
                let action: String = hook["command"]
                    .as_str()
                    .or(hook["type"].as_str())
                    .unwrap_or("hook")
                    .chars()
                    .take(160)
                    .collect();
                hooks.push(format!("{event}{matcher}: {action}"));
            }
        }
    }
    for (plugin, enabled) in effective["enabledPlugins"].as_object().into_iter().flatten() {
        if *enabled == true {
            hooks.push(format!("Plugin {plugin} (hooks not listed)"));
        }
    }
    hooks
}
