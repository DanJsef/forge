//! Operator Merge into current: merge a local or remote-tracking branch into the branch checked
//! out in one listed worktree. Fast-forwards when possible, otherwise Git's default merge commit.
//! A conflict is aborted so nothing changes.
use std::path::{Path, PathBuf};

use forge_core::ForgeStore;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::git;
use super::operation_guard;
use super::repository_browser::{BrowseError, listed_worktree, repository};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct MergeIntoCurrent {
    /// The command worktree, as listed by the repository browser.
    pub worktree: String,
    /// The branch the operator saw checked out there.
    pub current: String,
    /// A local branch name, or a remote-tracking name such as `origin/release`.
    pub source: String,
    pub remote: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MergeOutcome {
    FastForwarded {
        from: String,
        to: String,
    },
    Merged {
        from: String,
        commit: String,
    },
    UpToDate,
    /// Git stopped on conflicts; Forge aborted the merge and nothing changed.
    Conflict {
        paths: Vec<String>,
    },
    /// Git refused to start, e.g. local changes it would overwrite; nothing changed.
    Refused {
        message: String,
    },
}

pub fn merge_into_current(
    store: &ForgeStore,
    prefix: &str,
    request: &MergeIntoCurrent,
) -> Result<MergeOutcome, BrowseError> {
    let (path, name) = checked_source(store, prefix, request, "Merge")?;
    run(&path, &name).map_err(BrowseError::Unavailable)
}

/// Validates a branch-into-current request (also used by Rebase current onto this) and returns the
/// command worktree and the name to give Git: the short name when it is unambiguous.
pub(super) fn checked_source(
    store: &ForgeStore,
    prefix: &str,
    request: &MergeIntoCurrent,
    action: &str,
) -> Result<(PathBuf, String), BrowseError> {
    let root = repository(store, prefix)?;
    let worktree = listed_worktree(&root, &request.worktree)?;
    if worktree.branch.as_deref() != Some(request.current.as_str()) {
        return Err(BrowseError::Refused(format!(
            "{} no longer has {} checked out. Refresh and retry.",
            worktree.path, request.current
        )));
    }
    worktree.needs_head()?;
    let path = Path::new(&worktree.path);
    operation_guard::refuse_in_progress(path, action)?;
    let namespace = if request.remote { "refs/remotes" } else { "refs/heads" };
    let source = format!("{namespace}/{}", request.source);
    if request.source.starts_with('-') || git::read(&root, &["check-ref-format", &source]).is_err() {
        return Err(BrowseError::Refused(format!(
            "{} is not a valid branch name.",
            request.source
        )));
    }
    git::read(
        &root,
        &["rev-parse", "--verify", "--quiet", &format!("{source}^{{commit}}")],
    )
    .map_err(|_| BrowseError::Refused(format!("There is no branch named {}.", request.source)))?;
    // Git's default message names what it was given, so pass the short name when it is unambiguous.
    let full = git::read(
        &root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--symbolic-full-name",
            "--end-of-options",
            &request.source,
        ],
    );
    let name = if full.as_deref() == Ok(source.as_str()) {
        request.source.clone()
    } else {
        source
    };
    Ok((path.to_path_buf(), name))
}

pub(super) fn run(path: &Path, source: &str) -> Result<MergeOutcome, String> {
    let head = git::read(path, &["rev-parse", "--verify", "HEAD^{commit}"])?;
    let merge = git::write(
        path,
        &[
            "merge",
            "--no-edit",
            "--no-autostash",
            "--no-stat",
            "--quiet",
            "--end-of-options",
            source,
        ],
    );
    let in_merge = path
        .join(git::read_path(path, &["rev-parse", "--git-path", "MERGE_HEAD"])?)
        .exists();
    if let Err(message) = merge {
        if !in_merge {
            return Ok(MergeOutcome::Refused { message });
        }
        // A conflict or a failing pre-merge hook: never leave the worktree mid-merge.
        let paths = operation_guard::abort(path, &["merge", "--abort"])?;
        return Ok(if paths.is_empty() {
            MergeOutcome::Refused { message }
        } else {
            MergeOutcome::Conflict { paths }
        });
    }
    let now = git::read(path, &["rev-parse", "--verify", "HEAD^{commit}"])?;
    let parents = git::read(path, &["rev-list", "--parents", "-n1", "HEAD"])?;
    Ok(if now == head {
        MergeOutcome::UpToDate
    } else if parents.split(' ').count() > 2 {
        MergeOutcome::Merged {
            from: head,
            commit: now,
        }
    } else {
        MergeOutcome::FastForwarded { from: head, to: now }
    })
}
