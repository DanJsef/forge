use super::operator_branches::{self, BranchOutcome, CreateBranch, DetachHead, SwitchBranch};
use super::repository_browser_tests::{checkout_state, commit, two_worktree_fixture};
use super::test_git::git;

fn all_refs(repo: &std::path::Path) -> String {
    git(repo, &["for-each-ref", "--format=%(refname) %(objectname) %(upstream)"])
}

fn request(name: &str, commit: &str, upstream: Option<&str>) -> CreateBranch {
    CreateBranch {
        name: name.into(),
        commit: commit.into(),
        upstream: upstream.map(Into::into),
    }
}

#[test]
fn create_branch_at_an_ordinary_commit_adds_only_that_ref_without_an_upstream() {
    let f = two_worktree_fixture();
    let before = (checkout_state(&f.repo), checkout_state(&f.buoy), all_refs(&f.repo));
    let outcome =
        operator_branches::create_branch(&f.store, "GT", request("keep", &f.commits["shared"], None)).unwrap();
    assert_eq!(
        outcome,
        BranchOutcome::Created {
            branch: "keep".into(),
            commit: f.commits["shared"].clone(),
            upstream: None
        }
    );
    assert_eq!(
        git(&f.repo, &["rev-parse", "refs/heads/keep"]).trim(),
        f.commits["shared"]
    );
    assert!(
        git(&f.repo, &["for-each-ref", "--format=%(upstream)", "refs/heads/keep"])
            .trim()
            .is_empty()
    );
    let after_refs = all_refs(&f.repo);
    let added: Vec<_> = after_refs
        .lines()
        .filter(|l| !before.2.lines().any(|b| b == *l))
        .collect();
    assert_eq!(added, vec![format!("refs/heads/keep {} ", f.commits["shared"])]);
    assert_eq!((checkout_state(&f.repo), checkout_state(&f.buoy)), (before.0, before.1));
}

#[test]
fn create_branch_from_a_remote_branch_tracks_it_and_moves_no_checkout() {
    let f = two_worktree_fixture();
    let before = (checkout_state(&f.repo), checkout_state(&f.buoy));
    let outcome = operator_branches::create_branch(
        &f.store,
        "GT",
        request("offshore", &f.commits["offshore"], Some("origin/offshore")),
    )
    .unwrap();
    assert_eq!(
        outcome,
        BranchOutcome::Created {
            branch: "offshore".into(),
            commit: f.commits["offshore"].clone(),
            upstream: Some("origin/offshore".into())
        }
    );
    assert_eq!(
        git(&f.repo, &["rev-parse", "refs/heads/offshore"]).trim(),
        f.commits["offshore"]
    );
    assert_eq!(
        git(
            &f.repo,
            &["for-each-ref", "--format=%(upstream:short)", "refs/heads/offshore"]
        )
        .trim(),
        "origin/offshore"
    );
    assert_eq!((checkout_state(&f.repo), checkout_state(&f.buoy)), before);
}

#[test]
fn create_branch_refuses_an_existing_name_and_leaves_its_tip() {
    let f = two_worktree_fixture();
    let error =
        operator_branches::create_branch(&f.store, "GT", request("buoy", &f.commits["root"], None)).unwrap_err();
    assert!(error.to_string().contains("already exists"), "{error}");
    assert_eq!(
        git(&f.repo, &["rev-parse", "refs/heads/buoy"]).trim(),
        f.commits["buoy"]
    );
    assert!(operator_branches::create_branch(&f.store, "GT", request("--force", &f.commits["root"], None)).is_err());
}

fn switch(
    f: &super::repository_browser_tests::Fixture,
    worktree: &std::path::Path,
    branch: &str,
    create: Option<CreateBranch>,
) -> Result<BranchOutcome, super::repository_browser::BrowseError> {
    operator_branches::switch_branch(
        &f.store,
        "GT",
        SwitchBranch {
            worktree: worktree.to_str().unwrap().into(),
            branch: branch.into(),
            create,
        },
    )
}

#[test]
fn create_and_switch_moves_only_the_named_worktree() {
    let f = two_worktree_fixture();
    let main_before = checkout_state(&f.repo);
    let outcome = switch(&f, &f.buoy, "tune", Some(request("tune", &f.commits["root"], None))).unwrap();
    assert_eq!(
        outcome,
        BranchOutcome::Switched {
            worktree: f.buoy.to_str().unwrap().into(),
            branch: "tune".into(),
            previous: Some("buoy".into()),
            created: true,
            warning: None,
            left_behind: None
        }
    );
    assert_eq!(git(&f.buoy, &["symbolic-ref", "--short", "HEAD"]).trim(), "tune");
    assert_eq!(git(&f.buoy, &["rev-parse", "HEAD"]).trim(), f.commits["root"]);
    // The operator's own core.autocrlf may convert line endings on checkout.
    assert_eq!(
        std::fs::read_to_string(f.buoy.join("sensor.conf"))
            .unwrap()
            .replace("\r\n", "\n"),
        "[sensor]\ninterval = 15\n"
    );
    assert_eq!(
        git(&f.repo, &["rev-parse", "refs/heads/buoy"]).trim(),
        f.commits["buoy"]
    );
    assert_eq!(checkout_state(&f.repo), main_before);
}

#[test]
fn switching_to_an_existing_local_branch_is_explicit_and_leaves_other_checkouts() {
    let f = two_worktree_fixture();
    operator_branches::create_branch(&f.store, "GT", request("keep", &f.commits["shared"], None)).unwrap();
    let buoy_before = checkout_state(&f.buoy);
    let outcome = switch(&f, &f.repo, "keep", None).unwrap();
    assert_eq!(
        outcome,
        BranchOutcome::Switched {
            worktree: f.repo.to_str().unwrap().into(),
            branch: "keep".into(),
            previous: Some("main".into()),
            created: false,
            warning: None,
            left_behind: None
        }
    );
    assert_eq!(git(&f.repo, &["symbolic-ref", "--short", "HEAD"]).trim(), "keep");
    assert_eq!(
        git(&f.repo, &["rev-parse", "refs/heads/main"]).trim(),
        f.commits["main"]
    );
    assert_eq!(checkout_state(&f.buoy), buoy_before);
}

#[test]
fn a_switch_that_would_overwrite_edits_is_refused_keeps_them_and_creates_nothing() {
    let f = two_worktree_fixture();
    std::fs::write(f.repo.join("sensor.conf"), "[sensor]\ninterval = 99\n").unwrap();
    std::fs::write(f.repo.join("note.txt"), "debug\n").unwrap();
    let before = (checkout_state(&f.repo), checkout_state(&f.buoy));
    let outcome = switch(&f, &f.repo, "back", Some(request("back", &f.commits["root"], None))).unwrap();
    let BranchOutcome::SwitchRefused {
        worktree,
        branch,
        still_on,
        created,
        message,
    } = outcome
    else {
        panic!("{outcome:?}")
    };
    assert_eq!(
        (worktree.as_str(), branch.as_str(), still_on.as_deref(), created),
        (f.repo.to_str().unwrap(), "back", Some("main"), false)
    );
    assert!(message.contains("sensor.conf"), "{message}");
    assert!(git(&f.repo, &["for-each-ref", "refs/heads/back"]).is_empty());
    assert_eq!(
        std::fs::read_to_string(f.repo.join("sensor.conf")).unwrap(),
        "[sensor]\ninterval = 99\n"
    );
    assert_eq!((checkout_state(&f.repo), checkout_state(&f.buoy)), before);
    assert!(git(&f.repo, &["stash", "list"]).is_empty());
    // Create branch only remains available and still moves nothing.
    operator_branches::create_branch(&f.store, "GT", request("back", &f.commits["root"], None)).unwrap();
    assert_eq!(checkout_state(&f.repo), before.0);
}

#[test]
fn a_refused_switch_after_the_branch_was_created_reports_the_created_ref_and_unchanged_checkout() {
    let f = two_worktree_fixture();
    operator_branches::create_branch(&f.store, "GT", request("back", &f.commits["root"], None)).unwrap();
    std::fs::write(f.repo.join("sensor.conf"), "[sensor]\ninterval = 99\n").unwrap();
    let before = checkout_state(&f.repo);
    let outcome = switch(&f, &f.repo, "back", None).unwrap();
    assert!(
        matches!(&outcome, BranchOutcome::SwitchRefused { still_on: Some(on), created: false, .. } if on == "main"),
        "{outcome:?}"
    );
    assert_eq!(
        git(&f.repo, &["rev-parse", "refs/heads/back"]).trim(),
        f.commits["root"]
    );
    assert_eq!(checkout_state(&f.repo), before);
}

#[test]
fn a_worktree_outside_the_saved_repository_is_not_switched() {
    let f = two_worktree_fixture();
    let elsewhere = tempfile::tempdir().unwrap();
    git(elsewhere.path(), &["init", "-q", "-b", "main"]);
    git(elsewhere.path(), &["config", "user.email", "t@e.com"]);
    git(elsewhere.path(), &["config", "user.name", "T"]);
    commit(elsewhere.path(), "x", "x", "x");
    assert!(switch(&f, elsewhere.path(), "main", None).is_err());
}

#[test]
fn a_name_differing_only_in_case_from_a_packed_branch_is_refused_and_moves_nothing() {
    let f = two_worktree_fixture();
    git(&f.repo, &["pack-refs", "--all"]);
    let before = all_refs(&f.repo);
    let error =
        operator_branches::create_branch(&f.store, "GT", request("MAIN", &f.commits["root"], None)).unwrap_err();
    assert!(error.to_string().contains("already exists"), "{error}");
    assert_eq!(all_refs(&f.repo), before);
    assert_eq!(
        git(&f.repo, &["rev-parse", "refs/heads/main"]).trim(),
        f.commits["main"]
    );
}

#[test]
fn a_tracking_branch_is_refused_when_the_remote_tip_moved_since_it_was_inspected() {
    let f = two_worktree_fixture();
    let before = all_refs(&f.repo);
    let error = operator_branches::create_branch(
        &f.store,
        "GT",
        request("o", &f.commits["shared"], Some("origin/offshore")),
    )
    .unwrap_err();
    assert!(
        matches!(error, super::repository_browser::BrowseError::Refused(ref m) if m.contains("no longer points")),
        "{error:?}"
    );
    assert!(git(&f.repo, &["for-each-ref", "refs/heads/o"]).is_empty());
    assert_eq!(all_refs(&f.repo), before);
}

#[test]
fn a_switch_that_happened_is_reported_as_switched_even_when_a_post_checkout_hook_fails() {
    let f = two_worktree_fixture();
    let hooks = f.repo.join(".git/hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("post-checkout");
    std::fs::write(&hook, "#!/bin/sh\necho hook failed >&2\nexit 2\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let outcome = switch(&f, &f.repo, "fix", Some(request("fix", &f.commits["shared"], None))).unwrap();
    assert!(
        matches!(&outcome, BranchOutcome::Switched { branch, created: true, warning: Some(w), .. } if branch == "fix" && w.contains("hook failed")),
        "{outcome:?}"
    );
    assert_eq!(git(&f.repo, &["symbolic-ref", "--short", "HEAD"]).trim(), "fix");
}

fn detach(
    f: &super::repository_browser_tests::Fixture,
    worktree: &std::path::Path,
    commit: &str,
) -> Result<BranchOutcome, super::repository_browser::BrowseError> {
    operator_branches::detach_head(
        &f.store,
        "GT",
        DetachHead {
            worktree: worktree.to_str().unwrap().into(),
            commit: commit.into(),
        },
    )
}

#[test]
fn check_out_on_a_branch_tip_detaches_only_the_named_worktree() {
    let f = two_worktree_fixture();
    let buoy_before = checkout_state(&f.buoy);
    let outcome = detach(&f, &f.repo, &f.commits["main"]).unwrap();
    assert_eq!(
        outcome,
        BranchOutcome::Detached {
            worktree: f.repo.to_str().unwrap().into(),
            commit: f.commits["main"].clone(),
            previous: Some("main".into()),
            warning: None,
            left_behind: None
        }
    );
    assert_eq!(git(&f.repo, &["rev-parse", "HEAD"]).trim(), f.commits["main"]);
    assert!(!super::test_git::git_status(&f.repo, &["symbolic-ref", "-q", "HEAD"]).0);
    assert_eq!(
        git(&f.repo, &["rev-parse", "refs/heads/main"]).trim(),
        f.commits["main"]
    );
    assert_eq!(checkout_state(&f.buoy), buoy_before);
}

#[test]
fn detached_commits_are_in_the_graph_and_leaving_them_repeats_gits_warning_without_blocking() {
    let f = two_worktree_fixture();
    detach(&f, &f.repo, &f.commits["shared"]).unwrap();
    let lost = commit(&f.repo, "drift", "x\n", "Drift on a detached HEAD");
    let view = super::repository_browser::browse(&f.store, "GT").unwrap();
    assert!(
        view.commits.iter().any(|c| c.id == lost),
        "detached commit missing from the graph"
    );
    let main = view
        .worktrees
        .iter()
        .find(|w| w.path == f.repo.to_str().unwrap())
        .unwrap();
    assert_eq!(
        (main.branch.as_deref(), main.head.as_deref()),
        (None, Some(lost.as_str()))
    );
    let buoy_before = checkout_state(&f.buoy);
    let outcome = switch(&f, &f.repo, "main", None).unwrap();
    let BranchOutcome::Switched {
        previous: None,
        left_behind: Some(warning),
        ..
    } = &outcome
    else {
        panic!("{outcome:?}")
    };
    assert!(
        warning.contains(&lost[..7]) && warning.contains("Drift on a detached HEAD"),
        "{warning}"
    );
    assert_eq!(git(&f.repo, &["symbolic-ref", "--short", "HEAD"]).trim(), "main");
    assert_eq!(checkout_state(&f.buoy), buoy_before);
}

#[test]
fn a_detach_that_would_overwrite_edits_is_refused_and_keeps_them() {
    let f = two_worktree_fixture();
    std::fs::write(f.repo.join("sensor.conf"), "[sensor]\ninterval = 99\n").unwrap();
    let before = (checkout_state(&f.repo), checkout_state(&f.buoy));
    let outcome = detach(&f, &f.repo, &f.commits["root"]).unwrap();
    assert!(
        matches!(&outcome, BranchOutcome::DetachRefused { still_on: Some(on), message, .. } if on == "main" && message.contains("sensor.conf")),
        "{outcome:?}"
    );
    assert_eq!((checkout_state(&f.repo), checkout_state(&f.buoy)), before);
}
