use super::repository_browser::BrowseError;
use super::repository_browser_tests::{commit, saved_project};
use super::repository_merge::MergeIntoCurrent;
use super::repository_rebase::{self, RebaseOutcome};
use super::test_git::{git, git_status};
use forge_core::ForgeStore;
use std::path::{Path, PathBuf};

struct Fixture {
    _dir: tempfile::TempDir,
    store: ForgeStore,
    repo: PathBuf,
}

/// The saved repository on main with a bare origin; `side` branches from main's first commit.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (remote, repo) = (root.join("origin.git"), root.join("tide"));
    git(&root, &["init", "-q", "--bare", "-b", "main", remote.to_str().unwrap()]);
    git(&root, &["init", "-q", "-b", "main", repo.to_str().unwrap()]);
    git(&repo, &["config", "user.email", "test@example.com"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["remote", "add", "origin", remote.to_str().unwrap()]);
    commit(&repo, "sensor.conf", "interval = 15\n", "Start");
    commit(&repo, "notes.md", "notes\n", "Notes");
    git(&repo, &["branch", "side"]);
    let store = saved_project(&root, &repo);
    Fixture { _dir: dir, store, repo }
}

impl Fixture {
    fn on_side(&self, file: &str, text: &str) -> String {
        git(&self.repo, &["switch", "-q", "side"]);
        let tip = commit(&self.repo, file, text, "Side change");
        git(&self.repo, &["switch", "-q", "main"]);
        tip
    }

    fn rebase(&self, source: &str, remote: bool) -> Result<RebaseOutcome, BrowseError> {
        repository_rebase::rebase_current(
            &self.store,
            "GT",
            &MergeIntoCurrent {
                worktree: self.repo.to_str().unwrap().into(),
                current: "main".into(),
                source: source.into(),
                remote,
            },
        )
    }
}

/// HEAD, index, working files, refs and stashes: everything a stopped rebase must leave alone.
fn state(path: &Path) -> Vec<String> {
    let mut files: Vec<_> = std::fs::read_dir(path)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|file| file.is_file())
        // The operator's own core.autocrlf may convert line endings when Git rewrites a file.
        .map(|file| {
            let text = std::fs::read_to_string(&file).unwrap().replace("\r\n", "\n");
            format!("{}={text}", file.display())
        })
        .collect();
    files.sort();
    let mut state = vec![
        git(path, &["rev-parse", "HEAD"]),
        git(path, &["symbolic-ref", "-q", "HEAD"]),
        git(path, &["ls-files", "-s"]),
        git(
            path,
            &[
                "-c",
                "core.autocrlf=true",
                "status",
                "--porcelain=v1",
                "--untracked-files=all",
            ],
        ),
        git(path, &["for-each-ref"]),
        git(path, &["stash", "list"]),
    ];
    state.extend(files);
    state
}

#[test]
fn replays_the_current_branch_and_says_push_needs_force_when_it_was_on_its_upstream() {
    let fixture = fixture();
    let side = fixture.on_side("buoy.conf", "depth = 4\n");
    let main = commit(&fixture.repo, "notes.md", "more notes\n", "Main change");
    git(&fixture.repo, &["push", "-q", "-u", "origin", "main"]);
    let RebaseOutcome::Rebased { from, to, needs_force } = fixture.rebase("side", false).unwrap() else {
        panic!("expected a rebase");
    };
    assert_eq!(from, main);
    assert!(needs_force);
    assert_eq!(git(&fixture.repo, &["rev-parse", "HEAD"]).trim(), to);
    assert_eq!(git(&fixture.repo, &["rev-parse", "HEAD~1"]).trim(), side);
    assert_eq!(git(&fixture.repo, &["log", "-1", "--format=%s"]).trim(), "Main change");
    assert_eq!(fixture.rebase("side", false).unwrap(), RebaseOutcome::UpToDate);
}

#[test]
fn says_push_needs_force_when_a_pushed_branch_with_unpushed_commits_is_rebased() {
    let fixture = fixture();
    fixture.on_side("buoy.conf", "depth = 4\n");
    commit(&fixture.repo, "notes.md", "more notes\n", "Pushed change");
    git(&fixture.repo, &["push", "-q", "-u", "origin", "main"]);
    commit(&fixture.repo, "sensor.conf", "interval = 30\n", "Unpushed change");
    let outcome = fixture.rebase("side", false).unwrap();
    assert!(
        matches!(outcome, RebaseOutcome::Rebased { needs_force: true, .. }),
        "{outcome:?}"
    );
}

#[test]
fn a_fast_forward_onto_a_remote_tracking_branch_needs_no_force() {
    let fixture = fixture();
    git(&fixture.repo, &["push", "-q", "-u", "origin", "main"]);
    let tip = fixture.on_side("buoy.conf", "depth = 4\n");
    git(&fixture.repo, &["push", "-q", "origin", "side"]);
    let outcome = fixture.rebase("origin/side", true).unwrap();
    assert!(
        matches!(outcome, RebaseOutcome::Rebased { ref to, needs_force: false, .. } if *to == tip),
        "{outcome:?}"
    );
}

#[test]
fn a_conflict_is_aborted_and_restores_everything_exactly() {
    let fixture = fixture();
    fixture.on_side("sensor.conf", "interval = 30\n");
    commit(&fixture.repo, "sensor.conf", "interval = 5\n", "Main change");
    std::fs::write(fixture.repo.join("scratch.txt"), "untracked\n").unwrap();
    std::fs::write(fixture.repo.join("notes.md"), "stashed edit\n").unwrap();
    git(&fixture.repo, &["stash", "push", "-q", "-m", "kept", "--", "notes.md"]);
    let before = state(&fixture.repo);
    assert_eq!(
        fixture.rebase("side", false).unwrap(),
        RebaseOutcome::Conflict {
            paths: vec!["sensor.conf".into()]
        }
    );
    assert_eq!(state(&fixture.repo), before);
    assert!(!fixture.repo.join(".git/rebase-merge").exists());
}

#[test]
fn unstaged_changes_are_refused_without_autostash() {
    let fixture = fixture();
    git(&fixture.repo, &["config", "rebase.autoStash", "true"]);
    fixture.on_side("buoy.conf", "depth = 4\n");
    commit(&fixture.repo, "notes.md", "more notes\n", "Main change");
    std::fs::write(fixture.repo.join("sensor.conf"), "interval = 1\n").unwrap();
    let before = state(&fixture.repo);
    let outcome = fixture.rebase("side", false).unwrap();
    assert!(
        matches!(&outcome, RebaseOutcome::Refused { message } if message.contains("unstaged changes")),
        "{outcome:?}"
    );
    assert_eq!(state(&fixture.repo), before);
}

#[test]
fn an_operation_in_progress_or_a_detached_head_is_refused() {
    let fixture = fixture();
    let side = fixture.on_side("sensor.conf", "interval = 30\n");
    commit(&fixture.repo, "sensor.conf", "interval = 5\n", "Main change");
    let (ok, _, _) = git_status(&fixture.repo, &["cherry-pick", &side]);
    assert!(!ok, "the cherry-pick should stop on its conflict");
    let before = state(&fixture.repo);
    assert!(matches!(fixture.rebase("side", false), Err(BrowseError::Refused(r)) if r.contains("cherry-pick")));
    assert_eq!(state(&fixture.repo), before);
    git(&fixture.repo, &["cherry-pick", "--abort"]);
    git(&fixture.repo, &["switch", "-q", "--detach", "HEAD"]);
    assert!(matches!(fixture.rebase("side", false), Err(BrowseError::Refused(_))));
}
