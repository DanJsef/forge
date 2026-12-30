//! Operator Check out on a remote branch: fetch that one branch, switch the named worktree to
//! the local branch tracking it (creating one if needed), then fast-forward only when safe.
//! Never stashes; a refused switch keeps the worktree and its edits.
use std::path::Path;

use forge_core::ForgeStore;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::git;
use super::operator_branches::{BranchOutcome, CreateBranch, SwitchBranch, switch_in};
use super::repository_browser::{self, BrowseError, listed_worktree, taken_branch, valid_branch_name};
use super::repository_pull::{PullOutcome, fast_forward, fetch_branch};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct RemoteCheckout {
    /// Path of the worktree to switch, as listed by the repository browser.
    pub worktree: String,
    /// Remote-tracking branch such as `origin/release`.
    pub remote_branch: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RemoteCheckoutOutcome {
    CheckedOut {
        switch: BranchOutcome,
        /// `None` when the switch was refused.
        advance: Option<PullOutcome>,
        /// The fetch failed, so the last-fetched tip was used.
        fetch_error: Option<String>,
    },
    /// A local branch of that name exists but does not track the remote branch; nothing changed.
    NameTaken {
        name: String,
        upstream: String,
        commit: String,
        fetch_error: Option<String>,
    },
}

pub fn check_out_remote(
    store: &ForgeStore,
    prefix: &str,
    request: RemoteCheckout,
) -> Result<RemoteCheckoutOutcome, BrowseError> {
    let root = repository_browser::repository(store, prefix)?;
    check_out_in(&root, &request)
}

fn check_out_in(root: &Path, request: &RemoteCheckout) -> Result<RemoteCheckoutOutcome, BrowseError> {
    let worktree = listed_worktree(root, &request.worktree)?;
    let (remote, branch) = split_remote(root, &request.remote_branch)?;
    valid_branch_name(root, &branch)?;
    let fetch_error = fetch_branch(root, &remote, &branch).map_err(BrowseError::Unavailable)?;
    let tracking = format!("refs/remotes/{remote}/{branch}");
    let tip = git::read(
        root,
        &["rev-parse", "--verify", "--quiet", &format!("{tracking}^{{commit}}")],
    )
    .map_err(|_| BrowseError::Refused(format!("{} is not a remote-tracking branch.", request.remote_branch)))?;
    let create = match tracking_branch(root, &tracking, &branch)? {
        Some(local) => (local, None),
        None => match taken_branch(root, &branch)? {
            Some(name) => {
                return Ok(RemoteCheckoutOutcome::NameTaken {
                    name,
                    upstream: request.remote_branch.clone(),
                    commit: tip,
                    fetch_error,
                });
            }
            None => (
                branch.clone(),
                Some(CreateBranch {
                    name: branch.clone(),
                    commit: tip,
                    upstream: Some(request.remote_branch.clone()),
                }),
            ),
        },
    };
    let switch = switch_in(
        root,
        &SwitchBranch {
            worktree: worktree.path.clone(),
            branch: create.0,
            create: create.1,
        },
    )?;
    let advance = match switch {
        BranchOutcome::Switched { .. } => {
            Some(fast_forward(Path::new(&worktree.path), &tracking).map_err(BrowseError::Unavailable)?)
        }
        _ => None,
    };
    Ok(RemoteCheckoutOutcome::CheckedOut {
        switch,
        advance,
        fetch_error,
    })
}

/// `origin/release` → (`origin`, `release`), matching the longest configured remote name.
fn split_remote(root: &Path, name: &str) -> Result<(String, String), BrowseError> {
    let remotes = repository_browser::remotes(root).map_err(BrowseError::Unavailable)?;
    remotes
        .iter()
        .filter_map(|remote| Some((remote, name.strip_prefix(remote.as_str())?.strip_prefix('/')?)))
        .max_by_key(|(remote, _)| remote.len())
        .map(|(remote, branch)| (remote.clone(), branch.to_owned()))
        .ok_or_else(|| BrowseError::Refused(format!("{name} is not on a configured remote.")))
}

/// The local branch whose upstream is `tracking`, preferring one named `branch`: `git switch -c
/// fix origin/main` also tracks origin/main.
fn tracking_branch(root: &Path, tracking: &str, branch: &str) -> Result<Option<String>, BrowseError> {
    let refs = git::read_exact(
        root,
        &[
            "for-each-ref",
            "--format=%(upstream)%00%(refname:strip=2)",
            "refs/heads/",
        ],
    )
    .map_err(BrowseError::Unavailable)?;
    let tracking: Vec<&str> = refs
        .lines()
        .filter_map(|line| line.split_once('\0'))
        .filter(|(upstream, _)| *upstream == tracking)
        .map(|(_, name)| name)
        .collect();
    Ok(tracking
        .iter()
        .find(|name| **name == branch)
        .or(tracking.first())
        .map(|name| (*name).to_owned()))
}
