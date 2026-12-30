use super::git::GitSelection;
use super::remote_exchange::{self, DeleteRemoteOutcome, PublishOutcome, PushOutcome, PushTagOutcome};
use super::repository_browser_tests::saved_project;
#[cfg(unix)]
use super::test_git::desktop_tool;
use super::test_git::{git as shared_git, git_status as shared_git_status};
use super::{local_changes, stashes, workspaces};
use forge_core::ForgeStore;
use std::path::{Path, PathBuf};

fn git_status(path: &Path, args: &[&str]) -> (bool, String) {
    let (ok, out, _) = shared_git_status(path, args);
    (ok, out.trim().to_owned())
}

fn git(path: &Path, args: &[&str]) -> String {
    shared_git(path, args).trim().to_owned()
}

pub(super) struct Fixture {
    _dir: tempfile::TempDir,
    pub store: ForgeStore,
    pub remote: PathBuf,
    pub repo: PathBuf,
    pub other: PathBuf,
}

pub(super) fn commit(repo: &Path, file: &str, text: &str) -> String {
    std::fs::write(repo.join(file), text).unwrap();
    git(repo, &["add", file]);
    git(repo, &["commit", "-qm", text]);
    git(repo, &["rev-parse", "HEAD"])
}

/// A disposable bare remote with `main`, cloned into the saved repository and a second checkout.
pub(super) fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (remote, repo, other) = (root.join("origin.git"), root.join("tide"), root.join("other"));
    git(&root, &["init", "-q", "--bare", "-b", "main", remote.to_str().unwrap()]);
    for path in [&repo, &other] {
        git(
            &root,
            &["clone", "-q", remote.to_str().unwrap(), path.to_str().unwrap()],
        );
        git(path, &["config", "user.email", "test@example.com"]);
        git(path, &["config", "user.name", "Test"]);
    }
    git(&repo, &["checkout", "-q", "-b", "main"]);
    commit(&repo, "sensor.conf", "interval = 15\n");
    git(&repo, &["push", "-q", "-u", "origin", "main"]);
    git(&other, &["fetch", "-q", "origin"]);
    git(&other, &["checkout", "-q", "-b", "main", "origin/main"]);
    let store = saved_project(&root, &repo);
    Fixture {
        _dir: dir,
        store,
        remote,
        repo,
        other,
    }
}

fn remote_tip(f: &Fixture, branch: &str) -> Option<String> {
    let (ok, out) = git_status(
        &f.remote,
        &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")],
    );
    ok.then_some(out)
}

fn tracking(repo: &Path, branch: &str) -> (String, String) {
    (
        git_status(repo, &["config", &format!("branch.{branch}.remote")]).1,
        git_status(repo, &["config", &format!("branch.{branch}.merge")]).1,
    )
}

fn current(repo: &Path) -> String {
    git(repo, &["symbolic-ref", "--short", "HEAD"])
}

fn worktree(f: &Fixture) -> &str {
    f.repo.to_str().unwrap()
}

#[test]
fn push_from_a_dirty_worktree_sends_only_commits_and_reports_advanced_then_up_to_date() {
    let f = fixture();
    let tip = commit(&f.repo, "sensor.conf", "interval = 30\n");
    std::fs::write(f.repo.join("sensor.conf"), "interval = 99 # debug\n").unwrap();
    std::fs::write(f.repo.join("staged.txt"), "staged\n").unwrap();
    git(&f.repo, &["add", "staged.txt"]);
    std::fs::write(f.repo.join("note.txt"), "untracked\n").unwrap();
    let status = git(&f.repo, &["status", "--porcelain"]);

    let outcome =
        remote_exchange::push(&f.store, "GT", worktree(&f), &current(&f.repo), "origin", "main", None).unwrap();
    assert!(
        matches!(outcome, PushOutcome::Advanced { ref to, .. } if *to == tip),
        "{outcome:?}"
    );
    assert_eq!(remote_tip(&f, "main"), Some(tip.clone()));
    assert_eq!(git(&f.remote, &["show", "main:sensor.conf"]), "interval = 30");
    assert!(!git(&f.remote, &["ls-tree", "--name-only", "main"]).contains("staged.txt"));
    assert_eq!(git(&f.repo, &["status", "--porcelain"]), status);

    let again = remote_exchange::push(&f.store, "GT", worktree(&f), &current(&f.repo), "origin", "main", None).unwrap();
    assert_eq!(again, PushOutcome::UpToDate);
}

#[cfg(unix)]
#[test]
fn a_pre_push_hook_finds_tools_on_the_desktop_path() {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture();
    // A Dock launch inherits a bare PATH; the hook's tool is only on the resolved desktop PATH.
    desktop_tool("forge-hook-probe", "#!/bin/sh\nexit 0\n");
    let hook = f.repo.join(".git/hooks/pre-push");
    std::fs::write(&hook, "#!/bin/sh\nforge-hook-probe\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let tip = commit(&f.repo, "sensor.conf", "interval = 30\n");

    let outcome =
        remote_exchange::push(&f.store, "GT", worktree(&f), &current(&f.repo), "origin", "main", None).unwrap();
    assert!(matches!(outcome, PushOutcome::Advanced { .. }), "{outcome:?}");
    assert_eq!(remote_tip(&f, "main"), Some(tip));
}

/// Like Git LFS: `.conf` files can only be read or checked out with `tool`, which is only on the desktop PATH.
#[cfg(unix)]
fn require_filter(f: &Fixture, tool: &str) {
    desktop_tool(tool, "#!/bin/sh\nexec cat\n");
    commit(&f.repo, ".gitattributes", "*.conf filter=probe\n");
    for (key, value) in [("smudge", tool), ("clean", tool), ("required", "true")] {
        git(&f.repo, &["config", &format!("filter.probe.{key}"), value]);
    }
}

#[cfg(unix)]
fn managed_feature(f: &Fixture) -> (workspaces::Repository, workspaces::Workspace) {
    let selection = GitSelection {
        repository: worktree(f).into(),
        starting_ref: "HEAD".into(),
        feature_branch: "feature/FG-1".into(),
    };
    let start = super::git::prepare(&selection).unwrap();
    let repository = workspaces::revalidate(&selection, &start, None).unwrap();
    let feature = repository.create_feature(&f.repo.with_file_name("feature")).unwrap();
    (repository, feature)
}

#[cfg(unix)]
#[test]
fn a_feature_worktree_checkout_finds_tools_on_the_desktop_path() {
    let f = fixture();
    require_filter(&f, "forge-checkout-probe");

    let (_, feature) = managed_feature(&f);
    let text = std::fs::read_to_string(feature.path.join("sensor.conf")).unwrap();
    assert_eq!(text.trim(), "interval = 15");
}

#[cfg(unix)]
#[test]
fn an_integration_merge_signs_with_a_tool_on_the_desktop_path() {
    let f = fixture();
    let (repository, mut feature) = managed_feature(&f);
    let ticket = f.repo.with_file_name("ticket");
    let ticket = repository
        .create_child(&feature, &feature.commit, "ticket/FG-2", &ticket)
        .unwrap();
    let head = commit(&ticket.path, "ticket.txt", "ticket\n");
    feature.commit = commit(&feature.path, "feature.txt", "feature\n");
    desktop_tool(
        "forge-sign-probe",
        "#!/bin/sh\ncat >/dev/null\nprintf '\\n[GNUPG:] SIG_CREATED \\n' >&2\necho stand-in-signature\n",
    );
    git(&f.repo, &["config", "gpg.format", "openpgp"]);
    git(&f.repo, &["config", "gpg.program", "forge-sign-probe"]);
    git(&f.repo, &["config", "commit.gpgSign", "true"]);

    let merge = repository
        .merge_feature_tip(&feature, &ticket, &head, "FG-2", false)
        .unwrap()
        .expect("merged without conflicts");
    let merge = git(&ticket.path, &["cat-file", "commit", &merge]);
    assert!(merge.contains("gpgsig stand-in-signature"), "{merge}");
}

#[cfg(unix)]
#[test]
fn local_changes_and_stash_apply_find_tools_on_the_desktop_path() {
    let f = fixture();
    commit(&f.repo, "depth.conf", "depth = 5\n");
    require_filter(&f, "forge-changes-probe");
    std::fs::write(f.repo.join("sensor.conf"), "interval = 30\n").unwrap();

    let changes = local_changes::read(&f.store, "GT", worktree(&f)).unwrap();
    assert_eq!(changes.unstaged.len(), 1);
    assert_eq!(changes.unstaged[0].path, "sensor.conf");

    stashes::push(&f.store, "GT", worktree(&f), &[] as &[&str], "tide").unwrap();
    let id = git(&f.repo, &["rev-parse", "refs/stash"]);
    // Another local edit makes Git filter that file while Forge checks the stash for conflicts.
    std::fs::write(f.repo.join("depth.conf"), "depth = 10\n").unwrap();
    let changes = stashes::apply(&f.store, "GT", worktree(&f), &id, false).unwrap();
    let changed: Vec<_> = changes.unstaged.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(changed, ["depth.conf", "sensor.conf"]);
    let text = std::fs::read_to_string(f.repo.join("sensor.conf")).unwrap();
    assert_eq!(text.trim(), "interval = 30");
}

#[test]
fn a_non_fast_forward_push_is_rejected_without_forcing_or_integrating() {
    let f = fixture();
    let theirs = commit(&f.other, "other.txt", "theirs\n");
    git(&f.other, &["push", "-q", "origin", "main"]);
    let ours = commit(&f.repo, "sensor.conf", "interval = 30\n");

    let outcome =
        remote_exchange::push(&f.store, "GT", worktree(&f), &current(&f.repo), "origin", "main", None).unwrap();
    assert!(matches!(outcome, PushOutcome::Rejected { .. }), "{outcome:?}");
    assert_eq!(remote_tip(&f, "main"), Some(theirs));
    assert_eq!(git(&f.repo, &["rev-parse", "HEAD"]), ours);
    assert_eq!(git(&f.repo, &["rev-list", "--count", "HEAD"]), "2");
}

#[test]
fn a_one_off_push_to_another_existing_branch_leaves_tracking_unchanged() {
    let f = fixture();
    git(&f.other, &["push", "-q", "origin", "main:release"]);
    git(&f.repo, &["checkout", "-q", "-b", "fix"]);
    let tip = commit(&f.repo, "sensor.conf", "interval = 30\n");
    // A configured push destination must not be substituted for the chosen branch.
    git(
        &f.repo,
        &["config", "remote.origin.push", "refs/heads/fix:refs/heads/main"],
    );
    let main_before = remote_tip(&f, "main");

    let outcome = remote_exchange::push(
        &f.store,
        "GT",
        worktree(&f),
        &current(&f.repo),
        "origin",
        "release",
        None,
    )
    .unwrap();
    assert!(matches!(outcome, PushOutcome::Advanced { .. }), "{outcome:?}");
    assert_eq!(remote_tip(&f, "release"), Some(tip));
    assert_eq!(remote_tip(&f, "main"), main_before);
    assert_eq!(tracking(&f.repo, "fix"), (String::new(), String::new()));
}

#[test]
fn push_refuses_a_branch_that_does_not_exist_on_the_remote() {
    let f = fixture();
    git(&f.repo, &["checkout", "-q", "-b", "fix"]);
    let error =
        remote_exchange::push(&f.store, "GT", worktree(&f), &current(&f.repo), "origin", "fix", None).unwrap_err();
    assert!(error.to_string().contains("Publish"), "{error}");
    assert_eq!(remote_tip(&f, "fix"), None);
}

#[test]
fn publish_creates_a_new_branch_and_only_then_sets_its_upstream() {
    let f = fixture();
    git(&f.repo, &["checkout", "-q", "-b", "fix"]);
    let tip = commit(&f.repo, "sensor.conf", "interval = 30\n");

    let outcome =
        remote_exchange::publish(&f.store, "GT", worktree(&f), &current(&f.repo), "origin", "fix-remote").unwrap();
    assert_eq!(
        outcome,
        PublishOutcome::Published {
            local: "fix".into(),
            upstream: "origin/fix-remote".into()
        }
    );
    assert_eq!(remote_tip(&f, "fix-remote"), Some(tip));
    assert_eq!(
        tracking(&f.repo, "fix"),
        ("origin".into(), "refs/heads/fix-remote".into())
    );
    assert_eq!(
        git(&f.repo, &["rev-parse", "--abbrev-ref", "fix@{upstream}"]),
        "origin/fix-remote"
    );
}

#[test]
fn publish_refuses_an_existing_destination_even_when_push_could_update_it_and_keeps_tracking() {
    let f = fixture();
    git(&f.repo, &["checkout", "-q", "-b", "fix"]);
    git(&f.repo, &["push", "-q", "origin", "fix:release"]);
    commit(&f.repo, "sensor.conf", "interval = 30\n");
    let before = remote_tip(&f, "release");

    let outcome =
        remote_exchange::publish(&f.store, "GT", worktree(&f), &current(&f.repo), "origin", "release").unwrap();
    assert!(matches!(outcome, PublishOutcome::Refused { .. }), "{outcome:?}");
    assert_eq!(remote_tip(&f, "release"), before);
    assert_eq!(tracking(&f.repo, "fix"), (String::new(), String::new()));
    // The same destination is a fast-forward for Push.
    let pushed = remote_exchange::push(
        &f.store,
        "GT",
        worktree(&f),
        &current(&f.repo),
        "origin",
        "release",
        None,
    )
    .unwrap();
    assert!(matches!(pushed, PushOutcome::Advanced { .. }), "{pushed:?}");
    assert_eq!(tracking(&f.repo, "fix"), (String::new(), String::new()));
}

#[test]
fn push_and_publish_refuse_a_worktree_outside_the_saved_repository() {
    let f = fixture();
    let other = f.other.to_str().unwrap();
    assert!(remote_exchange::push(&f.store, "GT", other, &current(&f.repo), "origin", "main", None).is_err());
    assert!(remote_exchange::publish(&f.store, "GT", other, &current(&f.repo), "origin", "x").is_err());
}

#[test]
fn push_checks_the_push_url_and_never_creates_a_branch_there() {
    let f = fixture();
    let fork = f.remote.with_file_name("fork.git");
    git(
        &f.remote,
        &[
            "clone",
            "-q",
            "--bare",
            f.remote.to_str().unwrap(),
            fork.to_str().unwrap(),
        ],
    );
    git(&f.other, &["push", "-q", "origin", "main:x"]);
    git(&f.repo, &["config", "remote.origin.pushurl", fork.to_str().unwrap()]);
    git(&f.repo, &["checkout", "-q", "-b", "x"]);
    let error =
        remote_exchange::push(&f.store, "GT", worktree(&f), &current(&f.repo), "origin", "x", None).unwrap_err();
    assert!(error.to_string().contains("does not exist"), "{error}");
    assert!(!git_status(&fork, &["rev-parse", "--verify", "--quiet", "refs/heads/x"]).0);
}

#[test]
fn push_and_publish_refuse_when_the_shown_branch_is_no_longer_checked_out() {
    let f = fixture();
    git(&f.repo, &["checkout", "-q", "-b", "experiment"]);
    commit(&f.repo, "sensor.conf", "interval = 30\n");
    let before = remote_tip(&f, "main");
    for error in [
        remote_exchange::push(&f.store, "GT", worktree(&f), "main", "origin", "main", None).unwrap_err(),
        remote_exchange::publish(&f.store, "GT", worktree(&f), "main", "origin", "other").unwrap_err(),
    ] {
        assert!(error.to_string().contains("no longer has main checked out"), "{error}");
    }
    assert_eq!(remote_tip(&f, "main"), before);
    assert_eq!(remote_tip(&f, "other"), None);
}

fn refs_and_config(repo: &Path) -> (String, String) {
    (
        git(
            repo,
            &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads"],
        ),
        git(repo, &["config", "--local", "--get-regexp", "^branch\\."]),
    )
}

#[test]
fn delete_remote_branch_removes_it_and_its_tracking_ref_but_keeps_local_branches_and_upstreams() {
    let f = fixture();
    git(&f.repo, &["checkout", "-q", "-b", "fix"]);
    let tip = commit(&f.repo, "sensor.conf", "interval = 30\n");
    git(&f.repo, &["push", "-q", "-u", "origin", "fix"]);
    git(&f.repo, &["checkout", "-q", "main"]);
    let before = refs_and_config(&f.repo);

    let outcome = remote_exchange::delete_remote_branch(&f.store, "GT", "origin", "fix", &tip).unwrap();
    assert_eq!(outcome, DeleteRemoteOutcome::Deleted { was: tip });
    assert_eq!(remote_tip(&f, "fix"), None);
    assert!(
        !git_status(
            &f.repo,
            &["rev-parse", "--verify", "--quiet", "refs/remotes/origin/fix"]
        )
        .0
    );
    assert_eq!(refs_and_config(&f.repo), before);
    assert!(remote_tip(&f, "main").is_some());
}

#[test]
fn delete_remote_branch_pushes_no_tags_when_the_operator_pushes_tags_along() {
    let f = fixture();
    git(&f.repo, &["config", "push.followTags", "true"]);
    git(&f.repo, &["switch", "-q", "-c", "fix"]);
    let tip = commit(&f.repo, "fix.txt", "fix\n");
    git(&f.repo, &["push", "-q", "-u", "origin", "fix"]);
    git(&f.repo, &["tag", "-a", "-m", "Private", "private", "main"]);
    let outcome = remote_exchange::delete_remote_branch(&f.store, "GT", "origin", "fix", &tip).unwrap();
    assert_eq!(outcome, DeleteRemoteOutcome::Deleted { was: tip });
    assert_eq!(remote_tip(&f, "fix"), None);
    assert_eq!(git(&f.remote, &["tag", "-l"]), "");
}

#[test]
fn delete_remote_branch_reports_a_rejection_and_changes_nothing() {
    let f = fixture();
    git(&f.repo, &["checkout", "-q", "-b", "fix"]);
    let shown = commit(&f.repo, "sensor.conf", "interval = 30\n");
    git(&f.repo, &["push", "-q", "-u", "origin", "fix"]);
    // Someone else moves the branch after it was shown, so the lease rejects the delete.
    git(&f.other, &["fetch", "-q", "origin"]);
    git(&f.other, &["checkout", "-q", "-b", "fix", "origin/fix"]);
    let moved = commit(&f.other, "sensor.conf", "interval = 45\n");
    git(&f.other, &["push", "-q", "origin", "fix"]);
    let before = refs_and_config(&f.repo);
    let tracking_before = git(&f.repo, &["rev-parse", "refs/remotes/origin/fix"]);

    let outcome = remote_exchange::delete_remote_branch(&f.store, "GT", "origin", "fix", &shown).unwrap();
    assert!(matches!(outcome, DeleteRemoteOutcome::Rejected { .. }), "{outcome:?}");
    assert_eq!(remote_tip(&f, "fix"), Some(moved));
    assert_eq!(git(&f.repo, &["rev-parse", "refs/remotes/origin/fix"]), tracking_before);
    assert_eq!(refs_and_config(&f.repo), before);
}

#[test]
fn delete_remote_branch_refuses_an_unknown_remote_or_invalid_name() {
    let f = fixture();
    let tip = remote_tip(&f, "main").unwrap();
    assert!(remote_exchange::delete_remote_branch(&f.store, "GT", "nowhere", "main", &tip).is_err());
    assert!(remote_exchange::delete_remote_branch(&f.store, "GT", "origin", "--all", &tip).is_err());
    assert_eq!(remote_tip(&f, "main"), Some(tip));
}

#[test]
fn force_with_lease_replaces_amended_pushed_history_and_keeps_tracking() {
    let f = fixture();
    commit(&f.repo, "sensor.conf", "interval = 30\n");
    git(&f.repo, &["push", "-q", "origin", "main"]);
    let pushed = git(&f.repo, &["rev-parse", "HEAD"]);
    git(&f.repo, &["commit", "-q", "--amend", "-m", "interval 30, amended"]);
    let amended = git(&f.repo, &["rev-parse", "HEAD"]);
    let before = tracking(&f.repo, "main");

    let plain = remote_exchange::push(&f.store, "GT", worktree(&f), "main", "origin", "main", None).unwrap();
    assert!(matches!(plain, PushOutcome::Rejected { .. }), "{plain:?}");
    let outcome = remote_exchange::push(
        &f.store,
        "GT",
        worktree(&f),
        "main",
        "origin",
        "main",
        Some(pushed.as_str()),
    )
    .unwrap();
    assert_eq!(
        outcome,
        PushOutcome::Forced {
            from: pushed,
            to: amended.clone()
        }
    );
    assert_eq!(remote_tip(&f, "main"), Some(amended));
    assert_eq!(tracking(&f.repo, "main"), before);
}

#[test]
fn force_with_lease_is_rejected_when_the_remote_has_unfetched_commits() {
    let f = fixture();
    let theirs = commit(&f.other, "other.txt", "theirs\n");
    git(&f.other, &["push", "-q", "origin", "main"]);
    let shown = git(&f.repo, &["rev-parse", "origin/main"]);
    commit(&f.repo, "sensor.conf", "interval = 30\n");

    let outcome = remote_exchange::push(&f.store, "GT", worktree(&f), "main", "origin", "main", Some(&shown)).unwrap();
    assert!(matches!(outcome, PushOutcome::Rejected { .. }), "{outcome:?}");
    assert_eq!(remote_tip(&f, "main"), Some(theirs));
}

#[test]
fn force_with_lease_is_rejected_when_a_background_fetch_moved_the_tip_after_it_was_shown() {
    let f = fixture();
    let shown = git(&f.repo, &["rev-parse", "origin/main"]);
    let theirs = commit(&f.other, "other.txt", "theirs\n");
    git(&f.other, &["push", "-q", "origin", "main"]);
    git(&f.repo, &["fetch", "-q", "origin"]);
    commit(&f.repo, "sensor.conf", "interval = 30\n");

    let outcome = remote_exchange::push(&f.store, "GT", worktree(&f), "main", "origin", "main", Some(&shown)).unwrap();
    assert!(matches!(outcome, PushOutcome::Rejected { .. }), "{outcome:?}");
    assert_eq!(remote_tip(&f, "main"), Some(theirs));
}

#[test]
fn push_tag_sends_that_one_tag_and_a_rejection_changes_nothing() {
    let f = fixture();
    let main = remote_tip(&f, "main").unwrap();
    git(&f.repo, &["tag", "v1"]);
    git(&f.repo, &["tag", "other"]);
    assert_eq!(
        remote_exchange::push_tag(&f.store, "GT", "origin", "v1").unwrap(),
        PushTagOutcome::Pushed
    );
    let remote_tags = git(
        &f.remote,
        &["for-each-ref", "--format=%(refname) %(objectname)", "refs/tags"],
    );
    assert_eq!(remote_tags, format!("refs/tags/v1 {main}"));

    // A different v1 already on the remote is never replaced.
    git(&f.repo, &["tag", "-d", "v1"]);
    commit(&f.repo, "sensor.conf", "interval = 30\n");
    git(&f.repo, &["tag", "v1"]);
    let outcome = remote_exchange::push_tag(&f.store, "GT", "origin", "v1").unwrap();
    assert!(matches!(outcome, PushTagOutcome::Rejected { .. }), "{outcome:?}");
    assert_eq!(git(&f.remote, &["rev-parse", "refs/tags/v1"]), main);
}

#[test]
fn push_tag_refuses_an_unknown_remote_or_a_missing_tag() {
    let f = fixture();
    git(&f.repo, &["tag", "v1"]);
    assert!(remote_exchange::push_tag(&f.store, "GT", "nowhere", "v1").is_err());
    assert!(remote_exchange::push_tag(&f.store, "GT", "origin", "--all").is_err());
    assert!(remote_exchange::push_tag(&f.store, "GT", "origin", "missing").is_err());
    assert_eq!(git(&f.remote, &["tag", "-l"]), "");
}
