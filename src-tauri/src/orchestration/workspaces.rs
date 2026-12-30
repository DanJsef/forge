//! Synchronous Git effects. The runtime admits each call separately and owns Stop/order.
use super::git::{self, GitSelection, GitStartingPoint};
use super::owned_directory::{DirectoryFacts, OwnedDirectory};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

type Result<T> = std::result::Result<T, String>;

#[derive(Debug)]
pub(super) struct Repository {
    start: GitStartingPoint,
    binding: Arc<RepositoryBinding>,
    created_checkouts: std::sync::Mutex<std::collections::HashMap<PathBuf, OwnedDirectory>>,
    feature_branch: String,
    pub(super) effects: std::sync::Mutex<()>,
}

fn verify_created_root(root: &OwnedDirectory, path: &Path) -> Result<()> {
    match root.is_at(path) {
        Ok(true) => Ok(()),
        Ok(false) => Err(format!(
            "The worktree directory was replaced; inspect {} without removing it.",
            path.display()
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(format!("The worktree {} was moved or removed.", path.display()))
        }
        Err(e) => Err(format!("Cannot inspect the worktree {}: {e}", path.display())),
    }
}

/// What a later launch needs to recognize a group's repository and the worktrees Forge created in it.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct RepositoryRecord {
    start: GitStartingPoint,
    feature_branch: String,
    common_dir: PathBuf,
    common_dir_facts: DirectoryFacts,
    worktrees: std::collections::BTreeMap<PathBuf, DirectoryFacts>,
}

/// Which completion disposal effect failed.
#[derive(Debug)]
pub(super) enum DisposalFailure {
    Worktree(String),
    Branch(String),
}

#[derive(Debug, Clone)]
pub(super) struct Workspace {
    pub reference: String,
    pub path: PathBuf,
    pub commit: String,
}

/// A worktree's commit and uncommitted changes, compared to tell whether either changed.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct WorktreeState {
    pub head: String,
    changes: Vec<String>,
}

/// Observations can themselves fail; unknown is never reported as absent or rolled back.
#[derive(Debug)]
pub(super) struct WorkspaceObservation {
    pub reference: Result<Option<String>>,
    pub path_exists: Result<bool>,
    pub worktrees: Result<String>,
}

#[derive(Debug)]
pub(super) struct WorkspaceFailure {
    pub effect_free: bool,
    pub message: String,
    pub reference: String,
    pub path: PathBuf,
    pub observed: Box<WorkspaceObservation>,
}

/// Pairs each requested marker with its path, failing closed unless there is exactly one path per marker.
pub(super) fn marker_paths<'a, 'b>(markers: &[&'a str], paths: &[&'b str]) -> Result<Vec<(&'a str, &'b str)>> {
    if paths.len() != markers.len() {
        return Err("Cannot observe Git operation state: unexpected marker path count.".into());
    }
    Ok(markers.iter().copied().zip(paths.iter().copied()).collect())
}

pub(super) fn revalidate(
    selection: &GitSelection,
    expected: &GitStartingPoint,
    binding: Option<Arc<RepositoryBinding>>,
) -> Result<Repository> {
    let actual = git::prepare(selection)?;
    if &actual != expected {
        return Err("Repository or starting ref changed since preparation. Prepare again.".into());
    }
    let binding = match binding {
        Some(binding) => binding,
        None => Arc::new(RepositoryBinding::capture(Path::new(&actual.repository))?),
    };
    let repository = Repository {
        start: actual,
        binding,
        created_checkouts: Default::default(),
        feature_branch: selection.feature_branch.clone(),
        effects: std::sync::Mutex::new(()),
    };
    repository.verify()?;
    Ok(repository)
}

#[derive(Debug)]
pub(super) struct RepositoryBinding {
    common_dir: PathBuf,
    directory: OwnedDirectory,
}

impl RepositoryBinding {
    pub(super) fn capture(path: &Path) -> Result<Self> {
        let common_dir = common_dir(path)?;
        let directory = OwnedDirectory::open(&common_dir).map_err(|error| {
            format!("Cannot capture workspace repository identity (requires qualified Unix directory handles): {error}")
        })?;
        Ok(Self { common_dir, directory })
    }

    pub(super) fn verify(&self, path: &Path) -> Result<()> {
        let current = common_dir(path)?;
        if current != self.common_dir || !self.directory.is_at(&current).map_err(|e| e.to_string())? {
            return Err(
                "Selected repository identity changed. Reopen Queue work group to review the replacement.".into(),
            );
        }
        Ok(())
    }
}

fn common_dir(path: &Path) -> Result<PathBuf> {
    canonical_common_dir(&git::read_path(
        path,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?)
}

fn canonical_common_dir(dir: &str) -> Result<PathBuf> {
    std::fs::canonicalize(dir).map_err(|e| format!("Cannot identify Git repository: {e}"))
}

fn commit(path: &Path, reference: &str) -> Result<String> {
    git::read(
        path,
        &[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{reference}^{{commit}}"),
        ],
    )
}

impl Repository {
    /// Ownership of every worktree Forge created here and has not disposed of, as plain data.
    pub(super) fn record(&self) -> Result<RepositoryRecord> {
        let facts = |directory: &OwnedDirectory| {
            directory
                .facts()
                .map_err(|e| format!("Cannot record directory identity: {e}"))
        };
        Ok(RepositoryRecord {
            start: self.start.clone(),
            feature_branch: self.feature_branch.clone(),
            common_dir: self.binding.common_dir.clone(),
            common_dir_facts: facts(&self.binding.directory)?,
            worktrees: self
                .created_checkouts
                .lock()
                .unwrap()
                .iter()
                .map(|(path, root)| Ok((path.clone(), facts(root)?)))
                .collect::<Result<_>>()?,
        })
    }

    /// Reads nothing yet: each use checks the repository and its worktree against the record, and names what differs.
    pub(super) fn restore(record: RepositoryRecord) -> Self {
        let created_checkouts = record
            .worktrees
            .into_iter()
            .map(|(path, facts)| (path, OwnedDirectory::recorded(facts)))
            .collect();
        Self {
            start: record.start,
            binding: Arc::new(RepositoryBinding {
                common_dir: record.common_dir,
                directory: OwnedDirectory::recorded(record.common_dir_facts),
            }),
            created_checkouts: std::sync::Mutex::new(created_checkouts),
            feature_branch: record.feature_branch,
            effects: Default::default(),
        }
    }

    pub(super) fn verify(&self) -> Result<()> {
        let path = Path::new(&self.start.repository);
        if self.is_unchanged(path) {
            return Ok(());
        }
        // Asked again one at a time, to name what changed.
        self.binding.verify(path)?;
        if git::repository_root(path)? != self.start.repository {
            return Err("Selected repository root changed.".into());
        }
        Ok(())
    }

    /// Both identity checks of `verify` from one Git process; it runs before and after nearly every Git effect.
    fn is_unchanged(&self, path: &Path) -> bool {
        let args = [
            "rev-parse",
            "--show-toplevel",
            "--path-format=absolute",
            "--git-common-dir",
        ];
        git::read_exact(path, &args).is_ok_and(|output| {
            output
                .strip_prefix(&format!("{}\n", self.start.repository))
                .and_then(|rest| rest.strip_suffix('\n'))
                .and_then(|dir| std::fs::canonicalize(dir).ok())
                .is_some_and(|dir| {
                    dir == self.binding.common_dir && self.binding.directory.is_at(&dir).unwrap_or(false)
                })
        })
    }

    pub(super) fn create_feature(&self, path: &Path) -> std::result::Result<Workspace, WorkspaceFailure> {
        self.create(
            &self.start.starting_ref,
            &self.start.commit,
            &self.feature_branch,
            path,
            None,
        )
    }

    /// Verify the last recorded integration, never adopt an unexpected clean branch advance.
    pub(super) fn current_feature(&self, feature: &Workspace) -> Result<Workspace> {
        self.verify()?;
        self.verify_workspace(feature, &feature.commit)?;
        Ok(feature.clone())
    }

    /// The explicit feature tip is checked in both its ref and dedicated worktree before branching.
    pub(super) fn create_child(
        &self,
        feature: &Workspace,
        tip: &str,
        branch: &str,
        path: &Path,
    ) -> std::result::Result<Workspace, WorkspaceFailure> {
        self.create(&feature.reference, tip, branch, path, Some(feature))
    }

    fn observe(&self, reference: &str, path: &Path) -> WorkspaceObservation {
        let repo = Path::new(&self.start.repository);
        let identity = self.verify();
        WorkspaceObservation {
            reference: identity
                .clone()
                .and_then(|_| {
                    git::read(
                        repo,
                        &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads/"],
                    )
                })
                .map(|refs| {
                    refs.lines()
                        .find_map(|line| line.strip_prefix(&format!("{reference} ")).map(str::to_owned))
                }),
            path_exists: match std::fs::symlink_metadata(path) {
                Ok(_) => Ok(true),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
                Err(e) => Err(e.to_string()),
            },
            worktrees: identity.and_then(|_| git::read(repo, &["worktree", "list", "--porcelain"])),
        }
    }

    fn verify_workspace(&self, workspace: &Workspace, tip: &str) -> Result<()> {
        self.verify_workspace_state(workspace, tip, false)
    }

    pub(super) fn verify_workspace_state(&self, workspace: &Workspace, tip: &str, pending_merge: bool) -> Result<()> {
        verify_visible_index(&workspace.path)?;
        let repo = Path::new(&self.start.repository);
        // An unfinished operation is named first: it explains the dirty worktree it leaves.
        let markers: Vec<&str> = [
            "MERGE_HEAD",
            "CHERRY_PICK_HEAD",
            "REVERT_HEAD",
            "rebase-merge",
            "rebase-apply",
            "sequencer",
            "BISECT_LOG",
        ]
        .into_iter()
        .filter(|marker| !(pending_merge && *marker == "MERGE_HEAD"))
        .collect();
        // One Git process answers all of these. `--revs-only` leaves out a commit that does not exist, which then
        // fails the comparison below.
        let mut args = vec![
            "rev-parse",
            "--revs-only",
            "--show-toplevel",
            "--path-format=absolute",
            "--git-common-dir",
        ];
        for marker in &markers {
            args.extend(["--git-path", marker]);
        }
        let branch = format!("{}^{{commit}}", workspace.reference);
        args.extend(["HEAD^{commit}", &branch]);
        let output = git::read(&workspace.path, &args)?;
        let lines: Vec<&str> = output.split('\n').collect();
        let [top, common_dir, rest @ ..] = &lines[..] else {
            return Err("Cannot observe the managed worktree's identity.".into());
        };
        let (paths, commits) = rest.split_at(markers.len().min(rest.len()));
        for (marker, path) in marker_paths(&markers, paths)? {
            match std::fs::symlink_metadata(path) {
                Ok(_) => {
                    return Err(format!(
                        "Unfinished Git operation ({marker}); preserve and resolve it before evaluation."
                    ));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("Cannot observe Git operation state: {e}")),
            }
        }
        if canonical_common_dir(common_dir)? != self.binding.common_dir
            || git::read(&workspace.path, &["symbolic-ref", "HEAD"])? != workspace.reference
            || commits != [tip, tip]
            || !pending_merge
                && !git::read(&workspace.path, &["status", "--porcelain=v1", "--untracked-files=all"])?.is_empty()
        {
            return Err("Managed workspace identity, tip or clean state changed.".into());
        }
        if std::fs::canonicalize(top).map_err(|e| e.to_string())? != workspace.path {
            return Err("Managed workspace path changed.".into());
        }
        let listing = git::read(repo, &["worktree", "list", "--porcelain", "-z"])?;
        let registered = listing.split("\0\0").any(|record| {
            let fields: Vec<_> = record.split('\0').collect();
            fields.contains(&format!("worktree {}", workspace.path.display()).as_str())
                && fields.contains(&format!("HEAD {tip}").as_str())
                && fields.contains(&format!("branch {}", workspace.reference).as_str())
        });
        if !registered {
            return Err("Managed worktree registration changed.".into());
        }
        Ok(())
    }

    /// Observe only runtime-owned paths/refs, never paths or commands named by a report.
    pub(super) fn candidate(&self, feature: &Workspace, workspace: &Workspace) -> Result<super::ObservedCandidate> {
        self.verify()?;
        self.verify_workspace(feature, &feature.commit)?;
        let mut subject = workspace.clone();
        subject.commit = feature.commit.clone();
        let candidate = self.candidate_at_base(&subject)?;
        self.verify_workspace(feature, &feature.commit)?;
        Ok(candidate)
    }

    /// A retained implementation may finish against its original base while other outcomes integrate.
    pub(super) fn candidate_at_base(&self, workspace: &Workspace) -> Result<super::ObservedCandidate> {
        self.verify()?;
        let head = commit(&workspace.path, "HEAD")?;
        self.verify_workspace(workspace, &head)?;
        if git::read(&workspace.path, &["merge-base", &workspace.commit, &head])? != workspace.commit {
            return Err("Candidate does not contain the supplied feature base; preserve history and reconcile before evaluation.".into());
        }
        // Recheck after the reads: changed contents never inherit evidence from an earlier subject.
        self.verify_workspace(workspace, &head)?;
        self.verify()?;
        Ok(super::ObservedCandidate {
            base: workspace.commit.clone(),
            head,
            reference: workspace.reference.clone(),
            path: workspace.path.display().to_string(),
        })
    }

    /// A workflow step's role, observed after its turn: a clean worktree with no unfinished operation whose HEAD
    /// contains the step's start commit; a Reviewer must also leave HEAD at that commit.
    pub(super) fn observe_step(&self, workspace: &Workspace, reviewer: bool) -> Result<super::ObservedCandidate> {
        self.verify()?;
        if !git::read(&workspace.path, &["status", "--porcelain=v1", "--untracked-files=all"])?.is_empty() {
            return Err(if reviewer {
                "The worktree has changes; a Reviewer must leave it unchanged.".into()
            } else {
                "The worktree has uncommitted changes; commit them or remove them.".into()
            });
        }
        let observed = self.candidate_at_base(workspace)?;
        if reviewer && observed.head != workspace.commit {
            return Err(format!(
                "HEAD moved from {}; a Reviewer must leave HEAD at the commit it started from.",
                workspace.commit
            ));
        }
        Ok(observed)
    }

    /// The worktree's HEAD on its branch when it contains `workspace.commit`; an operator may have committed there.
    /// Observing a step's report later repeats every identity and clean-state check.
    pub(super) fn head_containing(&self, workspace: &Workspace) -> Option<String> {
        let head = commit(&workspace.path, "HEAD").ok()?;
        (git::read(&workspace.path, &["symbolic-ref", "HEAD"]).ok()? == workspace.reference
            && git::read(&workspace.path, &["merge-base", &workspace.commit, &head]).ok()? == workspace.commit)
            .then_some(head)
    }

    /// A Merger's result: HEAD is a merge commit containing both the ticket tip and the integration tip.
    pub(super) fn observe_merge(
        &self,
        workspace: &Workspace,
        ticket_tip: &str,
        integration_tip: &str,
        head: &str,
    ) -> Result<()> {
        let merge = git::read(
            &workspace.path,
            &["rev-parse", "--verify", "--quiet", &format!("{head}^2")],
        )
        .is_ok();
        if !merge || !self.contains(workspace, ticket_tip, head)? || !self.contains(workspace, integration_tip, head)? {
            return Err("HEAD must be a merge commit containing both the ticket tip and the integration tip; finish and commit the merge.".into());
        }
        Ok(())
    }

    /// A retained path must still be the original directory and sole unlocked checkout for its ref.
    pub(super) fn retained_ownership(&self, workspace: &Workspace) -> Result<()> {
        self.verify()?;
        {
            let checkouts = self.created_checkouts.lock().unwrap();
            let owned = checkouts
                .get(&workspace.path)
                .ok_or("No retained worktree ownership record.")?;
            verify_created_root(owned, &workspace.path)?;
        }
        let listing = git::read(
            Path::new(&self.start.repository),
            &["worktree", "list", "--porcelain", "-z"],
        )?;
        let branch = format!("branch {}", workspace.reference);
        let path = format!("worktree {}", workspace.path.display());
        let has = |row: &str, wanted: &str| row.split('\0').any(|field| field == wanted);
        let shown = workspace.path.display();
        let row = listing
            .split("\0\0")
            .find(|row| has(row, &path))
            .ok_or_else(|| format!("The worktree {shown} is no longer registered with Git."))?;
        if !has(row, &branch) {
            return Err(format!(
                "The worktree {shown} is no longer on branch {}.",
                workspace.reference.trim_start_matches("refs/heads/")
            ));
        }
        if row.split('\0').any(|f| f == "locked" || f.starts_with("locked ")) {
            return Err(format!(
                "The worktree {shown} is locked; unlock it with `git worktree unlock`."
            ));
        }
        if listing.split("\0\0").filter(|row| has(row, &branch)).count() > 1 {
            return Err(format!("Another worktree has the same branch as {shown} checked out."));
        }
        Ok(())
    }

    /// Why a paused group's worktree cannot be continued: it is not where and what it was, or its branch lost one of
    /// the recorded `commits`.
    pub(super) fn resume_problems<'a>(
        &self,
        workspace: &Workspace,
        commits: impl IntoIterator<Item = &'a str>,
    ) -> Vec<String> {
        let mut problems: Vec<_> = self.retained_ownership(workspace).err().into_iter().collect();
        let repo = Path::new(&self.start.repository);
        for recorded in commits {
            if git::read(repo, &["merge-base", recorded, &workspace.reference]).as_deref() != Ok(recorded) {
                problems.push(format!(
                    "Branch {} no longer contains commit {}, which Forge recorded.",
                    workspace.reference.trim_start_matches("refs/heads/"),
                    &recorded[..recorded.len().min(12)]
                ));
            }
        }
        problems
    }

    pub(super) fn worktree_state(&self, workspace: &Workspace) -> Result<WorktreeState> {
        let path = &workspace.path;
        let status = git::read_exact(
            path,
            &[
                "status",
                "--porcelain=v1",
                "-z",
                "--no-renames",
                "--untracked-files=all",
            ],
        )?;
        let changes = status.split_terminator('\0').map(|entry| {
            // A file edited again keeps its status line, so its size and time tell.
            let file = std::fs::symlink_metadata(path.join(entry.get(3..).unwrap_or_default())).ok();
            format!("{entry} {:?}", file.map(|f| (f.len(), f.modified().ok())))
        });
        Ok(WorktreeState {
            head: commit(path, "HEAD")?,
            changes: changes.collect(),
        })
    }

    pub(super) fn merge_in_progress(&self, workspace: &Workspace) -> bool {
        commit(&workspace.path, "MERGE_HEAD").is_ok()
    }

    pub(super) fn contains(&self, workspace: &Workspace, ancestor: &str, head: &str) -> Result<bool> {
        self.verify()?;
        Ok(git::read(&workspace.path, &["merge-base", ancestor, head])? == ancestor)
    }

    /// Merge the recorded feature tip into the clean candidate with the repository's configured identity.
    /// `Ok(None)`: the merge conflicted and is left in progress for a Merger. A merge failing without conflicts
    /// is aborted and the candidate proven exactly unchanged.
    pub(super) fn merge_feature_tip(
        &self,
        feature: &Workspace,
        workspace: &Workspace,
        head: &str,
        ticket_ref: &str,
        successor: bool,
    ) -> Result<Option<String>> {
        self.publication_ownership(feature, workspace, successor)?;
        self.current_feature(feature)
            .and_then(|_| self.verify_workspace(workspace, head))
            .map_err(|e| {
                format!("Candidate or recorded feature changed before integration; preserve work and inspect Git: {e}")
            })?;
        // Already contains the tip: a no-op `git merge` would still rewrite ORIG_HEAD.
        if self.contains(workspace, &feature.commit, head)? {
            return Ok(Some(head.to_owned()));
        }
        let short = git::read(&workspace.path, &["rev-parse", "--short", &feature.commit])?;
        let message = format!("🔀(integration): merge {short} into {ticket_ref}");
        // `--ff` overrides merge.ff config, so a no-change candidate fast-forwards instead of making an empty commit.
        // `--no-rerere-autoupdate` keeps a replayed resolution unstaged, so the conflict still reaches a merger.
        let output = git::command(&workspace.path)
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "merge",
                "--ff",
                "--no-edit",
                "--no-squash",
                "--no-autostash",
                "--no-rerere-autoupdate",
                "-m",
                &message,
                &feature.commit,
            ])
            .output()
            .map_err(|e| format!("Integration merge response unavailable: {e}"))?;
        if output.status.success() {
            let merge = commit(&workspace.path, "HEAD")?;
            self.verify_workspace(workspace, &merge)?;
            if !self.contains(workspace, head, &merge)? || !self.contains(workspace, &feature.commit, &merge)? {
                return Err("Integration merge did not preserve both histories; preserve and inspect Git.".into());
            }
            return Ok(Some(merge));
        }
        // Only unmerged paths are a merger's job; a failed commit step (signing, identity) is the environment's.
        let conflicted = git::read(&workspace.path, &["ls-files", "--unmerged"]).is_ok_and(|paths| !paths.is_empty());
        if conflicted {
            // The branch itself is untouched; only the merge of exactly the recorded tip is pending.
            if commit(&workspace.path, "MERGE_HEAD")? != feature.commit {
                return Err("Forge's conflicted integration merge is not of the recorded feature tip; preserve and inspect Git.".into());
            }
            self.verify_workspace_state(workspace, head, true).map_err(|e| {
                format!("Forge's conflicted integration merge left unexpected Git state; preserve and inspect Git: {e}")
            })?;
            return Ok(None);
        }
        // Undo only Forge's own unfinished merge (never a reset), then prove the implementer's branch is untouched.
        let _ = git::command(&workspace.path)
            .args(["-c", "core.hooksPath=/dev/null", "merge", "--abort"])
            .output();
        self.verify_workspace(workspace, head).map_err(|e| {
            format!("Forge's failed integration merge could not be undone exactly; preserve and inspect Git: {e}")
        })?;
        Err(format!(
            "Integration merge failed without conflicts; fix the Git environment (commit signing, identity) and retry: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }

    /// No repair: the accepted candidate must already descend from the expected feature tip.
    pub(super) fn publish(
        &self,
        feature: &Workspace,
        workspace: &Workspace,
        head: &str,
        successor: bool,
        #[cfg(test)] before_ref_update: Option<&(dyn Fn() + Send + Sync)>,
    ) -> Result<()> {
        let observed = self.candidate(feature, workspace)?;
        if observed.head != head {
            return Err("Accepted candidate changed before publication.".into());
        }
        #[cfg(test)]
        if let Some(probe) = before_ref_update {
            probe();
        }
        self.publication_ownership(feature, workspace, successor)?;
        // The ancestry check above establishes fast-forward; CAS prevents adopting any intervening tip.
        let output = git::command(&feature.path)
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "update-ref",
                "-m",
                "Forge exact-candidate fast-forward",
                &feature.reference,
                head,
                &feature.commit,
            ])
            .output()
            .map_err(|e| format!("Publication response unavailable: {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "Expected-old feature update failed or uncertain: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        if head != feature.commit {
            // Two-tree checkout refuses conflicting local edits. Failure preserves effects for attention, not reset.
            let output = git::command(&feature.path)
                .args([
                    "-c",
                    "core.hooksPath=/dev/null",
                    "read-tree",
                    "-u",
                    "-m",
                    &feature.commit,
                    head,
                ])
                .output()
                .map_err(|e| format!("Feature checkout response unavailable: {e}"))?;
            if !output.status.success() {
                return Err(format!(
                    "Feature checkout failed or uncertain after ref update: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                ));
            }
        }
        self.verify_published(feature, workspace, head, successor)
    }

    fn publication_ownership(&self, feature: &Workspace, workspace: &Workspace, successor: bool) -> Result<()> {
        if successor {
            self.retained_ownership(feature)?;
            self.retained_ownership(workspace)?;
        }
        Ok(())
    }

    pub(super) fn verify_published(
        &self,
        feature: &Workspace,
        workspace: &Workspace,
        head: &str,
        successor: bool,
    ) -> Result<()> {
        self.publication_ownership(feature, workspace, successor)?;
        self.verify()?;
        self.verify_workspace(feature, head)?;
        self.verify_workspace(workspace, head)
    }

    /// Completion disposal (ADR 0016): removes a managed worktree whatever it holds, then deletes `branch` locally.
    /// Refuses a directory Forge didn't create, one not registered here, or a locked one; Git keeps a checked-out branch.
    pub(super) fn dispose(
        &self,
        workspace: &Workspace,
        branch: Option<&str>,
    ) -> std::result::Result<(), DisposalFailure> {
        self.dispose_worktree(workspace).map_err(DisposalFailure::Worktree)?;
        if let Some(branch) = branch {
            git::read(
                Path::new(&self.start.repository),
                &["-c", "core.hooksPath=/dev/null", "branch", "-D", branch],
            )
            .map_err(DisposalFailure::Branch)?;
        }
        Ok(())
    }

    fn dispose_worktree(&self, workspace: &Workspace) -> Result<()> {
        let root = self
            .created_checkouts
            .lock()
            .unwrap()
            .remove(&workspace.path)
            .ok_or("No creation record; retain worktree.")?;
        let remove = || {
            // With the folder already gone, Git removes only this worktree's registration.
            let gone =
                std::fs::symlink_metadata(&workspace.path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
            if !gone {
                verify_created_root(&root, &workspace.path)?;
            }
            let output = git::command(Path::new(&self.start.repository))
                .args(["-c", "core.hooksPath=/dev/null", "worktree", "remove", "--force"])
                .arg(&workspace.path)
                .output()
                .map_err(|e| format!("Worktree removal response unavailable: {e}"))?;
            if output.status.success() {
                Ok(())
            } else {
                Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
            }
        };
        remove().inspect_err(|_| {
            // Keep the record so a retained worktree stays identifiable.
            self.created_checkouts
                .lock()
                .unwrap()
                .insert(workspace.path.clone(), root);
        })
    }

    /// Undoes a failed `worktree add -b` only when provably nothing else touched it: the new branch is still at
    /// `tip`, no worktree lists the branch or path, and the reserved path is gone or still empty.
    fn discard_failed_add(&self, reference: &str, tip: &str, path: &Path) -> Result<()> {
        let repo = Path::new(&self.start.repository);
        // A failed add may never have created the branch (e.g. its ref lock was held).
        let created = self.observe(reference, path).reference?;
        if created.as_deref().is_some_and(|at| at != tip) {
            return Err("the new branch moved".into());
        }
        let path_text = path.to_str().ok_or("workspace path is not UTF-8")?;
        let listing = git::read(repo, &["worktree", "list", "--porcelain", "-z"])?;
        if listing
            .split('\0')
            .any(|field| field == format!("worktree {path_text}") || field == format!("branch {reference}"))
        {
            return Err("a worktree is registered for the branch or path".into());
        }
        match std::fs::symlink_metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Ok(m) if m.is_dir() && std::fs::read_dir(path).map_err(|e| e.to_string())?.next().is_none() => {
                std::fs::remove_dir(path).map_err(|e| format!("reserved directory not removed: {e}"))?
            }
            Ok(_) => return Err("the reserved path is no longer empty".into()),
            Err(e) => return Err(e.to_string()),
        }
        if created.is_none() {
            return Ok(());
        }
        git::read(
            repo,
            &[
                "-c",
                "core.hooksPath=/dev/null",
                "update-ref",
                "--no-deref",
                "-d",
                reference,
                tip,
            ],
        )?;
        Ok(())
    }

    #[expect(clippy::too_many_lines)]
    fn create(
        &self,
        source: &str,
        tip: &str,
        branch: &str,
        path: &Path,
        feature: Option<&Workspace>,
    ) -> std::result::Result<Workspace, WorkspaceFailure> {
        let reference = format!("refs/heads/{branch}");
        let mut effect_attempted = false;
        let mut rolled_back = false;
        let mut effect = || -> Result<Workspace> {
            self.verify()?;
            let repo = Path::new(&self.start.repository);
            // Require a full object ID, not another ref/revision expression supplied as a commit.
            if !matches!(tip.len(), 40 | 64) || !tip.bytes().all(|b| b.is_ascii_hexdigit()) || commit(repo, tip)? != tip
            {
                return Err("Expected a full local commit object ID.".into());
            }
            if git::starting_commit(repo, source)? != tip {
                return Err("Starting ref changed before workspace creation.".into());
            }
            if let Some(feature) = feature {
                if feature.reference != format!("refs/heads/{}", self.feature_branch) {
                    return Err("Child source must be this group's feature workspace.".into());
                }
                self.verify_workspace(feature, tip)?;
            }
            if !path.is_absolute() || path.file_name().is_none() {
                return Err("Choose an absolute new workspace path.".into());
            }
            // Canonical parent prevents symlink/relative aliases of an existing worktree.
            let parent = std::fs::canonicalize(path.parent().ok_or("Workspace needs a parent directory.")?)
                .map_err(|e| format!("Workspace parent must already exist: {e}"))?;
            let path = parent.join(path.file_name().unwrap());
            let path_text = path.to_str().ok_or("Workspace path must be valid UTF-8.")?;
            // Shared Git text reads trim whitespace; reject ambiguous paths before creation.
            if path_text.trim_end() != path_text {
                return Err("Workspace paths must not end in trailing whitespace.".into());
            }
            let listing = git::read(repo, &["worktree", "list", "--porcelain", "-z"])?;
            for field in listing.split('\0') {
                if let Some(existing) = field.strip_prefix("worktree ")
                    && path.starts_with(existing)
                {
                    return Err("Keep managed workspaces outside existing worktrees.".into());
                }
            }
            git::admit_branch(repo, source, branch)?;
            // Git itself accepts an existing empty directory. mkdir must win before Git runs.
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new().mode(0o700).create(&path).map_err(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    format!(
                        "Workspace path already exists at {}; nothing was overwritten.",
                        path.display()
                    )
                } else {
                    format!("Could not reserve workspace at {}: {e}", path.display())
                }
            })?;
            effect_attempted = true;
            let root = OwnedDirectory::open(&path).map_err(|e| e.to_string())?;
            // Disable checkout hooks: managed setup must not run operator checkout side effects.
            let output = git::command(repo)
                .args(["-c", "core.hooksPath=/dev/null", "worktree", "add", "-b", branch])
                .arg(&path)
                .arg(tip)
                .output()
                .map_err(|e| format!("Git workspace setup could not run: {e}"))?;
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Err(match self.discard_failed_add(&reference, tip, &path) {
                    Ok(()) => {
                        rolled_back = true;
                        format!(
                            "Git workspace setup failed; Forge removed what it created: {}",
                            stderr.trim()
                        )
                    }
                    Err(e) => format!(
                        "Git workspace setup failed; branch {branch} and path {} may remain ({e}). Inspect them and remove what Forge created before starting again: {}",
                        path.display(),
                        stderr.trim()
                    ),
                });
            }
            let workspace = Workspace {
                reference: reference.clone(),
                path,
                commit: tip.into(),
            };
            verify_created_root(&root, &workspace.path)?;
            self.created_checkouts
                .lock()
                .unwrap()
                .insert(workspace.path.clone(), root);
            self.verify()?;
            // A group keeps the commit it checked when its starting ref moves; a ticket needs the current feature tip.
            if feature.is_some() && git::starting_commit(repo, source).as_deref() != Ok(tip) {
                return Err("Feature ref changed during child workspace creation; inspect retained output.".into());
            }
            self.verify_workspace(&workspace, tip)?;
            Ok(workspace)
        };
        effect().map_err(|message| {
            let observed = self.observe(&reference, path);
            WorkspaceFailure {
                effect_free: !effect_attempted
                    || rolled_back
                        && matches!(observed.reference, Ok(None))
                        && matches!(observed.path_exists, Ok(false))
                        && observed.worktrees.is_ok(),
                message,
                reference: reference.clone(),
                path: path.into(),
                observed: Box::new(observed),
            }
        })
    }
}

fn verify_visible_index(path: &Path) -> Result<()> {
    let index = git::read_exact(path, &["ls-files", "-v", "-z"])?;
    if index
        .split('\0')
        .filter_map(|entry| entry.as_bytes().first())
        .any(|tag| tag.is_ascii_lowercase() || *tag == b'S')
    {
        return Err("Index flags can hide local edits; worktree retained.".into());
    }
    Ok(())
}
