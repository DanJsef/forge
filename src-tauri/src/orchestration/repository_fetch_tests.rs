use super::repository_browser_tests::{commit as shared_commit, saved_project};
use super::repository_fetch::{self, RemoteFetchOutcome};
use super::test_git::git;
use forge_core::ForgeStore;

fn commit(repo: &Path, file: &str, text: &str) -> String {
    shared_commit(repo, file, text, text)
}
use std::path::Path;

fn identity(repo: &Path) {
    git(repo, &["config", "user.email", "test@example.com"]);
    git(repo, &["config", "user.name", "Test"]);
}

struct Fixture {
    _dir: tempfile::TempDir,
    store: ForgeStore,
    repo: std::path::PathBuf,
    upstream_clone: std::path::PathBuf,
}

/// `repo` is on `topic` (no upstream) with uncommitted edits. It has two remotes:
/// `upstream`, a disposable bare repository another clone can advance, and `mirror`,
/// whose last-known `mirror/main` exists but whose URL no longer resolves.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (upstream, mirror, repo, upstream_clone) = (
        root.join("upstream.git"),
        root.join("mirror.git"),
        root.join("tide"),
        root.join("clone"),
    );
    for bare in [&upstream, &mirror] {
        git(&root, &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()]);
    }
    git(&root, &["init", "-q", "-b", "main", repo.to_str().unwrap()]);
    identity(&repo);
    commit(&repo, "sensor.conf", "interval = 15\n");
    git(&repo, &["remote", "add", "upstream", upstream.to_str().unwrap()]);
    git(&repo, &["remote", "add", "mirror", mirror.to_str().unwrap()]);
    git(&repo, &["push", "-q", "upstream", "main"]);
    git(&repo, &["push", "-q", "mirror", "main"]);
    git(&repo, &["fetch", "-q", "--all"]);
    std::fs::remove_dir_all(&mirror).unwrap();
    git(&repo, &["checkout", "-q", "-b", "topic"]);
    commit(&repo, "notes", "topic work\n");
    std::fs::write(repo.join("sensor.conf"), "interval = 99\n").unwrap();
    std::fs::write(repo.join("scratch"), "untracked\n").unwrap();
    git(
        &root,
        &[
            "clone",
            "-q",
            upstream.to_str().unwrap(),
            upstream_clone.to_str().unwrap(),
        ],
    );
    identity(&upstream_clone);

    let store = saved_project(&root, &repo);
    Fixture {
        _dir: dir,
        store,
        repo,
        upstream_clone,
    }
}

fn advance_upstream(fixture: &Fixture, text: &str) -> String {
    let tip = commit(&fixture.upstream_clone, "sensor.conf", text);
    git(&fixture.upstream_clone, &["push", "-q", "origin", "main"]);
    tip
}

fn worktree_state(repo: &Path) -> (String, String, String, String, String) {
    (
        git(repo, &["rev-parse", "HEAD"]),
        git(repo, &["symbolic-ref", "HEAD"]),
        git(repo, &["status", "--porcelain=v1", "--untracked-files=all"]),
        std::fs::read_to_string(repo.join("sensor.conf")).unwrap(),
        std::fs::read_to_string(repo.join("scratch")).unwrap(),
    )
}

fn tip(repo: &Path, name: &str) -> String {
    git(repo, &["rev-parse", name]).trim().into()
}

#[test]
fn fetch_tries_every_remote_keeps_the_successful_update_and_names_the_failure_without_touching_the_worktree() {
    let fixture = fixture();
    let stale_mirror = tip(&fixture.repo, "mirror/main");
    let advanced = advance_upstream(&fixture, "interval = 30\n");
    let before = worktree_state(&fixture.repo);

    let report = repository_fetch::fetch_all(&fixture.store, "GT").unwrap();

    let names: Vec<_> = report.remotes.iter().map(|r| r.remote.as_str()).collect();
    assert_eq!(names, ["mirror", "upstream"]);
    match &report.remotes[0].outcome {
        RemoteFetchOutcome::Failed { reason } => {
            assert!(reason.contains("mirror.git"), "reason names the cause: {reason}")
        }
        other => panic!("mirror should fail, got {other:?}"),
    }
    assert_eq!(
        report.remotes[1].outcome,
        RemoteFetchOutcome::Fetched {
            updated: vec!["upstream/main".into()]
        }
    );
    assert_eq!(tip(&fixture.repo, "upstream/main"), advanced);
    assert_eq!(tip(&fixture.repo, "mirror/main"), stale_mirror);
    assert_eq!(worktree_state(&fixture.repo), before);
}

#[test]
fn a_later_fetch_is_a_new_attempt_at_every_remote() {
    let fixture = fixture();
    repository_fetch::fetch_all(&fixture.store, "GT").unwrap();
    let again = repository_fetch::fetch_all(&fixture.store, "GT").unwrap();
    assert!(matches!(again.remotes[0].outcome, RemoteFetchOutcome::Failed { .. }));
    assert_eq!(
        again.remotes[1].outcome,
        RemoteFetchOutcome::Fetched { updated: vec![] }
    );

    let advanced = advance_upstream(&fixture, "interval = 45\n");
    let third = repository_fetch::fetch_all(&fixture.store, "GT").unwrap();
    assert_eq!(
        third.remotes[1].outcome,
        RemoteFetchOutcome::Fetched {
            updated: vec!["upstream/main".into()]
        }
    );
    assert_eq!(tip(&fixture.repo, "upstream/main"), advanced);
}
