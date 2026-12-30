use super::local_changes::{self, ChangedFile};
use super::repository_browser::{self, BrowseError};
use super::repository_browser_tests::{Fixture, checkout_state, two_worktree_fixture};
use super::test_git::git;
use forge_core::ForgeStore;
use std::path::{Path, PathBuf};

fn paths(files: &[ChangedFile]) -> Vec<&str> {
    files.iter().map(|file| file.path.as_str()).collect()
}

fn file_patch<'a>(files: &'a [ChangedFile], path: &str) -> &'a str {
    &files.iter().find(|file| file.path == path).unwrap().patch
}

/// A fix staged, a debug edit unstaged in the same file and an untracked note in `tide`.
pub(super) fn staged_fix_fixture() -> Fixture {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    std::fs::write(repo.join("sensor.conf"), "[sensor]\ninterval = 45\n").unwrap();
    git(repo, &["add", "sensor.conf"]);
    std::fs::write(repo.join("sensor.conf"), "[sensor]\ninterval = 45\ndebug = true\n").unwrap();
    std::fs::write(repo.join("notes.md"), "remember the tide tables\n").unwrap();
    fixture
}

fn worktree(path: &Path) -> &str {
    path.to_str().unwrap()
}

type Write = fn(
    &ForgeStore,
    &str,
    &str,
    Option<&str>,
    Option<&str>,
    &str,
) -> Result<local_changes::CommittedChanges, BrowseError>;

/// Writes with the branch and commit Local changes shows right now.
fn write_shown(
    write: Write,
    store: &ForgeStore,
    prefix: &str,
    path: &str,
    message: &str,
) -> Result<local_changes::CommittedChanges, BrowseError> {
    let shown = local_changes::read(store, prefix, path)?;
    let commit = shown.head.map(|head| head.commit);
    write(store, prefix, path, shown.branch.as_deref(), commit.as_deref(), message)
}

pub(super) fn commit_shown(
    store: &ForgeStore,
    prefix: &str,
    path: &str,
    message: &str,
) -> Result<local_changes::CommittedChanges, BrowseError> {
    write_shown(local_changes::commit, store, prefix, path, message)
}

fn amend_shown(
    store: &ForgeStore,
    prefix: &str,
    path: &str,
    message: &str,
) -> Result<local_changes::CommittedChanges, BrowseError> {
    write_shown(local_changes::amend, store, prefix, path, message)
}

#[test]
fn staged_and_unstaged_show_the_index_against_head_and_files_against_the_index_with_untracked_files() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    let before = checkout_state(repo);
    let changes = local_changes::read(&fixture.store, "GT", worktree(repo)).unwrap();
    assert_eq!(changes.worktree, worktree(repo));
    assert_eq!(changes.branch.as_deref(), Some("main"));
    assert_eq!(paths(&changes.staged), ["sensor.conf"]);
    assert_eq!(paths(&changes.unstaged), ["notes.md", "sensor.conf"]);
    let staged = file_patch(&changes.staged, "sensor.conf");
    assert_eq!(
        staged,
        git(repo, &["diff", "--cached", "--full-index", "--", "sensor.conf"])
    );
    assert!(staged.contains("-interval = 60\n+interval = 45\n"), "{staged}");
    assert!(!staged.contains("debug"), "{staged}");
    let unstaged = file_patch(&changes.unstaged, "sensor.conf");
    assert_eq!(unstaged, git(repo, &["diff", "--full-index", "--", "sensor.conf"]));
    assert!(
        unstaged.contains("+debug = true\n") && !unstaged.contains("interval = 60"),
        "{unstaged}"
    );
    let note = file_patch(&changes.unstaged, "notes.md");
    assert!(
        note.contains("new file mode") && note.contains("+remember the tide tables"),
        "{note}"
    );
    assert_eq!(
        checkout_state(repo),
        before,
        "reading local changes changed the worktree"
    );
}

#[test]
fn committing_after_staging_and_unstaging_the_note_records_only_the_fix_and_keeps_excluded_work() {
    let fixture = staged_fix_fixture();
    let (repo, buoy) = (&fixture.repo, &fixture.buoy);
    std::fs::write(buoy.join("sensor.conf"), "[sensor]\ninterval = 5\n").unwrap();
    let buoy_before = checkout_state(buoy);

    let staged = local_changes::stage(&fixture.store, "GT", worktree(repo), &["notes.md"]).unwrap();
    assert_eq!(paths(&staged.staged), ["notes.md", "sensor.conf"]);
    assert_eq!(paths(&staged.unstaged), ["sensor.conf"]);
    let unstaged = local_changes::unstage(&fixture.store, "GT", worktree(repo), &["notes.md"]).unwrap();
    assert_eq!(paths(&unstaged.staged), ["sensor.conf"]);
    assert_eq!(paths(&unstaged.unstaged), ["notes.md", "sensor.conf"]);
    assert_eq!(
        std::fs::read_to_string(repo.join("notes.md")).unwrap(),
        "remember the tide tables\n"
    );

    let committed = commit_shown(&fixture.store, "GT", worktree(repo), "Sample every 45 seconds").unwrap();
    assert_eq!(committed.branch.as_deref(), Some("main"));
    assert_eq!(committed.commit, git(repo, &["rev-parse", "HEAD"]).trim());
    assert_eq!(git(repo, &["rev-parse", "HEAD^"]).trim(), fixture.commits["main"]);
    assert_eq!(git(repo, &["ls-tree", "--name-only", "HEAD"]), "sensor.conf\n");
    assert_eq!(git(repo, &["show", "HEAD:sensor.conf"]), "[sensor]\ninterval = 45\n");
    assert_eq!(
        git(repo, &["diff", "--cached", "--name-only"]),
        "",
        "index differs from the commit"
    );
    assert_eq!(
        std::fs::read_to_string(repo.join("sensor.conf")).unwrap(),
        "[sensor]\ninterval = 45\ndebug = true\n"
    );
    assert_eq!(
        git(repo, &["status", "--porcelain=v1", "--untracked-files=all"]),
        " M sensor.conf\n?? notes.md\n"
    );
    assert_eq!(checkout_state(buoy), buoy_before, "the other worktree changed");
}

#[test]
fn staging_a_partially_staged_file_adds_its_remaining_edits_and_unstaging_keeps_it_on_disk() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    let staged = local_changes::stage(&fixture.store, "GT", worktree(repo), &["sensor.conf"]).unwrap();
    assert_eq!(paths(&staged.staged), ["sensor.conf"]);
    assert_eq!(paths(&staged.unstaged), ["notes.md"]);
    assert!(file_patch(&staged.staged, "sensor.conf").contains("+debug = true"));
    let unstaged = local_changes::unstage(&fixture.store, "GT", worktree(repo), &["sensor.conf"]).unwrap();
    assert!(unstaged.staged.is_empty());
    assert_eq!(paths(&unstaged.unstaged), ["notes.md", "sensor.conf"]);
    assert_eq!(
        std::fs::read_to_string(repo.join("sensor.conf")).unwrap(),
        "[sensor]\ninterval = 45\ndebug = true\n"
    );
}

#[test]
fn staging_and_commit_act_only_on_the_selected_worktree_and_report_gits_refusal() {
    let fixture = staged_fix_fixture();
    let (repo, buoy) = (&fixture.repo, &fixture.buoy);
    let repo_before = checkout_state(repo);
    std::fs::write(buoy.join("buoy.md"), "calibrate\n").unwrap();
    let changes = local_changes::stage(&fixture.store, "GT", worktree(buoy), &["buoy.md"]).unwrap();
    assert_eq!(changes.branch.as_deref(), Some("buoy"));
    assert_eq!(paths(&changes.staged), ["buoy.md"]);
    commit_shown(&fixture.store, "GT", worktree(buoy), "Calibrate the buoy").unwrap();
    assert_eq!(git(buoy, &["show", "--name-only", "--format=", "HEAD"]), "buoy.md\n");
    assert_eq!(git(buoy, &["rev-parse", "HEAD^"]).trim(), fixture.commits["buoy"]);
    assert_eq!(
        checkout_state(repo),
        repo_before,
        "the selected worktree's sibling changed"
    );

    let refused = commit_shown(&fixture.store, "GT", worktree(buoy), "Nothing").unwrap_err();
    assert!(matches!(refused, BrowseError::Refused(_)), "{refused:?}");
    assert!(refused.to_string().contains("nothing"), "{refused}");
    let unlisted = local_changes::stage(&fixture.store, "GT", "/not/a/worktree", &["x"]).unwrap_err();
    assert!(unlisted.to_string().contains("not a worktree"), "{unlisted}");
}

#[test]
fn a_file_name_with_glob_characters_shows_only_its_own_patch() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    std::fs::write(repo.join("a*.conf"), "star\n").unwrap();
    std::fs::write(repo.join("ab.conf"), "plain\n").unwrap();
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "Add both"]);
    std::fs::write(repo.join("a*.conf"), "star edited\n").unwrap();
    std::fs::write(repo.join("ab.conf"), "plain edited\n").unwrap();
    let changes = local_changes::read(&fixture.store, "GT", worktree(repo)).unwrap();
    let star = file_patch(&changes.unstaged, "a*.conf");
    assert!(star.contains("+star edited") && !star.contains("plain"), "{star}");
}

#[test]
fn a_commit_message_keeps_lines_that_start_with_a_hash() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    let message = "#42 Sample every 45 seconds\n\n# reported by the buoy team";
    commit_shown(&fixture.store, "GT", worktree(repo), message).unwrap();
    assert_eq!(git(repo, &["log", "-1", "--format=%B"]).trim_end(), message);
}

#[test]
fn a_binary_change_is_named_without_sending_its_contents() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    std::fs::write(repo.join("blob.bin"), [0u8, 1, 2, 255].repeat(4096)).unwrap();
    std::fs::write(repo.join("tracked.bin"), [0u8, 9].repeat(10)).unwrap();
    git(repo, &["add", "tracked.bin"]);
    let changes = local_changes::read(&fixture.store, "GT", worktree(repo)).unwrap();
    for patch in [
        file_patch(&changes.unstaged, "blob.bin"),
        file_patch(&changes.staged, "tracked.bin"),
    ] {
        assert!(
            patch.contains("Binary files") && !patch.contains("GIT binary patch"),
            "{patch}"
        );
    }
}

#[test]
fn an_untracked_file_without_a_final_newline_matches_gits_patch() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    std::fs::write(repo.join("tail.txt"), "one\ntwo").unwrap();
    let changes = local_changes::read(&fixture.store, "GT", worktree(repo)).unwrap();
    let ours = file_patch(&changes.unstaged, "tail.txt");
    let output = super::test_git::fixture_git(repo)
        .args([
            "diff",
            "--no-ext-diff",
            "--no-color",
            "--no-index",
            "--",
            "/dev/null",
            "tail.txt",
        ])
        .output()
        .unwrap();
    let theirs = String::from_utf8(output.stdout).unwrap();
    // Git's own header carries an index line; the body must match exactly.
    let body = |p: &str| {
        p.lines()
            .filter(|l| !l.starts_with("index "))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(body(ours), body(&theirs));
}

#[test]
fn a_dangling_symlink_and_a_nested_repository_are_listed_and_commit_still_reports_success() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    std::os::unix::fs::symlink("missing-target", repo.join(".#lock")).unwrap();
    std::fs::create_dir(repo.join("nested")).unwrap();
    git(&repo.join("nested"), &["init", "-q"]);
    let changes = local_changes::read(&fixture.store, "GT", worktree(repo)).unwrap();
    let link = file_patch(&changes.unstaged, ".#lock");
    assert!(
        link.contains("new file mode 120000") && link.contains("+missing-target"),
        "{link}"
    );
    assert!(
        paths(&changes.unstaged).contains(&"nested/"),
        "{:?}",
        paths(&changes.unstaged)
    );
    let committed = commit_shown(&fixture.store, "GT", worktree(repo), "Sample every 45 seconds").unwrap();
    assert_eq!(committed.commit, git(repo, &["rev-parse", "HEAD"]).trim());
}

#[test]
fn a_conflicted_merge_still_lists_every_staged_and_unstaged_path() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    git(repo, &["checkout", "-q", "-b", "side", &fixture.commits["shared"]]);
    std::fs::write(repo.join("sensor.conf"), "[sensor]\ninterval = 5\n").unwrap();
    std::fs::write(repo.join("README.md"), "side readme\n").unwrap();
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "Side"]);
    git(repo, &["checkout", "-q", "main"]);
    let merge = super::test_git::fixture_git(repo)
        .args(["merge", "-q", "side"])
        .output()
        .unwrap();
    assert!(!merge.status.success());
    let changes = local_changes::read(&fixture.store, "GT", worktree(repo)).unwrap();
    assert!(
        paths(&changes.staged).contains(&"README.md"),
        "{:?}",
        paths(&changes.staged)
    );
    assert!(
        paths(&changes.staged).contains(&"sensor.conf"),
        "{:?}",
        paths(&changes.staged)
    );
    assert!(file_patch(&changes.unstaged, "sensor.conf").contains("sensor.conf"));
}

#[test]
fn a_non_ascii_path_keeps_its_name_in_patch_headings() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    std::fs::write(repo.join("Přehled.md"), "a\n").unwrap();
    git(repo, &["add", "."]);
    let changes = local_changes::read(&fixture.store, "GT", worktree(repo)).unwrap();
    assert!(file_patch(&changes.staged, "Přehled.md").starts_with("diff --git a/Přehled.md b/Přehled.md\n"));
}

#[test]
fn a_tracked_file_replaced_by_a_symlink_keeps_local_changes_readable_and_commit_succeeds() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    std::fs::write(repo.join("config.json"), "{}\n").unwrap();
    git(repo, &["add", "config.json"]);
    git(repo, &["commit", "-qm", "Add config"]);
    std::fs::remove_file(repo.join("config.json")).unwrap();
    std::os::unix::fs::symlink("config.dev.json", repo.join("config.json")).unwrap();
    let changes = local_changes::read(&fixture.store, "GT", worktree(repo)).unwrap();
    assert!(file_patch(&changes.unstaged, "config.json").contains("config.dev.json"));
    std::fs::write(repo.join("other.md"), "x\n").unwrap();
    local_changes::stage(&fixture.store, "GT", worktree(repo), &["other.md"]).unwrap();
    let committed = commit_shown(&fixture.store, "GT", worktree(repo), "Other").unwrap();
    assert_eq!(committed.commit, git(repo, &["rev-parse", "HEAD"]).trim());
}

/// A project whose saved repository was just created with `git init`.
fn new_repository() -> (tempfile::TempDir, ForgeStore, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let fresh = root.join("fresh");
    git(&root, &["init", "-q", "-b", "main", fresh.to_str().unwrap()]);
    git(&fresh, &["config", "user.email", "test@example.com"]);
    git(&fresh, &["config", "user.name", "Test"]);
    let store = super::repository_browser_tests::saved_project(&root, &fresh);
    (dir, store, fresh)
}

#[test]
fn a_new_repository_opens_empty_and_its_history_starts_with_the_first_commit() {
    let (_dir, store, fresh) = new_repository();
    let path = worktree(&fresh);
    let view = repository_browser::browse(&store, "GT").unwrap();
    assert!(view.commits.is_empty() && view.local_branches.is_empty() && !view.has_more);
    assert_eq!(view.worktrees.len(), 1);
    assert_eq!(view.worktrees[0].branch.as_deref(), Some("main"));
    assert_eq!(view.worktrees[0].head, None);

    std::fs::write(fresh.join("a.txt"), "a\n").unwrap();
    std::fs::write(fresh.join("b.txt"), "b\n").unwrap();
    let changes = local_changes::read(&store, "GT", path).unwrap();
    assert_eq!(paths(&changes.unstaged), ["a.txt", "b.txt"]);
    let staged = local_changes::stage(&store, "GT", path, &["a.txt", "b.txt"]).unwrap();
    assert_eq!(paths(&staged.staged), ["a.txt", "b.txt"]);
    let unstaged = local_changes::unstage(&store, "GT", path, &["b.txt"]).unwrap();
    assert_eq!(paths(&unstaged.staged), ["a.txt"]);
    assert_eq!(paths(&unstaged.unstaged), ["b.txt"]);

    let committed = commit_shown(&store, "GT", path, "Start here").unwrap();
    assert_eq!(committed.changes.head.unwrap().message, "Start here");
    assert_eq!(git(&fresh, &["ls-tree", "--name-only", "HEAD"]), "a.txt\n");
    let view = repository_browser::browse(&store, "GT").unwrap();
    assert_eq!(view.commits.len(), 1);
    assert_eq!(view.commits[0].subject, "Start here");
    assert_eq!(view.commits[0].id, committed.commit);
    assert_eq!(view.worktrees[0].head.as_deref(), Some(committed.commit.as_str()));
}

#[test]
fn unstaging_a_partially_staged_file_works_before_the_first_commit() {
    let (_dir, store, fresh) = new_repository();
    std::fs::write(fresh.join("f"), "a\n").unwrap();
    git(&fresh, &["add", "f"]);
    std::fs::write(fresh.join("f"), "b\n").unwrap();
    let changes = local_changes::unstage(&store, "GT", worktree(&fresh), &["f"]).unwrap();
    assert!(changes.staged.is_empty(), "{:?}", paths(&changes.staged));
    assert_eq!(std::fs::read_to_string(fresh.join("f")).unwrap(), "b\n");
}

#[test]
fn a_large_untracked_file_is_named_without_its_contents() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    std::fs::write(repo.join("dump.sql"), "insert;\n".repeat(300_000)).unwrap();
    let changes = local_changes::read(&fixture.store, "GT", worktree(repo)).unwrap();
    let patch = file_patch(&changes.unstaged, "dump.sql");
    assert!(
        patch.len() < 1000 && patch.contains("too large to show"),
        "{}",
        &patch[..200.min(patch.len())]
    );
}

#[test]
fn a_large_staged_file_is_named_without_its_contents() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    std::fs::write(repo.join("dump.sql"), "insert;\n".repeat(300_000)).unwrap();
    let changes = local_changes::stage(&fixture.store, "GT", worktree(repo), &["dump.sql"]).unwrap();
    let patch = file_patch(&changes.staged, "dump.sql");
    assert!(
        patch.len() < 1000
            && patch.starts_with("diff --git a/dump.sql")
            && (patch.contains("too large to show") || patch.contains("Binary files")),
        "{}",
        &patch[..200.min(patch.len())]
    );
}

#[test]
fn many_changed_files_are_named_once_the_total_limit_is_reached() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    for n in 0..40 {
        std::fs::write(repo.join(format!("gen{n:02}.txt")), "line\n".repeat(20_000)).unwrap();
    }
    let changes = local_changes::read(&fixture.store, "GT", worktree(repo)).unwrap();
    let total: usize = changes.unstaged.iter().map(|f| f.patch.len()).sum();
    assert!(total < 3 * 1024 * 1024, "{total}");
    let last = file_patch(&changes.unstaged, "gen39.txt");
    assert!(
        last.starts_with("diff --git a/gen39.txt") && last.contains("too large to show"),
        "{last}"
    );
}

#[test]
fn a_tracked_file_whose_name_git_quotes_keeps_local_changes_readable() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    let name = "say \"hi\"\\x.txt";
    std::fs::write(repo.join(name), "a\n").unwrap();
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "Add"]);
    std::fs::write(repo.join(name), "b\n").unwrap();
    let changes = local_changes::read(&fixture.store, "GT", worktree(repo)).unwrap();
    assert!(file_patch(&changes.unstaged, name).contains("+b"));
}

#[test]
fn a_conflicted_file_whose_name_git_quotes_keeps_local_changes_readable() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    let name = "say \"hi\".txt";
    std::fs::write(repo.join(name), "base\n").unwrap();
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "Base"]);
    git(repo, &["checkout", "-q", "-b", "side"]);
    std::fs::write(repo.join(name), "side\n").unwrap();
    git(repo, &["commit", "-qam", "Side"]);
    git(repo, &["checkout", "-q", "main"]);
    std::fs::write(repo.join(name), "main\n").unwrap();
    git(repo, &["commit", "-qam", "Main"]);
    let merge = super::test_git::fixture_git(repo)
        .args(["merge", "-q", "side"])
        .output()
        .unwrap();
    assert!(!merge.status.success());
    let changes = local_changes::read(&fixture.store, "GT", worktree(repo)).unwrap();
    assert!(paths(&changes.staged).contains(&name), "{:?}", paths(&changes.staged));
    assert!(
        paths(&changes.unstaged).contains(&name),
        "{:?}",
        paths(&changes.unstaged)
    );
}

#[test]
fn untracked_files_past_the_total_limit_are_named_without_being_read() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    for n in 0..4 {
        std::fs::write(repo.join(format!("gen{n}.txt")), "line\n".repeat(150_000)).unwrap();
    }
    // An unreadable file past the limit would otherwise report "Cannot show".
    let last = repo.join("gen9.txt");
    std::fs::write(&last, "secret\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&last, std::fs::Permissions::from_mode(0o000)).unwrap();
    let changes = local_changes::read(&fixture.store, "GT", worktree(repo)).unwrap();
    std::fs::set_permissions(&last, std::fs::Permissions::from_mode(0o644)).unwrap();
    let patch = file_patch(&changes.unstaged, "gen9.txt");
    assert!(
        patch.contains("too large to show") && !patch.contains("Cannot show"),
        "{patch}"
    );
}

#[test]
fn a_huge_staged_deletion_is_read_only_up_to_the_limit_and_names_the_rest() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    for n in 0..60 {
        std::fs::write(repo.join(format!("v{n:02}.js")), "x();\n".repeat(20_000)).unwrap();
    }
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "Vendor"]);
    git(repo, &["rm", "-rq", "--cached", "."]);
    let changes = local_changes::read(&fixture.store, "GT", worktree(repo)).unwrap();
    assert_eq!(changes.staged.len(), 61, "{:?}", paths(&changes.staged));
    let total: usize = changes.staged.iter().map(|f| f.patch.len()).sum();
    assert!(total < 3 * 1024 * 1024, "{total}");
    let last = file_patch(&changes.staged, "v59.js");
    assert!(
        last.starts_with("diff --git a/v59.js b/v59.js\n") && last.contains("too large to show"),
        "{last}"
    );
}

#[test]
fn bounded_git_output_stops_reading_at_the_limit() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    std::fs::write(repo.join("big.txt"), "line\n".repeat(400_000)).unwrap();
    git(repo, &["add", "."]);
    let (text, complete) = super::git::read_display_limited(repo, &["diff", "--cached"], 64 * 1024).unwrap();
    assert!(!complete);
    assert!(text.len() <= 64 * 1024 + 4096, "{}", text.len());
    let (small, complete) = super::git::read_display_limited(repo, &["rev-parse", "HEAD"], 64 * 1024).unwrap();
    assert!(complete && small.trim().len() == 40);
}

#[test]
fn many_line_ending_warnings_on_stderr_do_not_hang_local_changes() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    for n in 0..1000 {
        std::fs::write(repo.join(format!("f{n:04}.txt")), "a\n").unwrap();
    }
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "Many"]);
    git(repo, &["config", "core.autocrlf", "true"]);
    for n in 0..1000 {
        std::fs::write(repo.join(format!("f{n:04}.txt")), "b\n").unwrap();
    }
    let (store, path) = (fixture.store, worktree(repo).to_owned());
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(local_changes::read(&store, "GT", &path).map(|c| c.unstaged.len()));
    });
    let read = receive
        .recv_timeout(std::time::Duration::from_secs(60))
        .expect("Local changes hung");
    assert_eq!(read.unwrap(), 1000);
}

#[test]
fn a_failed_reread_after_a_completed_write_says_the_write_happened() {
    let dir = tempfile::tempdir().unwrap();
    let error = local_changes::reread_after(dir.path(), None, "Committed abc1234").unwrap_err();
    assert!(matches!(error, BrowseError::Unavailable(_)), "{error:?}");
    assert!(
        error
            .to_string()
            .starts_with("Committed abc1234, but Local changes could not be reread"),
        "{error}"
    );
}

#[test]
fn an_untracked_latin1_text_file_shows_its_text_like_git() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    std::fs::write(repo.join("app.properties"), b"name=caf\xe9\n").unwrap();
    let changes = local_changes::read(&fixture.store, "GT", worktree(repo)).unwrap();
    let patch = file_patch(&changes.unstaged, "app.properties");
    assert!(
        patch.contains("+name=caf") && !patch.contains("Binary files"),
        "{patch}"
    );
}

#[test]
fn a_file_named_only_past_the_total_limit_shows_its_note_once() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    for n in 0..40 {
        std::fs::write(repo.join(format!("t{n:02}.txt")), "a\n").unwrap();
    }
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "Many"]);
    for n in 0..40 {
        std::fs::write(repo.join(format!("t{n:02}.txt")), "line\n".repeat(20_000)).unwrap();
    }
    // Staged edits spend the total budget; the unstaged list is then cut by Git's read limit too.
    git(repo, &["add", "."]);
    for n in 0..40 {
        std::fs::write(repo.join(format!("t{n:02}.txt")), "other\n".repeat(20_000)).unwrap();
    }
    let changes = local_changes::read(&fixture.store, "GT", worktree(repo)).unwrap();
    let last = file_patch(&changes.unstaged, "t39.txt");
    assert_eq!(last.matches("too large to show").count(), 1, "{last}");
}

#[test]
fn a_blank_context_line_is_kept_when_the_operator_suppresses_blank_empty() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    git(repo, &["config", "diff.suppressBlankEmpty", "true"]);
    std::fs::write(repo.join("notes.txt"), "a\n\nb\n").unwrap();
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "Notes"]);
    std::fs::write(repo.join("notes.txt"), "a\n\nc\n").unwrap();
    let changes = local_changes::read(&fixture.store, "GT", worktree(repo)).unwrap();
    let patch = file_patch(&changes.unstaged, "notes.txt");
    assert!(patch.contains(" a\n \n-b\n+c\n"), "{patch}");
}

#[test]
fn new_files_in_a_new_folder_are_listed_and_staged_one_at_a_time() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    std::fs::create_dir_all(repo.join("src/feature")).unwrap();
    std::fs::write(repo.join("src/feature/a.rs"), "a\n").unwrap();
    std::fs::write(repo.join("src/feature/b.rs"), "b\n").unwrap();
    let changes = local_changes::read(&fixture.store, "GT", worktree(repo)).unwrap();
    assert_eq!(paths(&changes.unstaged), ["src/feature/a.rs", "src/feature/b.rs"]);
    assert!(file_patch(&changes.unstaged, "src/feature/a.rs").contains("+a"));
    let staged = local_changes::stage(&fixture.store, "GT", worktree(repo), &["src/feature/a.rs"]).unwrap();
    assert_eq!(paths(&staged.staged), ["src/feature/a.rs"]);
    assert_eq!(paths(&staged.unstaged), ["src/feature/b.rs"]);
}

#[test]
fn staging_and_unstaging_several_paths_in_one_write_matches_staging_each_whole_file() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    std::fs::write(repo.join("tides.md"), "high at noon\n").unwrap();
    git(repo, &["add", "tides.md"]);
    git(repo, &["commit", "-q", "-m", "tides"]);
    std::fs::remove_file(repo.join("tides.md")).unwrap();
    let files = ["notes.md", "sensor.conf", "tides.md"];
    let disk = || files.map(|f| std::fs::read(repo.join(f)).ok());
    let index = || git(repo, &["ls-files", "-s"]);
    let on_disk = disk();

    let together = local_changes::stage(&fixture.store, "GT", worktree(repo), &files).unwrap();
    assert_eq!(paths(&together.staged), files);
    assert!(together.unstaged.is_empty());
    let staged_together = index();
    let unstaged = local_changes::unstage(&fixture.store, "GT", worktree(repo), &files).unwrap();
    assert!(unstaged.staged.is_empty());
    assert_eq!(paths(&unstaged.unstaged), files);
    for file in files {
        local_changes::stage(&fixture.store, "GT", worktree(repo), &[file]).unwrap();
    }
    assert_eq!(index(), staged_together);
    assert_eq!(disk(), on_disk);
}

#[test]
fn file_paths_for_reveal_and_open_stay_inside_the_selected_worktree() {
    let fixture = staged_fix_fixture();
    let repo = worktree(&fixture.repo);
    let inside = local_changes::file_path(&fixture.store, "GT", repo, "notes.md").unwrap();
    assert_eq!(inside, fixture.repo.join("notes.md"));
    for escape in ["../secret", "/etc/hosts", "a/../../b", ""] {
        let refused = local_changes::file_path(&fixture.store, "GT", repo, escape).unwrap_err();
        assert!(matches!(refused, BrowseError::Refused(_)), "{escape}");
    }
}

#[test]
fn amend_with_nothing_staged_changes_only_the_message_and_keeps_unstaged_and_untracked_work() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    git(repo, &["reset", "-q"]);
    let tree = git(repo, &["rev-parse", "HEAD^{tree}"]);
    let changes = local_changes::read(&fixture.store, "GT", worktree(repo)).unwrap();
    let head = changes.head.unwrap();
    assert_eq!(head.message, "Sample once a minute");
    assert!(!head.published, "main has no upstream yet");

    let amended = amend_shown(&fixture.store, "GT", worktree(repo), "Sample every minute").unwrap();
    assert_eq!(amended.branch.as_deref(), Some("main"));
    assert_eq!(amended.commit, git(repo, &["rev-parse", "HEAD"]).trim());
    assert_ne!(amended.commit, fixture.commits["main"]);
    assert_eq!(git(repo, &["rev-parse", "HEAD^{tree}"]), tree);
    assert_eq!(git(repo, &["rev-parse", "HEAD^"]).trim(), fixture.commits["shared"]);
    assert_eq!(git(repo, &["log", "-1", "--format=%B"]).trim(), "Sample every minute");
    assert_eq!(amended.changes.head.unwrap().message, "Sample every minute");
    assert_eq!(
        git(repo, &["status", "--porcelain=v1", "--untracked-files=all"]),
        " M sensor.conf\n?? notes.md\n"
    );
}

#[test]
fn amend_replaces_head_with_exactly_the_index_and_reports_a_published_head() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    git(repo, &["push", "-q", "-u", "origin", "main"]);
    let changes = local_changes::read(&fixture.store, "GT", worktree(repo)).unwrap();
    assert!(changes.head.unwrap().published, "HEAD is on its upstream");

    let amended = amend_shown(&fixture.store, "GT", worktree(repo), "Sample every 45 seconds").unwrap();
    assert_eq!(git(repo, &["rev-parse", "HEAD^"]).trim(), fixture.commits["shared"]);
    assert_eq!(git(repo, &["show", "HEAD:sensor.conf"]), "[sensor]\ninterval = 45\n");
    assert_eq!(
        git(repo, &["diff", "--cached", "--name-only"]),
        "",
        "index differs from the commit"
    );
    assert_eq!(
        std::fs::read_to_string(repo.join("sensor.conf")).unwrap(),
        "[sensor]\ninterval = 45\ndebug = true\n"
    );
    assert!(
        !amended.changes.head.unwrap().published,
        "amended HEAD left its upstream"
    );
    let empty = amend_shown(&fixture.store, "GT", worktree(repo), " ").unwrap_err();
    assert!(empty.to_string().contains("Enter a commit message"), "{empty}");
}

#[test]
fn commit_and_amend_refuse_a_branch_or_commit_that_was_not_shown_and_change_nothing() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    let shown = fixture.commits["main"].as_str();
    let state = || git(repo, &["rev-parse", "HEAD"]) + &git(repo, &["status", "--porcelain=v1", "--branch"]);
    let refuse = |branch: Option<&str>, commit: Option<&str>, reason: &str| {
        let before = state();
        for write in [local_changes::commit as Write, local_changes::amend] {
            let error = write(&fixture.store, "GT", worktree(repo), branch, commit, "Mine").unwrap_err();
            assert!(matches!(error, BrowseError::Refused(_)), "{error:?}");
            assert!(error.to_string().contains(reason), "{error}");
        }
        assert_eq!(state(), before);
    };
    // Shown before its first commit, which was made in the meantime.
    refuse(Some("main"), None, "latest commit");
    refuse(None, Some(shown), "is now on main");

    git(repo, &["switch", "-q", "-c", "agent"]);
    refuse(Some("main"), Some(shown), "is now on agent");
    git(repo, &["switch", "-q", "main"]);

    git(repo, &["commit", "-q", "--allow-empty", "-m", "Agent work", "--only"]);
    refuse(Some("main"), Some(shown), "latest commit");
    git(repo, &["switch", "-q", "--detach"]);
    refuse(Some("main"), Some(shown), "a detached HEAD");
    refuse(None, Some(shown), "latest commit");

    // Reading again is enough to go on.
    commit_shown(&fixture.store, "GT", worktree(repo), "Mine").unwrap();
    assert_eq!(git(repo, &["log", "-2", "--format=%s"]), "Mine\nAgent work\n");
}

#[test]
fn a_worktree_without_commits_has_no_head_to_amend() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    git(repo, &["checkout", "-q", "--orphan", "fresh"]);
    let changes = local_changes::read(&fixture.store, "GT", worktree(repo)).unwrap();
    assert!(changes.head.is_none());
    let refused = amend_shown(&fixture.store, "GT", worktree(repo), "First").unwrap_err();
    assert!(matches!(refused, BrowseError::Refused(_)), "{refused:?}");
}

#[test]
fn discarding_returns_tracked_files_to_the_index_deletes_untracked_files_and_leaves_the_rest() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    std::fs::write(repo.join("keep.md"), "keep me\n").unwrap();
    let index_before = git(repo, &["ls-files", "-s"]);
    let head_before = git(repo, &["rev-parse", "HEAD"]);

    let changes = local_changes::discard(&fixture.store, "GT", worktree(repo), &["sensor.conf", "notes.md"]).unwrap();
    assert_eq!(
        // The operator's own core.autocrlf may convert line endings on checkout.
        std::fs::read_to_string(repo.join("sensor.conf"))
            .unwrap()
            .replace("\r\n", "\n"),
        "[sensor]\ninterval = 45\n"
    );
    assert!(!repo.join("notes.md").exists());
    assert_eq!(std::fs::read_to_string(repo.join("keep.md")).unwrap(), "keep me\n");
    assert_eq!(paths(&changes.staged), ["sensor.conf"]);
    assert_eq!(paths(&changes.unstaged), ["keep.md"]);
    assert_eq!(git(repo, &["ls-files", "-s"]), index_before);
    assert_eq!(git(repo, &["rev-parse", "HEAD"]), head_before);
    let none: [&str; 0] = [];
    let refused = local_changes::discard(&fixture.store, "GT", worktree(repo), &none).unwrap_err();
    assert!(matches!(refused, BrowseError::Refused(_)), "{refused:?}");
}

fn refusal(fixture: &Fixture, files: &[&str]) -> String {
    match local_changes::discard(&fixture.store, "GT", worktree(&fixture.repo), files).unwrap_err() {
        BrowseError::Refused(message) => message,
        other => panic!("{other:?}"),
    }
}

#[test]
fn discarding_a_tracked_link_or_file_that_became_a_folder_is_refused_and_names_every_file_inside() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    std::os::unix::fs::symlink("sensor.conf", repo.join("link")).unwrap();
    std::fs::write(repo.join("plain"), "tracked\n").unwrap();
    std::fs::write(repo.join(".gitignore"), "*.secret\n").unwrap();
    git(repo, &["add", "link", "plain", ".gitignore"]);
    git(repo, &["commit", "-q", "-m", "Track a link and a file"]);
    std::fs::write(repo.join("sensor.conf"), "edited\n").unwrap();
    for name in ["link", "plain"] {
        std::fs::remove_file(repo.join(name)).unwrap();
        std::fs::create_dir_all(repo.join(name).join("deep")).unwrap();
        std::fs::write(repo.join(name).join("shown.md"), "shown\n").unwrap();
        std::fs::write(repo.join(name).join("deep/key.secret"), "ignored\n").unwrap();

        let message = refusal(&fixture, &["sensor.conf", "notes.md", name]);
        assert!(message.contains(&format!("{name}/shown.md")), "{message}");
        assert!(message.contains(&format!("{name}/deep/key.secret")), "{message}");
        let read = |file: &str| std::fs::read_to_string(repo.join(file)).unwrap();
        assert_eq!(read(&format!("{name}/shown.md")), "shown\n");
        assert_eq!(read(&format!("{name}/deep/key.secret")), "ignored\n");
        assert_eq!(read("sensor.conf"), "edited\n");
        assert_eq!(read("notes.md"), "remember the tide tables\n");
    }
}

#[test]
fn discarding_a_tracked_file_that_became_a_folder_works_once_every_file_inside_is_selected_too() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    std::fs::remove_file(repo.join("sensor.conf")).unwrap();
    std::fs::create_dir(repo.join("sensor.conf")).unwrap();
    std::fs::write(repo.join("sensor.conf/shown.md"), "shown\n").unwrap();
    std::fs::write(repo.join("sensor.conf/other.md"), "other\n").unwrap();
    let discard = |files: &[&str]| local_changes::discard(&fixture.store, "GT", worktree(repo), files);

    let refused = discard(&["sensor.conf", "sensor.conf/shown.md"])
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("sensor.conf/other.md") && !refused.contains("shown.md"),
        "{refused}"
    );
    assert!(repo.join("sensor.conf/shown.md").exists());

    let changes = discard(&["sensor.conf", "sensor.conf/shown.md", "sensor.conf/other.md"]).unwrap();
    assert!(changes.unstaged.is_empty());
    assert_eq!(
        // The operator's own core.autocrlf may convert line endings on checkout.
        std::fs::read_to_string(repo.join("sensor.conf"))
            .unwrap()
            .replace("\r\n", "\n"),
        "[sensor]\ninterval = 60\n"
    );
}

#[test]
fn discarding_a_tracked_file_whose_parent_folder_became_a_file_or_link_is_refused_and_names_it() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    std::fs::create_dir(repo.join("docs")).unwrap();
    std::fs::write(repo.join("docs/guide.md"), "guide\n").unwrap();
    git(repo, &["add", "docs"]);
    std::fs::rename(repo.join("docs"), repo.join("moved")).unwrap();

    std::os::unix::fs::symlink("moved", repo.join("docs")).unwrap();
    let message = refusal(&fixture, &["notes.md", "docs/guide.md"]);
    assert!(message.contains("untracked files: docs."), "{message}");
    assert_eq!(std::fs::read_link(repo.join("docs")).unwrap(), Path::new("moved"));

    std::fs::remove_file(repo.join("docs")).unwrap();
    std::fs::write(repo.join("docs"), "operator notes\n").unwrap();
    let message = refusal(&fixture, &["notes.md", "docs/guide.md"]);
    assert!(message.contains("untracked files: docs."), "{message}");
    assert_eq!(std::fs::read_to_string(repo.join("docs")).unwrap(), "operator notes\n");
    assert!(repo.join("notes.md").exists());

    // The file in the way can itself be discarded; the tracked file can then be put back.
    local_changes::discard(&fixture.store, "GT", worktree(repo), &["docs"]).unwrap();
    assert!(!repo.join("docs").exists());
    local_changes::discard(&fixture.store, "GT", worktree(repo), &["docs/guide.md"]).unwrap();
    assert!(repo.join("docs/guide.md").is_file());
}

#[test]
fn discarding_changed_deleted_and_untracked_files_takes_unusual_names_literally() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    let tracked = ["a b.txt", "*.txt", "line\nbreak.txt"];
    for name in tracked {
        std::fs::write(repo.join(name), "original\n").unwrap();
    }
    std::fs::write(repo.join("other.txt"), "original\n").unwrap();
    git(repo, &["add", "--all"]);
    std::fs::write(repo.join("a b.txt"), "edited\n").unwrap();
    std::fs::remove_file(repo.join("*.txt")).unwrap();
    std::fs::write(repo.join("line\nbreak.txt"), "edited\n").unwrap();
    std::fs::write(repo.join("other.txt"), "keep this edit\n").unwrap();
    let untracked = ["new file.md", "?.md", "new\nline.md"];
    for name in untracked.iter().chain(&["x.md"]) {
        std::fs::write(repo.join(name), "new\n").unwrap();
    }

    let files = [tracked, untracked].concat();
    let changes = local_changes::discard(&fixture.store, "GT", worktree(repo), &files).unwrap();
    assert_eq!(paths(&changes.unstaged), ["other.txt", "x.md"]);
    for name in tracked {
        let text = std::fs::read_to_string(repo.join(name)).unwrap();
        assert_eq!(text.replace("\r\n", "\n"), "original\n");
    }
}

#[test]
fn discarding_a_submodule_puts_back_a_deleted_folder_and_leaves_an_existing_one_alone() {
    let fixture = staged_fix_fixture();
    let repo = &fixture.repo;
    let head = git(repo, &["rev-parse", "HEAD"]);
    git(
        repo,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{},module", head.trim()),
        ],
    );

    local_changes::discard(&fixture.store, "GT", worktree(repo), &["module"]).unwrap();
    assert!(repo.join("module").is_dir());

    git(repo, &["init", "-q", "module"]);
    std::fs::write(repo.join("module/work.md"), "work\n").unwrap();
    local_changes::discard(&fixture.store, "GT", worktree(repo), &["module"]).unwrap();
    assert_eq!(std::fs::read_to_string(repo.join("module/work.md")).unwrap(), "work\n");
}
