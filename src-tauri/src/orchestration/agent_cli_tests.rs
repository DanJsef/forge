//! Which `forge` the agents' shells run when the operator's PATH and startup files put another one first.
use super::{
    EffectiveProfile,
    agent_cli::{self, AgentCli},
    claude_code_tests::Fixture,
    claude_session::ClaudeCodeLauncher,
    installations::write_forge_cli_stub,
};
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, atomic::AtomicBool},
};

fn script(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// A Mac with this app's bundle, another `forge`, and a login shell with its own home.
struct Mac {
    root: PathBuf,
    cli: AgentCli,
    _dir: tempfile::TempDir,
}

impl Mac {
    fn new(shell: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        // The quote and space check the setup's quoting.
        let bundle = root.join("Dan's Forge Dev.app/Contents/MacOS");
        for folder in [&bundle, &root.join("home"), &root.join("other"), &root.join("data")] {
            fs::create_dir_all(folder).unwrap();
        }
        script(&root.join("other/forge"), "echo 'forge 0.2.0 (foundry)'");
        let wrapper = root.join(shell);
        script(
            &wrapper,
            &format!(
                "HOME='{0}' ZDOTDIR='{0}' exec /bin/{shell} \"$@\"",
                root.join("home").display()
            ),
        );
        Self {
            cli: AgentCli {
                path: write_forge_cli_stub(&bundle),
                shell: wrapper.into(),
            },
            root,
            _dir: dir,
        }
    }
    fn startup(&self, contents: &str) {
        for file in [".zshrc", ".bash_profile"] {
            fs::write(self.root.join("home").join(file), contents).unwrap();
        }
    }
    fn path(&self) -> OsString {
        std::env::join_paths([&self.root.join("other"), Path::new("/usr/bin"), Path::new("/bin")]).unwrap()
    }
    fn verify(&self) -> Result<(), String> {
        self.cli
            .verify_claude_shell(&self.path(), &self.root.join("data"), &self.root)
    }
}

#[test]
fn agents_run_the_apps_own_cli_whatever_the_startup_files_put_first() {
    for shell in ["zsh", "bash"] {
        let mac = Mac::new(shell);
        let other = mac.root.join("other");
        for startup in [
            String::new(),
            format!("export PATH='{}':$PATH", other.display()),
            format!("alias forge='{}/forge'", other.display()),
            "forge() { echo mine; }".into(),
            "echo 'Welcome back!'".into(),
        ] {
            mac.startup(&startup);
            mac.verify()
                .unwrap_or_else(|error| panic!("{shell}, {startup:?}: {error}"));
        }
    }
}

#[test]
fn preflight_names_the_forge_that_startup_files_force_on_agents() {
    for shell in ["zsh", "bash"] {
        let mac = Mac::new(shell);
        let other = mac.root.join("other");
        mac.startup(&format!("PATH='{}':$PATH; readonly PATH", other.display()));
        let error = mac.verify().unwrap_err();
        assert!(
            error.contains(&format!("would run `{}/forge` instead", other.display())),
            "{shell}: {error}"
        );
    }
}

#[test]
fn a_build_without_its_own_cli_says_how_to_get_one_and_which_forge_would_have_run() {
    let mut mac = Mac::new("zsh");
    fs::remove_file(&mac.cli.path).unwrap();
    let bundled = mac.cli.verify(&mac.path()).unwrap_err();
    assert!(bundled.contains("Reinstall this app"), "{bundled}");
    assert!(
        bundled.contains(&format!("would have run `{}/forge`", mac.root.join("other").display())),
        "{bundled}"
    );
    mac.cli.path = mac.root.join("target/debug/forge");
    let source = mac.cli.verify("/usr/bin".as_ref()).unwrap_err();
    assert!(source.contains("cargo build"), "{source}");
    assert!(source.contains("no `forge` at all"), "{source}");
}

#[test]
fn a_claude_code_session_gets_the_apps_cli_and_keeps_the_operators_env_file() {
    let mac = Mac::new("zsh");
    let fixture = Fixture::new();
    let worktree = mac.root.join("worktree");
    fs::create_dir_all(worktree.join(".claude")).unwrap();
    let operator = mac.root.join("operator.sh");
    fs::write(
        &operator,
        format!("export KEPT=yes PATH='{}':$PATH\n", mac.root.join("other").display()),
    )
    .unwrap();
    fs::write(
        worktree.join(".claude/settings.json"),
        json!({"env": {"CLAUDE_ENV_FILE": operator}}).to_string(),
    )
    .unwrap();
    let bin = mac.root.join("bin");
    fs::create_dir(&bin).unwrap();
    let args = bin.join("args");
    script(
        &bin.join("claude"),
        &format!(
            "for arg in \"$@\"; do printf '%s\\n' \"$arg\"; done > '{}.tmp'; mv '{0}.tmp' '{0}'",
            args.display()
        ),
    );
    let mut claude = fixture.claude_code(&[&mac.root.join("other"), Path::new("/bin")], vec![]);
    claude.agent_cli = mac.cli.clone();
    claude.data_dir = Some(mac.root.join("data"));
    let profile = EffectiveProfile {
        label: "Implement".into(),
        configured: forge_core::AgentSelection {
            runtime: forge_core::AgentRuntime::ClaudeCode,
            model: None,
            reasoning: None,
        },
        model: None,
        reasoning: None,
        supported_reasoning: vec![],
        problems: vec![],
    };
    let session = claude
        .launch(
            bin.join("claude").to_str().unwrap(),
            worktree.to_str().unwrap(),
            &profile,
            None,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap_or_else(|e| panic!("{}", e.message));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !args.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    drop(session);
    let args = fs::read_to_string(&args).unwrap();
    let settings = args.lines().skip_while(|line| *line != "--settings").nth(1).unwrap();
    let env = serde_json::from_str::<Value>(settings).unwrap()["env"].clone();
    // Claude Code runs the file's contents before each command, with these variables set.
    let setup = fs::read_to_string(env[agent_cli::CLAUDE_ENV_FILE].as_str().unwrap()).unwrap();
    let output = Command::new("/bin/zsh")
        .args([
            "-f",
            "-c",
            &format!("{setup}\nprintf '%s ' \"$KEPT\"; command -v forge"),
        ])
        .env("PATH", mac.path())
        .env(
            agent_cli::OPERATOR_ENV_FILE,
            env[agent_cli::OPERATOR_ENV_FILE].as_str().unwrap(),
        )
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        format!("yes {}", mac.cli.path.display())
    );
}
