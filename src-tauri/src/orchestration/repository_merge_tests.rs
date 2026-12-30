use super::repository_browser::BrowseError;
use super::repository_browser_tests::{commit, saved_project};
use super::repository_merge::{self, MergeIntoCurrent, MergeOutcome};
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

    fn merge(&self, source: &str, remote: bool) -> Result<MergeOutcome, BrowseError> {
        repository_merge::merge_into_current(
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

/// HEAD, index, working files, refs and stashes: everything a stopped merge must leave alone.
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
fn fast_forwards_when_the_current_branch_is_behind() {
    let fixture = fixture();
    let head = git(&fixture.repo, &["rev-parse", "HEAD"]).trim().to_owned();
    let tip = fixture.on_side("buoy.conf", "depth = 4\n");
    assert_eq!(
        fixture.merge("side", false).unwrap(),
        MergeOutcome::FastForwarded {
            from: head,
            to: tip.clone()
        }
    );
    assert_eq!(git(&fixture.repo, &["rev-parse", "HEAD"]).trim(), tip);
    assert_eq!(fixture.merge("side", false).unwrap(), MergeOutcome::UpToDate);
}

#[test]
fn fast_forwards_to_a_remote_tracking_branch() {
    let fixture = fixture();
    let tip = fixture.on_side("buoy.conf", "depth = 4\n");
    git(&fixture.repo, &["push", "-q", "origin", "side"]);
    let outcome = fixture.merge("origin/side", true).unwrap();
    assert!(
        matches!(outcome, MergeOutcome::FastForwarded { ref to, .. } if *to == tip),
        "{outcome:?}"
    );
}

#[test]
fn creates_a_merge_commit_with_gits_default_message() {
    let fixture = fixture();
    let side = fixture.on_side("buoy.conf", "depth = 4\n");
    let main = commit(&fixture.repo, "notes.md", "more notes\n", "Main change");
    let MergeOutcome::Merged { from, commit } = fixture.merge("side", false).unwrap() else {
        panic!("expected a merge commit");
    };
    assert_eq!(from, main);
    assert_eq!(git(&fixture.repo, &["rev-parse", "HEAD"]).trim(), commit);
    assert_eq!(
        git(&fixture.repo, &["rev-list", "--parents", "-n1", "HEAD"]).trim(),
        format!("{commit} {main} {side}")
    );
    assert_eq!(
        git(&fixture.repo, &["log", "-1", "--format=%s"]).trim(),
        "Merge branch 'side'"
    );
}

#[test]
fn a_conflict_is_aborted_and_restores_everything_exactly() {
    let fixture = fixture();
    fixture.on_side("sensor.conf", "interval = 30\n");
    commit(&fixture.repo, "sensor.conf", "interval = 5\n", "Main change");
    // Unrelated local work the merge does not touch must survive the abort byte for byte.
    std::fs::write(fixture.repo.join("notes.md"), "draft edit\n").unwrap();
    std::fs::write(fixture.repo.join("scratch.txt"), "untracked\n").unwrap();
    git(&fixture.repo, &["stash", "push", "-q", "-m", "kept", "--", "notes.md"]);
    std::fs::write(fixture.repo.join("notes.md"), "draft edit\n").unwrap();
    let before = state(&fixture.repo);
    assert_eq!(
        fixture.merge("side", false).unwrap(),
        MergeOutcome::Conflict {
            paths: vec!["sensor.conf".into()]
        }
    );
    assert_eq!(state(&fixture.repo), before);
    assert!(!fixture.repo.join(".git/MERGE_HEAD").exists());
}

#[test]
fn local_changes_git_would_overwrite_are_refused_and_kept() {
    let fixture = fixture();
    fixture.on_side("sensor.conf", "interval = 30\n");
    commit(&fixture.repo, "notes.md", "more notes\n", "Main change");
    std::fs::write(fixture.repo.join("sensor.conf"), "interval = 1\n").unwrap();
    let before = state(&fixture.repo);
    let outcome = fixture.merge("side", false).unwrap();
    assert!(
        matches!(&outcome, MergeOutcome::Refused { message } if message.contains("would be overwritten")),
        "{outcome:?}"
    );
    assert_eq!(state(&fixture.repo), before);
}

#[test]
fn an_operation_started_outside_forge_is_refused_and_left_untouched() {
    let fixture = fixture();
    let side = fixture.on_side("sensor.conf", "interval = 30\n");
    commit(&fixture.repo, "sensor.conf", "interval = 5\n", "Main change");
    let (ok, _, _) = git_status(&fixture.repo, &["cherry-pick", &side]);
    assert!(!ok, "the cherry-pick should stop on its conflict");
    let before = state(&fixture.repo);
    let Err(BrowseError::Refused(reason)) = fixture.merge("side", false) else {
        panic!("expected a refusal");
    };
    assert!(reason.contains("cherry-pick"), "{reason}");
    assert_eq!(state(&fixture.repo), before);
    assert!(fixture.repo.join(".git/CHERRY_PICK_HEAD").exists());
}

#[test]
fn a_detached_head_or_a_moved_branch_is_refused() {
    let fixture = fixture();
    git(&fixture.repo, &["switch", "-q", "--detach", "HEAD"]);
    assert!(matches!(fixture.merge("side", false), Err(BrowseError::Refused(_))));
    git(&fixture.repo, &["switch", "-q", "side"]);
    assert!(matches!(fixture.merge("side", false), Err(BrowseError::Refused(_))));
}
