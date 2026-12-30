//! Operator local changes for one explicitly selected worktree of a project's saved repository.
//! Staged is HEAD against the index; Unstaged is the index against files on disk, including
//! untracked files. Writes change only that worktree's index or commit exactly that index.
//! Nothing here consults work-group ownership: Git's own checks decide success or refusal.
use std::path::{Path, PathBuf};

use forge_core::ForgeStore;
use serde::Serialize;
use ts_rs::TS;

use super::git;
use super::repository_browser::{self, BrowseError, Worktree};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct ChangedFile {
    pub path: String,
    pub patch: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct LocalChanges {
    pub worktree: String,
    pub branch: Option<String>,
    pub staged: Vec<ChangedFile>,
    pub unstaged: Vec<ChangedFile>,
    /// None when the worktree has no commits yet, so there is nothing to amend.
    pub head: Option<HeadCommit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct HeadCommit {
    pub commit: String,
    pub message: String,
    /// HEAD is reachable from its upstream tip, so amending it will need a forced push.
    pub published: bool,
}

/// Display diffs: a binary file is named ("Binary files … differ"), never sent as a literal.
/// Paths stay unquoted and prefixes fixed so headings match the listed names whatever the
/// operator's own Git configuration says.
const DIFF: [&str; 8] = [
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
    "--full-index",
    "--no-renames",
    "--submodule=short",
    "--src-prefix=a/",
    "--dst-prefix=b/",
];

/// Resolves a worktree only if Git lists it for the saved repository.
fn listed(store: &ForgeStore, prefix: &str, worktree: &str) -> Result<Worktree, BrowseError> {
    let root = repository_browser::repository(store, prefix)?;
    repository_browser::listed_worktree(&root, worktree)
}

/// The listed worktree's path and branch.
fn selected_worktree(
    store: &ForgeStore,
    prefix: &str,
    worktree: &str,
) -> Result<(PathBuf, Option<String>), BrowseError> {
    let item = listed(store, prefix, worktree)?;
    Ok((PathBuf::from(item.path), item.branch))
}

/// `selected_worktree` for a write that needs a head commit.
pub(super) fn committed_worktree(
    store: &ForgeStore,
    prefix: &str,
    worktree: &str,
) -> Result<(PathBuf, Option<String>), BrowseError> {
    let item = listed(store, prefix, worktree)?;
    item.needs_head()?;
    Ok((PathBuf::from(item.path), item.branch))
}

pub fn read(store: &ForgeStore, prefix: &str, worktree: &str) -> Result<LocalChanges, BrowseError> {
    let (path, branch) = selected_worktree(store, prefix, worktree)?;
    read_changes(&path, branch).map_err(BrowseError::Unavailable)
}

fn names(path: &Path, args: &[&str]) -> Result<Vec<String>, String> {
    let list = git::read_exact(path, args)?;
    Ok(list
        .split('\0')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect())
}

/// One `git diff` for a whole list, split into per-file patches. `--name-only -z` and the patch
/// list the same paths in the same order; a file's patch starts with `diff --git`, `diff --cc`
/// (a conflict) or `* Unmerged path` (an unmerged index entry).
fn tracked_changes(path: &Path, cached: bool) -> Result<Vec<ChangedFile>, String> {
    let mut args = vec!["diff"];
    if cached {
        args.push("--cached");
    }
    let mut list = args.clone();
    list.extend(["--name-only", "-z", "--no-renames"]);
    let mut files = names(path, &list)?;
    // An unmerged path is named once per conflict stage but has one patch.
    files.dedup();
    args.extend(DIFF);
    // Display only: a file in another encoding must not hide the whole list.
    // Files over the big-file threshold are named as binary by Git without diffing them.
    // Read at most the view's total budget; files past it are named from the list above.
    let (patch, complete) = git::read_display_limited(
        path,
        &[
            &[
                "-c",
                "core.quotePath=false",
                "-c",
                "core.bigFileThreshold=1m",
                "-c",
                "diff.suppressBlankEmpty=false",
            ][..],
            &args,
        ]
        .concat(),
        MAX_TOTAL,
    )?;
    let mut sections = repository_browser::split_files(&patch);
    // Names and patches come from two Git runs; a worktree changing in between must not pair a
    // name with another file's patch.
    let heads = |name: &str| {
        // Git prints `* Unmerged path` with the raw name; the other headers quote it.
        let (a, b, n) = (quoted(&format!("a/{name}")), quoted(&format!("b/{name}")), quoted(name));
        [
            format!("diff --git {a} {b}\n"),
            format!("diff --cc {n}\n"),
            format!("* Unmerged path {name}\n"),
        ]
    };
    if !complete {
        // The last section read may be cut short; it and every unread file are named only.
        sections.pop();
        let read = sections.len().min(files.len());
        sections.extend(files[read..].iter().map(|name| {
            format!(
                "diff --git {} {}\nPatch too large to show; too many changes are listed.\n",
                quoted(&format!("a/{name}")),
                quoted(&format!("b/{name}"))
            )
        }));
    }
    if sections.len() != files.len()
        || files
            .iter()
            .zip(&sections)
            .any(|(name, section)| !heads(name).iter().any(|h| section.starts_with(h.as_str())))
    {
        return Err("Git listed changed files and patches that do not match; refresh and retry.".into());
    }
    Ok(files
        .into_iter()
        .zip(sections)
        .map(|(path, patch)| ChangedFile {
            patch: capped(patch),
            path,
        })
        .collect())
}

/// A path as Git prints it in patch headers: C-quoted when it holds `"`, `\\` or a control
/// character (core.quotePath=false leaves other bytes alone).
fn quoted(path: &str) -> String {
    if !path.chars().any(|c| c == '"' || c == '\\' || c.is_ascii_control()) {
        return path.to_owned();
    }
    let mut out = String::from("\"");
    for c in path.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\x0b' => out.push_str("\\v"),
            '\x0c' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            c if c.is_ascii_control() => out.push_str(&format!("\\{:03o}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A tracked patch over MAX_SHOWN keeps its header lines and is otherwise named, as for an
/// untracked file, so staging a large file does not send it to the view on every refresh.
fn capped(patch: String) -> String {
    if patch.len() as u64 <= MAX_SHOWN {
        return patch;
    }
    let header: String = patch
        .split_inclusive('\n')
        .take_while(|line| !line.starts_with("@@"))
        .collect();
    format!(
        "{header}Patch too large to show ({:.1} MB).\n",
        patch.len() as f64 / 1_048_576.0
    )
}

/// Git decides "binary" from the first 8000 bytes.
const BINARY_PROBE: usize = 8000;

/// Larger untracked files are named, not read and sent to the view on every refresh.
const MAX_SHOWN: u64 = 1024 * 1024;

/// The patch Git shows for a new entry, built without one Git process per untracked file. A
/// symlink shows its target (mode 120000); an entry that cannot be read as a file, such as a
/// nested repository, gets a one-line note instead of failing the whole list.
fn untracked_patch(path: &Path, file: &str) -> String {
    let full = path.join(file);
    let header = |mode: &str| format!("diff --git a/{file} b/{file}\nnew file mode {mode}\n");
    let meta = match std::fs::symlink_metadata(&full) {
        Ok(meta) => meta,
        Err(error) => return format!("{}Cannot show {file}: {error}.\n", header("100644")),
    };
    if meta.file_type().is_symlink() {
        let target = std::fs::read_link(&full)
            .map(|t| t.to_string_lossy().into_owned())
            .unwrap_or_default();
        return header("120000") + &text_body(file, &target);
    }
    if !meta.is_file() {
        return format!(
            "{}Untracked directory or repository {file}; stage it to see its files.\n",
            header("160000")
        );
    }
    use std::os::unix::fs::PermissionsExt;
    let mode = if meta.permissions().mode() & 0o111 != 0 {
        "100755"
    } else {
        "100644"
    };
    let patch = header(mode);
    if meta.len() > MAX_SHOWN {
        return format!(
            "{patch}File too large to show ({:.1} MB); stage it to commit it.\n",
            meta.len() as f64 / 1_048_576.0
        );
    }
    let bytes = match std::fs::read(&full) {
        Ok(bytes) => bytes,
        Err(error) => {
            return format!(
                "{patch}Cannot show {file}: {error}.
"
            );
        }
    };
    if bytes[..bytes.len().min(BINARY_PROBE)].contains(&0) {
        return patch
            + &format!(
                "Binary files /dev/null and b/{file} differ
"
            );
    }
    if bytes.is_empty() {
        return patch;
    }
    patch + &text_body(file, &String::from_utf8_lossy(&bytes))
}

fn text_body(file: &str, text: &str) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let count = if lines.len() == 1 {
        String::new()
    } else {
        format!(",{}", lines.len())
    };
    let mut body = format!("--- /dev/null\n+++ b/{file}\n@@ -0,0 +1{count} @@\n");
    for line in lines {
        body.push('+');
        body.push_str(line);
    }
    if !text.ends_with('\n') {
        body.push_str("\n\\ No newline at end of file\n");
    }
    body
}

/// Total patch text sent for one Local changes read.
const MAX_TOTAL: usize = 2 * 1024 * 1024;

fn named_only(patch: &str) -> String {
    // A patch already reduced to its header and a size note keeps its single note.
    if patch.contains("too large to show") && !patch.contains("\n@@") {
        return patch.to_owned();
    }
    let header: String = patch
        .split_inclusive('\n')
        .take_while(|l| !l.starts_with("@@") && !l.starts_with("--- "))
        .collect();
    format!("{header}Patch too large to show; too many changes are listed.\n")
}

fn read_changes(path: &Path, branch: Option<String>) -> Result<LocalChanges, String> {
    // Before the lists, so a commit made while they are read is refused as one that was not shown.
    let head = head_commit(path)?;
    let mut staged = tracked_changes(path, true)?;
    let unstaged = tracked_changes(path, false)?;
    let untracked = names(path, &["ls-files", "--others", "--exclude-standard", "-z"])?;
    // Untracked patches are built inside the budget loop, so files past the limit are never read.
    let mut unstaged: Vec<(bool, ChangedFile)> = unstaged
        .into_iter()
        .map(|file| (false, file))
        .chain(untracked.into_iter().map(|path| {
            (
                true,
                ChangedFile {
                    path,
                    patch: String::new(),
                },
            )
        }))
        .collect();
    unstaged.sort_by(|a, b| a.1.path.cmp(&b.1.path));
    // The view shows one file at a time; past MAX_TOTAL, later files are named, not sent.
    let mut total = 0;
    for file in staged.iter_mut() {
        total += file.patch.len();
        if total > MAX_TOTAL {
            file.patch = named_only(&file.patch);
        }
    }
    for (untracked, file) in unstaged.iter_mut() {
        if *untracked {
            file.patch = if total > MAX_TOTAL {
                format!("diff --git a/{0} b/{0}\nnew file mode 100644\n", file.path)
            } else {
                untracked_patch(path, &file.path)
            };
        }
        total += file.patch.len();
        if total > MAX_TOTAL {
            file.patch = named_only(&file.patch);
        }
    }
    let unstaged: Vec<ChangedFile> = unstaged.into_iter().map(|(_, file)| file).collect();
    Ok(LocalChanges {
        worktree: path.to_string_lossy().into_owned(),
        branch,
        staged,
        unstaged,
        head,
    })
}

fn head_commit(path: &Path) -> Result<Option<HeadCommit>, String> {
    let Ok(commit) = git::read(path, &["rev-parse", "--verify", "--quiet", "HEAD"]) else {
        return Ok(None);
    };
    let message = git::read(
        path,
        &[
            "-c",
            "i18n.logOutputEncoding=UTF-8",
            "log",
            "-1",
            "--no-show-signature",
            "--format=%B",
            &commit,
        ],
    )?;
    // No upstream (or a detached HEAD) means nothing was pushed that amending would rewrite.
    let published = match git::read(path, &["rev-parse", "--verify", "--quiet", "HEAD@{upstream}"]) {
        Ok(upstream) => super::repository_pull::is_ancestor(path, &commit, &upstream)?,
        Err(_) => false,
    };
    Ok(Some(HeadCommit {
        commit,
        message,
        published,
    }))
}

/// Rereads after a write Git already completed; a failed reread must not read as a failed write.
pub(super) fn reread_after(path: &Path, branch: Option<String>, done: &str) -> Result<LocalChanges, BrowseError> {
    read_changes(path, branch).map_err(|error| {
        BrowseError::Unavailable(format!(
            "{done}, but Local changes could not be reread: {error} Refresh to see them."
        ))
    })
}

fn write(path: &Path, args: &[&str]) -> Result<(), BrowseError> {
    git::write(path, args).map(drop).map_err(BrowseError::Refused)
}

pub(super) fn literal(file: &str) -> String {
    format!(":(literal){file}")
}

/// One write over every listed path; the list is never empty.
fn write_paths(path: &Path, args: &[&str], files: &[impl AsRef<str>]) -> Result<(), BrowseError> {
    if files.is_empty() {
        return Err(BrowseError::Refused("Select at least one file.".into()));
    }
    let literals: Vec<String> = files.iter().map(|f| literal(f.as_ref())).collect();
    let mut all = args.to_vec();
    all.push("--");
    all.extend(literals.iter().map(String::as_str));
    write(path, &all)
}

fn described(files: &[impl AsRef<str>]) -> String {
    match files {
        [one] => one.as_ref().to_owned(),
        many => format!("{} files", many.len()),
    }
}

/// Stages whole files as they are on disk, including new or deleted files, in one Git write.
pub fn stage(
    store: &ForgeStore,
    prefix: &str,
    worktree: &str,
    files: &[impl AsRef<str>],
) -> Result<LocalChanges, BrowseError> {
    let (path, branch) = selected_worktree(store, prefix, worktree)?;
    write_paths(&path, &["add", "--all"], files)?;
    reread_after(&path, branch, &format!("Staged {}", described(files)))
}

/// Returns the files' index entries to HEAD in one Git write; files on disk are not touched.
pub fn unstage(
    store: &ForgeStore,
    prefix: &str,
    worktree: &str,
    files: &[impl AsRef<str>],
) -> Result<LocalChanges, BrowseError> {
    let (path, branch) = selected_worktree(store, prefix, worktree)?;
    // Without a first commit, `reset HEAD` resets the entries against the empty tree.
    write_paths(&path, &["reset", "-q", "HEAD"], files)?;
    reread_after(&path, branch, &format!("Unstaged {}", described(files)))
}

/// `checkout-index -f` replaces whatever is in the way: a folder at a file's path with everything in it, or a
/// file or link where a parent folder belongs. `clean` likewise empties a folder named as a file.
fn refuse_unlisted_deletions(root: &Path, tracked: &[&str], files: &[&str]) -> Result<(), BrowseError> {
    let mut lost = std::collections::BTreeSet::new();
    for name in tracked {
        let blocking = name
            .match_indices('/')
            .map(|(end, _)| &name[..end])
            .find(|folder| std::fs::symlink_metadata(root.join(folder)).is_ok_and(|meta| !meta.is_dir()));
        lost.extend(blocking.map(str::to_owned));
    }
    for name in files {
        if std::fs::symlink_metadata(root.join(name)).is_ok_and(|meta| meta.is_dir()) {
            files_below(root, &root.join(name), &mut lost)
                .map_err(|error| BrowseError::Refused(format!("Cannot check the folder {name}: {error}.")))?;
        }
    }
    for name in files {
        lost.remove(*name);
    }
    if lost.is_empty() {
        return Ok(());
    }
    let shown: Vec<&str> = lost.iter().take(MAX_NAMED).map(String::as_str).collect();
    let more = match lost.len() - shown.len() {
        0 => String::new(),
        count => format!(" and {count} more"),
    };
    Err(BrowseError::Refused(format!(
        "Discard would delete untracked files: {}{more}. Move or discard them first.",
        shown.join(", ")
    )))
}

/// A folder such as `node_modules` can hold more names than a message can show.
const MAX_NAMED: usize = 50;

fn files_below(root: &Path, folder: &Path, found: &mut std::collections::BTreeSet<String>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            files_below(root, &path, found)?;
        } else {
            let name = path.strip_prefix(root).unwrap_or(&path);
            found.insert(name.to_string_lossy().into_owned());
        }
    }
    Ok(())
}

/// Returns tracked files to their index state and deletes untracked ones; the index is not touched.
/// Refuses before any write when that would delete files other than the listed ones.
pub fn discard(
    store: &ForgeStore,
    prefix: &str,
    worktree: &str,
    files: &[impl AsRef<str>],
) -> Result<LocalChanges, BrowseError> {
    let (path, branch) = selected_worktree(store, prefix, worktree)?;
    if files.is_empty() {
        return Err(BrowseError::Refused("Select at least one file.".into()));
    }
    let mut list = vec!["ls-files", "--stage", "-z", "--"];
    let literals: Vec<String> = files.iter().map(|f| literal(f.as_ref())).collect();
    list.extend(literals.iter().map(String::as_str));
    let entries = names(&path, &list).map_err(BrowseError::Unavailable)?;
    // A pathspec also matches files below it; only the selected names themselves are restored.
    let selected: Vec<(&str, &str)> = entries
        .iter()
        .filter_map(|entry| entry.split_once('\t'))
        .filter(|(_, name)| files.iter().any(|file| file.as_ref() == *name))
        .collect();
    let tracked: Vec<&str> = selected.iter().map(|(_, name)| *name).collect();
    let submodule = |file: &str| {
        selected
            .iter()
            .any(|(entry, name)| *name == file && entry.starts_with("160000"))
    };
    // A submodule and an untracked repository (listed with a final slash) are folders already, and are left alone.
    let expected_files: Vec<&str> = files
        .iter()
        .map(AsRef::as_ref)
        .filter(|file| !file.ends_with('/') && !submodule(file))
        .collect();
    refuse_unlisted_deletions(&path, &tracked, &expected_files)?;
    if !tracked.is_empty() {
        // checkout-index takes literal paths, not pathspecs, and writes the index version.
        let mut restore = vec!["checkout-index", "-f", "--"];
        restore.extend(&tracked);
        write(&path, &restore)?;
    }
    // clean only removes untracked files, so the tracked ones restored above are kept.
    write_paths(&path, &["clean", "-f", "-q"], files)?;
    reread_after(&path, branch, &format!("Discarded {}", described(files)))
}

/// A listed file's path on disk; refuses paths that could leave the worktree.
pub fn file_path(store: &ForgeStore, prefix: &str, worktree: &str, file: &str) -> Result<PathBuf, BrowseError> {
    let (path, _) = selected_worktree(store, prefix, worktree)?;
    let relative = Path::new(file);
    if file.is_empty()
        || !relative
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return Err(BrowseError::Refused(format!(
            "{file} is not a path inside the worktree."
        )));
    }
    Ok(path.join(relative))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct CommittedChanges {
    pub commit: String,
    pub branch: Option<String>,
    pub changes: LocalChanges,
}

/// Commits exactly the index as it stands; nothing is staged implicitly.
/// `shown_commit` is `None` for a worktree shown without commits.
pub fn commit(
    store: &ForgeStore,
    prefix: &str,
    worktree: &str,
    shown_branch: Option<&str>,
    shown_commit: Option<&str>,
    message: &str,
) -> Result<CommittedChanges, BrowseError> {
    let item = listed(store, prefix, worktree)?;
    item.still_shown(shown_branch, shown_commit, "Refresh, then commit again.")?;
    record(item, message, &[])
}

/// Replaces HEAD with a commit of exactly the index; with nothing staged only the message changes.
/// `shown_commit` is the commit the operator chose to amend; a newer one is never replaced.
pub fn amend(
    store: &ForgeStore,
    prefix: &str,
    worktree: &str,
    shown_branch: Option<&str>,
    shown_commit: Option<&str>,
    message: &str,
) -> Result<CommittedChanges, BrowseError> {
    let item = listed(store, prefix, worktree)?;
    item.needs_head()?;
    item.still_shown(
        shown_branch,
        shown_commit,
        "Refresh, then untick and tick Amend to amend the latest commit.",
    )?;
    record(item, message, &["--amend"])
}

fn record(item: Worktree, message: &str, options: &[&str]) -> Result<CommittedChanges, BrowseError> {
    let (path, branch) = (PathBuf::from(item.path), item.branch);
    if message.trim().is_empty() {
        return Err(BrowseError::Refused("Enter a commit message.".into()));
    }
    write(&path, &[&["commit", "-q"][..], options, &["-m", message]].concat())?;
    let commit = git::read(&path, &["rev-parse", "HEAD"]).map_err(BrowseError::Unavailable)?;
    let changes = reread_after(
        &path,
        branch.clone(),
        &format!("Committed {}", &commit[..7.min(commit.len())]),
    )?;
    Ok(CommittedChanges {
        commit,
        branch,
        changes,
    })
}
