use super::operator_branches::BranchOutcome;
use super::remote_checkout::{self, RemoteCheckout, RemoteCheckoutOutcome};
use super::repository_browser_tests::{commit, saved_project};
use super::repository_pull::PullOutcome;
use super::test_git::{git, git_status};
use forge_core::ForgeStore;
use std::path::{Path, PathBuf};

struct Fixture {
    _dir: tempfile::TempDir,
    store: ForgeStore,
    repo: PathBuf,
    feature: PathBuf,
    other: PathBuf,
}

/// A bare remote with `main` and `release`, the saved repository with a second worktree on
/// `fix`, and a second clone that advances the remote.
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
    git(&repo, &["fetch", "-q", "origin"]);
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
        repo,
        feature,
        other,
    }
}

fn advance_remote(fixture: &Fixture, file: &str, text: &str) -> String {
    git(&fixture.other, &["checkout", "-q", "-B", "release", "origin/release"]);
    let id = commit(&fixture.other, file, text, "Advance");
    git(&fixture.other, &["push", "-q", "origin", "release"]);
    id
}

fn check_out(fixture: &Fixture) -> RemoteCheckoutOutcome {
    remote_checkout::check_out_remote(
        &fixture.store,
        "GT",
        RemoteCheckout {
            worktree: fixture.feature.to_str().unwrap().into(),
            remote_branch: "origin/release".into(),
        },
    )
    .unwrap()
}

fn rev(path: &Path, name: &str) -> String {
    git(path, &["rev-parse", name]).trim().to_owned()
}

fn head_branch(path: &Path) -> String {
    git(path, &["symbolic-ref", "--short", "HEAD"]).trim().to_owned()
}

fn upstream(repo: &Path, branch: &str) -> String {
    let remote = git(repo, &["config", &format!("branch.{branch}.remote")]);
    let merge = git(repo, &["config", &format!("branch.{branch}.merge")]);
    format!("{}:{}", remote.trim(), merge.trim())
}

fn parts(outcome: RemoteCheckoutOutcome) -> (BranchOutcome, Option<PullOutcome>, Option<String>) {
    match outcome {
        RemoteCheckoutOutcome::CheckedOut {
            switch,
            advance,
            fetch_error,
        } => (switch, advance, fetch_error),
        other => panic!("expected a checkout, got {other:?}"),
    }
}

#[test]
fn without_a_local_branch_it_fetches_creates_a_tracking_branch_and_switches_to_the_latest_tip() {
    let fixture = fixture();
    let tip = advance_remote(&fixture, "notes.md", "release notes\n");
    let (switch, advance, fetch_error) = parts(check_out(&fixture));
    assert!(matches!(switch, BranchOutcome::Switched { created: true, ref branch, .. } if branch == "release"));
    assert_eq!(advance, Some(PullOutcome::UpToDate));
    assert_eq!(fetch_error, None);
    assert_eq!(head_branch(&fixture.feature), "release");
    assert_eq!(rev(&fixture.feature, "HEAD"), tip);
    assert_eq!(upstream(&fixture.repo, "release"), "origin:refs/heads/release");
    assert!(fixture.feature.join("notes.md").exists());
}

#[test]
fn a_behind_tracking_branch_is_switched_to_and_fast_forwarded() {
    let fixture = fixture();
    git(&fixture.repo, &["branch", "-q", "--track", "stable", "origin/release"]);
    let before = rev(&fixture.repo, "stable");
    let tip = advance_remote(&fixture, "notes.md", "release notes\n");
    let (switch, advance, _) = parts(check_out(&fixture));
    assert!(matches!(switch, BranchOutcome::Switched { created: false, ref branch, .. } if branch == "stable"));
    assert_eq!(
        advance,
        Some(PullOutcome::Advanced {
            from: before,
            to: tip.clone()
        })
    );
    assert_eq!(head_branch(&fixture.feature), "stable");
    assert_eq!(rev(&fixture.repo, "stable"), tip);
    assert!(
        !git_status(
            &fixture.repo,
            &["rev-parse", "--verify", "--quiet", "refs/heads/release"]
        )
        .0
    );
    assert!(fixture.feature.join("notes.md").exists());
}

#[test]
fn a_diverged_tracking_branch_is_switched_to_but_not_moved() {
    let fixture = fixture();
    git(&fixture.repo, &["branch", "-q", "--track", "release", "origin/release"]);
    advance_remote(&fixture, "notes.md", "release notes\n");
    git(&fixture.feature, &["switch", "-q", "release"]);
    let local = commit(&fixture.feature, "local.md", "mine\n", "Local");
    git(&fixture.feature, &["switch", "-q", "fix"]);
    let (switch, advance, _) = parts(check_out(&fixture));
    assert!(matches!(switch, BranchOutcome::Switched { .. }));
    assert_eq!(advance, Some(PullOutcome::Diverged));
    assert_eq!(head_branch(&fixture.feature), "release");
    assert_eq!(rev(&fixture.feature, "HEAD"), local);
}

#[test]
fn a_switch_that_would_overwrite_edits_is_refused_and_keeps_them() {
    let fixture = fixture();
    advance_remote(&fixture, "sensor.conf", "interval = 30\n");
    std::fs::write(fixture.feature.join("sensor.conf"), "interval = 20\n").unwrap();
    let head = rev(&fixture.feature, "HEAD");
    let (switch, advance, _) = parts(check_out(&fixture));
    assert!(
        matches!(switch, BranchOutcome::SwitchRefused { created: false, .. }),
        "{switch:?}"
    );
    assert_eq!(advance, None);
    assert_eq!(head_branch(&fixture.feature), "fix");
    assert_eq!(rev(&fixture.feature, "HEAD"), head);
    assert_eq!(
        std::fs::read_to_string(fixture.feature.join("sensor.conf")).unwrap(),
        "interval = 20\n"
    );
    assert!(
        !git_status(
            &fixture.repo,
            &["rev-parse", "--verify", "--quiet", "refs/heads/release"]
        )
        .0
    );
}

#[test]
fn a_failed_fetch_uses_the_last_fetched_tip() {
    let fixture = fixture();
    let last = rev(&fixture.repo, "origin/release");
    advance_remote(&fixture, "notes.md", "release notes\n");
    git(
        &fixture.repo,
        &["remote", "set-url", "origin", "/nonexistent/origin.git"],
    );
    let (switch, advance, fetch_error) = parts(check_out(&fixture));
    assert!(matches!(switch, BranchOutcome::Switched { created: true, .. }));
    assert_eq!(advance, Some(PullOutcome::UpToDate));
    assert!(fetch_error.is_some());
    assert_eq!(rev(&fixture.feature, "HEAD"), last);
}

#[test]
fn a_taken_name_that_does_not_track_the_remote_branch_changes_nothing() {
    let fixture = fixture();
    git(&fixture.repo, &["branch", "-q", "--no-track", "release", "main"]);
    let tip = advance_remote(&fixture, "notes.md", "release notes\n");
    let outcome = check_out(&fixture);
    assert_eq!(
        outcome,
        RemoteCheckoutOutcome::NameTaken {
            name: "release".into(),
            upstream: "origin/release".into(),
            commit: tip,
            fetch_error: None,
        }
    );
    assert_eq!(head_branch(&fixture.feature), "fix");
    assert!(!git_status(&fixture.repo, &["config", "branch.release.merge"]).0);
}

#[test]
fn of_two_branches_tracking_the_remote_branch_the_same_named_one_is_switched_to() {
    let fixture = fixture();
    git(&fixture.repo, &["branch", "-q", "--track", "aaa-fix", "origin/release"]);
    git(&fixture.repo, &["branch", "-q", "--track", "release", "origin/release"]);
    let (switch, _, _) = parts(check_out(&fixture));
    assert!(matches!(switch, BranchOutcome::Switched { created: false, ref branch, .. } if branch == "release"));
    assert_eq!(head_branch(&fixture.feature), "release");
}
