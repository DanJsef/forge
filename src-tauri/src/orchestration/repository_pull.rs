//! Operator Pull: fetch one selected remote branch, then fast-forward, rebase or merge the selected
//! worktree's checked-out branch. Never stashes, discards or changes tracking; a conflicted rebase
//! or merge is aborted so only the fetch remains.
use std::path::Path;

use forge_core::ForgeStore;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::git;
use super::operation_guard;
use super::repository_browser::{self, BrowseError};
use super::repository_merge::{self, MergeOutcome};
use super::repository_rebase::{self, RebaseOutcome};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PullMode {
    FastForwardOnly,
    Rebase,
    Merge,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PullTarget {
    /// Worktree whose checked-out branch is the local endpoint.
    pub worktree: String,
    /// The local branch shown to the operator before acting.
    pub local_branch: String,
    pub remote: String,
    pub remote_branch: String,
    pub mode: PullMode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PullOutcome {
    Advanced {
        from: String,
        to: String,
    },
    UpToDate,
    /// The fetch succeeded; the local branch has commits the remote branch lacks and did not move.
    Diverged,
    /// Fast-forwarding would overwrite local work; the edits were kept and nothing moved.
    OverwriteRefused {
        detail: String,
    },
    FetchFailed {
        message: String,
    },
    /// The fetch succeeded and the fetched branch was rebased onto, per the Rebase outcome.
    Rebase {
        outcome: RebaseOutcome,
    },
    /// The fetch succeeded and the fetched branch was merged, per the Merge outcome.
    Merge {
        outcome: MergeOutcome,
    },
}

pub fn pull(store: &ForgeStore, prefix: &str, target: &PullTarget) -> Result<PullOutcome, BrowseError> {
    let root = repository_browser::repository(store, prefix)?;
    let worktree = repository_browser::exchange_target(
        &root,
        &target.worktree,
        &target.local_branch,
        &target.remote,
        &target.remote_branch,
    )?;
    if target.mode != PullMode::FastForwardOnly {
        operation_guard::refuse_in_progress(&worktree, "Pull")?;
    }
    run(&worktree, target).map_err(BrowseError::Unavailable)
}

fn run(worktree: &Path, target: &PullTarget) -> Result<PullOutcome, String> {
    if let Some(message) = fetch_branch(worktree, &target.remote, &target.remote_branch)? {
        return Ok(PullOutcome::FetchFailed { message });
    }
    let tracking = format!("refs/remotes/{}/{}", target.remote, target.remote_branch);
    Ok(match target.mode {
        PullMode::FastForwardOnly => fast_forward(worktree, &tracking)?,
        PullMode::Rebase => PullOutcome::Rebase {
            outcome: repository_rebase::run(worktree, &tracking)?,
        },
        PullMode::Merge => PullOutcome::Merge {
            outcome: repository_merge::run(worktree, &tracking)?,
        },
    })
}

/// Fetch one remote branch into its remote-tracking ref. `Some` is Git's reason it failed.
pub(super) fn fetch_branch(path: &Path, remote: &str, branch: &str) -> Result<Option<String>, String> {
    let refspec = format!("+refs/heads/{branch}:refs/remotes/{remote}/{branch}");
    let fetch = git::operator(path)
        .args([
            "fetch",
            "--no-tags",
            "--no-write-fetch-head",
            "--no-recurse-submodules",
            "--end-of-options",
        ])
        .args([remote, &refspec])
        .output()
        .map_err(|error| format!("Git could not run: {error}"))?;
    Ok((!fetch.status.success()).then(|| String::from_utf8_lossy(&fetch.stderr).trim().into()))
}

/// Fast-forward the worktree's checked-out branch to `tracking` when it is strictly behind.
pub(super) fn fast_forward(worktree: &Path, tracking: &str) -> Result<PullOutcome, String> {
    let fetched = git::read(
        worktree,
        &[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{tracking}^{{commit}}"),
        ],
    )?;
    let head = git::read(worktree, &["rev-parse", "--verify", "HEAD^{commit}"])?;
    if is_ancestor(worktree, &fetched, &head)? {
        return Ok(PullOutcome::UpToDate);
    }
    if !is_ancestor(worktree, &head, &fetched)? {
        return Ok(PullOutcome::Diverged);
    }
    let merge = git::operator(worktree)
        .args(["merge", "--ff-only", "--no-autostash", "--no-stat", "--quiet", &fetched])
        .output()
        .map_err(|error| format!("Git could not run: {error}"))?;
    if !merge.status.success() {
        let detail = String::from_utf8_lossy(&merge.stderr).trim().to_owned();
        // Only an overwrite refusal keeps edits by design; any other failure is Git's own reason.
        if detail.contains("would be overwritten") {
            return Ok(PullOutcome::OverwriteRefused { detail });
        }
        return Err(detail);
    }
    Ok(PullOutcome::Advanced {
        from: head,
        to: fetched,
    })
}

pub(super) fn is_ancestor(path: &Path, ancestor: &str, descendant: &str) -> Result<bool, String> {
    let status = git::operator(path)
        .args(["merge-base", "--is-ancestor", ancestor, descendant])
        .status()
        .map_err(|error| format!("Git could not run: {error}"))?;
    match status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err("Git could not compare the local and fetched tips.".into()),
    }
}
