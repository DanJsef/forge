use super::repository_browser;
use super::repository_browser_tests::{commit, saved_project};
use super::repository_merge::MergeOutcome;
use super::repository_pull::{self, PullMode, PullOutcome, PullTarget};
use super::repository_rebase::RebaseOutcome;
use super::test_git::{fixture_git, git};
use forge_core::ForgeStore;
use std::path::{Path, PathBuf};

struct Fixture {
    _dir: tempfile::TempDir,
    store: ForgeStore,
    remote: PathBuf,
    repo: PathBuf,
    feature: PathBuf,
    other: PathBuf,
}

/// A bare remote, the saved repository (main tracks origin/main) with a second worktree on
/// `fix` that has no upstream, and a second clone that advances the remote.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (remote, repo, feature, other) = (
        root.join("origin.git"),
        root.join("tide"),
        root.join("tide-fix"),
        root.join("other"),
    );
    git(&root, &["init", "-q", "--bare", "-b", "main", remote.to_str().unwrap()]);
    git(&root, &["init", "-q", "-b", "main", repo.to_str().unwrap()]);
    git(&repo, &["config", "user.email", "test@example.com"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["remote", "add", "origin", remote.to_str().unwrap()]);
    commit(&repo, "sensor.conf", "interval = 15\n", "Start");
    git(&repo, &["push", "-q", "-u", "origin", "main"]);
    git(&repo, &["push", "-q", "origin", "main:release"]);
    git(
        &repo,
        &["worktree", "add", "-q", "-b", "fix", feature.to_str().unwrap(), "main"],
    );
    git(
        &root,
        &["clone", "-q", remote.to_str().unwrap(), other.to_str().unwrap()],
    );
    git(&other, &["config", "user.email", "test@example.com"]);
    git(&other, &["config", "user.name", "Test"]);
    let store = saved_project(&root, &repo);
    Fixture {
        _dir: dir,
        store,
        remote,
        repo,
        feature,
        other,
    }
}

fn target(worktree: &Path, local: &str, branch: &str) -> PullTarget {
    PullTarget {
        worktree: worktree.to_str().unwrap().into(),
        local_branch: local.into(),
        remote: "origin".into(),
        remote_branch: branch.into(),
        mode: PullMode::FastForwardOnly,
    }
}

/// HEAD, index, working files and tracking: everything a refused Pull must leave alone.
fn local_state(path: &Path) -> (String, String, String, String) {
    (
        git(path, &["rev-parse", "HEAD"]),
        git(path, &["ls-files", "-s"]),
        // The operator's own core.autocrlf may convert line endings when Git rewrites a file.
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
        std::fs::read_to_string(path.join("sensor.conf"))
            .unwrap()
            .replace("\r\n", "\n"),
    )
}

fn advance_remote(fixture: &Fixture, branch: &str, file: &str, text: &str) -> String {
    git(&fixture.other, &["fetch", "-q", "origin"]);
    git(
        &fixture.other,
        &["checkout", "-q", "-B", branch, &format!("origin/{branch}")],
    );
    let id = commit(&fixture.other, file, text, "Advance");
    git(&fixture.other, &["push", "-q", "origin", branch]);
    id
}

#[test]
fn the_view_offers_remotes_and_each_local_branch_upstream_for_preselection() {
    let fixture = fixture();
    let view = repository_browser::browse(&fixture.store, "GT").unwrap();
    assert_eq!(view.remotes, vec!["origin".to_owned()]);
    let upstream = |name: &str| {
        view.local_branches
            .iter()
            .find(|tip| tip.name == name)
            .unwrap()
            .upstream
            .clone()
    };
    let main = upstream("main").unwrap();
    assert_eq!((main.remote.as_str(), main.branch.as_str()), ("origin", "main"));
    assert_eq!(upstream("fix"), None);
}

#[test]
fn a_one_off_pull_without_an_upstream_fast_forwards_a_dirty_checkout_and_keeps_its_edits_and_tracking() {
    let fixture = fixture();
    let tip = advance_remote(&fixture, "release", "notes.md", "release notes\n");
    // Unrelated staged, unstaged and untracked work in the selected worktree.
    std::fs::write(fixture.feature.join("sensor.conf"), "interval = 20\n").unwrap();
    std::fs::write(fixture.feature.join("staged.txt"), "staged\n").unwrap();
    git(&fixture.feature, &["add", "staged.txt"]);
    std::fs::write(fixture.feature.join("scratch.txt"), "untracked\n").unwrap();
    let main_before = local_state(&fixture.repo);

    let outcome = repository_pull::pull(&fixture.store, "GT", &target(&fixture.feature, "fix", "release")).unwrap();
    assert!(
        matches!(outcome, PullOutcome::Advanced { ref to, .. } if *to == tip),
        "{outcome:?}"
    );
    assert_eq!(git(&fixture.feature, &["rev-parse", "fix"]).trim(), tip);
    assert_eq!(
        git(&fixture.feature, &["symbolic-ref", "--short", "HEAD"]).trim(),
        "fix"
    );
    // The operator's own core.autocrlf may convert line endings on checkout.
    assert_eq!(
        std::fs::read_to_string(fixture.feature.join("notes.md"))
            .unwrap()
            .replace("\r\n", "\n"),
        "release notes\n"
    );
    assert_eq!(
        std::fs::read_to_string(fixture.feature.join("sensor.conf")).unwrap(),
        "interval = 20\n"
    );
    assert_eq!(
        std::fs::read_to_string(fixture.feature.join("scratch.txt")).unwrap(),
        "untracked\n"
    );
    assert_eq!(
        git(&fixture.feature, &["diff", "--cached", "--name-only"]),
        "staged.txt\n"
    );
    // Tracking is unchanged and the other worktree did not move.
    assert!(
        fixture_git(&fixture.feature)
            .args(["config", "branch.fix.merge"])
            .output()
            .unwrap()
            .stdout
            .is_empty()
    );
    assert_eq!(local_state(&fixture.repo), main_before);

    let again = repository_pull::pull(&fixture.store, "GT", &target(&fixture.feature, "fix", "release")).unwrap();
    assert_eq!(again, PullOutcome::UpToDate);
}

#[test]
fn pull_fetches_only_the_selected_remote_branch() {
    let fixture = fixture();
    advance_remote(&fixture, "release", "notes.md", "release\n");
    let main_tip = advance_remote(&fixture, "main", "other.md", "main\n");
    repository_pull::pull(&fixture.store, "GT", &target(&fixture.feature, "fix", "release")).unwrap();
    assert_ne!(git(&fixture.repo, &["rev-parse", "origin/main"]).trim(), main_tip);
}

#[test]
fn a_divergent_pull_reports_the_fetch_and_leaves_the_local_branch_head_index_and_files_unchanged() {
    let fixture = fixture();
    let remote_tip = advance_remote(&fixture, "main", "remote.md", "remote\n");
    commit(&fixture.repo, "sensor.conf", "interval = 30\n", "Local advance");
    std::fs::write(fixture.repo.join("sensor.conf"), "interval = 45\n").unwrap();
    let before = local_state(&fixture.repo);

    let outcome = repository_pull::pull(&fixture.store, "GT", &target(&fixture.repo, "main", "main")).unwrap();
    assert_eq!(outcome, PullOutcome::Diverged);
    assert_eq!(local_state(&fixture.repo), before);
    // The remote-tracking ref advanced; that is not local integration.
    assert_eq!(git(&fixture.repo, &["rev-parse", "origin/main"]).trim(), remote_tip);
    assert_eq!(
        git(&fixture.repo, &["rev-list", "--count", "main..origin/main"]).trim(),
        "1"
    );
    assert_eq!(
        git(&fixture.repo, &["rev-list", "--merges", "--count", "main"]).trim(),
        "0"
    );
    assert!(!fixture.repo.join("remote.md").exists());
    assert_eq!(git(&fixture.remote, &["rev-parse", "main"]).trim(), remote_tip);
}

#[test]
fn a_fast_forward_that_would_overwrite_edits_is_refused_and_a_retry_rechecks_current_state() {
    let fixture = fixture();
    let tip = advance_remote(&fixture, "main", "sensor.conf", "interval = 90\n");
    std::fs::write(fixture.repo.join("sensor.conf"), "interval = 45\n").unwrap();
    let before = local_state(&fixture.repo);
    let outcome = repository_pull::pull(&fixture.store, "GT", &target(&fixture.repo, "main", "main")).unwrap();
    assert!(matches!(outcome, PullOutcome::OverwriteRefused { .. }), "{outcome:?}");
    assert_eq!(local_state(&fixture.repo), before);
    // An untracked file in the way is refused the same way.
    let fresh = advance_remote(&fixture, "release", "scratch.txt", "remote\n");
    std::fs::write(fixture.feature.join("scratch.txt"), "mine\n").unwrap();
    let outcome = repository_pull::pull(&fixture.store, "GT", &target(&fixture.feature, "fix", "release")).unwrap();
    assert!(matches!(outcome, PullOutcome::OverwriteRefused { .. }), "{outcome:?}");
    assert_eq!(
        std::fs::read_to_string(fixture.feature.join("scratch.txt")).unwrap(),
        "mine\n"
    );
    assert_ne!(git(&fixture.feature, &["rev-parse", "HEAD"]).trim(), fresh);
    // Retry is an ordinary attempt: it is refused again, then succeeds once the edit is gone.
    let outcome = repository_pull::pull(&fixture.store, "GT", &target(&fixture.repo, "main", "main")).unwrap();
    assert!(matches!(outcome, PullOutcome::OverwriteRefused { .. }));
    git(&fixture.repo, &["checkout", "--", "sensor.conf"]);
    let outcome = repository_pull::pull(&fixture.store, "GT", &target(&fixture.repo, "main", "main")).unwrap();
    assert!(matches!(outcome, PullOutcome::Advanced { ref to, .. } if *to == tip));
}

#[test]
fn a_failed_fetch_and_a_stale_target_are_reported_without_moving_anything() {
    let fixture = fixture();
    let before = local_state(&fixture.repo);
    let outcome = repository_pull::pull(&fixture.store, "GT", &target(&fixture.repo, "main", "missing")).unwrap();
    assert!(matches!(outcome, PullOutcome::FetchFailed { .. }), "{outcome:?}");
    // Pull refuses a stale target exactly as Push and Publish do.
    let stale = repository_pull::pull(&fixture.store, "GT", &target(&fixture.repo, "fix", "main")).unwrap_err();
    assert!(
        stale
            .to_string()
            .contains("no longer has fix checked out. Refresh and retry."),
        "{stale}"
    );
    let mut unknown = target(&fixture.repo, "main", "main");
    unknown.remote = "upstream".into();
    assert!(repository_pull::pull(&fixture.store, "GT", &unknown).is_err());
    assert!(repository_pull::pull(&fixture.store, "GT", &target(&fixture.other, "main", "main")).is_err());
    assert_eq!(local_state(&fixture.repo), before);
}

#[test]
fn a_staged_edit_in_the_fast_forward_path_is_kept_and_refused() {
    let fixture = fixture();
    advance_remote(&fixture, "main", "sensor.conf", "interval = 90\n");
    std::fs::write(fixture.repo.join("sensor.conf"), "interval = 45\n").unwrap();
    git(&fixture.repo, &["add", "sensor.conf"]);
    let before = local_state(&fixture.repo);
    let outcome = repository_pull::pull(&fixture.store, "GT", &target(&fixture.repo, "main", "main")).unwrap();
    assert!(matches!(outcome, PullOutcome::OverwriteRefused { .. }), "{outcome:?}");
    assert_eq!(local_state(&fixture.repo), before);
}

#[test]
fn a_fast_forward_blocked_by_a_held_index_lock_reports_gits_reason_not_an_overwrite() {
    let fixture = fixture();
    advance_remote(&fixture, "main", "notes.md", "remote\n");
    std::fs::write(fixture.repo.join(".git/index.lock"), "").unwrap();
    let error = repository_pull::pull(&fixture.store, "GT", &target(&fixture.repo, "main", "main")).unwrap_err();
    assert!(error.to_string().contains("index.lock"), "{error}");
}

/// main and origin/main diverge: a local commit and a remote commit, on `file` each.
fn diverge(fixture: &Fixture, local_file: &str, remote_file: &str) -> (String, String) {
    let remote = advance_remote(fixture, "main", remote_file, "remote\n");
    let local = commit(&fixture.repo, local_file, "local\n", "Local");
    (local, remote)
}

fn pull_with(fixture: &Fixture, mode: PullMode) -> PullOutcome {
    let target = PullTarget {
        mode,
        ..target(&fixture.repo, "main", "main")
    };
    repository_pull::pull(&fixture.store, "GT", &target).unwrap()
}

#[test]
fn pull_with_rebase_fetches_and_replays_the_local_branch_onto_the_remote_branch() {
    let fixture = fixture();
    let (local, remote) = diverge(&fixture, "notes.md", "buoy.conf");
    let PullOutcome::Rebase {
        outcome: RebaseOutcome::Rebased { from, to, needs_force },
    } = pull_with(&fixture, PullMode::Rebase)
    else {
        panic!("expected a rebase")
    };
    assert_eq!((from, needs_force), (local, false));
    assert_eq!(git(&fixture.repo, &["rev-parse", "HEAD~1"]).trim(), remote);
    assert_eq!(git(&fixture.repo, &["rev-parse", "HEAD"]).trim(), to);
}

#[test]
fn pull_with_merge_fetches_and_merges_the_remote_branch_into_the_local_branch() {
    let fixture = fixture();
    let (local, remote) = diverge(&fixture, "notes.md", "buoy.conf");
    let PullOutcome::Merge {
        outcome: MergeOutcome::Merged { from, commit },
    } = pull_with(&fixture, PullMode::Merge)
    else {
        panic!("expected a merge commit")
    };
    assert_eq!(from, local);
    assert_eq!(
        git(&fixture.repo, &["rev-list", "--parents", "-n1", "HEAD"]).trim(),
        format!("{commit} {local} {remote}")
    );
}

#[test]
fn a_conflicted_pull_with_rebase_or_merge_is_aborted_and_changes_nothing_but_the_fetch() {
    for mode in [PullMode::Rebase, PullMode::Merge] {
        let fixture = fixture();
        diverge(&fixture, "sensor.conf", "sensor.conf");
        git(&fixture.repo, &["fetch", "-q", "origin"]);
        let before = (local_state(&fixture.repo), git(&fixture.repo, &["stash", "list"]));
        let outcome = pull_with(&fixture, mode);
        let paths = match outcome {
            PullOutcome::Rebase {
                outcome: RebaseOutcome::Conflict { paths },
            }
            | PullOutcome::Merge {
                outcome: MergeOutcome::Conflict { paths },
            } => paths,
            other => panic!("expected a conflict for {mode:?}, got {other:?}"),
        };
        assert_eq!(paths, ["sensor.conf"]);
        assert_eq!(
            (local_state(&fixture.repo), git(&fixture.repo, &["stash", "list"])),
            before
        );
    }
}

#[test]
fn pull_with_rebase_or_merge_refuses_while_git_is_mid_operation() {
    let fixture = fixture();
    let head = git(&fixture.repo, &["rev-parse", "HEAD"]);
    std::fs::write(fixture.repo.join(".git/MERGE_HEAD"), format!("{head}\n")).unwrap();
    for mode in [PullMode::Rebase, PullMode::Merge] {
        let target = PullTarget {
            mode,
            ..target(&fixture.repo, "main", "main")
        };
        assert!(matches!(
            repository_pull::pull(&fixture.store, "GT", &target),
            Err(super::repository_browser::BrowseError::Refused(_))
        ));
    }
}
