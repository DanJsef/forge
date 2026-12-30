use super::local_changes_tests::staged_fix_fixture;
use super::repository_browser;
use super::stashes;
use super::test_git::git;

fn status(repo: &std::path::Path) -> String {
    // The operator's own core.autocrlf may convert line endings when Git rewrites a file.
    git(
        repo,
        &[
            "-c",
            "core.autocrlf=true",
            "status",
            "--porcelain",
            "--untracked-files=all",
        ],
    )
    .trim()
    .to_owned()
}

#[test]
fn stashing_selected_files_takes_their_staged_unstaged_and_untracked_parts_and_leaves_others() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    std::fs::write(repo.join("keep.txt"), "keep me\n").unwrap();
    let wt = repo.to_str().unwrap();

    let changes = stashes::push(&fixture.store, "GT", wt, &["sensor.conf", "notes.md"], "tide work").unwrap();
    assert!(changes.staged.is_empty(), "{:?}", changes.staged);
    assert_eq!(status(repo), "?? keep.txt");
    assert!(!repo.join("notes.md").exists());

    let view = repository_browser::browse(&fixture.store, "GT").unwrap();
    assert_eq!(view.stashes.len(), 1);
    assert!(
        view.stashes[0].message.ends_with("tide work"),
        "{}",
        view.stashes[0].message
    );
    let patch = stashes::patch(&fixture.store, "GT", &view.stashes[0].id).unwrap().patch;
    assert!(
        patch.contains("+debug = true") && patch.contains("+interval = 45"),
        "{patch}"
    );
    assert!(patch.contains("+remember the tide tables"), "{patch}");
    assert!(!patch.contains("keep me"), "{patch}");
}

#[test]
fn stashing_everything_includes_untracked_files_and_delete_drops_only_that_stash() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    let wt = repo.to_str().unwrap();
    stashes::push(&fixture.store, "GT", wt, &[] as &[&str], "").unwrap();
    assert_eq!(status(repo), "");
    std::fs::write(repo.join("second.txt"), "second\n").unwrap();
    stashes::push(&fixture.store, "GT", wt, &[] as &[&str], "second").unwrap();

    let view = repository_browser::browse(&fixture.store, "GT").unwrap();
    assert_eq!(view.stashes.len(), 2);
    assert!(view.stashes[0].message.ends_with("second"), "newest first");
    assert_eq!((view.stashes[0].position, view.stashes[1].position), (0, 1));
    let head = git(repo, &["rev-parse", "HEAD"]);
    assert_eq!(view.stashes[1].base, head.trim(), "made on HEAD");
    let older = view.stashes[1].id.clone();
    stashes::drop(&fixture.store, "GT", &view.stashes[0].id).unwrap();
    let after = repository_browser::browse(&fixture.store, "GT").unwrap();
    assert_eq!(
        after.stashes.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        [older.as_str()]
    );
    assert!(stashes::drop(&fixture.store, "GT", "0000000").is_err());
}

fn only_stash(store: &forge_core::ForgeStore) -> String {
    let view = repository_browser::browse(store, "GT").unwrap();
    assert_eq!(view.stashes.len(), 1);
    view.stashes[0].id.clone()
}

#[test]
fn applying_a_stash_restores_its_changes_and_keeps_it_and_pop_drops_it() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    let wt = repo.to_str().unwrap();
    stashes::push(&fixture.store, "GT", wt, &[] as &[&str], "tide").unwrap();
    let id = only_stash(&fixture.store);

    stashes::apply(&fixture.store, "GT", wt, &id, false).unwrap();
    assert_eq!(status(repo), "M sensor.conf\n?? notes.md");
    assert_eq!(only_stash(&fixture.store), id, "apply keeps the stash");

    git(repo, &["reset", "-q", "--hard"]);
    std::fs::remove_file(repo.join("notes.md")).unwrap();
    let changes = stashes::apply(&fixture.store, "GT", wt, &id, true).unwrap();
    assert_eq!(changes.unstaged.len(), 2);
    assert!(
        repository_browser::browse(&fixture.store, "GT")
            .unwrap()
            .stashes
            .is_empty()
    );
}

#[test]
fn a_conflicting_apply_or_pop_changes_nothing_keeps_the_stash_and_names_the_paths() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    let wt = repo.to_str().unwrap();
    stashes::push(&fixture.store, "GT", wt, &["sensor.conf"], "").unwrap();
    let id = only_stash(&fixture.store);
    std::fs::write(repo.join("sensor.conf"), "[sensor]\ninterval = 30\n").unwrap();
    git(repo, &["commit", "-qam", "thirty"]);
    std::fs::write(repo.join("staged.txt"), "staged\n").unwrap();
    git(repo, &["add", "staged.txt"]);
    std::fs::write(repo.join("staged.txt"), "staged then edited\n").unwrap();
    let snapshot = || {
        (
            git(repo, &["rev-parse", "HEAD"]),
            git(repo, &["ls-files", "-s"]),
            status(repo),
            ["sensor.conf", "staged.txt", "notes.md"].map(|f| std::fs::read(repo.join(f)).unwrap()),
        )
    };
    let before = snapshot();
    for pop in [false, true] {
        let error = stashes::apply(&fixture.store, "GT", wt, &id, pop).unwrap_err();
        assert!(format!("{error:?}").contains("sensor.conf"), "{error:?}");
        assert_eq!(snapshot(), before);
        assert_eq!(only_stash(&fixture.store), id);
    }
}

#[test]
fn an_apply_whose_untracked_file_already_exists_changes_nothing_and_names_it() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    let wt = repo.to_str().unwrap();
    stashes::push(&fixture.store, "GT", wt, &[] as &[&str], "").unwrap();
    let id = only_stash(&fixture.store);
    std::fs::write(repo.join("notes.md"), "a different note\n").unwrap();
    let before = (
        git(repo, &["ls-files", "-s"]),
        status(repo),
        std::fs::read(repo.join("sensor.conf")).unwrap(),
    );
    for pop in [false, true] {
        let error = stashes::apply(&fixture.store, "GT", wt, &id, pop).unwrap_err();
        assert!(format!("{error:?}").contains("notes.md"), "{error:?}");
        let after = (
            git(repo, &["ls-files", "-s"]),
            status(repo),
            std::fs::read(repo.join("sensor.conf")).unwrap(),
        );
        assert_eq!(after, before);
        assert_eq!(
            std::fs::read_to_string(repo.join("notes.md")).unwrap(),
            "a different note\n"
        );
        assert_eq!(only_stash(&fixture.store), id);
    }
}

#[test]
fn an_apply_whose_untracked_folder_meets_a_file_changes_nothing_and_names_it() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    let wt = repo.to_str().unwrap();
    std::fs::create_dir(repo.join("dir")).unwrap();
    std::fs::write(repo.join("dir/x"), "x\n").unwrap();
    stashes::push(&fixture.store, "GT", wt, &[] as &[&str], "").unwrap();
    let id = only_stash(&fixture.store);
    std::fs::write(repo.join("dir"), "a file\n").unwrap();
    let before = status(repo);
    let error = stashes::apply(&fixture.store, "GT", wt, &id, false).unwrap_err();
    assert!(format!("{error:?}").contains("dir"), "{error:?}");
    assert_eq!(status(repo), before);
    assert_eq!(only_stash(&fixture.store), id);
}

#[test]
fn applying_works_when_a_changed_file_is_not_utf8() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    let wt = repo.to_str().unwrap();
    stashes::push(&fixture.store, "GT", wt, &[] as &[&str], "").unwrap();
    let id = only_stash(&fixture.store);
    std::fs::write(repo.join("latin.txt"), b"caf\xe9\n").unwrap();
    git(repo, &["add", "latin.txt"]);
    git(repo, &["commit", "-q", "-m", "latin"]);
    std::fs::write(repo.join("latin.txt"), b"caf\xe9 au lait\n").unwrap();
    stashes::apply(&fixture.store, "GT", wt, &id, false).unwrap();
    assert!(status(repo).contains("sensor.conf"), "{}", status(repo));
}

#[test]
fn applying_works_when_a_tracked_file_was_touched_but_not_changed() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    let wt = repo.to_str().unwrap();
    stashes::push(&fixture.store, "GT", wt, &[] as &[&str], "").unwrap();
    let id = only_stash(&fixture.store);
    let file = std::fs::File::options()
        .append(true)
        .open(repo.join("sensor.conf"))
        .unwrap();
    file.set_modified(std::time::SystemTime::UNIX_EPOCH).unwrap();
    stashes::apply(&fixture.store, "GT", wt, &id, false).unwrap();
    assert_eq!(status(repo), "M sensor.conf\n?? notes.md");
}

#[test]
fn apply_and_pop_are_refused_during_an_operation_started_outside_forge() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    let wt = repo.to_str().unwrap();
    stashes::push(&fixture.store, "GT", wt, &[] as &[&str], "").unwrap();
    let id = only_stash(&fixture.store);
    let head = git(repo, &["rev-parse", "HEAD"]);
    std::fs::write(repo.join(".git/MERGE_HEAD"), head).unwrap();
    for pop in [false, true] {
        let error = stashes::apply(&fixture.store, "GT", wt, &id, pop).unwrap_err();
        assert!(format!("{error:?}").contains("a merge"), "{error:?}");
        assert_eq!(status(repo), "");
        assert_eq!(only_stash(&fixture.store), id);
    }
}

#[test]
fn stashing_selected_files_leaves_other_staged_files_out_of_the_stash_and_staged() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    let wt = repo.to_str().unwrap();
    std::fs::write(repo.join("other.txt"), "other\n").unwrap();
    git(repo, &["add", "other.txt"]);

    stashes::push(&fixture.store, "GT", wt, &["sensor.conf"], "").unwrap();
    assert_eq!(status(repo), "A  other.txt\n?? notes.md");
    let id = only_stash(&fixture.store);
    let stashed = git(repo, &["diff", "--name-only", &format!("{id}^1"), &id]);
    assert_eq!(stashed.trim(), "sensor.conf");
}

#[test]
fn stashing_a_clean_worktree_is_refused_as_nothing_to_stash() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    let wt = repo.to_str().unwrap();
    stashes::push(&fixture.store, "GT", wt, &[] as &[&str], "").unwrap();
    let error = stashes::push(&fixture.store, "GT", wt, &[] as &[&str], "").unwrap_err();
    assert!(format!("{error:?}").contains("nothing to stash"), "{error:?}");
}

#[test]
fn a_drop_whose_position_now_names_another_stash_restores_it_and_refuses() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    let wt = repo.to_str().unwrap();
    stashes::push(&fixture.store, "GT", wt, &[] as &[&str], "mine").unwrap();
    std::fs::write(repo.join("second.txt"), "second\n").unwrap();
    stashes::push(&fixture.store, "GT", wt, &[] as &[&str], "theirs").unwrap();
    let before = repository_browser::browse(&fixture.store, "GT").unwrap().stashes;
    // "mine" moved to stash@{1}; stash@{0} is another session's.
    assert!(stashes::drop_at(repo, 0, &before[1].id).is_err());
    let after = repository_browser::browse(&fixture.store, "GT").unwrap().stashes;
    let ids = |s: &[stashes::Stash]| -> Vec<String> { s.iter().map(|s| s.id.clone()).collect() };
    let mut expected = ids(&before);
    expected.sort();
    let mut actual = ids(&after);
    actual.sort();
    assert_eq!(actual, expected);
    assert!(after.iter().any(|s| s.message.ends_with("theirs")));
}

/// Committed files to delete and rename, with nothing changed yet.
fn committed_files_fixture() -> super::repository_browser_tests::Fixture {
    let fixture = super::repository_browser_tests::two_worktree_fixture();
    let repo = &fixture.repo;
    std::fs::create_dir(repo.join("dir")).unwrap();
    for name in ["gone.txt", "old.txt", "kept.txt", "dir/inner.txt"] {
        std::fs::write(repo.join(name), format!("{name}\n")).unwrap();
    }
    git(repo, &["add", "."]);
    git(repo, &["commit", "-q", "-m", "files"]);
    fixture
}

#[test]
fn a_staged_deletion_and_rename_are_stashed_once_and_come_back() {
    let cases: [(&[&str], &str); 4] = [
        (&["gone.txt"], "D gone.txt"),
        (&["old.txt", "new.txt"], "D old.txt\nA  new.txt"),
        (
            &["gone.txt", "old.txt", "new.txt", "kept.txt", "note.txt"],
            "D gone.txt\n M kept.txt\n D old.txt\nA  new.txt\n?? note.txt",
        ),
        (&[], "D gone.txt\n M kept.txt\n D old.txt\nA  new.txt\n?? note.txt"),
    ];
    for (selected, restored) in cases {
        for pop in [false, true] {
            let fixture = committed_files_fixture();
            let repo = &fixture.repo;
            let wt = repo.to_str().unwrap();
            git(repo, &["rm", "-q", "gone.txt"]);
            git(repo, &["mv", "old.txt", "new.txt"]);
            std::fs::write(repo.join("kept.txt"), "edited\n").unwrap();
            std::fs::write(repo.join("note.txt"), "note\n").unwrap();

            stashes::push(&fixture.store, "GT", wt, selected, "").unwrap();
            let id = only_stash(&fixture.store);
            for name in selected.iter().filter(|name| !["new.txt", "note.txt"].contains(name)) {
                assert!(repo.join(name).exists(), "{name} is back while stashed");
            }
            git(repo, &["reset", "-q", "--hard"]);
            let _ = std::fs::remove_file(repo.join("note.txt"));

            stashes::apply(&fixture.store, "GT", wt, &id, pop).unwrap();
            let mut lines: Vec<_> = status(repo).lines().map(|l| l.trim().to_owned()).collect();
            lines.sort();
            let mut expected: Vec<_> = restored.lines().map(|l| l.trim().to_owned()).collect();
            expected.sort();
            assert_eq!(lines, expected, "{selected:?}");
        }
    }
}

#[test]
fn stashing_a_staged_deletion_leaves_other_staged_changes_staged() {
    let fixture = committed_files_fixture();
    let repo = &fixture.repo;
    let wt = repo.to_str().unwrap();
    git(repo, &["rm", "-q", "gone.txt", "dir/inner.txt"]);
    git(repo, &["mv", "old.txt", "new.txt"]);
    std::fs::write(repo.join("kept.txt"), "edited\n").unwrap();
    git(repo, &["add", "kept.txt"]);

    stashes::push(&fixture.store, "GT", wt, &["gone.txt"], "").unwrap();
    assert_eq!(status(repo), "D  dir/inner.txt\nM  kept.txt\nR  old.txt -> new.txt");
    let id = only_stash(&fixture.store);
    let stashed = git(repo, &["diff", "--name-status", &format!("{id}^1"), &id]);
    assert_eq!(stashed.trim(), "D\tgone.txt");
}

#[test]
fn a_folder_replaced_by_a_file_and_a_file_replaced_by_a_folder_are_stashed_and_come_back() {
    let fixture = committed_files_fixture();
    let repo = &fixture.repo;
    let wt = repo.to_str().unwrap();
    git(repo, &["rm", "-q", "gone.txt", "dir/inner.txt"]);
    std::fs::write(repo.join("dir"), "a file now\n").unwrap();
    std::fs::create_dir(repo.join("gone.txt")).unwrap();
    std::fs::write(repo.join("gone.txt/inner"), "a folder now\n").unwrap();
    git(repo, &["add", "."]);

    let selected = ["dir", "dir/inner.txt", "gone.txt", "gone.txt/inner"];
    stashes::push(&fixture.store, "GT", wt, &selected, "").unwrap();
    assert_eq!(status(repo), "");
    let id = only_stash(&fixture.store);
    stashes::apply(&fixture.store, "GT", wt, &id, true).unwrap();
    assert_eq!(std::fs::read_to_string(repo.join("dir")).unwrap().trim(), "a file now");
    assert!(repo.join("gone.txt/inner").is_file());
}

#[test]
fn a_deletion_whose_file_is_still_on_disk_is_refused_before_anything_is_stashed() {
    let fixture = committed_files_fixture();
    let repo = &fixture.repo;
    let wt = repo.to_str().unwrap();
    git(repo, &["rm", "-q", "--cached", "gone.txt"]);
    for selected in [&["gone.txt"] as &[&str], &[]] {
        let error = stashes::push(&fixture.store, "GT", wt, selected, "").unwrap_err();
        assert!(error.to_string().contains("gone.txt"), "{error}");
        assert_eq!(status(repo), "D  gone.txt\n?? gone.txt");
        let view = repository_browser::browse(&fixture.store, "GT").unwrap();
        assert!(view.stashes.is_empty());
    }
}

#[test]
fn a_push_that_saves_nothing_leaves_the_deletion_staged() {
    let fixture = committed_files_fixture();
    let repo = &fixture.repo;
    let wt = repo.to_str().unwrap();
    git(repo, &["rm", "-q", "gone.txt"]);
    // The stash ref cannot be written, so Git fails before it saves.
    std::fs::write(repo.join(".git/refs/stash.lock"), "").unwrap();
    let error = stashes::push(&fixture.store, "GT", wt, &["gone.txt"], "").unwrap_err();
    assert!(!error.to_string().contains("was saved"), "{error}");
    assert_eq!(status(repo), "D  gone.txt");
}

#[test]
fn a_stash_git_saved_before_failing_is_reported_as_saved() {
    let fixture = committed_files_fixture();
    let repo = &fixture.repo;
    let wt = repo.to_str().unwrap();
    git(repo, &["rm", "-q", "dir/inner.txt"]);
    // The unselected file stands where Git must put the folder back after saving.
    std::fs::write(repo.join("dir"), "in the way\n").unwrap();
    let error = stashes::push(&fixture.store, "GT", wt, &["dir/inner.txt"], "").unwrap_err();
    assert!(
        matches!(&error, repository_browser::BrowseError::Unavailable(m) if m.contains("stash was saved")),
        "{error:?}"
    );
    only_stash(&fixture.store);
    assert_eq!(std::fs::read_to_string(repo.join("dir")).unwrap(), "in the way\n");
}
