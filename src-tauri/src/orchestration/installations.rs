//! Desktop-local executable discovery. Never search the project checkout; the only shell run is the
//! operator's login shell, once at app start, to learn its PATH.
use serde::{Deserialize, Serialize};
use std::{
    ffi::{OsStr, OsString},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct NativeInstallation {
    pub executable: String,
    pub runtime: String,
}

impl NativeInstallation {
    pub(super) fn same_executables(&self, other: &Self) -> bool {
        let identity = |pair: &Self| {
            fs::canonicalize(&pair.executable)
                .ok()
                .zip(fs::canonicalize(&pair.runtime).ok())
        };
        let Some(this) = identity(self) else {
            return false;
        };
        Some(this) == identity(other)
    }
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct NativeRuntimeSettings {
    pub selected: Option<NativeInstallation>,
    pub selection_error: Option<String>,
    pub detected: Vec<NativeInstallation>,
    pub problems: Vec<String>,
}

/// The machine-local `native-runtime.json`: the Pi/Node selection beside the Claude Code one.
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedRuntimes {
    #[serde(default)]
    pi: Option<NativeInstallation>,
    #[serde(default)]
    claude_code: Option<String>,
}

pub(super) struct CandidatePairs {
    pub preferred: Option<NativeInstallation>,
    pub alternatives: Vec<NativeInstallation>,
}

pub(super) struct InstallationSearch {
    pub settings_path: Option<PathBuf>,
    pub desktop_path: OsString,
    pub common_bins: Vec<PathBuf>,
    pub nvm_root: Option<PathBuf>,
}
impl Default for InstallationSearch {
    fn default() -> Self {
        let home = std::env::var_os("HOME").map(PathBuf::from).filter(|p| p.is_absolute());
        let mut common_bins = vec!["/opt/homebrew/bin".into(), "/usr/local/bin".into()];
        if let Some(home) = &home {
            common_bins.extend([home.join(".local/bin"), home.join(".npm-global/bin")]);
        }
        Self {
            settings_path: None,
            desktop_path: std::env::var_os("PATH").unwrap_or_default(),
            common_bins,
            nvm_root: std::env::var_os("NVM_DIR")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .or_else(|| home.map(|p| p.join(".nvm"))),
        }
    }
}
impl InstallationSearch {
    fn saved(&self) -> Result<SavedRuntimes, String> {
        let Some(path) = &self.settings_path else {
            return Ok(SavedRuntimes::default());
        };
        let file = match fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(SavedRuntimes::default()),
            Err(_) => return Err("Saved native runtime settings could not be read. Repair access or save a selection in Agent runtimes → Native runtime; no automatic fallback was used.".into()),
        };
        let mut contents = vec![];
        file.take(16 * 1024 + 1)
            .read_to_end(&mut contents)
            .map_err(|_| "Saved native runtime settings could not be read.")?;
        if contents.len() > 16 * 1024 {
            return Err(
                "Saved native runtime settings are too large. Save a selection in Agent runtimes → Native runtime."
                    .into(),
            );
        }
        serde_json::from_slice(&contents)
            // Before Claude Code, the file held only the Pi selection.
            .or_else(|_| serde_json::from_slice(&contents).map(|pi| SavedRuntimes { pi, claude_code: None }))
            .map_err(|_| "Saved native runtime settings are malformed. Save a selection in Agent runtimes → Native runtime; no automatic fallback was used.".into())
    }

    pub fn selected(&self) -> Result<Option<NativeInstallation>, String> {
        Ok(self.saved()?.pi)
    }

    pub fn claude_code_selected(&self) -> Result<Option<String>, String> {
        Ok(self.saved()?.claude_code)
    }

    pub fn save(&self, selected: Option<&NativeInstallation>) -> Result<(), String> {
        // An unreadable file is replaced, as before; that is how a broken selection is repaired.
        let saved = self.saved().unwrap_or_default();
        self.write(&SavedRuntimes {
            pi: selected.cloned(),
            ..saved
        })
    }

    pub fn save_claude_code(&self, selected: Option<&str>) -> Result<(), String> {
        let saved = self.saved().unwrap_or_default();
        self.write(&SavedRuntimes {
            claude_code: selected.map(Into::into),
            ..saved
        })
    }

    fn write(&self, saved: &SavedRuntimes) -> Result<(), String> {
        let path = self
            .settings_path
            .as_ref()
            .ok_or("Native runtime settings storage is unavailable.")?;
        let parent = path
            .parent()
            .ok_or("Native runtime settings directory is unavailable.")?;
        let temporary = path.with_extension(format!("{}.tmp", super::runtime::identity()));
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&temporary)
            .map_err(|_| "Native runtime settings could not be saved; check the data directory permissions.")?;
        let result = (|| {
            file.write_all(&serde_json::to_vec(saved).expect("serializable native paths"))?;
            file.sync_all()?;
            fs::rename(&temporary, path)?;
            fs::File::open(parent)?.sync_all()
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result.map_err(|_: std::io::Error| {
            "Native runtime save could not be confirmed. Reload saved runtime settings before retrying.".into()
        })
    }

    pub fn desktop_bins(&self) -> Vec<PathBuf> {
        std::env::split_paths(&self.desktop_path)
            .filter(|p| p.is_absolute())
            .collect()
    }

    pub fn path_installation(&self) -> Option<NativeInstallation> {
        let bins = self.desktop_bins();
        Some(NativeInstallation {
            executable: find(&bins, "pi")?.to_str()?.into(),
            runtime: find(&bins, "node")?.to_str()?.into(),
        })
    }
    /// Common install locations after the desktop PATH: Homebrew, user-local and nvm global bins.
    pub fn install_bins(&self) -> Vec<PathBuf> {
        let mut bins = self.common_bins.clone();
        if let Some(nvm) = &self.nvm_root
            && let Ok(entries) = fs::read_dir(nvm.join("versions/node"))
        {
            let mut versions: Vec<_> = entries.flatten().map(|e| e.path().join("bin")).collect();
            versions.sort();
            bins.extend(versions);
        }
        bins
    }

    pub fn candidates(&self) -> Vec<CandidatePairs> {
        let mut bins = self.install_bins();
        let desktop_bins = self.desktop_bins();
        let path_node = find(&desktop_bins, "node");
        bins.splice(0..0, desktop_bins);
        let nodes: Vec<_> = bins
            .iter()
            .map(|bin| bin.join("node"))
            .filter(|node| executable_file(node))
            .collect();
        let mut candidates = vec![];
        for bin in &bins {
            let pi = bin.join("pi");
            if !executable_file(&pi) {
                continue;
            }
            let pair = |node: &PathBuf| {
                Some(NativeInstallation {
                    executable: pi.to_str()?.into(),
                    runtime: node.to_str()?.into(),
                })
            };
            let sibling = bin.join("node");
            let preferred = if executable_file(&sibling) {
                pair(&sibling)
            } else {
                path_node.as_ref().and_then(pair)
            };
            let mut alternatives = vec![];
            for other in nodes.iter().filter_map(pair) {
                if preferred.as_ref().is_some_and(|p| p.same_executables(&other)) {
                    continue;
                }
                if !alternatives
                    .iter()
                    .any(|p: &NativeInstallation| p.same_executables(&other))
                {
                    alternatives.push(other);
                }
            }
            candidates.push(CandidatePairs {
                preferred,
                alternatives,
            });
        }
        candidates
    }
}

pub(super) const LOGIN_SHELL_TIMEOUT: Duration = Duration::from_secs(5);
const FORGE_CLI_VERSION_TIMEOUT: Duration = Duration::from_secs(5);
const PATH_MARKER: &str = "__FORGE_LOGIN_PATH__";

/// Verifies that Forge's own `forge` CLI is executable on `desktop_path` and responds to `forge version`.
pub(super) fn verify_forge_cli(desktop_path: &OsStr) -> Result<PathBuf, String> {
    let bins: Vec<PathBuf> = std::env::split_paths(desktop_path)
        .filter(|p| p.is_absolute())
        .collect();
    let forge = find(&bins, "forge").ok_or_else(|| {
        "The `forge` CLI was not found or is not executable on the desktop PATH. Install `forge` on your PATH and retry.".to_string()
    })?;
    let mut command = Command::new(&forge);
    command
        .arg("version")
        .env("PATH", desktop_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let output = run_bounded_stdout(command, FORGE_CLI_VERSION_TIMEOUT).ok_or_else(|| {
        format!(
            "The `forge` executable at `{}` failed or timed out when running `forge version`. Ensure Forge's `forge` CLI is first on your desktop PATH and retry.",
            forge.display()
        )
    })?;
    let parsed: serde_json::Value = serde_json::from_slice(&output).map_err(|_| {
        format!(
            "The `forge` executable at `{}` did not return Forge CLI JSON from `forge version` (another tool named `forge` may be shadowing it). Put Forge's `forge` CLI first on your desktop PATH and retry.",
            forge.display()
        )
    })?;
    let is_forge = parsed.get("ok").and_then(serde_json::Value::as_bool) == Some(true)
        && parsed
            .get("data")
            .and_then(|data| data.get("release"))
            .and_then(serde_json::Value::as_str)
            .is_some_and(|release| !release.is_empty());
    if !is_forge {
        return Err(format!(
            "The `forge` executable at `{}` is not Forge's CLI (`forge version` returned unexpected JSON). Put Forge's `forge` CLI first on your desktop PATH and retry.",
            forge.display()
        ));
    }
    Ok(forge)
}

/// The PATH `shell` reports in interactive login mode, or `desktop_path` when it fails, prints none or
/// outlives `timeout`. A GUI app inherits a bare PATH without the operator's tools.
pub(super) fn login_shell_path(shell: Option<OsString>, timeout: Duration, desktop_path: OsString) -> OsString {
    shell
        .filter(|shell| Path::new(shell).is_absolute())
        .and_then(|shell| run_marked_path_print(shell, timeout))
        .and_then(|output| marked_path(&output))
        .unwrap_or(desktop_path)
}

/// Stdout of `shell` printing PATH between markers, or `None` when it fails or outlives `timeout`.
fn run_marked_path_print(shell: OsString, timeout: Duration) -> Option<Vec<u8>> {
    let mut command = Command::new(shell);
    // Markers separate PATH from banners or anything else the operator's startup files print.
    command
        .args([
            "-i",
            "-l",
            "-c",
            &format!("printf '{PATH_MARKER}%s{PATH_MARKER}' \"$PATH\""),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    run_bounded_stdout(command, timeout)
}

/// Runs `command` in its own process group, returning stdout on exit 0 within `timeout`, or killing it and returning `None`.
fn run_bounded_stdout(mut command: Command, timeout: Duration) -> Option<Vec<u8>> {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn().ok()?;
    let mut stdout = child.stdout.take().expect("piped stdout");
    let (sender, output) = mpsc::channel();
    std::thread::spawn(move || {
        let mut text = vec![];
        let read = (&mut stdout).take(1024 * 1024).read_to_end(&mut text);
        let _ = sender.send(read.map(|_| text));
    });
    let deadline = Instant::now() + timeout;
    let text = output.recv_timeout(timeout);
    let mut status = None;
    while text.is_ok() && status.is_none() && Instant::now() < deadline {
        status = child.try_wait().ok().flatten();
        if status.is_none() {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    if status.is_none() {
        // Kill the whole group so a hung process's children cannot outlive Forge's check.
        #[cfg(unix)]
        // SAFETY: the unreaped child leads its own process group; a negative pid signals only that group.
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGKILL);
        }
        let _ = child.kill();
        let _ = child.wait();
    }
    if !status.is_some_and(|status| status.success()) {
        return None;
    }
    text.ok()?.ok()
}

/// The non-empty PATH between the first pair of markers in `output`.
fn marked_path(output: &[u8]) -> Option<OsString> {
    match String::from_utf8_lossy(output).split(PATH_MARKER).nth(1) {
        Some(path) if !path.is_empty() => Some(path.into()),
        _ => None,
    }
}

pub(super) fn find(bins: &[PathBuf], name: &str) -> Option<PathBuf> {
    bins.iter().map(|dir| dir.join(name)).find(|path| executable_file(path))
}

pub(super) fn executable_file(path: &Path) -> bool {
    if !path.is_absolute() || !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::{ffi::CString, os::unix::ffi::OsStrExt};
        let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
            return false;
        };
        // SAFETY: CString supplies a live NUL-terminated path; access only checks permissions.
        unsafe { libc::access(path.as_ptr(), libc::X_OK) == 0 }
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(test)]
pub(super) struct ForgeCliStub {
    pub _dir: tempfile::TempDir,
    pub path: OsString,
}

#[cfg(test)]
pub(super) fn write_forge_cli_stub(bin_dir: &Path) -> PathBuf {
    let forge = bin_dir.join("forge");
    fs::write(
        &forge,
        "#!/bin/sh\nif [ \"$1\" = \"version\" ]; then\n  printf '{\"schema_version\":1,\"ok\":true,\"data\":{\"release\":\"0.7.0\"}}\\n'\n  exit 0\nfi\nexit 0\n",
    )
    .expect("write stub forge CLI");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&forge, fs::Permissions::from_mode(0o755)).expect("chmod stub forge CLI");
    }
    forge
}

#[cfg(test)]
pub(super) fn forge_cli_stub() -> ForgeCliStub {
    let dir = tempfile::tempdir().expect("create temp dir for stub forge CLI");
    let bin_dir = dir.path().to_path_buf();
    write_forge_cli_stub(&bin_dir);
    let mut entries: Vec<PathBuf> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    entries.insert(0, bin_dir);
    let path = std::env::join_paths(entries).expect("join stub forge PATH");
    ForgeCliStub { _dir: dir, path }
}
