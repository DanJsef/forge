//! The `forge` CLI agents run: the one beside this app's executable, whatever `forge` the operator's PATH or
//! shell startup files put first (ADR 0010, amended by ADR 0019).
use super::installations::{PATH_MARKER, executable_file, find, run_bounded_stdout, verify_forge_cli};
use serde_json::Value;
use std::{
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

/// The script agent shells run after the operator's startup files; Pi's extension reads it from this variable.
pub(super) const SETUP_VARIABLE: &str = "FORGE_AGENT_SHELL_SETUP";
/// The CLI Pi's extension expects its shell to find.
pub(super) const CLI_VARIABLE: &str = "FORGE_AGENT_CLI";
/// Claude Code runs this file's contents before each Bash command, after its snapshot of the startup files.
pub(super) const CLAUDE_ENV_FILE: &str = "CLAUDE_ENV_FILE";
/// The operator's own `CLAUDE_ENV_FILE`, which Forge's replaces and therefore runs first.
pub(super) const OPERATOR_ENV_FILE: &str = "FORGE_OPERATOR_CLAUDE_ENV_FILE";
const SHELL_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Clone)]
pub(super) struct AgentCli {
    pub path: PathBuf,
    /// The shell whose startup files Claude Code loads.
    pub shell: OsString,
}

impl Default for AgentCli {
    fn default() -> Self {
        let executable = std::env::current_exe().and_then(fs::canonicalize).unwrap_or_default();
        // Claude Code supports only these two, and falls back to zsh.
        let shell = std::env::var_os("SHELL")
            .filter(|shell| {
                matches!(
                    Path::new(shell).file_name().and_then(OsStr::to_str),
                    Some("zsh" | "bash")
                )
            })
            .unwrap_or_else(|| "/bin/zsh".into());
        Self {
            path: executable.with_file_name("forge"),
            shell,
        }
    }
}

impl AgentCli {
    fn directory(&self) -> &Path {
        self.path.parent().unwrap_or(Path::new(""))
    }

    /// `path` with this CLI's directory first.
    pub fn search_path(&self, path: &OsStr) -> Result<OsString, String> {
        let directory = self.directory();
        let others = std::env::split_paths(path).filter(|entry| entry != directory);
        std::env::join_paths(std::iter::once(directory.to_path_buf()).chain(others)).map_err(|_| {
            format!(
                "The folder of Forge's own `forge` CLI cannot be put on PATH: {}. Move the app to a folder without `:` in its path.",
                directory.display()
            )
        })
    }

    /// Writes the agents' shell setup into the data directory and returns its path.
    pub fn write_setup(&self, data_dir: &Path) -> Result<String, String> {
        let utf8 = |path: &Path| {
            path.to_str()
                .map(str::to_owned)
                .ok_or("The Forge data directory and app paths must be valid UTF-8.")
        };
        let contents = include_str!("agent-shell-setup.sh").replace(
            "@FORGE_CLI_DIRECTORY@",
            &super::inspection::quote(&utf8(self.directory())?),
        );
        let path = data_dir.join("agent-shell-setup.sh");
        let name = utf8(&path)?;
        if fs::read_to_string(&path).is_ok_and(|current| current == contents) {
            return Ok(name);
        }
        // Replaced whole, because running agents read it before every command.
        let temporary = path.with_extension(format!("{}.tmp", super::runtime::identity()));
        fs::write(&temporary, contents)
            .and_then(|()| fs::rename(&temporary, &path))
            .map_err(|error| {
                let _ = fs::remove_file(&temporary);
                format!("The agents' shell setup could not be written to {name}: {error}")
            })?;
        Ok(name)
    }

    /// Checks that this app has a working CLI to give its agents.
    pub fn verify(&self, desktop_path: &OsStr) -> Result<(), String> {
        self.search_path(desktop_path)?;
        if executable_file(&self.path) {
            return verify_forge_cli(&self.path);
        }
        let bins: Vec<_> = std::env::split_paths(desktop_path).collect();
        let instead = find(&bins, "forge").map_or("no `forge` at all".into(), |forge| format!("`{}`", forge.display()));
        let repair = if self.directory().ends_with("Contents/MacOS") {
            "Reinstall this app and retry."
        } else if cfg!(debug_assertions) {
            "This build runs from source without a bundle: run `cargo build -p forge-cli` and retry."
        } else {
            "This build runs from source without a bundle: run `cargo build --release -p forge-cli` and retry."
        };
        Err(format!(
            "This app's own `forge` CLI is missing or not executable at `{}`; agents would have run {instead}. {repair}",
            self.path.display()
        ))
    }

    /// Checks which `forge` a Claude Code agent's shell finds after the operator's startup files and Forge's setup.
    pub fn verify_claude_shell(&self, desktop_path: &OsStr, data_dir: &Path, repository: &Path) -> Result<(), String> {
        let setup = self.write_setup(data_dir)?;
        let mut command = Command::new(&self.shell);
        // The subshell keeps a setup that aborts from hiding which `forge` came first without it.
        command
            .args([
                "-i",
                "-l",
                "-c",
                &format!(
                    "printf '{PATH_MARKER}%s{PATH_MARKER}' \"$(command -v forge)\"; (. \"${SETUP_VARIABLE}\"; printf '%s{PATH_MARKER}' \"$(command -v forge)\"); exit 0"
                ),
            ])
            .current_dir(repository)
            .env("PATH", self.search_path(desktop_path)?)
            .env(SETUP_VARIABLE, setup)
            .env(OPERATOR_ENV_FILE, operator_env_file(repository).unwrap_or_default())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let output = run_bounded_stdout(command, SHELL_TIMEOUT).ok_or_else(|| {
            format!(
                "Forge could not check which `forge` agents run: `{}` failed or did not finish its startup files within {} seconds. Repair them and retry.",
                Path::new(&self.shell).display(),
                SHELL_TIMEOUT.as_secs()
            )
        })?;
        let output = String::from_utf8_lossy(&output);
        let mut answers = output.split(PATH_MARKER).skip(1);
        let before = answers.next().unwrap_or_default();
        // Text after the last marker is not an answer.
        let after = answers.next().filter(|_| answers.next().is_some());
        if after.is_some_and(|found| Path::new(found) == self.path) {
            return Ok(());
        }
        let found = match after.unwrap_or(before) {
            "" => "no `forge` at all".into(),
            found => format!("`{found}`"),
        };
        Err(format!(
            "Claude Code agents would run {found} instead of this app's own `forge` CLI at `{}`. Your shell startup files keep Forge from putting its CLI first, for example with a read-only PATH. Change them and retry.",
            self.path.display()
        ))
    }
}

/// The `CLAUDE_ENV_FILE` Claude Code would use in `directory` without Forge's, by its settings precedence.
pub(super) fn operator_env_file(directory: &Path) -> Option<String> {
    let user = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".claude")));
    [
        Some(directory.join(".claude/settings.local.json")),
        Some(directory.join(".claude/settings.json")),
        user.map(|user| user.join("settings.json")),
    ]
    .into_iter()
    .flatten()
    .find_map(|file| {
        let settings: Value = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
        settings["env"][CLAUDE_ENV_FILE].as_str().map(Into::into)
    })
    .or_else(|| std::env::var(CLAUDE_ENV_FILE).ok())
}
