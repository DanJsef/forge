//! Operator Fetch for a project's saved repository.
use forge_core::ForgeStore;
use serde::Serialize;
use ts_rs::TS;

use std::{collections::BTreeMap, path::Path};

use super::{
    git,
    repository_browser::{self, BrowseError},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct FetchReport {
    pub remotes: Vec<RemoteFetch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct RemoteFetch {
    pub remote: String,
    pub outcome: RemoteFetchOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum RemoteFetchOutcome {
    Fetched { updated: Vec<String> },
    Failed { reason: String },
}

/// Fetch every configured remote independently of any upstream. A failed remote does not stop
/// the others; its remote-tracking refs stay as they were. Fetch never touches HEAD, the index
/// or worktree files. Each call is a fresh attempt at every remote.
pub fn fetch_all(store: &ForgeStore, prefix: &str) -> Result<FetchReport, BrowseError> {
    let root = repository_browser::repository(store, prefix)?;
    let mut remotes = repository_browser::remotes(&root).map_err(BrowseError::Unavailable)?;
    remotes.retain(|name| !name.is_empty());
    remotes.sort_unstable();
    Ok(FetchReport {
        remotes: remotes
            .into_iter()
            .map(|remote| RemoteFetch {
                outcome: fetch_remote(&root, &remote),
                remote,
            })
            .collect(),
    })
}

fn fetch_remote(root: &Path, remote: &str) -> RemoteFetchOutcome {
    let before = match tracking_tips(root, remote) {
        Ok(tips) => tips,
        Err(reason) => return RemoteFetchOutcome::Failed { reason },
    };
    let output = git::operator(root)
        .args([
            "fetch",
            "--quiet",
            "--no-write-fetch-head",
            "--recurse-submodules=no",
            "--no-auto-gc",
            "--end-of-options",
            remote,
        ])
        .output();
    let failure = match output {
        Err(error) => Some(format!("Git could not run: {error}.")),
        Ok(output) if !output.status.success() => {
            let reason = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            Some(if reason.is_empty() {
                format!("git fetch exited with {}", output.status)
            } else {
                reason
            })
        }
        Ok(_) => None,
    };
    if let Some(reason) = failure {
        return RemoteFetchOutcome::Failed { reason };
    }
    match tracking_tips(root, remote) {
        Ok(after) => RemoteFetchOutcome::Fetched {
            updated: after
                .into_iter()
                .filter(|(name, commit)| before.get(name) != Some(commit))
                .map(|(name, _)| name)
                .collect(),
        },
        Err(reason) => RemoteFetchOutcome::Failed { reason },
    }
}

fn tracking_tips(root: &Path, remote: &str) -> Result<BTreeMap<String, String>, String> {
    let refs = git::read_exact(
        root,
        &[
            "for-each-ref",
            "--format=%(objectname) %(refname:strip=2)",
            &format!("refs/remotes/{remote}/"),
        ],
    )?;
    Ok(refs
        .lines()
        .filter_map(|line| line.split_once(' '))
        .filter(|(_, name)| !name.ends_with("/HEAD"))
        .map(|(commit, name)| (name.to_owned(), commit.to_owned()))
        .collect())
}
