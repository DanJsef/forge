//! The operator's login-shell PATH, resolved once at app start, reaches Claude Code discovery and
//! launch and Pi's prepared runtime PATH; any login-shell failure keeps the desktop PATH.
use super::{
    EffectiveProfile,
    claude_code::ClaudeCode,
    claude_session::ClaudeCodeLauncher,
    installations::{InstallationSearch, login_shell_path},
    native::NativePi,
    native_process::InstalledPi,
    session_protocol::AgentSession,
};
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_millis(500);

struct Machine {
    root: PathBuf,
    _dir: tempfile::TempDir,
}

impl Machine {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        // Pi's prepared PATH uses canonical directories; macOS aliases /var to /private/var.
        Self {
            root: fs::canonicalize(dir.path()).unwrap(),
            _dir: dir,
        }
    }
    fn script(&self, path: &Path, body: &str) {
        fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    /// A bin directory holding a fake `claude` session plus fake `pi` and `node`, as on PATH.
    fn bin(&self, name: &str) -> PathBuf {
        let bin = self.root.join(name);
        fs::create_dir(&bin).unwrap();
        let scenario = bin.join("scenario.json");
        fs::write(
            &scenario,
            json!({"turns": [], "env_file": bin.join("env.jsonl")}).to_string(),
        )
        .unwrap();
        let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/orchestration/fake-claude-session.mjs");
        self.script(
            &bin.join("claude"),
            &format!(
                "[ \"$1\" = --version ] && {{ echo '2.1.335 (Claude Code)'; exit 0; }}\nexec '{}' '{}' '{}' \"$@\"\n",
                super::claude_code_tests::fake_node().display(),
                fake.display(),
                scenario.display()
            ),
        );
        self.script(&bin.join("pi"), "exit 0\n");
        self.script(&bin.join("node"), "if [ \"$1\" = --version ]; then echo v22.22.0; else echo '{\"problems\":[],\"pi_version\":\"1.4.0\"}'; fi\n");
        bin
    }
    /// A fake login shell running `body`, where `$CMD` is the command Forge passed after `-c`.
    fn shell(&self, body: &str) -> OsString {
        let shell = self.root.join("login-shell");
        self.script(
            &shell,
            &format!("while [ \"$1\" != -c ]; do shift; done\nCMD=$2\n{body}\n"),
        );
        shell.into()
    }
}

fn path(entries: &[&Path]) -> OsString {
    std::env::join_paths(
        entries
            .iter()
            .copied()
            .chain([Path::new("/usr/bin"), Path::new("/bin")]),
    )
    .unwrap()
}

fn search(desktop_path: OsString) -> InstallationSearch {
    InstallationSearch {
        settings_path: None,
        desktop_path,
        common_bins: vec![],
        nvm_root: None,
    }
}

fn profile() -> EffectiveProfile {
    EffectiveProfile {
        label: "implementer".into(),
        configured: forge_core::AgentSelection {
            runtime: forge_core::AgentRuntime::ClaudeCode,
            model: None,
            reasoning: None,
        },
        model: None,
        reasoning: None,
        supported_reasoning: vec![],
        problems: vec![],
    }
}

/// What a discovered, launched Claude Code session and a prepared Pi session receive as PATH.
fn received(resolved: OsString) -> (PathBuf, String, Vec<String>) {
    let claude = ClaudeCode {
        search: search(resolved.clone()),
        data_dir: None,
    };
    let installation = claude.discover().unwrap();
    let bin = Path::new(&installation.executable).parent().unwrap().to_path_buf();
    let worktree = bin.join("worktree");
    fs::create_dir(&worktree).unwrap();
    let mut session: Box<dyn AgentSession> = claude
        .launch(
            &installation.executable,
            worktree.to_str().unwrap(),
            &profile(),
            None,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap_or_else(|e| panic!("{}", e.message));
    session.initialize().unwrap();
    drop(session);
    let env: Value = serde_json::from_str(
        fs::read_to_string(bin.join("env.jsonl"))
            .unwrap()
            .lines()
            .next()
            .unwrap(),
    )
    .unwrap();
    let tuple = InstalledPi::with_environment(None, resolved, vec![], None)
        .discover()
        .unwrap();
    (bin, env["PATH"].as_str().unwrap().into(), tuple.path_entries)
}

fn entries(path: &OsString) -> Vec<String> {
    std::env::split_paths(path)
        .map(|p| p.to_str().unwrap().into())
        .collect()
}

#[test]
fn agents_receive_the_path_the_login_shell_prints_past_its_banner() {
    let machine = Machine::new();
    let desktop = path(&[&machine.bin("desktop-bin")]);
    let login = path(&[&machine.bin("login-bin")]);
    let shell = machine.shell(&format!(
        "echo 'Welcome back!'\nPATH='{}'; export PATH\nexec /bin/sh -c \"$CMD\"",
        login.to_str().unwrap()
    ));
    let resolved = login_shell_path(Some(shell), TIMEOUT, desktop);
    assert_eq!(resolved, login);
    let (bin, claude_path, pi_entries) = received(resolved);
    assert_eq!(
        bin,
        machine.root.join("login-bin"),
        "Claude Code discovery searches the login PATH"
    );
    assert_eq!(claude_path, login.to_str().unwrap());
    assert_eq!(pi_entries, entries(&login));
}

#[test]
fn a_failing_silent_or_hanging_login_shell_keeps_the_desktop_path_without_blocking() {
    for (case, body) in [
        ("fails", "/bin/sh -c \"$CMD\"; exit 3"),
        ("prints nothing", "exit 0"),
        ("hangs", "/bin/sh -c \"$CMD\"; sleep 30"),
    ] {
        let machine = Machine::new();
        let desktop = path(&[&machine.bin("desktop-bin")]);
        machine.bin("login-bin");
        let started = Instant::now();
        let resolved = login_shell_path(Some(machine.shell(body)), TIMEOUT, desktop.clone());
        assert!(
            started.elapsed() < TIMEOUT + Duration::from_secs(2),
            "{case}: resolution blocked for {:?}",
            started.elapsed()
        );
        assert_eq!(resolved, desktop, "{case}");
        let (bin, claude_path, pi_entries) = received(resolved);
        assert_eq!(bin, machine.root.join("desktop-bin"), "{case}");
        assert_eq!(claude_path, desktop.to_str().unwrap(), "{case}");
        assert_eq!(pi_entries, entries(&desktop), "{case}");
    }
}

#[test]
fn without_a_login_shell_the_desktop_path_is_kept() {
    assert_eq!(login_shell_path(None, TIMEOUT, "/usr/bin".into()), "/usr/bin");
}

#[test]
fn forge_cli_preflight_passes_when_executable_and_fails_closed_when_absent_non_executable_or_invalid() {
    let machine = Machine::new();
    let bin = machine.root.join("forge-bin");
    fs::create_dir(&bin).unwrap();
    let forge = bin.join("forge");

    // Absent -> fail closed
    let err = super::installations::verify_forge_cli(&path(&[&bin])).unwrap_err();
    assert!(err.contains("forge"), "expected actionable forge CLI error, got: {err}");

    // Present but not executable -> fail closed
    fs::write(&forge, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&forge, fs::Permissions::from_mode(0o644)).unwrap();
    let err = super::installations::verify_forge_cli(&path(&[&bin])).unwrap_err();
    assert!(err.contains("forge"), "expected actionable forge CLI error, got: {err}");

    // Executable but exits non-zero -> fail closed
    fs::write(&forge, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&forge, fs::Permissions::from_mode(0o755)).unwrap();
    let err = super::installations::verify_forge_cli(&path(&[&bin])).unwrap_err();
    assert!(
        err.contains("forge version"),
        "expected version failure error, got: {err}"
    );

    // Executable but outputs non-Forge text (e.g. Foundry's `forge`) -> fail closed
    fs::write(&forge, "#!/bin/sh\necho 'forge 0.2.0 (foundry)'\n").unwrap();
    fs::set_permissions(&forge, fs::Permissions::from_mode(0o755)).unwrap();
    let err = super::installations::verify_forge_cli(&path(&[&bin])).unwrap_err();
    assert!(err.contains("JSON"), "expected non-Forge JSON error, got: {err}");

    // Executable with unexpected JSON shape -> fail closed
    fs::write(&forge, "#!/bin/sh\necho '{\"ok\":false}'\n").unwrap();
    fs::set_permissions(&forge, fs::Permissions::from_mode(0o755)).unwrap();
    let err = super::installations::verify_forge_cli(&path(&[&bin])).unwrap_err();
    assert!(
        err.contains("not Forge's CLI"),
        "expected non-Forge CLI error, got: {err}"
    );

    // Valid Forge CLI stub -> passes
    super::installations::write_forge_cli_stub(&bin);
    let found = super::installations::verify_forge_cli(&path(&[&bin])).unwrap();
    assert_eq!(found, forge);
}
