//! FG-144 release walkthroughs 1–3, composed over the desktop Git operations on disposable
//! repositories with no work group. Walkthrough 4 (live assignment) is in
//! `runtime_operator_git_tests.rs`. Focused edge cases stay in the per-feature test files.
use super::branch_operations;
use super::local_changes;
use super::operator_branches::{self, BranchOutcome, CreateBranch, SwitchBranch};
use super::remote_exchange::{self, PublishOutcome, PushOutcome};
use super::remote_exchange_tests;
use super::repository_browser::{self, BrowseError};
use super::repository_browser_tests::{checkout_state, two_worktree_fixture};
use super::repository_fetch::{self, RemoteFetchOutcome};
use super::repository_pull::{self, PullMode, PullOutcome, PullTarget};
use super::test_git::git;
use std::path::Path;

fn path(p: &Path) -> String {
    p.to_str().unwrap().into()
}

fn snapshot(repo: &Path) -> (String, String, String, String) {
    (
        git(repo, &["rev-parse", "HEAD"]),
        git(repo, &["symbolic-ref", "HEAD"]),
        git(repo, &["ls-files", "--stage"]),
        git(repo, &["status", "--porcelain=v1", "--untracked-files=all"]),
    )
}

#[test]
fn walkthrough_1_inspect_compare_swap_and_visit_local_changes_without_retargeting() {
    let f = two_worktree_fixture();
    let c = &f.commits;
    let before = (checkout_state(&f.repo), checkout_state(&f.buoy));
    let view = repository_browser::browse(&f.store, "GT").unwrap();
    let offshore = view
        .remote_branches
        .iter()
        .find(|t| t.name == "origin/offshore")
        .unwrap();
    assert_eq!(offshore.commit, c["offshore"]);
    assert!(
        view.local_branches.iter().all(|t| t.name != "offshore"),
        "remote-only tip"
    );

    let one = repository_browser::commit_patch(&f.store, "GT", &c["main"]).unwrap();
    assert_eq!(one.from.as_deref(), Some(c["shared"].as_str()));
    let pair = repository_browser::compare_patch(&f.store, "GT", &c["main"], &c["offshore"]).unwrap();
    let swapped = repository_browser::compare_patch(&f.store, "GT", &c["offshore"], &c["main"]).unwrap();
    let direct = |a: &str, b: &str| {
        git(
            &f.repo,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--full-index",
                a,
                b,
                "--",
            ],
        )
    };
    assert_eq!(pair.patch, direct(&c["main"], &c["offshore"]));
    assert_eq!(swapped.patch, direct(&c["offshore"], &c["main"]));
    assert_ne!(pair.patch, swapped.patch);
    assert!(
        pair.patch.contains("-interval = 60") && pair.patch.contains("+interval = 30"),
        "{}",
        pair.patch
    );

    // Selecting the other worktree for Local changes, then returning to History, rereads the same pair.
    let local = local_changes::read(&f.store, "GT", &path(&f.buoy)).unwrap();
    assert_eq!(local.branch.as_deref(), Some("buoy"));
    let returned = repository_browser::compare_patch(&f.store, "GT", &c["offshore"], &c["main"]).unwrap();
    assert_eq!(returned, swapped);
    assert_eq!((checkout_state(&f.repo), checkout_state(&f.buoy)), before);
}

#[test]
fn walkthrough_2_branch_at_inspected_commit_switch_then_commit_exactly_the_staged_fix() {
    let f = two_worktree_fixture();
    let c = &f.commits;
    let repo = path(&f.repo);
    let buoy_before = snapshot(&f.buoy);
    let main_before = snapshot(&f.repo);

    let created = operator_branches::create_branch(
        &f.store,
        "GT",
        CreateBranch {
            name: "fix".into(),
            commit: c["shared"].clone(),
            upstream: None,
        },
    )
    .unwrap();
    assert!(matches!(created, BranchOutcome::Created { ref commit, upstream: None, .. } if *commit == c["shared"]));
    assert_eq!(git(&f.repo, &["rev-parse", "refs/heads/fix"]).trim(), c["shared"]);
    let view = repository_browser::browse(&f.store, "GT").unwrap();
    assert!(
        view.local_branches
            .iter()
            .any(|t| t.name == "fix" && t.upstream.is_none()),
        "no upstream"
    );
    assert_eq!(
        (snapshot(&f.repo), snapshot(&f.buoy)),
        (main_before, buoy_before.clone()),
        "no checkout moved"
    );

    let switched = operator_branches::switch_branch(
        &f.store,
        "GT",
        SwitchBranch {
            worktree: repo.clone(),
            branch: "fix".into(),
            create: None,
        },
    )
    .unwrap();
    assert!(matches!(switched, BranchOutcome::Switched { ref branch, created: false, .. } if branch == "fix"));
    assert_eq!(git(&f.repo, &["symbolic-ref", "--short", "HEAD"]).trim(), "fix");

    std::fs::write(f.repo.join("sensor.conf"), "[sensor]\ninterval = 45\n").unwrap();
    git(&f.repo, &["add", "sensor.conf"]);
    std::fs::write(f.repo.join("sensor.conf"), "[sensor]\ninterval = 45\ndebug = true\n").unwrap();
    std::fs::write(f.repo.join("note.md"), "remember the tide tables\n").unwrap();
    let both = local_changes::stage(&f.store, "GT", &repo, &["note.md"]).unwrap();
    assert!(both.staged.iter().any(|f| f.path == "note.md"));
    let changes = local_changes::unstage(&f.store, "GT", &repo, &["note.md"]).unwrap();
    let names = |list: &[local_changes::ChangedFile]| list.iter().map(|f| f.path.clone()).collect::<Vec<_>>();
    assert_eq!(names(&changes.staged), ["sensor.conf"]);
    assert_eq!(names(&changes.unstaged), ["note.md", "sensor.conf"]);
    assert!(changes.staged[0].patch.contains("+interval = 45") && !changes.staged[0].patch.contains("debug"));
    assert!(
        changes
            .unstaged
            .iter()
            .any(|f| f.path == "sensor.conf" && f.patch.contains("+debug = true"))
    );

    let committed = super::local_changes_tests::commit_shown(&f.store, "GT", &repo, "Sample every 45 seconds").unwrap();
    assert_eq!(committed.branch.as_deref(), Some("fix"));
    assert_eq!(git(&f.repo, &["rev-parse", "fix"]).trim(), committed.commit);
    assert_eq!(git(&f.repo, &["rev-parse", "fix^"]).trim(), c["shared"]);
    assert_eq!(git(&f.repo, &["ls-tree", "-r", "--name-only", "fix"]), "sensor.conf\n");
    assert_eq!(git(&f.repo, &["show", "fix:sensor.conf"]), "[sensor]\ninterval = 45\n");
    assert_eq!(
        git(&f.repo, &["diff", "--cached", "--name-only"]),
        "",
        "index equals the commit"
    );
    assert_eq!(
        std::fs::read_to_string(f.repo.join("sensor.conf")).unwrap(),
        "[sensor]\ninterval = 45\ndebug = true\n"
    );
    assert_eq!(
        std::fs::read_to_string(f.repo.join("note.md")).unwrap(),
        "remember the tide tables\n"
    );
    assert_eq!(
        git(&f.repo, &["status", "--porcelain=v1", "--untracked-files=all"]),
        " M sensor.conf\n?? note.md\n"
    );
    assert_eq!(snapshot(&f.buoy), buoy_before, "other worktree untouched");

    // Rename in another checkout keeps its tip and contents; deletion while checked out is refused twice.
    let renamed = branch_operations::rename_branch(&f.store, "GT", "buoy", "buoy-north").unwrap();
    assert_eq!(renamed.commit, c["buoy"]);
    assert_eq!(git(&f.buoy, &["symbolic-ref", "--short", "HEAD"]).trim(), "buoy-north");
    assert_eq!(git(&f.buoy, &["rev-parse", "HEAD"]).trim(), c["buoy"]);
    for _ in 0..2 {
        let refused = branch_operations::delete_branch(&f.store, "GT", "fix", &committed.commit).unwrap_err();
        assert!(
            matches!(refused, BrowseError::Refused(ref m) if m.contains("checked out")),
            "{refused:?}"
        );
    }
    assert_eq!(git(&f.repo, &["rev-parse", "fix"]).trim(), committed.commit);
}

/// The disposable bare remote, saved clone and second clone shared with the Push/Publish tests.
fn exchange() -> remote_exchange_tests::Fixture {
    remote_exchange_tests::fixture()
}

fn advance(repo: &Path, file: &str, text: &str) -> String {
    remote_exchange_tests::commit(repo, file, text)
}

#[test]
#[expect(clippy::too_many_lines)]
fn walkthrough_3_publish_fetch_pull_push_then_stop_on_divergence_without_integrating() {
    let f = exchange();
    let repo = path(&f.repo);
    let local = |branch: &str| {
        git(&f.repo, &["rev-parse", &format!("refs/heads/{branch}")])
            .trim()
            .to_owned()
    };
    let tracking = |branch: &str| {
        git(&f.repo, &["rev-parse", &format!("refs/remotes/origin/{branch}")])
            .trim()
            .to_owned()
    };
    let remote = |branch: &str| {
        git(&f.remote, &["rev-parse", &format!("refs/heads/{branch}")])
            .trim()
            .to_owned()
    };
    let upstream = || {
        (
            git(&f.repo, &["config", "branch.release-fix.remote"]).trim().to_owned(),
            git(&f.repo, &["config", "branch.release-fix.merge"]).trim().to_owned(),
        )
    };

    let start = local("main");
    operator_branches::switch_branch(
        &f.store,
        "GT",
        SwitchBranch {
            worktree: repo.clone(),
            branch: "release-fix".into(),
            create: Some(CreateBranch {
                name: "release-fix".into(),
                commit: start.clone(),
                upstream: None,
            }),
        },
    )
    .unwrap();
    let published = remote_exchange::publish(&f.store, "GT", &repo, "release-fix", "origin", "release-fix").unwrap();
    assert_eq!(
        published,
        PublishOutcome::Published {
            local: "release-fix".into(),
            upstream: "origin/release-fix".into()
        }
    );
    assert_eq!(
        (remote("release-fix"), tracking("release-fix")),
        (start.clone(), start.clone())
    );
    assert_eq!(upstream(), ("origin".into(), "refs/heads/release-fix".into()));
    let again = remote_exchange::publish(&f.store, "GT", &repo, "release-fix", "origin", "release-fix").unwrap();
    assert_eq!(
        again,
        PublishOutcome::Refused {
            reason: "origin/release-fix already exists. Publish only creates a new branch; tracking is unchanged."
                .into()
        },
        "Publish never updates an existing branch"
    );

    git(&f.other, &["fetch", "-q", "origin"]);
    git(&f.other, &["checkout", "-q", "-b", "release-fix", "origin/release-fix"]);
    let outside = advance(&f.other, "sensor.conf", "interval = 20\n");
    git(&f.other, &["push", "-q", "origin", "release-fix"]);

    let fetched = repository_fetch::fetch_all(&f.store, "GT").unwrap();
    assert!(
        matches!(fetched.remotes[..], [ref r] if r.remote == "origin" && matches!(r.outcome, RemoteFetchOutcome::Fetched { .. }))
    );
    assert_eq!(
        (tracking("release-fix"), local("release-fix")),
        (outside.clone(), start.clone()),
        "fetch is not integration"
    );

    let target = PullTarget {
        worktree: repo.clone(),
        local_branch: "release-fix".into(),
        remote: "origin".into(),
        remote_branch: "release-fix".into(),
        mode: PullMode::FastForwardOnly,
    };
    let pulled = repository_pull::pull(&f.store, "GT", &target).unwrap();
    assert_eq!(
        pulled,
        PullOutcome::Advanced {
            from: start.clone(),
            to: outside.clone()
        }
    );
    assert_eq!(git(&f.repo, &["rev-parse", "HEAD"]).trim(), outside);

    let ours = advance(&f.repo, "sensor.conf", "interval = 25\n");
    let pushed = remote_exchange::push(&f.store, "GT", &repo, "release-fix", "origin", "release-fix", None).unwrap();
    assert!(
        matches!(pushed, PushOutcome::Advanced { ref to, .. } if *to == ours),
        "{pushed:?}"
    );
    assert_eq!(
        (remote("release-fix"), tracking("release-fix")),
        (ours.clone(), ours.clone())
    );
    assert_eq!(
        upstream(),
        ("origin".into(), "refs/heads/release-fix".into()),
        "tracking unchanged"
    );

    git(&f.other, &["pull", "-q", "--ff-only", "origin", "release-fix"]);
    let theirs = advance(&f.other, "tides.md", "high water 06:12\n");
    git(&f.other, &["push", "-q", "origin", "release-fix"]);
    let mine = advance(&f.repo, "sensor.conf", "interval = 35\n");
    std::fs::write(f.repo.join("sensor.conf"), "interval = 35\ndebug = true\n").unwrap();
    std::fs::write(f.repo.join("note.md"), "local note\n").unwrap();
    let before = snapshot(&f.repo);

    let stopped = repository_pull::pull(&f.store, "GT", &target).unwrap();
    assert_eq!(stopped, PullOutcome::Diverged);
    assert_eq!(tracking("release-fix"), theirs, "the fetch itself succeeded");
    assert_eq!(snapshot(&f.repo), before, "HEAD, index and status unchanged");
    assert_eq!(local("release-fix"), mine);
    assert_eq!(
        git(&f.repo, &["rev-list", "--parents", "-n", "1", "HEAD"])
            .split_whitespace()
            .count(),
        2,
        "no merge"
    );
    assert_eq!(
        std::fs::read_to_string(f.repo.join("sensor.conf")).unwrap(),
        "interval = 35\ndebug = true\n"
    );
    assert!(
        !f.repo.join("tides.md").exists(),
        "no rebase or merge brought remote files in"
    );
    assert_eq!(remote("release-fix"), theirs);
}

#[test]
fn walkthrough_3_focused_partial_fetch_keeps_the_successful_update() {
    let f = exchange();
    git(
        &f.repo,
        &[
            "remote",
            "add",
            "broken",
            f.remote.join("missing.git").to_str().unwrap(),
        ],
    );
    let outside = advance(&f.other, "sensor.conf", "interval = 20\n");
    git(&f.other, &["push", "-q", "origin", "main"]);
    let before = snapshot(&f.repo);
    let report = repository_fetch::fetch_all(&f.store, "GT").unwrap();
    let outcome = |name: &str| &report.remotes.iter().find(|r| r.remote == name).unwrap().outcome;
    assert!(matches!(outcome("broken"), RemoteFetchOutcome::Failed { .. }));
    assert!(matches!(outcome("origin"), RemoteFetchOutcome::Fetched { .. }));
    assert_eq!(git(&f.repo, &["rev-parse", "origin/main"]).trim(), outside);
    assert_eq!(snapshot(&f.repo), before);
}

#[test]
fn walkthrough_3_focused_overwrite_refusal_keeps_edits_on_every_attempt() {
    let f = exchange();
    advance(&f.other, "note.md", "remote note\n");
    git(&f.other, &["push", "-q", "origin", "main"]);
    std::fs::write(f.repo.join("note.md"), "my untracked note\n").unwrap();
    let before = snapshot(&f.repo);
    let target = PullTarget {
        worktree: path(&f.repo),
        local_branch: "main".into(),
        remote: "origin".into(),
        remote_branch: "main".into(),
        mode: PullMode::FastForwardOnly,
    };
    for _ in 0..2 {
        let outcome = repository_pull::pull(&f.store, "GT", &target).unwrap();
        assert!(matches!(outcome, PullOutcome::OverwriteRefused { .. }), "{outcome:?}");
        assert_eq!(snapshot(&f.repo), before);
        assert_eq!(
            std::fs::read_to_string(f.repo.join("note.md")).unwrap(),
            "my untracked note\n"
        );
    }
}
