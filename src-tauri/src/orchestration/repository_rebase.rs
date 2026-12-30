//! Operator Rebase current onto this: replay the branch checked out in one listed worktree onto a
//! local or remote-tracking branch. No autostash; a conflict is aborted so nothing changes.
use std::path::Path;

use forge_core::ForgeStore;
use serde::Serialize;
use ts_rs::TS;

use super::git;
use super::operation_guard;
use super::repository_browser::BrowseError;
use super::repository_merge::{MergeIntoCurrent, checked_source};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RebaseOutcome {
    Rebased {
        from: String,
        to: String,
        /// The rebase rewrote commits already on the upstream, so Push needs the force option.
        needs_force: bool,
    },
    UpToDate,
    /// Git stopped on conflicts; Forge aborted the rebase and nothing changed.
    Conflict {
        paths: Vec<String>,
    },
    /// Git refused to start, e.g. unstaged changes; nothing changed.
    Refused {
        message: String,
    },
}

pub fn rebase_current(
    store: &ForgeStore,
    prefix: &str,
    request: &MergeIntoCurrent,
) -> Result<RebaseOutcome, BrowseError> {
    let (path, onto) = checked_source(store, prefix, request, "Rebase")?;
    run(&path, &onto).map_err(BrowseError::Unavailable)
}

pub(super) fn run(path: &Path, onto: &str) -> Result<RebaseOutcome, String> {
    let head = git::read(path, &["rev-parse", "--verify", "HEAD^{commit}"])?;
    let upstream = git::read(path, &["rev-parse", "--verify", "--quiet", "@{upstream}^{commit}"]).ok();
    let rebase = git::write(path, &["rebase", "--no-autostash", "--quiet", "--end-of-options", onto]);
    let in_rebase = ["rebase-merge", "rebase-apply"]
        .iter()
        .any(|marker| git::read_path(path, &["rev-parse", "--git-path", marker]).is_ok_and(|p| path.join(p).exists()));
    if let Err(message) = rebase {
        if !in_rebase {
            return Ok(RebaseOutcome::Refused { message });
        }
        // A conflict or a stopped pick: never leave the worktree mid-rebase.
        let paths = operation_guard::abort(path, &["rebase", "--abort"])?;
        return Ok(if paths.is_empty() {
            RebaseOutcome::Refused { message }
        } else {
            RebaseOutcome::Conflict { paths }
        });
    }
    let now = git::read(path, &["rev-parse", "--verify", "HEAD^{commit}"])?;
    if now == head {
        return Ok(RebaseOutcome::UpToDate);
    }
    Ok(RebaseOutcome::Rebased {
        needs_force: upstream.is_some_and(|u| git::read(path, &["merge-base", "--is-ancestor", &u, &now]).is_err()),
        from: head,
        to: now,
    })
}
