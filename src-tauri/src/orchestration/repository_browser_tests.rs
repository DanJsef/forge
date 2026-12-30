use super::branch_operations::{ResetMode, reset_current};
use super::repository_browser::{self, BrowseError};
use super::repository_merge::{MergeIntoCurrent, merge_into_current};
use super::repository_pull::{self, PullMode, PullTarget};
use super::repository_rebase::rebase_current;
use super::test_git::{fixture_git, git};
use super::{local_changes, remote_exchange, stashes};
use forge_core::{CreateProject, ForgeStore, SetProjectRepository};
use std::path::Path;

/// A Forge store whose project GT has `repository` saved, as Project settings would.
pub(super) fn saved_project(dir: &Path, repository: &Path) -> ForgeStore {
    let store = project(dir);
    let revision = store.get_project("GT").unwrap().revision;
    store
        .set_project_repository(SetProjectRepository {
            request_key: "repo".into(),
            prefix: "GT".into(),
            repository: Some(repository.to_str().unwrap().into()),
            expected_revision: revision,
        })
        .unwrap();
    store
}

fn project(dir: &Path) -> ForgeStore {
    let store = ForgeStore::initialize(dir.join("forge.sqlite3")).unwrap();
    store
        .create_project(CreateProject {
            request_key: "p".into(),
            name: "Git".into(),
            prefix: "GT".into(),
        })
        .unwrap();
    store
}

#[test]
fn a_project_without_a_saved_repository_is_directed_to_project_settings() {
    let dir = tempfile::tempdir().unwrap();
    let store = project(dir.path());
    let error = repository_browser::browse(&store, "GT").unwrap_err();
    assert!(matches!(error, BrowseError::NoRepository(_)));
    assert!(error.to_string().contains("Project settings"), "{error}");
}

pub(super) struct Fixture {
    pub _dir: tempfile::TempDir,
    pub store: ForgeStore,
    pub repo: std::path::PathBuf,
    pub buoy: std::path::PathBuf,
    pub commits: std::collections::HashMap<&'static str, String>,
}

pub(super) fn commit(repo: &Path, file: &str, text: &str, message: &str) -> String {
    std::fs::write(repo.join(file), text).unwrap();
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", message]);
    git(repo, &["rev-parse", "HEAD"]).trim().into()
}

/// main is ahead of origin/main, buoy and origin/buoy coincide in a second worktree,
/// and origin/offshore exists only as a last-fetched remote-tracking tip.
pub(super) fn two_worktree_fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (remote, repo, other, buoy) = (
        root.join("origin.git"),
        root.join("tide"),
        root.join("other"),
        root.join("tide-buoy"),
    );
    git(&root, &["init", "-q", "--bare", "-b", "main", remote.to_str().unwrap()]);
    git(&root, &["init", "-q", "-b", "main", repo.to_str().unwrap()]);
    git(&repo, &["config", "user.email", "test@example.com"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["remote", "add", "origin", remote.to_str().unwrap()]);
    let mut commits = std::collections::HashMap::new();
    commits.insert(
        "root",
        commit(&repo, "sensor.conf", "[sensor]\ninterval = 15\n", "Start collecting"),
    );
    commits.insert(
        "shared",
        commit(&repo, "sensor.conf", "[sensor]\ninterval = 30\n", "Set the default"),
    );
    git(&repo, &["push", "-q", "origin", "main"]);
    commits.insert(
        "main",
        commit(
            &repo,
            "sensor.conf",
            "[sensor]\ninterval = 60\n",
            "Sample once a minute",
        ),
    );
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "buoy",
            buoy.to_str().unwrap(),
            &commits["shared"],
        ],
    );
    commits.insert(
        "buoy",
        commit(
            &buoy,
            "sensor.conf",
            "[sensor]\ninterval = 10\n",
            "Sample every ten seconds",
        ),
    );
    git(&buoy, &["push", "-q", "origin", "buoy"]);
    git(
        &root,
        &["clone", "-q", remote.to_str().unwrap(), other.to_str().unwrap()],
    );
    git(&other, &["config", "user.email", "test@example.com"]);
    git(&other, &["config", "user.name", "Test"]);
    git(&other, &["checkout", "-q", "-b", "offshore"]);
    commits.insert(
        "offshore",
        commit(&other, "station", "offshore\n", "Sample beyond the breakwater"),
    );
    git(&other, &["push", "-q", "origin", "offshore"]);
    git(&repo, &["fetch", "-q", "origin"]);
    let store = saved_project(&root, &repo);
    Fixture {
        _dir: dir,
        store,
        repo,
        buoy,
        commits,
    }
}

pub(super) fn checkout_state(path: &Path) -> (String, String, String) {
    (
        git(path, &["rev-parse", "HEAD"]),
        git(path, &["symbolic-ref", "HEAD"]),
        git(path, &["status", "--porcelain=v1", "--untracked-files=all"]),
    )
}

#[test]
fn browsing_shows_local_and_last_fetched_tips_and_both_worktrees_without_moving_them() {
    let fixture = two_worktree_fixture();
    let c = &fixture.commits;
    let before = (checkout_state(&fixture.repo), checkout_state(&fixture.buoy));
    let view = repository_browser::browse(&fixture.store, "GT").unwrap();
    assert_eq!(view.root, fixture.repo.to_str().unwrap());
    let tips = |list: &[repository_browser::BranchTip]| {
        list.iter()
            .map(|t| (t.name.clone(), t.commit.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        tips(&view.local_branches),
        vec![("buoy".into(), c["buoy"].clone()), ("main".into(), c["main"].clone())]
    );
    assert_eq!(
        tips(&view.remote_branches),
        vec![
            ("origin/buoy".into(), c["buoy"].clone()),
            ("origin/main".into(), c["shared"].clone()),
            ("origin/offshore".into(), c["offshore"].clone()),
        ]
    );
    let ids = view
        .commits
        .iter()
        .map(|commit| commit.id.as_str())
        .collect::<std::collections::HashSet<_>>();
    for name in ["root", "shared", "main", "buoy", "offshore"] {
        assert!(ids.contains(c[name].as_str()), "{name} missing from the graph");
    }
    let main = view.commits.iter().find(|commit| commit.id == c["main"]).unwrap();
    assert_eq!(main.parents, vec![c["shared"].clone()]);
    assert_eq!(main.subject, "Sample once a minute");
    let root = view.commits.iter().find(|commit| commit.id == c["root"]).unwrap();
    assert!(root.parents.is_empty());
    let worktrees = view
        .worktrees
        .iter()
        .map(|w| (w.path.clone(), w.branch.clone()))
        .collect::<Vec<_>>();
    assert_eq!(
        worktrees,
        vec![
            (fixture.repo.to_str().unwrap().to_owned(), Some("main".to_owned())),
            (fixture.buoy.to_str().unwrap().to_owned(), Some("buoy".to_owned())),
        ]
    );
    assert_eq!((checkout_state(&fixture.repo), checkout_state(&fixture.buoy)), before);
}

fn git_show_patch(repo: &Path, commit: &str) -> String {
    git(
        repo,
        &[
            "show",
            "--format=",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--full-index",
            commit,
        ],
    )
}

#[test]
fn a_commit_patch_agrees_with_git_against_its_parent_or_the_empty_tree_without_moving_either_worktree() {
    let fixture = two_worktree_fixture();
    let c = &fixture.commits;
    let before = (checkout_state(&fixture.repo), checkout_state(&fixture.buoy));
    for name in ["main", "buoy", "offshore", "shared"] {
        let patch = repository_browser::commit_patch(&fixture.store, "GT", &c[name]).unwrap();
        assert_eq!(patch.to, c[name]);
        assert!(patch.from.is_some(), "{name} has a parent");
        assert_eq!(patch.patch, git_show_patch(&fixture.repo, &c[name]), "{name}");
    }
    assert_eq!(
        repository_browser::commit_patch(&fixture.store, "GT", &c["main"])
            .unwrap()
            .from,
        Some(c["shared"].clone())
    );
    let initial = repository_browser::commit_patch(&fixture.store, "GT", &c["root"]).unwrap();
    assert_eq!(initial.from, None);
    assert_eq!(initial.patch, git_show_patch(&fixture.repo, &c["root"]));
    assert!(initial.patch.contains("+interval = 15"));
    assert!(repository_browser::commit_patch(&fixture.store, "GT", "--output=/tmp/x").is_err());
    assert!(repository_browser::commit_patch(&fixture.store, "GT", &"0".repeat(40)).is_err());
    assert_eq!((checkout_state(&fixture.repo), checkout_state(&fixture.buoy)), before);
}

fn git_direct_diff(repo: &Path, from: &str, to: &str) -> String {
    git(
        repo,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--full-index",
            from,
            to,
        ],
    )
}

#[test]
fn comparing_divergent_tips_agrees_with_git_in_both_directions_without_moving_either_worktree() {
    let fixture = two_worktree_fixture();
    let c = &fixture.commits;
    let before = (checkout_state(&fixture.repo), checkout_state(&fixture.buoy));
    let forward = repository_browser::compare_patch(&fixture.store, "GT", &c["main"], &c["offshore"]).unwrap();
    assert_eq!(forward.from, Some(c["main"].clone()));
    assert_eq!(forward.to, c["offshore"]);
    assert_eq!(
        forward.patch,
        git_direct_diff(&fixture.repo, &c["main"], &c["offshore"])
    );
    // A direct snapshot difference, not a merge-base comparison: main's own change shows.
    assert!(forward.patch.contains("-interval = 60"), "{}", forward.patch);
    assert!(forward.patch.contains("+offshore"), "{}", forward.patch);
    let swapped = repository_browser::compare_patch(&fixture.store, "GT", &c["offshore"], &c["main"]).unwrap();
    assert_eq!(swapped.from, Some(c["offshore"].clone()));
    assert_eq!(swapped.to, c["main"]);
    assert_eq!(
        swapped.patch,
        git_direct_diff(&fixture.repo, &c["offshore"], &c["main"])
    );
    assert!(swapped.patch.contains("+interval = 60"), "{}", swapped.patch);
    assert!(repository_browser::compare_patch(&fixture.store, "GT", "--output=/tmp/x", &c["main"]).is_err());
    assert_eq!((checkout_state(&fixture.repo), checkout_state(&fixture.buoy)), before);
}

/// `count` empty commits on top of HEAD in one `git fast-import` run.
fn many_commits(repo: &Path, count: usize) {
    let head = git(repo, &["rev-parse", "HEAD"]);
    let mut stream = format!("reset refs/heads/main\nfrom {}\n", head.trim());
    for n in 0..count {
        let message = format!("Reading {n}");
        stream += &format!(
            "commit refs/heads/main\ncommitter Test <test@example.com> {} +0000\ndata {}\n{message}\n",
            1_900_000_000 + n,
            message.len()
        );
    }
    let mut child = fixture_git(repo)
        .args(["fast-import", "--quiet"])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    child.stdin.take().unwrap().write_all(stream.as_bytes()).unwrap();
    assert!(child.wait().unwrap().success());
    git(repo, &["reset", "-q", "--hard", "main"]);
}

#[test]
fn the_graph_grows_by_depth_and_reports_whether_more_history_exists() {
    let fixture = two_worktree_fixture();
    many_commits(&fixture.repo, 450);
    let first = repository_browser::browse_to(&fixture.store, "GT", 400).unwrap();
    assert_eq!((first.commits.len(), first.has_more), (400, true));
    let buoy = &fixture.commits["buoy"];
    assert!(
        first.commits.iter().all(|c| &c.id != buoy),
        "no rows for tips outside the window"
    );
    let all = repository_browser::browse_to(&fixture.store, "GT", 10_000).unwrap();
    assert!(!all.has_more);
    assert!(all.commits.len() > 450 && all.commits.len() < 10_000);
    assert_eq!(all.commits[..400], first.commits[..]);
    assert!(all.commits.iter().any(|c| &c.id == buoy));
}

#[test]
fn a_commit_in_the_graph_has_its_topological_position() {
    let fixture = two_worktree_fixture();
    many_commits(&fixture.repo, 450);
    let buoy = &fixture.commits["buoy"];
    let position = repository_browser::commit_position(&fixture.store, "GT", buoy).unwrap();
    let all = repository_browser::browse_to(&fixture.store, "GT", 10_000).unwrap();
    assert_eq!(position, all.commits.iter().position(|c| &c.id == buoy));
    assert!(position.unwrap() >= 400, "beyond the first page");
}

#[test]
fn a_position_lookup_stops_at_its_budget_instead_of_reading_the_whole_history() {
    let fixture = two_worktree_fixture();
    many_commits(&fixture.repo, 450);
    let buoy = &fixture.commits["buoy"];
    let error = repository_browser::commit_position_within(&fixture.store, "GT", buoy, 100).unwrap_err();
    assert!(
        matches!(error, BrowseError::Unavailable(ref m) if m.contains("100")),
        "{error:?}"
    );
    let head = git(&fixture.repo, &["rev-parse", "HEAD"]);
    let found = repository_browser::commit_position_within(&fixture.store, "GT", head.trim(), 100).unwrap();
    assert!(found.is_some_and(|position| position < 100));
}

#[test]
fn a_commit_only_a_tag_points_to_is_not_in_the_graph() {
    let fixture = two_worktree_fixture();
    let tree = git(&fixture.repo, &["rev-parse", "HEAD^{tree}"]);
    let lonely = git(
        &fixture.repo,
        &["commit-tree", tree.trim(), "-p", "HEAD", "-m", "lonely"],
    );
    git(&fixture.repo, &["tag", "lonely", lonely.trim()]);
    assert_eq!(
        repository_browser::commit_position(&fixture.store, "GT", lonely.trim()).unwrap(),
        None
    );
}

#[test]
fn branch_tracking_counts_come_from_git_even_outside_the_graph_window() {
    let fixture = two_worktree_fixture();
    let buoy = &fixture.buoy;
    for n in 0..3 {
        commit(buoy, "upstream", &format!("{n}\n"), &format!("Upstream {n}"));
    }
    git(buoy, &["push", "-q", "origin", "buoy"]);
    git(buoy, &["reset", "-q", "--hard", &fixture.commits["buoy"]]);
    for n in 0..2 {
        commit(buoy, "local", &format!("{n}\n"), &format!("Local {n}"));
    }
    git(&fixture.repo, &["branch", "-q", "-u", "origin/buoy", "buoy"]);
    git(
        &fixture.repo,
        &["branch", "-q", "--track", "stranded", "origin/offshore"],
    );
    git(&fixture.repo, &["update-ref", "-d", "refs/remotes/origin/offshore"]);
    many_commits(&fixture.repo, 450);
    let view = repository_browser::browse(&fixture.store, "GT").unwrap();
    let local = |name: &str| view.local_branches.iter().find(|t| t.name == name).unwrap();
    assert!(
        view.commits.iter().take(400).all(|c| c.id != local("buoy").commit),
        "buoy is outside the window"
    );
    let tracking = local("buoy").upstream.as_ref().unwrap().tracking;
    assert_eq!(tracking, Some(repository_browser::Tracking { ahead: 2, behind: 3 }));
    assert_eq!(
        local("stranded").upstream.as_ref().unwrap().tracking,
        None,
        "upstream is gone"
    );
    assert!(local("main").upstream.is_none());
}

#[test]
fn a_binary_commit_is_named_without_its_contents() {
    let fixture = two_worktree_fixture();
    std::fs::write(fixture.repo.join("blob.bin"), [0u8, 1, 2, 255].repeat(4096)).unwrap();
    let id = commit(&fixture.repo, "x.txt", "x\n", "Add a blob");
    let patch = repository_browser::commit_patch(&fixture.store, "GT", &id)
        .unwrap()
        .patch;
    assert!(
        patch.contains("Binary files") && !patch.contains("GIT binary patch"),
        "{patch}"
    );
}

#[test]
fn a_latin1_subject_and_file_keep_history_readable() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    std::fs::write(repo.join("app.properties"), b"name=caf\xe9\n").unwrap();
    git(repo, &["add", "."]);
    let message = repo.join("msg");
    std::fs::write(&message, b"Caf\xe9 settings\n").unwrap();
    git(
        repo,
        &[
            "-c",
            "i18n.commitEncoding=",
            "commit",
            "-q",
            "-F",
            message.to_str().unwrap(),
        ],
    );
    let id = git(repo, &["rev-parse", "HEAD"]).trim().to_owned();
    let view = repository_browser::browse(&fixture.store, "GT").unwrap();
    assert!(view.commits.iter().any(|c| c.id == id && c.subject.starts_with("Caf")));
    let patch = repository_browser::commit_patch(&fixture.store, "GT", &id)
        .unwrap()
        .patch;
    assert!(patch.contains("+name=caf"), "{patch}");
}

#[test]
fn a_commit_adding_a_huge_vendor_directory_names_the_files_past_the_limit() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    for n in 0..60 {
        std::fs::write(repo.join(format!("v{n:02}.js")), "x();\n".repeat(20_000)).unwrap();
    }
    let id = commit(repo, "v00.js", &"x();\n".repeat(20_000), "Vendor");
    let patch = repository_browser::commit_patch(&fixture.store, "GT", &id)
        .unwrap()
        .patch;
    assert!(patch.len() < 3 * 1024 * 1024, "{}", patch.len());
    assert!(
        patch.contains("diff --git a/v59.js b/v59.js\nDiff too large to show."),
        "{}",
        &patch[patch.len().saturating_sub(300)..]
    );
}

#[test]
fn a_type_change_before_the_limit_does_not_drop_a_later_file_from_the_list() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    std::fs::write(repo.join("a-config.json"), "{}\n").unwrap();
    commit(repo, "a-config.json", "{}\n", "Config");
    std::fs::remove_file(repo.join("a-config.json")).unwrap();
    std::os::unix::fs::symlink("elsewhere.json", repo.join("a-config.json")).unwrap();
    for n in 0..60 {
        std::fs::write(repo.join(format!("v{n:02}.js")), "x();\n".repeat(20_000)).unwrap();
    }
    let id = commit(repo, "v00.js", &"x();\n".repeat(20_000), "Vendor and link");
    let patch = repository_browser::commit_patch(&fixture.store, "GT", &id)
        .unwrap()
        .patch;
    for n in 0..60 {
        assert!(
            patch.contains(&format!("diff --git a/v{n:02}.js b/v{n:02}.js\n")),
            "v{n:02}.js missing"
        );
    }
}

#[test]
fn a_blobless_clone_still_shows_history_diffs() {
    let fixture = two_worktree_fixture();
    let root = fixture.repo.parent().unwrap().to_path_buf();
    let remote = root.join("origin.git");
    git(&remote, &["config", "uploadpack.allowFilter", "true"]);
    let partial = root.join("partial");
    let url = format!("file://{}", remote.display());
    git(
        &root,
        &[
            "clone",
            "-q",
            "--filter=blob:none",
            "--branch",
            "offshore",
            &url,
            partial.to_str().unwrap(),
        ],
    );
    std::fs::create_dir(root.join("p2")).unwrap();
    let store = saved_project(&root.join("p2"), &partial);
    let patch = repository_browser::commit_patch(&store, "GT", &fixture.commits["shared"]).unwrap();
    assert!(patch.patch.contains("+interval = 30"), "{}", patch.patch);
}

#[test]
fn a_blank_context_line_is_kept_when_the_operator_suppresses_blank_empty() {
    let fixture = two_worktree_fixture();
    let repo = &fixture.repo;
    git(repo, &["config", "diff.suppressBlankEmpty", "true"]);
    commit(repo, "notes.txt", "a\n\nb\n", "Notes");
    let id = commit(repo, "notes.txt", "a\n\nc\n", "Edit notes");
    let patch = repository_browser::commit_patch(&fixture.store, "GT", &id)
        .unwrap()
        .patch;
    assert!(patch.contains(" a\n \n-b\n+c\n"), "{patch}");
}

#[test]
fn a_worktree_without_commits_keeps_the_history_of_the_others_and_refuses_what_needs_a_commit() {
    let fixture = two_worktree_fixture();
    let (store, c) = (&fixture.store, &fixture.commits);
    let buoy = fixture.buoy.to_str().unwrap();
    git(&fixture.buoy, &["checkout", "-q", "--orphan", "fresh"]);

    let view = repository_browser::browse(store, "GT").unwrap();
    let ids: Vec<&str> = view.commits.iter().map(|commit| commit.id.as_str()).collect();
    assert!(ids.contains(&c["main"].as_str()) && ids.contains(&c["buoy"].as_str()));
    let fresh = view.worktrees.iter().find(|item| item.path == buoy).unwrap();
    assert_eq!((fresh.branch.as_deref(), &fresh.head), (Some("fresh"), &None));
    assert!(
        repository_browser::commit_position(store, "GT", &c["root"])
            .unwrap()
            .is_some()
    );
    let changes = local_changes::read(store, "GT", buoy).unwrap();
    assert_eq!(changes.staged.len(), 1);

    let onto_main = MergeIntoCurrent {
        worktree: buoy.into(),
        current: "fresh".into(),
        source: "main".into(),
        remote: false,
    };
    let pull = PullTarget {
        worktree: buoy.into(),
        local_branch: "fresh".into(),
        remote: "origin".into(),
        remote_branch: "main".into(),
        mode: PullMode::FastForwardOnly,
    };
    let state = || git(&fixture.buoy, &["status", "--porcelain=v1", "--branch"]);
    let before = state();
    let refusals = [
        reset_current(store, "GT", buoy, Some("fresh"), None, &c["main"], ResetMode::Hard).map(drop),
        merge_into_current(store, "GT", &onto_main).map(drop),
        rebase_current(store, "GT", &onto_main).map(drop),
        repository_pull::pull(store, "GT", &pull).map(drop),
        remote_exchange::push(store, "GT", buoy, "fresh", "origin", "main", None).map(drop),
        remote_exchange::publish(store, "GT", buoy, "fresh", "origin", "fresh").map(drop),
        local_changes::amend(store, "GT", buoy, Some("fresh"), None, "First").map(drop),
        stashes::push(store, "GT", buoy, &[] as &[&str], "").map(drop),
    ];
    for refusal in refusals {
        let error = refusal.unwrap_err();
        assert!(matches!(error, BrowseError::Refused(_)), "{error:?}");
        assert!(error.to_string().contains("has no commits yet"), "{error}");
    }
    assert_eq!(state(), before);
}
