//! Git for building and inspecting test fixtures, shared by the orchestration tests.
use std::{path::Path, process::Command, sync::LazyLock};

/// The Git the tests run. macOS's /usr/bin/git is a launcher that takes longer than most Git commands the
/// tests run, so they call the Git it launches.
pub(super) fn program() -> &'static str {
    static GIT: LazyLock<String> = LazyLock::new(|| {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let first = std::env::split_paths(&path)
            .map(|dir| dir.join("git"))
            .find(|git| git.is_file());
        if first.is_some_and(|git| git == Path::new("/usr/bin/git"))
            && let Ok(found) = Command::new("xcrun").args(["-f", "git"]).output()
            && found.status.success()
        {
            return String::from_utf8(found.stdout).unwrap().trim().into();
        }
        "git".into()
    });
    &GIT
}

/// Git that builds and inspects test fixtures: no inherited GIT_* overrides and an empty global
/// config, so only the production Git under test reads the operator's (hostile) config.
pub(super) fn fixture_git(path: &Path) -> Command {
    let mut command = Command::new(program());
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    command.env("GIT_CONFIG_GLOBAL", "/dev/null").arg("-C").arg(path);
    command
}

/// Runs fixture Git; (succeeded, stdout, stderr).
pub(super) fn git_status(path: &Path, args: &[&str]) -> (bool, String, String) {
    let output = fixture_git(path).args(args).output().unwrap();
    (
        output.status.success(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

pub(super) fn git(path: &Path, args: &[&str]) -> String {
    let (ok, stdout, stderr) = git_status(path, args);
    assert!(ok, "{stderr}");
    stdout
}

/// Fixture Git's stdout without surrounding whitespace, for single-value reads.
pub(super) fn git_trimmed(path: &Path, args: &[&str]) -> String {
    git(path, args).trim().into()
}

/// Puts a stand-in tool on the desktop PATH only, as a Dock launch finds the operator's tools. The desktop PATH
/// is set once per process, so all tests share one tool directory; give each tool its own name.
#[cfg(unix)]
pub(super) fn desktop_tool(name: &str, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    static TOOLS: LazyLock<std::path::PathBuf> = LazyLock::new(|| {
        let tools = tempfile::tempdir().unwrap().keep();
        let mut desktop = std::ffi::OsString::from(&tools);
        desktop.push(":");
        desktop.push(std::env::var_os("PATH").unwrap_or_default());
        super::use_desktop_path(desktop);
        tools
    });
    let tool = TOOLS.join(name);
    std::fs::write(&tool, body).unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
}
