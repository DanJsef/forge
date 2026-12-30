use super::branch_operations;
use super::repository_browser::BrowseError;
use super::repository_browser_tests::{Fixture, checkout_state, two_worktree_fixture};
use super::test_git::git;

fn tip(fixture: &Fixture, name: &str) -> Option<String> {
    let refs = git(
        &fixture.repo,
        &["for-each-ref", "--format=%(objectname)", &format!("refs/heads/{name}")],
    );
    Some(refs.trim().to_owned()).filter(|id| !id.is_empty())
}

fn remote_tips(fixture: &Fixture) -> String {
    git(&fixture.repo, &["for-each-ref", "refs/remotes"])
}

/// Adds the fixture's merged (`settled`, at main's ancestor) and unmerged (`offshore`) local branches.
fn with_idle_branches() -> Fixture {
    let fixture = two_worktree_fixture();
    git(&fixture.repo, &["branch", "settled", &fixture.commits["shared"]]);
    git(&fixture.repo, &["branch", "offshore", "origin/offshore"]);
    fixture
}

#[test]
fn rename_keeps_merged_unmerged_and_checked_out_branches_at_their_tips_without_switching_any_worktree() {
    let fixture = with_idle_branches();
    let c = &fixture.commits;
    let files = |path| std::fs::read_to_string(std::path::Path::new(path).join("sensor.conf")).unwrap();
    let before_files = (files(&fixture.repo), files(&fixture.buoy));
    let remotes = remote_tips(&fixture);
    for (from, to, commit) in [
        ("settled", "settled-renamed", &c["shared"]),
        ("offshore", "breakwater", &c["offshore"]),
        ("main", "trunk", &c["main"]),
        ("buoy", "buoy-renamed", &c["buoy"]),
    ] {
        let renamed = branch_operations::rename_branch(&fixture.store, "GT", from, to).unwrap();
        assert_eq!((renamed.name.as_str(), &renamed.commit), (to, commit));
        assert_eq!(tip(&fixture, from), None, "{from} still exists");
        assert_eq!(tip(&fixture, to).as_ref(), Some(commit));
    }
    let (repo_head, repo_branch, repo_status) = checkout_state(&fixture.repo);
    let (buoy_head, buoy_branch, buoy_status) = checkout_state(&fixture.buoy);
    assert_eq!(
        (repo_head.trim(), repo_branch.trim()),
        (c["main"].as_str(), "refs/heads/trunk")
    );
    assert_eq!(
        (buoy_head.trim(), buoy_branch.trim()),
        (c["buoy"].as_str(), "refs/heads/buoy-renamed")
    );
    assert_eq!((repo_status, buoy_status), (String::new(), String::new()));
    assert_eq!((files(&fixture.repo), files(&fixture.buoy)), before_files);
    assert_eq!(remote_tips(&fixture), remotes);
}

#[test]
fn rename_refuses_an_existing_or_invalid_name_and_changes_nothing() {
    let fixture = with_idle_branches();
    for (from, to) in [
        ("settled", "main"),
        ("settled", "bad..name"),
        ("settled", "-x"),
        ("missing", "x"),
    ] {
        let error = branch_operations::rename_branch(&fixture.store, "GT", from, to).unwrap_err();
        assert!(matches!(error, BrowseError::Refused(_)), "{from}->{to}: {error:?}");
    }
    assert_eq!(tip(&fixture, "settled").as_ref(), Some(&fixture.commits["shared"]));
    assert_eq!(tip(&fixture, "main").as_ref(), Some(&fixture.commits["main"]));
}

#[test]
fn delete_is_refused_while_any_worktree_has_the_branch_checked_out_and_every_retry_checks_again() {
    let fixture = with_idle_branches();
    let before = (checkout_state(&fixture.repo), checkout_state(&fixture.buoy));
    for (name, commit) in [("main", "main"), ("buoy", "buoy"), ("buoy", "buoy")] {
        let error = branch_operations::delete_branch(&fixture.store, "GT", name, &fixture.commits[commit]).unwrap_err();
        let BrowseError::Refused(message) = error else {
            panic!("{name}: {error:?}")
        };
        assert!(message.contains("checked out"), "{message}");
        assert_eq!(tip(&fixture, name).as_ref(), Some(&fixture.commits[commit]));
    }
    assert_eq!((checkout_state(&fixture.repo), checkout_state(&fixture.buoy)), before);
    // Once the other worktree leaves the branch, the same single delete action succeeds.
    git(&fixture.buoy, &["switch", "-q", "--detach"]);
    branch_operations::delete_branch(&fixture.store, "GT", "buoy", &fixture.commits["buoy"]).unwrap();
    assert_eq!(tip(&fixture, "buoy"), None);
}

#[test]
fn one_delete_removes_a_merged_or_unmerged_branch_and_leaves_remote_branches_checkouts_and_files_alone() {
    let fixture = with_idle_branches();
    let before = (checkout_state(&fixture.repo), checkout_state(&fixture.buoy));
    let remotes = remote_tips(&fixture);
    let deleted =
        branch_operations::delete_branch(&fixture.store, "GT", "settled", &fixture.commits["shared"]).unwrap();
    assert_eq!(
        (deleted.name.as_str(), &deleted.commit),
        ("settled", &fixture.commits["shared"])
    );
    branch_operations::delete_branch(&fixture.store, "GT", "offshore", &fixture.commits["offshore"]).unwrap();
    assert_eq!((tip(&fixture, "settled"), tip(&fixture, "offshore")), (None, None));
    assert!(remotes.contains("refs/remotes/origin/offshore"));
    assert_eq!(remote_tips(&fixture), remotes);
    assert_eq!((checkout_state(&fixture.repo), checkout_state(&fixture.buoy)), before);
}

#[test]
fn delete_refuses_when_the_branch_moved_since_it_was_confirmed() {
    let fixture = with_idle_branches();
    let error =
        branch_operations::delete_branch(&fixture.store, "GT", "offshore", &fixture.commits["shared"]).unwrap_err();
    assert!(matches!(error, BrowseError::Refused(_)), "{error:?}");
    assert_eq!(tip(&fixture, "offshore").as_ref(), Some(&fixture.commits["offshore"]));
}

#[test]
fn rename_to_a_case_variant_of_a_packed_branch_is_refused() {
    let fixture = with_idle_branches();
    git(&fixture.repo, &["pack-refs", "--all"]);
    let error = branch_operations::rename_branch(&fixture.store, "GT", "settled", "MAIN").unwrap_err();
    assert!(matches!(error, BrowseError::Refused(_)), "{error:?}");
    assert_eq!(tip(&fixture, "main").as_ref(), Some(&fixture.commits["main"]));
    assert_eq!(tip(&fixture, "settled").as_ref(), Some(&fixture.commits["shared"]));
}

mod reset {
    use super::*;
    use branch_operations::ResetMode;

    fn read(path: &std::path::Path, file: &str) -> Option<String> {
        // The operator's own core.autocrlf may convert line endings on checkout.
        std::fs::read_to_string(path.join(file))
            .ok()
            .map(|text| text.replace("\r\n", "\n"))
    }

    /// The command worktree on main with a staged edit, an unstaged edit and an untracked note.
    fn dirty() -> Fixture {
        let fixture = with_idle_branches();
        std::fs::write(fixture.repo.join("sensor.conf"), "[sensor]\ninterval = 45\n").unwrap();
        git(&fixture.repo, &["add", "sensor.conf"]);
        std::fs::write(fixture.repo.join("sensor.conf"), "[sensor]\ninterval = 50\n").unwrap();
        std::fs::write(fixture.repo.join("notes.md"), "tide tables\n").unwrap();
        fixture
    }

    fn head(fixture: &Fixture) -> String {
        git(&fixture.repo, &["rev-parse", "HEAD"]).trim().to_owned()
    }

    fn reset(fixture: &Fixture, commit: &str, mode: ResetMode) -> branch_operations::ResetOutcome {
        branch_operations::reset_current(
            &fixture.store,
            "GT",
            fixture.repo.to_str().unwrap(),
            Some("main"),
            Some(&head(fixture)),
            commit,
            mode,
        )
        .unwrap()
    }

    fn staged(fixture: &Fixture) -> String {
        git(&fixture.repo, &["show", ":sensor.conf"])
    }

    #[test]
    fn each_mode_moves_only_the_command_worktrees_branch_and_resets_index_and_files_as_git_does() {
        for mode in [ResetMode::Soft, ResetMode::Mixed, ResetMode::Hard] {
            let fixture = dirty();
            let c = &fixture.commits;
            let buoy = checkout_state(&fixture.buoy);
            let outcome = reset(&fixture, &c["root"], mode);
            assert_eq!(
                (outcome.branch.as_deref(), &outcome.from, &outcome.to),
                (Some("main"), &c["main"], &c["root"])
            );
            assert_eq!(tip(&fixture, "main").as_ref(), Some(&c["root"]), "{mode:?}");
            assert_eq!(git(&fixture.repo, &["symbolic-ref", "HEAD"]).trim(), "refs/heads/main");
            assert_eq!(tip(&fixture, "buoy").as_ref(), Some(&c["buoy"]));
            assert_eq!(checkout_state(&fixture.buoy), buoy);
            let (index, files) = match mode {
                ResetMode::Soft => ("[sensor]\ninterval = 45\n", "[sensor]\ninterval = 50\n"),
                ResetMode::Mixed => ("[sensor]\ninterval = 15\n", "[sensor]\ninterval = 50\n"),
                ResetMode::Hard => ("[sensor]\ninterval = 15\n", "[sensor]\ninterval = 15\n"),
            };
            assert_eq!(staged(&fixture), index, "{mode:?}");
            assert_eq!(read(&fixture.repo, "sensor.conf").as_deref(), Some(files), "{mode:?}");
            assert_eq!(
                read(&fixture.repo, "notes.md").as_deref(),
                Some("tide tables\n"),
                "{mode:?}"
            );
        }
    }

    #[test]
    fn hard_refuses_when_the_target_tracks_an_untracked_file_and_changes_nothing() {
        let fixture = dirty();
        std::fs::write(fixture.repo.join("tide.md"), "old\n").unwrap();
        git(&fixture.repo, &["add", "tide.md"]);
        git(&fixture.repo, &["commit", "-q", "-m", "tide"]);
        let with_tide = git(&fixture.repo, &["rev-parse", "HEAD"]).trim().to_owned();
        git(&fixture.repo, &["rm", "-q", "tide.md"]);
        git(&fixture.repo, &["commit", "-q", "-m", "drop tide"]);
        std::fs::write(fixture.repo.join("tide.md"), "my untracked work\n").unwrap();
        let before = (checkout_state(&fixture.repo), staged(&fixture));
        let error = branch_operations::reset_current(
            &fixture.store,
            "GT",
            fixture.repo.to_str().unwrap(),
            Some("main"),
            Some(&head(&fixture)),
            &with_tide,
            ResetMode::Hard,
        )
        .unwrap_err();
        assert!(format!("{error:?}").contains("tide.md"), "{error:?}");
        assert_eq!((checkout_state(&fixture.repo), staged(&fixture)), before);
        assert_eq!(read(&fixture.repo, "tide.md").as_deref(), Some("my untracked work\n"));
    }

    #[test]
    fn hard_refuses_when_the_target_tracks_a_folder_named_like_an_untracked_file() {
        let fixture = dirty();
        std::fs::create_dir(fixture.repo.join("build")).unwrap();
        std::fs::write(fixture.repo.join("build/x"), "x\n").unwrap();
        git(&fixture.repo, &["add", "build/x"]);
        git(&fixture.repo, &["commit", "-q", "-m", "build"]);
        let with_build = git(&fixture.repo, &["rev-parse", "HEAD"]).trim().to_owned();
        git(&fixture.repo, &["rm", "-q", "build/x"]);
        git(&fixture.repo, &["commit", "-q", "-m", "drop build"]);
        std::fs::write(fixture.repo.join("build"), "my untracked work\n").unwrap();
        let error = branch_operations::reset_current(
            &fixture.store,
            "GT",
            fixture.repo.to_str().unwrap(),
            Some("main"),
            Some(&head(&fixture)),
            &with_build,
            ResetMode::Hard,
        )
        .unwrap_err();
        assert!(format!("{error:?}").contains("build"), "{error:?}");
        assert_eq!(read(&fixture.repo, "build").as_deref(), Some("my untracked work\n"));
    }

    #[test]
    fn hard_resets_across_a_case_only_rename() {
        let fixture = dirty();
        std::fs::write(fixture.repo.join("Readme.md"), "tide\n").unwrap();
        git(&fixture.repo, &["add", "Readme.md"]);
        git(&fixture.repo, &["commit", "-q", "-m", "readme"]);
        let before_rename = git(&fixture.repo, &["rev-parse", "HEAD"]).trim().to_owned();
        git(&fixture.repo, &["mv", "Readme.md", "README.md"]);
        git(&fixture.repo, &["commit", "-q", "-m", "rename"]);
        branch_operations::reset_current(
            &fixture.store,
            "GT",
            fixture.repo.to_str().unwrap(),
            Some("main"),
            Some(&head(&fixture)),
            &before_rename,
            ResetMode::Hard,
        )
        .unwrap();
        assert_eq!(git(&fixture.repo, &["rev-parse", "HEAD"]).trim(), before_rename);
    }

    #[test]
    fn on_a_detached_head_only_head_moves() {
        let fixture = dirty();
        let c = &fixture.commits;
        git(&fixture.repo, &["switch", "-q", "--detach"]);
        let outcome = branch_operations::reset_current(
            &fixture.store,
            "GT",
            fixture.repo.to_str().unwrap(),
            None,
            Some(&head(&fixture)),
            &c["shared"],
            ResetMode::Mixed,
        )
        .unwrap();
        assert_eq!(outcome.branch, None);
        assert_eq!(git(&fixture.repo, &["rev-parse", "HEAD"]).trim(), c["shared"]);
        assert_eq!(tip(&fixture, "main").as_ref(), Some(&c["main"]));
    }

    #[test]
    fn an_unknown_commit_or_unlisted_worktree_is_refused_and_changes_nothing() {
        let fixture = dirty();
        let before = (checkout_state(&fixture.repo), staged(&fixture));
        for (worktree, commit) in [
            (fixture.repo.to_str().unwrap(), "-q"),
            (fixture.repo.to_str().unwrap(), "deadbeef"),
            ("/nowhere", fixture.commits["root"].as_str()),
        ] {
            let error = branch_operations::reset_current(
                &fixture.store,
                "GT",
                worktree,
                Some("main"),
                Some(&head(&fixture)),
                commit,
                ResetMode::Hard,
            )
            .unwrap_err();
            assert!(matches!(error, BrowseError::Refused(_)), "{error:?}");
        }
        assert_eq!((checkout_state(&fixture.repo), staged(&fixture)), before);
    }

    #[test]
    fn a_worktree_that_switched_branch_since_it_was_shown_is_refused_and_changes_nothing() {
        let fixture = dirty();
        let before = (checkout_state(&fixture.repo), staged(&fixture));
        for shown in [Some("settled"), None] {
            let error = branch_operations::reset_current(
                &fixture.store,
                "GT",
                fixture.repo.to_str().unwrap(),
                shown,
                Some(&head(&fixture)),
                &fixture.commits["root"],
                ResetMode::Hard,
            )
            .unwrap_err();
            assert!(matches!(error, BrowseError::Refused(_)), "{error:?}");
        }
        assert_eq!((checkout_state(&fixture.repo), staged(&fixture)), before);
    }

    #[test]
    fn a_branch_that_gained_a_commit_since_it_was_shown_is_refused_and_changes_nothing() {
        let fixture = dirty();
        git(&fixture.repo, &["commit", "-q", "-m", "Agent work"]);
        let before = (checkout_state(&fixture.repo), staged(&fixture));
        for mode in [ResetMode::Soft, ResetMode::Mixed, ResetMode::Hard] {
            let error = branch_operations::reset_current(
                &fixture.store,
                "GT",
                fixture.repo.to_str().unwrap(),
                Some("main"),
                Some(&fixture.commits["main"]),
                &fixture.commits["root"],
                mode,
            )
            .unwrap_err();
            assert!(matches!(error, BrowseError::Refused(_)), "{error:?}");
            assert!(error.to_string().contains("latest commit"), "{error}");
        }
        assert_eq!((checkout_state(&fixture.repo), staged(&fixture)), before);
    }

    #[test]
    fn a_merge_started_outside_forge_refuses_every_mode_and_changes_nothing() {
        let fixture = dirty();
        let merge_head = git(&fixture.repo, &["rev-parse", "HEAD"]);
        std::fs::write(fixture.repo.join(".git/MERGE_HEAD"), &merge_head).unwrap();
        let before = (checkout_state(&fixture.repo), staged(&fixture));
        for mode in [ResetMode::Soft, ResetMode::Mixed, ResetMode::Hard] {
            let error = branch_operations::reset_current(
                &fixture.store,
                "GT",
                fixture.repo.to_str().unwrap(),
                Some("main"),
                Some(&head(&fixture)),
                &fixture.commits["root"],
                mode,
            )
            .unwrap_err();
            assert!(format!("{error:?}").contains("a merge"), "{error:?}");
        }
        assert_eq!((checkout_state(&fixture.repo), staged(&fixture)), before);
        assert!(fixture.repo.join(".git/MERGE_HEAD").exists());
    }
}
