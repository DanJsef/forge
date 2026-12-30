//! Operator Git reads for a project's saved repository. Read-only: nothing here moves refs,
//! the index or files, and nothing depends on a work group, ticket or managed assignment.
use std::path::Path;

use forge_core::ForgeStore;

use super::git;
use serde::Serialize;
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", content = "message", rename_all = "snake_case")]
pub enum BrowseError {
    NoRepository(String),
    Unavailable(String),
    /// Git's ordinary checks refused an operator write; the message is Git's own reason.
    Refused(String),
}

impl std::fmt::Display for BrowseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoRepository(message) | Self::Unavailable(message) | Self::Refused(message) => f.write_str(message),
        }
    }
}

fn saved_repository(store: &ForgeStore, prefix: &str) -> Result<std::path::PathBuf, BrowseError> {
    let project = store
        .get_project(prefix)
        .map_err(|e| BrowseError::Unavailable(e.to_string()))?;
    let Some(repository) = project.repository else {
        return Err(BrowseError::NoRepository(
            "No repository is saved for this project. Choose one in Project settings.".into(),
        ));
    };
    Ok(repository.into())
}

/// The graph's first page and the step it grows by as the operator scrolls.
pub const GRAPH_PAGE: usize = 400;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct RepositoryView {
    pub root: String,
    pub commits: Vec<GraphCommit>,
    /// Whether history continues past the requested depth.
    pub has_more: bool,
    pub local_branches: Vec<BranchTip>,
    /// Remote-tracking refs as last fetched; not a live claim about the server.
    pub remote_branches: Vec<BranchTip>,
    pub worktrees: Vec<Worktree>,
    /// Configured remote names, the choices for Pull, Push and Publish targets.
    pub remotes: Vec<String>,
    /// Every stash in the repository, newest first.
    pub stashes: Vec<super::stashes::Stash>,
    /// Every local tag, by name; the graph labels only commits it already shows.
    pub tags: Vec<Tag>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct Tag {
    pub name: String,
    /// The commit the tag finally points at, peeled through an annotated tag object.
    pub commit: String,
    pub annotated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct GraphCommit {
    pub id: String,
    pub parents: Vec<String>,
    pub author: String,
    pub date: String,
    pub subject: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct BranchTip {
    pub name: String,
    pub commit: String,
    /// Configured upstream of a local branch; always `None` for remote-tracking tips.
    pub upstream: Option<Upstream>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct Upstream {
    pub remote: String,
    pub branch: String,
    /// Git's own counts against the upstream; `None` when the upstream ref is gone.
    pub tracking: Option<Tracking>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
pub struct Tracking {
    pub ahead: u32,
    pub behind: u32,
}

/// Parses `%(upstream:track,nobracket)`: empty when in sync, `gone`, or `ahead N, behind M`.
fn parse_track(track: &str) -> Option<Tracking> {
    if track == "gone" {
        return None;
    }
    let mut counts = Tracking { ahead: 0, behind: 0 };
    for part in track.split(", ").filter(|p| !p.is_empty()) {
        match part.split_once(' ')? {
            ("ahead", n) => counts.ahead = n.parse().ok()?,
            ("behind", n) => counts.behind = n.parse().ok()?,
            _ => return None,
        }
    }
    Some(counts)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct Worktree {
    pub path: String,
    /// Checked-out local branch; `None` for a detached HEAD.
    pub branch: Option<String>,
    /// `None` when the checked-out branch has no commits yet.
    pub head: Option<String>,
}

impl Worktree {
    /// The head commit, or the refusal for an action that needs one.
    pub(super) fn needs_head(&self) -> Result<&str, BrowseError> {
        self.head.as_deref().ok_or_else(|| {
            BrowseError::Refused(format!(
                "{} has no commits yet. Make its first commit, then retry.",
                self.path
            ))
        })
    }

    /// Refuses a write when the branch or its latest commit is no longer what the operator was shown.
    pub(super) fn still_shown(
        &self,
        branch: Option<&str>,
        commit: Option<&str>,
        next: &str,
    ) -> Result<(), BrowseError> {
        let found = if self.branch.as_deref() != branch {
            format!("is now on {}", self.branch.as_deref().unwrap_or("a detached HEAD"))
        } else if self.head.as_deref() != commit {
            "has another latest commit than the one shown".into()
        } else {
            return Ok(());
        };
        Err(BrowseError::Refused(format!(
            "{} {found}. Nothing was changed. {next}",
            self.path
        )))
    }
}

pub fn browse(store: &ForgeStore, prefix: &str) -> Result<RepositoryView, BrowseError> {
    browse_to(store, prefix, GRAPH_PAGE)
}

/// Reads the repository with the graph walked to `depth` commits.
pub fn browse_to(store: &ForgeStore, prefix: &str, depth: usize) -> Result<RepositoryView, BrowseError> {
    let root = repository(store, prefix)?;
    read_view(&root, depth.max(1)).map_err(BrowseError::Unavailable)
}

pub(super) fn repository(store: &ForgeStore, prefix: &str) -> Result<std::path::PathBuf, BrowseError> {
    let saved = saved_repository(store, prefix)?;
    let root = git::repository_root(&saved).map_err(|error| {
        BrowseError::Unavailable(format!(
            "The saved repository {} cannot be opened. {error}",
            saved.display()
        ))
    })?;
    Ok(root.into())
}

fn read_view(root: &Path, depth: usize) -> Result<RepositoryView, String> {
    let (local_branches, remote_branches) = branch_tips(root)?;
    let worktrees = worktrees(root)?;
    let heads: Vec<&str> = worktrees.iter().filter_map(|w| w.head.as_deref()).collect();
    let (commits, has_more) = if local_branches.is_empty() && remote_branches.is_empty() && heads.is_empty() {
        (Vec::new(), false)
    } else {
        graph(root, &heads, depth)?
    };
    Ok(RepositoryView {
        root: root.to_string_lossy().into_owned(),
        commits,
        has_more,
        local_branches,
        remote_branches,
        worktrees,
        remotes: remotes(root)?,
        stashes: super::stashes::list(root)?,
        tags: tags(root)?,
    })
}

fn tags(root: &Path) -> Result<Vec<Tag>, String> {
    let refs = git::read_exact(
        root,
        &[
            "for-each-ref",
            "--format=%(refname:strip=2)%00%(objecttype)%00%(objectname)%00%(*objecttype)%00%(*objectname)",
            "refs/tags",
        ],
    )?;
    Ok(refs
        .lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split('\0').collect();
            let (name, kind, object, peeled_kind, peeled) = (f.first()?, f.get(1)?, f.get(2)?, f.get(3)?, f.get(4)?);
            // Tags of trees or blobs, or tags of tags, name no commit to label.
            let (commit, annotated) = match (*kind, *peeled_kind) {
                ("commit", _) => (*object, false),
                ("tag", "commit") => (*peeled, true),
                _ => return None,
            };
            Some(Tag {
                name: (*name).into(),
                commit: commit.into(),
                annotated,
            })
        })
        .collect())
}

pub(super) fn remotes(root: &Path) -> Result<Vec<String>, String> {
    Ok(git::read_exact(root, &["remote"])?.lines().map(str::to_owned).collect())
}

const GRAPH_FORMAT: &str = "--format=%H%x1f%P%x1f%an%x1f%aI%x1f%s";

/// The newest `depth` commits in topological order; one more is read to learn whether history
/// continues. Worktree HEADs are walked too, so commits made on a detached HEAD are drawn.
fn graph(root: &Path, heads: &[&str], depth: usize) -> Result<(Vec<GraphCommit>, bool), String> {
    let limit = format!("--max-count={}", depth + 1);
    let mut commits = parse_log(&git::read_display(root, &graph_walk(&[&limit, GRAPH_FORMAT], heads))?);
    let has_more = commits.len() > depth;
    commits.truncate(depth);
    Ok((commits, has_more))
}

/// The graph's `git log` walk; `extra` sets the limit and format.
fn graph_walk<'a>(extra: &[&'a str], heads: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec![
        "log",
        "--no-show-signature",
        "--branches",
        "--remotes",
        "--topo-order",
        "-z",
    ];
    args.extend(extra);
    args.extend(heads);
    args.push("--");
    args
}

/// Where `commit` sits in the graph's topological order, or `None` when no walked ref reaches it
/// (a commit only a tag points to, say).
pub fn commit_position(store: &ForgeStore, prefix: &str, commit: &str) -> Result<Option<usize>, BrowseError> {
    commit_position_within(store, prefix, commit, POSITION_BUDGET)
}

/// Most commits a position lookup walks before giving up; far beyond any graph an operator scrolls.
const POSITION_BUDGET: usize = 1_000_000;

pub(super) fn commit_position_within(
    store: &ForgeStore,
    prefix: &str,
    commit: &str,
    budget: usize,
) -> Result<Option<usize>, BrowseError> {
    let root = repository(store, prefix)?;
    read_position(&root, commit, budget).map_err(BrowseError::Unavailable)
}

fn read_position(root: &Path, commit: &str, budget: usize) -> Result<Option<usize>, String> {
    let commit = resolve_commit(root, commit)?;
    let worktrees = worktrees(root)?;
    let heads: Vec<&str> = worktrees.iter().filter_map(|w| w.head.as_deref()).collect();
    if heads.is_empty()
        && git::read_exact(
            root,
            &["for-each-ref", "--count=1", "--format=x", "refs/heads", "refs/remotes"],
        )?
        .is_empty()
    {
        return Ok(None);
    }
    git::find_in_walk(root, &graph_walk(&["--format=%H"], &heads), &commit, budget)
}

fn parse_log(log: &str) -> Vec<GraphCommit> {
    log.split('\0')
        .filter(|record| !record.is_empty())
        .filter_map(|record| {
            let mut fields = record.splitn(5, '\x1f');
            Some(GraphCommit {
                id: fields.next()?.into(),
                parents: fields.next()?.split_whitespace().map(str::to_owned).collect(),
                author: fields.next()?.into(),
                date: fields.next()?.into(),
                subject: fields.next()?.into(),
            })
        })
        .collect()
}

fn branch_tips(root: &Path) -> Result<(Vec<BranchTip>, Vec<BranchTip>), String> {
    let refs = git::read_exact(
        root,
        &[
            "for-each-ref",
            "--format=%(objectname)%00%(refname)%00%(symref)%00%(upstream:remotename)%00%(upstream:remoteref)%00%(upstream:track,nobracket)",
            "refs/heads",
            "refs/remotes",
        ],
    )?;
    let (mut local, mut remote) = (Vec::new(), Vec::new());
    for line in refs.lines() {
        let mut fields = line.split('\0');
        let (Some(commit), Some(name), symref) = (fields.next(), fields.next(), fields.next().unwrap_or("")) else {
            continue;
        };
        // origin/HEAD is an alias of another remote-tracking tip, not a branch.
        if !symref.is_empty() {
            continue;
        }
        let upstream = match (fields.next(), fields.next().and_then(|r| r.strip_prefix("refs/heads/"))) {
            (Some(remote), Some(branch)) if !remote.is_empty() && remote != "." => Some(Upstream {
                remote: remote.into(),
                branch: branch.into(),
                tracking: parse_track(fields.next().unwrap_or("gone")),
            }),
            _ => None,
        };
        let tip = |name: &str| BranchTip {
            name: name.into(),
            commit: commit.into(),
            upstream: None,
        };
        if let Some(name) = name.strip_prefix("refs/heads/") {
            local.push(BranchTip { upstream, ..tip(name) });
        } else if let Some(name) = name.strip_prefix("refs/remotes/") {
            remote.push(tip(name));
        }
    }
    Ok((local, remote))
}

pub(super) fn worktrees(root: &Path) -> Result<Vec<Worktree>, String> {
    let list = git::read_exact(root, &["worktree", "list", "--porcelain", "-z"])?;
    let mut result = Vec::new();
    let mut current: Option<Worktree> = None;
    for field in list.split('\0') {
        if field.is_empty() {
            result.extend(current.take());
        } else if let Some(path) = field.strip_prefix("worktree ") {
            result.extend(current.take());
            current = Some(Worktree {
                path: path.into(),
                branch: None,
                head: None,
            });
        } else if let Some(worktree) = current.as_mut() {
            if let Some(head) = field.strip_prefix("HEAD ") {
                // Git lists a branch without commits at the all-zero object ID.
                worktree.head = head.bytes().any(|byte| byte != b'0').then(|| head.into());
            } else if let Some(branch) = field.strip_prefix("branch refs/heads/") {
                worktree.branch = Some(branch.into());
            } else if field == "bare" {
                current = None;
            }
        }
    }
    result.extend(current);
    Ok(result)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct CommitPatch {
    /// First parent; `None` means the initial commit is compared with the empty tree.
    pub from: Option<String>,
    pub to: String,
    pub patch: String,
}

/// The inspected commit against its first parent. Reading it never checks anything out.
pub fn commit_patch(store: &ForgeStore, prefix: &str, commit: &str) -> Result<CommitPatch, BrowseError> {
    let root = repository(store, prefix)?;
    read_commit_patch(&root, commit).map_err(BrowseError::Unavailable)
}

/// The direct snapshot difference From `from` → To `to` (not a merge-base comparison).
/// Reading it never checks anything out.
pub fn compare_patch(store: &ForgeStore, prefix: &str, from: &str, to: &str) -> Result<CommitPatch, BrowseError> {
    let root = repository(store, prefix)?;
    read_compare_patch(&root, from, to).map_err(BrowseError::Unavailable)
}

fn read_compare_patch(root: &Path, from: &str, to: &str) -> Result<CommitPatch, String> {
    let (from, to) = (resolve_commit(root, from)?, resolve_commit(root, to)?);
    Ok(CommitPatch {
        patch: display_diff(root, &from, &to)?,
        from: Some(from),
        to,
    })
}

/// The snapshot difference for display: a binary file is named, not sent as a base85 literal.
pub(super) fn display_diff(root: &Path, from: &str, to: &str) -> Result<String, String> {
    let config = [
        "-c",
        "core.quotePath=false",
        "-c",
        "core.bigFileThreshold=2m",
        "-c",
        "diff.suppressBlankEmpty=false",
    ];
    let (patch, complete) = git::read_display_limited(
        root,
        &[
            &config[..],
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--full-index",
                "--submodule=short",
                "--src-prefix=a/",
                "--dst-prefix=b/",
                from,
                to,
                "--",
            ],
        ]
        .concat(),
        MAX_DIFF,
    )?;
    if complete {
        return Ok(patch);
    }
    // Git was stopped at the limit: keep whole files read, name the rest from a cheap list.
    let names = git::read_display(
        root,
        &[&config[..], &["diff", "--name-only", "-z", from, to, "--"]].concat(),
    )?;
    let mut files = split_files(&patch);
    files.pop();
    let mut kept: String = files.concat();
    for name in names.split('\0').filter(|n| !n.is_empty()).skip(files.len()) {
        kept += &format!("diff --git a/{name} b/{name}\nDiff too large to show.\n");
    }
    Ok(kept)
}

/// Cuts `git diff` output into one piece per file. A piece starts at `diff --git`, `diff --cc`
/// (a conflict) or `* Unmerged path`; a type change is a deletion and a creation under one
/// repeated header and one name, so both halves stay in one piece.
pub(super) fn split_files(patch: &str) -> Vec<String> {
    patch.split_inclusive('\n').fold(Vec::new(), |mut files, line| {
        let starts = ["diff --git ", "diff --cc ", "* Unmerged path "]
            .iter()
            .any(|s| line.starts_with(s));
        let same_file = files
            .last()
            .is_some_and(|last: &String| last.lines().next() == Some(line.trim_end_matches('\n')));
        if (starts && !same_file) || files.is_empty() {
            files.push(String::new());
        }
        files.last_mut().unwrap().push_str(line);
        files
    })
}

/// History diffs are read up to this size; later files are named only.
const MAX_DIFF: usize = 2 * 1024 * 1024;

pub(super) fn resolve_commit(root: &Path, commit: &str) -> Result<String, String> {
    if commit.is_empty() || !commit.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("Select a commit from the graph.".into());
    }
    git::read(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &format!("{commit}^{{commit}}"),
        ],
    )
    .map_err(|_| format!("Commit {commit} is not in this repository."))
}

fn read_commit_patch(root: &Path, commit: &str) -> Result<CommitPatch, String> {
    let to = resolve_commit(root, commit)?;
    let parents = git::read(root, &["rev-list", "--parents", "-n", "1", &to])?;
    let from = parents.split_whitespace().nth(1).map(str::to_owned);
    let base = match &from {
        Some(parent) => parent.clone(),
        None => git::read(root, &["hash-object", "-t", "tree", "/dev/null"])?,
    };
    Ok(CommitPatch {
        patch: display_diff(root, &base, &to)?,
        from,
        to,
    })
}

/// A worktree Git lists for the saved repository; any other path is refused the same way for
/// every operator action.
pub(super) fn listed_worktree(root: &Path, path: &str) -> Result<Worktree, BrowseError> {
    worktrees(root)
        .map_err(BrowseError::Unavailable)?
        .into_iter()
        .find(|item| item.path == path)
        .ok_or_else(|| {
            BrowseError::Refused(format!(
                "{path} is not a worktree of the saved repository. Refresh and select a listed worktree."
            ))
        })
}

/// The guard before Pull, Push or Publish: a listed worktree still on the branch the operator
/// saw, with a commit, a configured remote and a valid remote branch name. Returns the worktree path.
pub(super) fn exchange_target(
    root: &Path,
    worktree: &str,
    shown: &str,
    remote: &str,
    branch: &str,
) -> Result<std::path::PathBuf, BrowseError> {
    let selected = listed_worktree(root, worktree)?;
    if selected.branch.as_deref() != Some(shown) {
        return Err(BrowseError::Refused(format!(
            "{worktree} no longer has {shown} checked out. Refresh and retry."
        )));
    }
    selected.needs_head()?;
    if !remotes(root)
        .map_err(BrowseError::Unavailable)?
        .iter()
        .any(|name| name == remote)
    {
        return Err(BrowseError::Refused(format!("{remote} is not a configured remote.")));
    }
    valid_branch_name(root, branch)?;
    Ok(selected.path.into())
}

/// Git's branch-name rules, plus refusing names that read as options.
pub(super) fn valid_branch_name(root: &Path, name: &str) -> Result<(), BrowseError> {
    let checked = git::read(root, &["check-ref-format", "--branch", name]);
    if name.starts_with('-') || checked.as_deref() != Ok(name) {
        return Err(BrowseError::Refused(format!("{name} is not a valid branch name.")));
    }
    Ok(())
}

/// The tip of an existing local branch, or `None`.
pub(super) fn local_tip(root: &Path, name: &str) -> Option<String> {
    git::read(
        root,
        &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{name}")],
    )
    .ok()
}

/// An existing local branch whose name equals `name` as the ref store compares it: on a
/// case-insensitive store `Main` would alias a packed `main`, so it counts as taken.
pub(super) fn taken_branch(root: &Path, name: &str) -> Result<Option<String>, BrowseError> {
    let ignore_case = git::heads_ignores_case(root).map_err(BrowseError::Unavailable)?;
    let names = git::read_exact(root, &["for-each-ref", "--format=%(refname:strip=2)", "refs/heads/"])
        .map_err(BrowseError::Unavailable)?;
    Ok(names
        .lines()
        .find(|existing| git::ref_name_equal(existing, name, ignore_case))
        .map(str::to_owned))
}
