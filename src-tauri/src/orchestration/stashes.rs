//! Operator stashes for a project's saved repository. Stashes are repository-wide; a push takes
//! changes from one listed worktree. Listing and showing a stash never change anything.
use std::path::Path;

use forge_core::ForgeStore;
use serde::Serialize;
use ts_rs::TS;

use super::git;
use super::local_changes::{self, LocalChanges, literal};
use super::operation_guard;
use super::repository_browser::{self, BrowseError, CommitPatch};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct Stash {
    pub id: String,
    /// Its place in the stash list, 0 for the newest.
    pub position: usize,
    pub message: String,
    /// The commit the stash was made on.
    pub base: String,
}

/// Every stash, newest first.
pub(super) fn list(root: &Path) -> Result<Vec<Stash>, String> {
    if git::read(root, &["rev-parse", "--verify", "--quiet", "refs/stash"]).is_err() {
        return Ok(Vec::new());
    }
    let text = git::read_display(
        root,
        &[
            "-c",
            "i18n.logOutputEncoding=UTF-8",
            "stash",
            "list",
            "--format=%H%x1f%P%x1f%gs",
        ],
    )?;
    Ok(text
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(3, '\x1f');
            Some((fields.next()?, fields.next()?, fields.next()?))
        })
        .enumerate()
        .map(|(position, (id, parents, message))| Stash {
            id: id.to_owned(),
            position,
            message: message.to_owned(),
            base: parents.split(' ').next().unwrap_or_default().to_owned(),
        })
        .collect())
}

/// Stashes the listed whole files (staged, unstaged and untracked parts), or everything when
/// `files` is empty, in one Git write.
pub fn push(
    store: &ForgeStore,
    prefix: &str,
    worktree: &str,
    files: &[impl AsRef<str>],
    message: &str,
) -> Result<LocalChanges, BrowseError> {
    let (path, branch) = local_changes::committed_worktree(store, prefix, worktree)?;
    let (listed, gone) = plan_push(&path, files)?;
    let mut args = vec!["stash", "push", "-q", "--include-untracked"];
    let message = message.trim();
    if !message.is_empty() {
        args.extend(["-m", message]);
    }
    args.push("--");
    args.extend(listed.iter().map(String::as_str));
    let before = tip(&path);
    let aside = SetAside::plan(&path, files, gone).map_err(BrowseError::Unavailable)?;
    let pushed = aside.unstage(&path).and_then(|()| git::write(&path, &args));
    let saved = tip(&path) != before;
    let restored = aside.restore(&path, saved);
    let done = match files {
        [] => "Stashed all changes".to_owned(),
        [one] => format!("Stashed {}", one.as_ref()),
        many => format!("Stashed {} files", many.len()),
    };
    check_push(pushed.err(), restored.err(), saved, &done, worktree)?;
    local_changes::reread_after(&path, branch, &done)
}

/// The newest stash's commit, if there is one.
fn tip(path: &Path) -> Option<String> {
    git::read(path, &["rev-parse", "--verify", "--quiet", "refs/stash"]).ok()
}

/// The pathspecs to stash, and those of them that must be unstaged first: `git stash push` saves the
/// stash and then fails on a path that is in neither the index nor the worktree.
fn plan_push(path: &Path, files: &[impl AsRef<str>]) -> Result<(Vec<String>, Vec<String>), BrowseError> {
    let deleted = staged_deletions(path, files).map_err(BrowseError::Unavailable)?;
    if let Some(kept) = deleted.iter().find(|name| still_on_disk(path, name)) {
        return Err(BrowseError::Refused(format!(
            "{kept} is staged as deleted, but a file with that name is still on disk, so a stash would lose the deletion. Commit or unstage it first; nothing changed."
        )));
    }
    // A selected file that replaced a folder already covers what was deleted in that folder.
    let covered = |name: &str| {
        deleted.iter().any(|d| d == name)
            && Path::new(name)
                .ancestors()
                .skip(1)
                .any(|folder| files.iter().any(|f| Path::new(f.as_ref()) == folder))
    };
    let listed = files
        .iter()
        .map(AsRef::as_ref)
        .filter(|name| !covered(name))
        .map(literal)
        .collect();
    let gone = deleted
        .iter()
        .filter(|name| !files.is_empty() && !covered(name) && std::fs::symlink_metadata(path.join(name)).is_err())
        .map(|name| literal(name))
        .collect();
    Ok((listed, gone))
}

/// Index entries unstaged while Git stashes, and the tree they are restored from.
struct SetAside {
    tree: String,
    /// Selected deletions; the stash keeps them once it is saved.
    gone: Vec<String>,
    /// Other files' staged changes: Git would save the whole index in the stash.
    others: Vec<String>,
}

impl SetAside {
    /// Changes nothing in the index yet.
    fn plan(path: &Path, files: &[impl AsRef<str>], gone: Vec<String>) -> Result<Self, String> {
        let mut others: Vec<String> = std::iter::once(".".to_owned())
            .chain(files.iter().map(|f| format!(":(exclude,literal){}", f.as_ref())))
            .collect();
        if files.is_empty() || on_index(path, &["diff", "--cached", "--quiet", "--"], &others).is_ok() {
            others.clear();
        }
        let tree = match gone.is_empty() && others.is_empty() {
            true => String::new(),
            false => git::read(path, &["write-tree"])?,
        };
        Ok(Self { tree, gone, others })
    }

    fn unstage(&self, path: &Path) -> Result<(), String> {
        on_index(path, &["reset", "-q", "--"], &self.gone)?;
        on_index(path, &["reset", "-q", "--"], &self.others)
    }

    fn restore(&self, path: &Path, saved: bool) -> Result<(), String> {
        let restore = ["restore", "--staged", "--source", self.tree.as_str(), "--"];
        let gone = if saved {
            Ok(())
        } else {
            on_index(path, &restore, &self.gone)
        };
        gone.and(on_index(path, &restore, &self.others)).map_err(|error| {
            format!(
                "Staged changes could not be restored: {error} They are saved in tree {}.",
                self.tree
            )
        })
    }
}

/// Runs an index command on these paths. Without paths it does nothing: Git would take every file.
fn on_index(path: &Path, head: &[&str], paths: &[String]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    let args: Vec<&str> = head.iter().copied().chain(paths.iter().map(String::as_str)).collect();
    git::write(path, &args).map(|_| ())
}

/// Says what a failed push left behind: a saved stash, an index not restored, or nothing changed.
fn check_push(
    pushed: Option<String>,
    unrestored: Option<String>,
    saved: bool,
    done: &str,
    worktree: &str,
) -> Result<(), BrowseError> {
    let index_changed = unrestored.is_some();
    let reason = pushed.into_iter().chain(unrestored).collect::<Vec<_>>().join(" ");
    match (reason.is_empty(), saved) {
        (true, true) => Ok(()),
        (true, false) => Err(BrowseError::Refused(
            "There was nothing to stash; nothing changed.".into(),
        )),
        (false, true) => Err(BrowseError::Unavailable(format!(
            "{done} and the stash was saved, but Git then failed, so the changes may also still be in {worktree}. Do not stash them again before checking. {reason}"
        ))),
        (false, false) if index_changed => Err(BrowseError::Unavailable(reason)),
        (false, false) => Err(BrowseError::Refused(reason)),
    }
}

/// The stash's tracked changes against the commit it was made on, then its untracked files.
pub fn patch(store: &ForgeStore, prefix: &str, id: &str) -> Result<CommitPatch, BrowseError> {
    let root = repository_browser::repository(store, prefix)?;
    position(&root, id)?;
    let read = || -> Result<CommitPatch, String> {
        let base = git::read(&root, &["rev-parse", &format!("{id}^1")])?;
        let mut patch = repository_browser::display_diff(&root, &base, id)?;
        if let Ok(untracked) = git::read(&root, &["rev-parse", "--verify", "--quiet", &format!("{id}^3")]) {
            let empty = git::read(&root, &["hash-object", "-t", "tree", "/dev/null"])?;
            patch += &repository_browser::display_diff(&root, &empty, &untracked)?;
        }
        Ok(CommitPatch {
            from: Some(base),
            to: id.to_owned(),
            patch,
        })
    };
    read().map_err(BrowseError::Unavailable)
}

/// Drops exactly the stash with this commit, wherever it now sits in the list.
pub fn drop(store: &ForgeStore, prefix: &str, id: &str) -> Result<(), BrowseError> {
    let root = repository_browser::repository(store, prefix)?;
    drop_exact(&root, id)
}

/// Drops `stash@{n}` for this id; if another session moved the list in between and Git dropped a
/// different stash, puts that one back and refuses.
fn drop_exact(root: &Path, id: &str) -> Result<(), BrowseError> {
    let index = position(root, id)?;
    drop_at(root, index, id)
}

pub(super) fn drop_at(root: &Path, index: usize, id: &str) -> Result<(), BrowseError> {
    let message = list(root)
        .ok()
        .and_then(|stashes| stashes.into_iter().nth(index))
        .map(|stash| stash.message)
        .unwrap_or_default();
    // "Dropped stash@{n} (<id>)"
    let output = git::write(root, &["stash", "drop", &format!("stash@{{{index}}}")]).map_err(BrowseError::Refused)?;
    let dropped = output
        .rsplit_once('(')
        .and_then(|(_, rest)| rest.strip_suffix(')'))
        .unwrap_or_default();
    if dropped == id {
        return Ok(());
    }
    if !dropped.is_empty() {
        git::write(root, &["stash", "store", "-m", &message, dropped]).map_err(|error| {
            BrowseError::Unavailable(format!(
                "Git dropped stash {dropped} by mistake and could not restore it: {error}"
            ))
        })?;
    }
    Err(BrowseError::Refused(
        "The stash list changed while deleting; nothing was deleted. Refresh and retry.".into(),
    ))
}

/// Applies the stash onto the worktree, then with `pop` drops it. A stash that would conflict (a
/// tracked merge conflict or an untracked file already present) is refused before Git writes
/// anything, so HEAD, the index, files and the stash stay as they were. Unlike merge and rebase
/// there is nothing to abort: `git stash apply` has no abort.
pub fn apply(
    store: &ForgeStore,
    prefix: &str,
    worktree: &str,
    id: &str,
    pop: bool,
) -> Result<LocalChanges, BrowseError> {
    let (path, branch) = local_changes::committed_worktree(store, prefix, worktree)?;
    let action = if pop { "Pop" } else { "Apply" };
    operation_guard::refuse_in_progress(&path, action)?;
    // Every read and the apply use the commit id: stash@{n} can shift if another session pushes a stash.
    position(&path, id)?;
    let snapshot = snapshot(&path).map_err(BrowseError::Unavailable)?;
    let mut paths = conflicts(&path, id, &snapshot).map_err(BrowseError::Unavailable)?;
    paths.extend(untracked_collisions(&path, id).map_err(BrowseError::Unavailable)?);
    if !paths.is_empty() {
        return Err(BrowseError::Refused(format!(
            "The stash conflicts with {} in {worktree}; {action} changed nothing and kept the stash.",
            paths.join(", ")
        )));
    }
    let before = state(&path, &snapshot).map_err(BrowseError::Unavailable)?;
    if let Err(error) = git::write(&path, &["stash", "apply", "-q", id]) {
        // Never report "changed nothing" for an apply Git left half done.
        let after = self::snapshot(&path);
        return Err(match after.and_then(|snapshot| state(&path, &snapshot)) {
            Ok(after) if after == before => {
                BrowseError::Refused(format!("{error} {action} changed nothing and kept the stash."))
            }
            _ => BrowseError::Unavailable(format!(
                "{action} failed partway and may have changed files in {worktree}; the stash was kept. {error}"
            )),
        });
    }
    let applied = format!("Applied {}", stash_label(id));
    if pop {
        // The list may have moved while applying; drop by id.
        let dropped = drop_exact(&path, id);
        if let Err(error) = dropped {
            let reason = error.to_string();
            return Err(BrowseError::Unavailable(format!(
                "{applied}, but the stash could not be deleted: {reason} Do not pop it again."
            )));
        }
    }
    local_changes::reread_after(&path, branch, &format!("{action} succeeded"))
}

/// The listed files, or every file when none is listed, that the index deletes; a rename's old name counts.
fn staged_deletions(path: &Path, files: &[impl AsRef<str>]) -> Result<Vec<String>, String> {
    let literals: Vec<String> = files.iter().map(|f| literal(f.as_ref())).collect();
    let mut args = vec![
        "diff",
        "--cached",
        "--name-only",
        "--diff-filter=D",
        "--no-renames",
        "-z",
        "--",
    ];
    args.extend(literals.iter().map(String::as_str));
    let names = git::read_exact(path, &args)?;
    Ok(names.split('\0').filter(|n| !n.is_empty()).map(str::to_owned).collect())
}

/// Whether a file answers to this name: one kept by `git rm --cached`, or its new name after a
/// letter-case rename on a case-insensitive disk. A folder in its place, or a path that only
/// resolves through a symlinked folder, does not count.
fn still_on_disk(root: &Path, name: &str) -> bool {
    std::fs::symlink_metadata(root.join(name)).is_ok_and(|meta| !meta.is_dir())
        && !Path::new(name)
            .ancestors()
            .skip(1)
            .filter(|folder| !folder.as_os_str().is_empty())
            .any(|folder| root.join(folder).is_symlink())
}

fn stash_label(id: &str) -> &str {
    id.get(..7).unwrap_or(id)
}

/// `stash create` snapshots tracked files without changing them; empty when clean.
fn snapshot(path: &Path) -> Result<String, String> {
    // It fails without a message when a file was touched but not changed, unless the index is
    // refreshed first. The refresh itself exits non-zero whenever a file really changed.
    let _ = git::write(path, &["update-index", "-q", "--refresh"]);
    git::read(path, &["stash", "create"])
}

/// The worktree's tracked changes and untracked files, to tell whether a failed write changed them.
/// `snapshot` is a `stash create` commit: its tree ids change when any tracked content does.
fn state(path: &Path, snapshot: &str) -> Result<String, String> {
    let status = git::read_exact(path, &["status", "--porcelain", "-z", "--untracked-files=all"])?;
    if snapshot.is_empty() {
        return Ok(status);
    }
    let trees = git::read(
        path,
        &[
            "rev-parse",
            &format!("{snapshot}^{{tree}}"),
            &format!("{snapshot}^2^{{tree}}"),
        ],
    )?;
    Ok(status + &trees)
}

/// The stash's untracked files that already exist in the worktree; Git refuses to overwrite them,
/// but only after it has applied the tracked changes.
fn untracked_collisions(path: &Path, stash: &str) -> Result<Vec<String>, String> {
    let untracked = format!("{stash}^3");
    if git::read(path, &["rev-parse", "--verify", "--quiet", &untracked]).is_err() {
        return Ok(Vec::new());
    }
    let names = git::read_exact(path, &["ls-tree", "-r", "-z", "--name-only", &untracked])?;
    let mut taken: Vec<String> = names
        .split('\0')
        .filter(|name| !name.is_empty())
        .filter_map(|name| git::occupied(path, name))
        .collect();
    taken.dedup();
    Ok(taken)
}

/// Paths a three-way merge of the stash onto the worktree's current files would leave conflicted.
fn conflicts(path: &Path, stash: &str, snapshot: &str) -> Result<Vec<String>, String> {
    let ours = if snapshot.is_empty() { "HEAD" } else { snapshot };
    let base = format!("{stash}^1");
    let output = git::operator(path)
        .args([
            "merge-tree",
            "--write-tree",
            "--name-only",
            "-z",
            "--merge-base",
            &base,
            ours,
            stash,
        ])
        .output()
        .map_err(|error| format!("Git could not run: {error}."))?;
    match output.status.code() {
        Some(0) => Ok(Vec::new()),
        // Exit 1: the tree, the conflicted paths, an empty field, then informational messages.
        Some(1) => Ok(String::from_utf8_lossy(&output.stdout)
            .split('\0')
            .skip(1)
            .take_while(|p| !p.is_empty())
            .map(str::to_owned)
            .collect()),
        _ => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            // `merge-tree --merge-base` arrived in Git 2.40.
            if stderr.contains("unknown option") {
                return Err("Stash Apply and Pop need Git 2.40 or newer.".into());
            }
            Err(stderr.trim().into())
        }
    }
}

fn position(root: &Path, id: &str) -> Result<usize, BrowseError> {
    list(root)
        .map_err(BrowseError::Unavailable)?
        .iter()
        .position(|stash| stash.id == id)
        .ok_or_else(|| BrowseError::Refused("That stash no longer exists; refresh to see the current stashes.".into()))
}
