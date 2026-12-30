//! Operator branch writes in a project's saved repository: create a local ref, or switch one
//! explicitly named worktree. No work-group ownership is consulted; Git's own checks decide.
use std::path::Path;

use forge_core::ForgeStore;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::git;
use super::repository_browser::{
    BrowseError, listed_worktree, local_tip, repository, resolve_commit, taken_branch, valid_branch_name,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct CreateBranch {
    pub name: String,
    /// The inspected commit the new branch points at.
    pub commit: String,
    /// Remote-tracking branch such as `origin/release` to track; `None` sets no upstream.
    pub upstream: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BranchOutcome {
    /// Only the local ref was created; no checkout moved.
    Created {
        branch: String,
        commit: String,
        upstream: Option<String>,
    },
    /// The named worktree now has `branch` checked out.
    Switched {
        worktree: String,
        branch: String,
        previous: Option<String>,
        created: bool,
        /// Git's report when it switched but still failed, e.g. a post-checkout hook.
        warning: Option<String>,
        /// Git's warning naming commits a detached HEAD left on no branch.
        left_behind: Option<String>,
    },
    /// Git refused the switch; the worktree and its edits are unchanged.
    SwitchRefused {
        worktree: String,
        branch: String,
        still_on: Option<String>,
        created: bool,
        message: String,
    },
    /// The named worktree now has a detached HEAD at `commit`.
    Detached {
        worktree: String,
        commit: String,
        previous: Option<String>,
        warning: Option<String>,
        left_behind: Option<String>,
    },
    /// Git refused the checkout; the worktree and its edits are unchanged.
    DetachRefused {
        worktree: String,
        commit: String,
        still_on: Option<String>,
        message: String,
    },
}

/// A new branch name: valid, and not already a local branch.
fn new_name(root: &Path, name: &str) -> Result<(), BrowseError> {
    valid_branch_name(root, name)?;
    if let Some(existing) = taken_branch(root, name)? {
        return Err(BrowseError::Refused(format!(
            "A local branch named “{existing}” already exists."
        )));
    }
    Ok(())
}

/// The start point for `git branch`/`git switch -c`: the remote-tracking ref when tracking,
/// refused if that tip no longer matches the inspected commit.
fn start_point(root: &Path, request: &CreateBranch) -> Result<(String, String), BrowseError> {
    let commit = resolve_commit(root, &request.commit).map_err(BrowseError::Refused)?;
    let Some(upstream) = &request.upstream else {
        return Ok((commit.clone(), commit));
    };
    let remote_ref = format!("refs/remotes/{upstream}");
    let tip = git::read(
        root,
        &["rev-parse", "--verify", "--quiet", &format!("{remote_ref}^{{commit}}")],
    )
    .map_err(|_| {
        BrowseError::Refused(format!(
            "{upstream} is not a remote-tracking branch in this repository."
        ))
    })?;
    if tip != commit {
        return Err(BrowseError::Refused(format!(
            "{upstream} no longer points at {}; refresh and retry.",
            &commit[..7]
        )));
    }
    Ok((remote_ref, commit))
}

/// Create a local branch at the inspected commit. Changes only that ref; no worktree moves.
pub fn create_branch(store: &ForgeStore, prefix: &str, request: CreateBranch) -> Result<BranchOutcome, BrowseError> {
    let root = repository(store, prefix)?;
    create_at(&root, &request)
}

fn create_at(root: &Path, request: &CreateBranch) -> Result<BranchOutcome, BrowseError> {
    new_name(root, &request.name)?;
    let (start, commit) = start_point(root, request)?;
    let track = if request.upstream.is_some() {
        "--track"
    } else {
        "--no-track"
    };
    git::write(root, &["branch", track, "--end-of-options", &request.name, &start]).map_err(BrowseError::Refused)?;
    Ok(BranchOutcome::Created {
        branch: request.name.clone(),
        commit,
        upstream: request.upstream.clone(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SwitchBranch {
    /// Path of the worktree to switch, as listed by the repository browser.
    pub worktree: String,
    pub branch: String,
    /// Create `branch` first; `None` switches to an existing local branch.
    pub create: Option<CreateBranch>,
}

/// Switch exactly the named worktree. Git refuses a switch that would overwrite edits; the
/// edits are kept, nothing is stashed and a branch that already exists is never deleted.
pub fn switch_branch(store: &ForgeStore, prefix: &str, request: SwitchBranch) -> Result<BranchOutcome, BrowseError> {
    let root = repository(store, prefix)?;
    switch_in(&root, &request)
}

pub(super) fn switch_in(root: &Path, request: &SwitchBranch) -> Result<BranchOutcome, BrowseError> {
    let worktree = listed_worktree(root, &request.worktree)?;
    let path = Path::new(&worktree.path);
    let branch = request.branch.as_str();
    let result = match &request.create {
        Some(create) => {
            if create.name != branch {
                return Err(BrowseError::Refused(
                    "The branch to create and the branch to switch to differ.".into(),
                ));
            }
            new_name(root, branch)?;
            let (start, _) = start_point(root, create)?;
            let track = if create.upstream.is_some() {
                "--track"
            } else {
                "--no-track"
            };
            git::write_noting(path, &["switch", "--no-guess", track, "-c", branch, &start])
        }
        None => {
            if branch.starts_with('-') || local_tip(root, branch).is_none() {
                return Err(BrowseError::Refused(format!(
                    "There is no local branch named “{branch}”."
                )));
            }
            git::write_noting(path, &["switch", "--no-guess", branch])
        }
    };
    let created = request.create.is_some() && local_tip(root, branch).is_some();
    let now_on = git::read(path, &["symbolic-ref", "--quiet", "--short", "HEAD"]).ok();
    // A failing post-checkout hook fails `git switch` after the worktree already moved.
    let (result, warning) = match result {
        Err(message) if now_on.as_deref() == Some(branch) => (Ok(left_behind(&message)), Some(message)),
        Ok((_, stderr)) => (Ok(left_behind(&stderr)), None),
        Err(message) => (Err(message), None),
    };
    Ok(match result {
        Ok(left_behind) => BranchOutcome::Switched {
            worktree: worktree.path,
            branch: branch.into(),
            previous: worktree.branch,
            created,
            warning,
            left_behind,
        },
        Err(message) => BranchOutcome::SwitchRefused {
            still_on: now_on,
            worktree: worktree.path,
            branch: branch.into(),
            created,
            message,
        },
    })
}

/// Git's own warning, from its stderr, when a switch leaves detached commits on no branch.
fn left_behind(stderr: &str) -> Option<String> {
    stderr
        .find("Warning: you are leaving")
        .map(|start| stderr[start..].trim().to_owned())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct DetachHead {
    /// Path of the worktree to move, as listed by the repository browser.
    pub worktree: String,
    pub commit: String,
}

/// Detach exactly the named worktree at a commit, even one a branch points at. Git refuses a
/// checkout that would overwrite edits; the edits are kept.
pub fn detach_head(store: &ForgeStore, prefix: &str, request: DetachHead) -> Result<BranchOutcome, BrowseError> {
    let root = repository(store, prefix)?;
    let worktree = listed_worktree(&root, &request.worktree)?;
    let commit = resolve_commit(&root, &request.commit).map_err(BrowseError::Refused)?;
    let path = Path::new(&worktree.path);
    let result = git::write_noting(path, &["switch", "--detach", "--end-of-options", &commit]);
    let moved = git::read(path, &["symbolic-ref", "--quiet", "HEAD"]).is_err()
        && git::read(path, &["rev-parse", "--verify", "HEAD"]).ok().as_deref() == Some(commit.as_str());
    // A failing post-checkout hook fails `git switch` after the worktree already moved.
    Ok(match result {
        Ok((_, stderr)) => BranchOutcome::Detached {
            left_behind: left_behind(&stderr),
            worktree: worktree.path,
            commit,
            previous: worktree.branch,
            warning: None,
        },
        Err(message) if moved => BranchOutcome::Detached {
            left_behind: left_behind(&message),
            worktree: worktree.path,
            commit,
            previous: worktree.branch,
            warning: Some(message),
        },
        Err(message) => BranchOutcome::DetachRefused {
            still_on: git::read(path, &["symbolic-ref", "--quiet", "--short", "HEAD"]).ok(),
            worktree: worktree.path,
            commit,
            message,
        },
    })
}
