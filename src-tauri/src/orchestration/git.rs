use std::{ffi::OsString, path::Path, process::Command, sync::OnceLock};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct GitSelection {
    pub repository: String,
    pub starting_ref: String,
    pub feature_branch: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct GitStartingPoint {
    pub repository: String,
    pub starting_ref: String,
    pub commit: String,
    /// Branch the feature branch was created from; none for a tag, commit or detached HEAD.
    pub base_branch: Option<String>,
}

#[cfg(test)]
use super::test_git::program;
#[cfg(not(test))]
fn program() -> &'static str {
    "git"
}

pub(super) fn command(repository: &Path) -> Command {
    let mut command = Command::new(program());
    // The desktop's inherited Git overrides must not redirect the selected repository.
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    command
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        // Desktop Git never waits on a terminal for credentials; it fails and reports instead.
        .env("GIT_TERMINAL_PROMPT", "0")
        // Refusals are recognised by Git's English wording; the UI is English too.
        .env("LC_ALL", "C")
        .arg("-C")
        .arg(repository);
    // Filters (Git LFS), signing programs and hooks need the login-shell PATH a Dock launch lacks.
    if let Some(path) = DESKTOP_PATH.get() {
        command.env("PATH", path);
    }
    command
}

// Only read-only Git plumbing is admitted here; preparation never changes refs or worktrees.
pub(super) fn read(repository: &Path, args: &[&str]) -> std::result::Result<String, String> {
    read_exact(repository, args).map(|text| text.trim().into())
}

static DESKTOP_PATH: OnceLock<OsString> = OnceLock::new();

/// Gives every Git command the desktop PATH resolved at app start; tests keep the inherited PATH.
pub fn use_desktop_path(path: OsString) {
    let _ = DESKTOP_PATH.set(path);
}

/// Operator Git (FG-135) may fetch missing objects on demand in a partial clone, unlike the
/// managed worktrees and admission reads that `command` serves.
pub(super) fn operator(repository: &Path) -> Command {
    let mut command = command(repository);
    command.env_remove("GIT_NO_LAZY_FETCH");
    command
}

/// Display-only reads (history, subjects, diffs): bytes in another encoding are shown lossily
/// instead of failing the whole view.
pub(super) fn read_display(repository: &Path, args: &[&str]) -> std::result::Result<String, String> {
    let output = operator(repository)
        .args(args)
        .output()
        .map_err(|error| format!("Git could not run: {error}. Install Git and retry."))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Display reads with a byte budget: stdout is streamed and Git is stopped once `limit` bytes
/// are read, so a huge diff is never produced or held in full. Returns (text, complete).
pub(super) fn read_display_limited(
    repository: &Path,
    args: &[&str],
    limit: usize,
) -> std::result::Result<(String, bool), String> {
    use std::io::Read;
    let mut child = operator(repository)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|error| format!("Git could not run: {error}. Install Git and retry."))?;
    // Drain stderr concurrently: Git blocks once a full stderr pipe is left unread.
    let mut stderr = child.stderr.take().expect("piped");
    let drain = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = stderr.read_to_end(&mut text);
        text
    });
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .expect("piped")
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes);
    let complete = bytes.len() <= limit;
    if !complete {
        let _ = child.kill();
        let _ = child.wait();
        let _ = drain.join();
        bytes.truncate(limit);
        return Ok((String::from_utf8_lossy(&bytes).into_owned(), false));
    }
    read.map_err(|error| error.to_string())?;
    let status = child.wait().map_err(|error| error.to_string())?;
    let stderr = drain.join().unwrap_or_default();
    if !status.success() {
        return Err(String::from_utf8_lossy(&stderr).trim().into());
    }
    Ok((String::from_utf8_lossy(&bytes).into_owned(), true))
}

/// Streams a `-z` walk of one ID per record and returns the index of `needle`. Git is stopped at the
/// match, and after `budget` records it is stopped and the lookup fails, so no walk is held in full.
pub(super) fn find_in_walk(
    repository: &Path,
    args: &[&str],
    needle: &str,
    budget: usize,
) -> std::result::Result<Option<usize>, String> {
    use std::io::BufRead;
    let mut child = operator(repository)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|error| format!("Git could not run: {error}. Install Git and retry."))?;
    // Drain stderr concurrently: Git blocks once a full stderr pipe is left unread.
    let mut stderr = child.stderr.take().expect("piped");
    let drain = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = std::io::Read::read_to_end(&mut stderr, &mut text);
        text
    });
    let stop = |mut child: std::process::Child, drain: std::thread::JoinHandle<Vec<u8>>| {
        let _ = child.kill();
        let _ = child.wait();
        let _ = drain.join();
    };
    let records = std::io::BufReader::new(child.stdout.take().expect("piped")).split(0);
    let mut index = 0;
    for record in records {
        let record = record.map_err(|error| error.to_string())?;
        if String::from_utf8_lossy(&record).trim() == needle {
            stop(child, drain);
            return Ok(Some(index));
        }
        index += 1;
        if index >= budget {
            stop(child, drain);
            return Err(format!(
                "The commit is not within the newest {budget} commits, so it was not looked up further."
            ));
        }
    }
    let status = child.wait().map_err(|error| error.to_string())?;
    let stderr = drain.join().unwrap_or_default();
    if !status.success() {
        return Err(String::from_utf8_lossy(&stderr).trim().into());
    }
    Ok(None)
}

pub(super) fn read_exact(repository: &Path, args: &[&str]) -> std::result::Result<String, String> {
    let output = command(repository)
        .args(args)
        .output()
        .map_err(|error| format!("Git could not run: {error}. Install Git and retry."))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().into());
    }
    String::from_utf8(output.stdout)
        .map_err(|_| "Git output is not valid UTF-8; it cannot be displayed losslessly.".into())
}

/// Operator writes (FG-135) in the project's saved repository. A non-zero exit is Git's own
/// refusal; its stderr and any stdout are returned as the reason.
pub(super) fn write(repository: &Path, args: &[&str]) -> std::result::Result<String, String> {
    write_noting(repository, args).map(|(stdout, _)| stdout)
}

/// Like [`write`], but a success also returns Git's stderr, where it puts warnings.
pub(super) fn write_noting(repository: &Path, args: &[&str]) -> std::result::Result<(String, String), String> {
    let output = operator(repository)
        .args(args)
        .output()
        .map_err(|error| format!("Git could not run: {error}. Install Git and retry."))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if output.status.success() {
        return Ok((stdout, String::from_utf8_lossy(&output.stderr).trim().to_owned()));
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    Err([stderr, stdout]
        .into_iter()
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n"))
}

pub(super) fn commit_diff(repository: &Path, base: &str, head: &str) -> Result<String, String> {
    read_exact(
        repository,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--binary",
            "--full-index",
            base,
            head,
            "--",
        ],
    )
}

pub(super) fn read_path(path: &Path, args: &[&str]) -> Result<String, String> {
    let output = read_exact(path, args)?;
    forge_core::decode_git_path(output.as_bytes())
        .map(str::to_owned)
        .ok_or_else(|| "Git returned an invalid path.".into())
}

pub(super) fn repository_root(path: &Path) -> Result<String, String> {
    if path.as_os_str().is_empty() || !path.is_dir() {
        return Err("Select an existing local Git repository directory.".into());
    }
    read_path(path, &["rev-parse", "--show-toplevel"])
        .map_err(|error| format!("Select a local Git working repository: {error}"))
}

// Packed ref names have no loose file to probe. Compare directory identities on the ref store.
pub(super) fn heads_ignores_case(repository: &Path) -> Result<bool, String> {
    use std::os::unix::fs::MetadataExt;
    let heads = repository.join(read_path(repository, &["rev-parse", "--git-path", "refs/heads"])?);
    let actual = std::fs::metadata(&heads).map_err(|e| e.to_string())?;
    match std::fs::metadata(heads.with_file_name("HEADS")) {
        Ok(other) => Ok((actual.dev(), actual.ino()) == (other.dev(), other.ino())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

pub(super) fn prepare(selection: &GitSelection) -> std::result::Result<GitStartingPoint, String> {
    let path = Path::new(&selection.repository);
    let repository = repository_root(path)?;
    let starting_ref = if selection.starting_ref.is_empty() {
        "HEAD"
    } else {
        &selection.starting_ref
    };
    let commit = starting_commit(path, starting_ref)?;
    admit_branch(path, starting_ref, &selection.feature_branch)?;
    let full = read(
        path,
        &[
            "rev-parse",
            "--symbolic-full-name",
            "--verify",
            "--end-of-options",
            starting_ref,
        ],
    )?;
    Ok(GitStartingPoint {
        repository,
        starting_ref: starting_ref.into(),
        commit,
        base_branch: base_branch(&full),
    })
}

fn base_branch(full: &str) -> Option<String> {
    let name = full.strip_prefix("refs/heads/").or_else(|| {
        full.strip_prefix("refs/remotes/")?
            .split_once('/')
            .map(|(_, name)| name)
    })?;
    (!name.is_empty()).then(|| name.into())
}

pub(super) fn ref_name_equal(left: &str, right: &str, ignore_case: bool) -> bool {
    if left.is_ascii() && right.is_ascii() {
        return left == right || ignore_case && left.eq_ignore_ascii_case(right);
    }
    #[cfg(target_os = "macos")]
    {
        use core_foundation::{
            base::{CFComparisonResult, TCFType},
            string::*,
        };
        let flags = kCFCompareNonliteral | if ignore_case { kCFCompareCaseInsensitive } else { 0 };
        let (left, right) = (CFString::new(left), CFString::new(right));
        unsafe {
            CFStringCompare(left.as_concrete_TypeRef(), right.as_concrete_TypeRef(), flags)
                == CFComparisonResult::EqualTo
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        left == right || ignore_case && left.to_lowercase() == right.to_lowercase()
    }
}

pub(super) fn admit_branch(path: &Path, starting_ref: &str, branch: &str) -> Result<(), String> {
    let reference = format!("refs/heads/{branch}");
    if branch.is_empty()
        || branch.starts_with('-')
        || branch == "HEAD"
        || read(path, &["check-ref-format", &reference]).is_err()
    {
        return Err("Enter a valid new feature branch name (for example feature/my-change).".into());
    }
    let existing = read(path, &["for-each-ref", "--format=%(refname)", "refs/heads/"])?;
    let namespace_names =
        std::iter::once(branch).chain(existing.lines().filter_map(|name| name.strip_prefix("refs/heads/")));
    let ignore_case = heads_ignores_case(path)?;
    let equal = |a: &str, b: &str| ref_name_equal(a, b, ignore_case);
    if namespace_names.into_iter().any(|name| equal(name, "forge")) {
        return Err("The forge branch conflicts with managed work branches. Choose another feature name or resolve the existing forge branch.".into());
    }
    if existing.lines().any(|name| name == reference) {
        return Err(format!(
            "Branch {branch} already exists. Choose a new feature branch name."
        ));
    }
    if equal(starting_ref, branch) {
        let full = read(
            path,
            &[
                "rev-parse",
                "--symbolic-full-name",
                "--verify",
                "--end-of-options",
                starting_ref,
            ],
        )?;
        if !full.is_empty() {
            return Err(format!(
                "Creating branch {branch} would make the starting ref ambiguous. Use {full} as the starting ref."
            ));
        }
    }
    let names = [
        reference.clone(),
        format!("logs/{reference}"),
        format!("{reference}.lock"),
    ];
    let mut args = vec!["rev-parse"];
    args.extend(names.iter().flat_map(|name| ["--git-path", name]));
    let leaves = read_path(path, &args)?;
    if leaves.split('\n').count() != names.len() {
        return Err(format!("Could not inspect the paths of branch {branch}."));
    }
    for leaf in leaves.split('\n') {
        let leaf = path.join(leaf);
        match std::fs::symlink_metadata(&leaf) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Ok(_) => {
                return Err(format!(
                    "Branch {branch} conflicts with an existing branch path: {}",
                    leaf.display()
                ));
            }
            Err(e) => {
                return Err(format!("Could not inspect branch path {}: {e}", leaf.display()));
            }
        }
    }
    // A shared prefix of whole components conflicts in either parent/child direction.
    if existing
        .lines()
        .any(|name| reference.split('/').zip(name.split('/')).all(|(a, b)| equal(a, b)))
    {
        return Err(format!(
            "Branch {branch} conflicts with an existing branch path. Choose a different name."
        ));
    }
    Ok(())
}

// Git reports ambiguous DWIM lookups on stderr even when rev-parse succeeds.
pub(super) fn starting_commit(path: &Path, reference: &str) -> Result<String, String> {
    let output = command(path)
        .args([
            "-c",
            "core.warnAmbiguousRefs=true",
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{reference}^{{commit}}"),
        ])
        .output()
        .map_err(|e| format!("Git could not run: {e}"))?;
    let diagnostics = String::from_utf8_lossy(&output.stderr);
    if let Some(name) = diagnostics
        .lines()
        .find_map(|line| line.strip_prefix("warning: refname '")?.strip_suffix("' is ambiguous."))
    {
        let candidates = [
            format!("refs/{name}"),
            format!("refs/tags/{name}"),
            format!("refs/heads/{name}"),
            format!("refs/remotes/{name}"),
            format!("refs/remotes/{name}/HEAD"),
        ];
        let refs = read(path, &["for-each-ref", "--format=%(refname)"])?;
        let matches: Vec<_> = refs
            .lines()
            .filter(|r| *r == name || candidates.iter().any(|n| n == r))
            .collect();
        return Err(format!(
            "Ambiguous starting ref {name}. Choose a full ref: {}",
            matches.join(", ")
        ));
    }
    if !output.status.success() || !diagnostics.is_empty() {
        return Err(format!(
            "Starting ref must resolve to a local commit. Check the ref: {diagnostics}"
        ));
    }
    String::from_utf8(output.stdout)
        .map(|s| s.trim().into())
        .map_err(|e| e.to_string())
}

/// The path, or its first leading folder that exists as a file, that would block Git writing `name` under `root`.
pub(super) fn occupied(root: &Path, name: &str) -> Option<String> {
    if std::fs::symlink_metadata(root.join(name)).is_ok() {
        return Some(name.to_owned());
    }
    name.match_indices('/').map(|(end, _)| &name[..end]).find_map(|folder| {
        let meta = std::fs::symlink_metadata(root.join(folder)).ok()?;
        (!meta.is_dir()).then(|| folder.to_owned())
    })
}
