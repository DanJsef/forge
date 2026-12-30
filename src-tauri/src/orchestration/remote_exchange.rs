//! Operator Push and Publish from a selected worktree of a project's saved repository.
//! Both send commits only: the checked-out branch's ref, never the index or working files.
//! Push forces only with a lease when asked; neither integrates nor depends on a work group, ticket or managed assignment.
use std::path::{Path, PathBuf};

use forge_core::ForgeStore;
use serde::Serialize;
use ts_rs::TS;

use super::git;
use super::repository_browser::{self, BrowseError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PushOutcome {
    Advanced {
        from: String,
        to: String,
    },
    UpToDate,
    /// The branch disappeared before the push and Git created it; reported, never hidden.
    Created {
        to: String,
    },
    /// A force with lease replaced `from`, the last-fetched tip, with `to`.
    Forced {
        from: String,
        to: String,
    },
    /// Git refused the update, e.g. a non-fast-forward or a stale lease. Nothing was overwritten.
    Rejected {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PublishOutcome {
    /// The remote branch was created and `local` now tracks `upstream`.
    Published { local: String, upstream: String },
    /// The destination already exists or Git refused it; tracking is unchanged.
    Refused { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DeleteRemoteOutcome {
    /// The remote branch and its remote-tracking ref are gone; local branches are unchanged.
    Deleted { was: String },
    /// The remote refused, or the branch moved since it was shown. Nothing changed.
    Rejected { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PushTagOutcome {
    /// The remote now has the tag; it was created there or already pointed at the same object.
    Pushed,
    /// The remote refused, e.g. it has a different tag of that name. Nothing was replaced.
    Rejected { reason: String },
}

struct Target {
    worktree: PathBuf,
    local: String,
    remote: String,
    branch: String,
}

fn unavailable(message: impl Into<String>) -> BrowseError {
    BrowseError::Unavailable(message.into())
}

fn target(
    store: &ForgeStore,
    prefix: &str,
    worktree: &str,
    shown: &str,
    remote: &str,
    branch: &str,
) -> Result<Target, BrowseError> {
    let root = repository_browser::repository(store, prefix)?;
    let worktree = repository_browser::exchange_target(&root, worktree, shown, remote, branch)?;
    Ok(Target {
        worktree,
        local: shown.into(),
        remote: remote.into(),
        branch: branch.into(),
    })
}

/// Checks the URL `git push` will use (pushurl when set), not the fetch URL.
fn remote_branch_exists(target: &Target) -> Result<bool, BrowseError> {
    let url = git::read(&target.worktree, &["remote", "get-url", "--push", "--", &target.remote])
        .map_err(|error| unavailable(format!("Could not read the push URL of {}: {error}", target.remote)))?;
    let refs = git::read(
        &target.worktree,
        &[
            "ls-remote",
            "--heads",
            "--",
            &url,
            &format!("refs/heads/{}", target.branch),
        ],
    )
    .map_err(|error| unavailable(format!("Could not reach {}: {error}", target.remote)))?;
    Ok(!refs.is_empty())
}

/// One porcelain status line for the pushed ref: flag and summary.
fn send(target: &Target, lease: Option<&str>) -> Result<(char, String), BrowseError> {
    let refspec = format!("refs/heads/{}:refs/heads/{}", target.local, target.branch);
    let mut command = git::operator(&target.worktree);
    command.args(["push", "--porcelain", "--no-follow-tags", "--recurse-submodules=no"]);
    if let Some(lease) = lease {
        command.arg(lease);
    }
    let output = command
        .args(["--", &target.remote, &refspec])
        .output()
        .map_err(|error| unavailable(format!("Git could not run: {error}.")))?;
    let destination = format!(":refs/heads/{}", target.branch);
    Ok(ref_status(&output, |spec| spec.ends_with(&destination)))
}

/// Flag and summary of the porcelain line whose refspec matches; `!` and stderr when Git printed none.
fn ref_status(output: &std::process::Output, matches: impl Fn(&str) -> bool) -> (char, String) {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout
        .lines()
        .find(|line| line.split('\t').nth(1).is_some_and(&matches));
    match line {
        Some(line) => {
            let mut fields = line.splitn(3, '\t');
            let flag = fields.next().and_then(|f| f.chars().next()).unwrap_or('!');
            (flag, fields.nth(1).unwrap_or("").to_owned())
        }
        None => ('!', String::from_utf8_lossy(&output.stderr).trim().to_owned()),
    }
}

/// Push the checked-out branch of `worktree` to the chosen existing `remote`/`branch`.
/// Tracking configuration is never read for the destination nor changed.
/// `lease` force-pushes only while the remote is still at that tip (the one the operator was shown), so unseen commits are never overwritten.
pub fn push(
    store: &ForgeStore,
    prefix: &str,
    worktree: &str,
    local: &str,
    remote: &str,
    branch: &str,
    lease: Option<&str>,
) -> Result<PushOutcome, BrowseError> {
    let target = target(store, prefix, worktree, local, remote, branch)?;
    if !remote_branch_exists(&target)? {
        return Err(unavailable(format!(
            "{remote}/{branch} does not exist. Push only updates an existing branch; use Publish branch… to create one."
        )));
    }
    let lease = lease.map(|shown| format!("--force-with-lease=refs/heads/{branch}:{shown}"));
    let (flag, summary) = send(&target, lease.as_deref())?;
    let tip = || {
        git::read(
            &target.worktree,
            &["rev-parse", &format!("refs/heads/{}", target.local)],
        )
    };
    Ok(match flag {
        '=' => PushOutcome::UpToDate,
        '*' => PushOutcome::Created {
            to: git::read(
                &target.worktree,
                &["rev-parse", &format!("refs/heads/{}", target.local)],
            )
            .unwrap_or_default(),
        },
        ' ' => {
            let (from, to) = summary.split_once("..").unwrap_or(("", &summary));
            let to = git::read(
                &target.worktree,
                &["rev-parse", &format!("refs/heads/{}", target.local)],
            )
            .unwrap_or_else(|_| to.to_owned());
            PushOutcome::Advanced { from: from.into(), to }
        }
        '+' => {
            let (from, to) = summary.split_once("...").unwrap_or(("", &summary));
            PushOutcome::Forced {
                from: git::read(
                    &target.worktree,
                    &["rev-parse", "--verify", "--quiet", &format!("{from}^{{commit}}")],
                )
                .unwrap_or_else(|_| from.to_owned()),
                to: tip().unwrap_or_else(|_| to.to_owned()),
            }
        }
        _ => PushOutcome::Rejected { reason: summary },
    })
}

/// Create `remote`/`name` from the checked-out branch, then make it that branch's upstream.
pub fn publish(
    store: &ForgeStore,
    prefix: &str,
    worktree: &str,
    local: &str,
    remote: &str,
    name: &str,
) -> Result<PublishOutcome, BrowseError> {
    let target = target(store, prefix, worktree, local, remote, name)?;
    let destination = format!("{remote}/{name}");
    let refused = || PublishOutcome::Refused {
        reason: format!("{destination} already exists. Publish only creates a new branch; tracking is unchanged."),
    };
    // An empty lease admits creation only, so a branch appearing meanwhile is never updated.
    let (flag, summary) = send(&target, Some(&format!("--force-with-lease=refs/heads/{name}:")))?;
    if flag != '*' {
        return Ok(if flag == '=' || summary.contains("stale info") {
            refused()
        } else {
            PublishOutcome::Refused {
                reason: format!("Git refused to create {destination}: {summary}. Tracking is unchanged."),
            }
        });
    }
    set_upstream(&target.worktree, &target.local, remote, name).map_err(|error| {
        unavailable(format!(
            "Created {destination}, but its tracking could not be set: {error}"
        ))
    })?;
    Ok(PublishOutcome::Published {
        local: target.local,
        upstream: destination,
    })
}

fn set_upstream(worktree: &Path, local: &str, remote: &str, name: &str) -> Result<(), String> {
    git::write(worktree, &["config", &format!("branch.{local}.remote"), remote])?;
    git::write(
        worktree,
        &[
            "config",
            &format!("branch.{local}.merge"),
            &format!("refs/heads/{name}"),
        ],
    )?;
    Ok(())
}

fn configured_remote(root: &Path, remote: &str) -> Result<(), BrowseError> {
    if !repository_browser::remotes(root)
        .map_err(BrowseError::Unavailable)?
        .iter()
        .any(|name| name == remote)
    {
        return Err(BrowseError::Refused(format!("{remote} is not a configured remote.")));
    }
    Ok(())
}

/// Send one local tag to `remote` without force, so a different remote tag of that name is never replaced.
pub fn push_tag(store: &ForgeStore, prefix: &str, remote: &str, name: &str) -> Result<PushTagOutcome, BrowseError> {
    let root = repository_browser::repository(store, prefix)?;
    configured_remote(&root, remote)?;
    let tag = format!("refs/tags/{name}");
    if name.starts_with('-')
        || git::read(&root, &["check-ref-format", &tag]).is_err()
        || git::read(&root, &["rev-parse", "--verify", "--quiet", &tag]).is_err()
    {
        return Err(BrowseError::Refused(format!("There is no local tag named {name}.")));
    }
    let output = git::operator(&root)
        .args(["push", "--porcelain", "--no-follow-tags", "--recurse-submodules=no"])
        .args(["--", remote, &format!("{tag}:{tag}")])
        .output()
        .map_err(|error| unavailable(format!("Git could not run: {error}.")))?;
    let refspec = format!("{tag}:{tag}");
    Ok(match ref_status(&output, |spec| spec == refspec) {
        ('*' | '=', _) => PushTagOutcome::Pushed,
        (_, reason) => PushTagOutcome::Rejected { reason },
    })
}

/// Delete `remote`/`branch` on the remote, leased to the `shown` tip so a moved branch is never deleted.
/// Git drops the remote-tracking ref on success; local branches and their upstream config are untouched.
pub fn delete_remote_branch(
    store: &ForgeStore,
    prefix: &str,
    remote: &str,
    branch: &str,
    shown: &str,
) -> Result<DeleteRemoteOutcome, BrowseError> {
    let root = repository_browser::repository(store, prefix)?;
    configured_remote(&root, remote)?;
    repository_browser::valid_branch_name(&root, branch)?;
    let output = git::operator(&root)
        .args(["push", "--porcelain", "--no-follow-tags", "--recurse-submodules=no"])
        .arg(format!("--force-with-lease=refs/heads/{branch}:{shown}"))
        .args(["--", remote, &format!(":refs/heads/{branch}")])
        .output()
        .map_err(|error| unavailable(format!("Git could not run: {error}.")))?;
    let refspec = format!(":refs/heads/{branch}");
    Ok(match ref_status(&output, |spec| spec == refspec) {
        ('-', _) => DeleteRemoteOutcome::Deleted { was: shown.into() },
        (_, reason) => DeleteRemoteOutcome::Rejected { reason },
    })
}
