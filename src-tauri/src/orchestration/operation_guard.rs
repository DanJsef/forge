//! The conflict policy shared by operator merges, rebases, pull modes, resets and stash Apply/Pop:
//! refuse while Git is mid-operation, and abort a conflicted merge, rebase or pull Forge started so
//! the worktree is never left mid-operation. Stash Apply/Pop cannot be aborted, so it refuses a
//! conflict before writing instead (see stashes.rs).
use std::path::Path;

use super::git;
use super::repository_browser::BrowseError;

/// Git state files that mark an operation in progress, and the operation's name.
const IN_PROGRESS: [(&str, &str); 6] = [
    ("MERGE_HEAD", "a merge"),
    ("rebase-merge", "a rebase"),
    ("rebase-apply", "a rebase or am"),
    ("CHERRY_PICK_HEAD", "a cherry-pick"),
    ("REVERT_HEAD", "a revert"),
    ("BISECT_LOG", "a bisect"),
];

/// Refuses when the worktree is already in an operation; that operation is left untouched.
pub(super) fn refuse_in_progress(worktree: &Path, action: &str) -> Result<(), BrowseError> {
    for (marker, operation) in IN_PROGRESS {
        let path = git::read_path(worktree, &["rev-parse", "--git-path", marker]).map_err(BrowseError::Unavailable)?;
        if worktree.join(path).exists() {
            return Err(BrowseError::Refused(format!(
                "{} is in {operation} started outside Forge. Finish or abort it there; {action} changed nothing.",
                worktree.display()
            )));
        }
    }
    Ok(())
}

/// Paths Git left unmerged, then `git <abort>` to restore the state before the operation.
/// Returns the unmerged paths; an abort that fails is an error naming the stuck operation.
pub(super) fn abort(worktree: &Path, abort: &[&str]) -> Result<Vec<String>, String> {
    let unmerged = git::read_exact(worktree, &["diff", "--name-only", "--diff-filter=U", "-z"])?;
    let mut paths: Vec<String> = unmerged
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect();
    paths.dedup();
    git::write(worktree, abort).map_err(|error| {
        format!(
            "Git could not abort `git {}`; the worktree is mid-operation: {error}",
            abort.join(" ")
        )
    })?;
    Ok(paths)
}
