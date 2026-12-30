//! Operator writes to local branch refs of a project's saved repository. They never switch a
//! worktree and need no work group, ticket or managed-assignment ownership; Git's ordinary
//! checks decide each attempt afresh.
use forge_core::ForgeStore;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::git;
use super::repository_browser::{
    BrowseError, listed_worktree, local_tip, repository, resolve_commit, taken_branch, valid_branch_name, worktrees,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct BranchChange {
    pub name: String,
    pub commit: String,
}

fn existing_tip(root: &std::path::Path, name: &str) -> Result<String, BrowseError> {
    valid_branch_name(root, name)?;
    local_tip(root, name).ok_or_else(|| BrowseError::Refused(format!("There is no local branch named {name}.")))
}

/// Renames a local branch in place, including one checked out in any worktree.
pub fn rename_branch(
    store: &ForgeStore,
    prefix: &str,
    name: &str,
    new_name: &str,
) -> Result<BranchChange, BrowseError> {
    let root = repository(store, prefix)?;
    let commit = existing_tip(&root, name)?;
    valid_branch_name(&root, new_name)?;
    if let Some(existing) = taken_branch(&root, new_name)? {
        return Err(BrowseError::Refused(format!(
            "A local branch named {existing} already exists. Nothing was renamed."
        )));
    }
    git::write(&root, &["branch", "-m", name, new_name]).map_err(BrowseError::Refused)?;
    Ok(BranchChange {
        name: new_name.into(),
        commit,
    })
}

/// Deletes a local branch at its confirmed tip, merged or not. Refused while any worktree has it
/// checked out; no worktree is switched to make deletion possible. Remote branches are untouched.
pub fn delete_branch(
    store: &ForgeStore,
    prefix: &str,
    name: &str,
    confirmed_tip: &str,
) -> Result<BranchChange, BrowseError> {
    let root = repository(store, prefix)?;
    let commit = existing_tip(&root, name)?;
    let checked_out = worktrees(&root).map_err(BrowseError::Unavailable)?;
    if let Some(worktree) = checked_out.iter().find(|w| w.branch.as_deref() == Some(name)) {
        return Err(BrowseError::Refused(format!(
            "{name} is checked out in {}, so it was not deleted.",
            worktree.path
        )));
    }
    if commit != confirmed_tip {
        return Err(BrowseError::Refused(format!(
            "{name} moved since you confirmed it, so it was not deleted. Review its new tip and retry."
        )));
    }
    git::write(&root, &["branch", "-D", name]).map_err(BrowseError::Refused)?;
    Ok(BranchChange {
        name: name.into(),
        commit,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ResetMode {
    Soft,
    Mixed,
    Hard,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct ResetOutcome {
    pub worktree: String,
    /// The branch that moved; `None` when only a detached HEAD moved.
    pub branch: Option<String>,
    pub from: String,
    pub to: String,
}

/// Moves exactly the named worktree's checked-out branch (or its detached HEAD) to `commit`.
/// Hard discards staged and unstaged changes but keeps untracked files; other worktrees are untouched.
pub fn reset_current(
    store: &ForgeStore,
    prefix: &str,
    worktree: &str,
    shown_branch: Option<&str>,
    shown_commit: Option<&str>,
    commit: &str,
    mode: ResetMode,
) -> Result<ResetOutcome, BrowseError> {
    let root = repository(store, prefix)?;
    let target = listed_worktree(&root, worktree)?;
    let from = target.needs_head()?.to_owned();
    target.still_shown(shown_branch, shown_commit, "Refresh before resetting.")?;
    // A reset would delete MERGE_HEAD or move HEAD under a rebase it did not start.
    super::operation_guard::refuse_in_progress(std::path::Path::new(&target.path), "Reset")?;
    let to = resolve_commit(&root, commit).map_err(BrowseError::Refused)?;
    if mode == ResetMode::Hard {
        refuse_untracked_overwrites(std::path::Path::new(&target.path), &to)?;
    }
    let flag = match mode {
        ResetMode::Soft => "--soft",
        ResetMode::Mixed => "--mixed",
        ResetMode::Hard => "--hard",
    };
    git::write(std::path::Path::new(&target.path), &["reset", "-q", flag, &to, "--"]).map_err(BrowseError::Refused)?;
    Ok(ResetOutcome {
        worktree: target.path,
        branch: target.branch,
        from,
        to,
    })
}

/// `reset --hard` silently replaces an untracked file when `to` tracks the same path.
fn refuse_untracked_overwrites(path: &std::path::Path, to: &str) -> Result<(), BrowseError> {
    let names = git::read_exact(
        path,
        &["diff-index", "--cached", "--name-only", "-z", "--diff-filter=D", to],
    )
    .map_err(BrowseError::Refused)?;
    let mut kept: Vec<String> = names
        .split('\0')
        .filter(|name| !name.is_empty())
        .filter_map(|name| git::occupied(path, name))
        .collect();
    kept.dedup();
    if kept.is_empty() {
        return Ok(());
    }
    // A case-insensitive file system also finds a tracked file whose name differs only in case; Git knows which are untracked.
    let mut args = vec!["ls-files".to_owned(), "-z".into(), "--others".into(), "--".into()];
    args.extend(kept.iter().map(|name| format!(":(icase,literal){name}")));
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let untracked = git::read_exact(path, &args).map_err(BrowseError::Refused)?;
    let untracked: Vec<&str> = untracked.split('\0').filter(|name| !name.is_empty()).collect();
    if untracked.is_empty() {
        return Ok(());
    }
    Err(BrowseError::Refused(format!(
        "A hard reset would overwrite untracked files: {}. Move them first.",
        untracked.join(", ")
    )))
}
