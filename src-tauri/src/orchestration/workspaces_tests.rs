use super::git::{self, GitSelection};
use super::test_git::git_trimmed as git;
use super::workspaces;
use std::{path::Path, process::Command};
use tempfile::TempDir;

fn fixture() -> (TempDir, GitSelection) {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("original");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.email", "test@example.com"]);
    git(&repo, &["config", "user.name", "Test"]);
    std::fs::write(repo.join("tracked"), "baseline").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-m", "baseline"]);
    (
        dir,
        GitSelection {
            repository: repo.to_str().unwrap().into(),
            starting_ref: "HEAD".into(),
            feature_branch: "feature/FG-56".into(),
        },
    )
}

#[test]
fn workspaces_use_exact_commits_and_preserve_dirty_original() {
    let (dir, selection) = fixture();
    let original = Path::new(&selection.repository);
    let start = git::prepare(&selection).unwrap();
    std::fs::write(original.join("tracked"), "dirty").unwrap();
    std::fs::write(original.join("untracked"), "keep").unwrap();
    let status = git(original, &["status", "--porcelain=v1"]);
    let repository = workspaces::revalidate(&selection, &start, None).unwrap();
    let feature = repository.create_feature(&dir.path().join("feature")).unwrap();
    assert_eq!(feature.commit, start.commit);
    assert_eq!(git(&feature.path, &["rev-parse", "HEAD"]), start.commit);
    assert_eq!(
        std::fs::read_to_string(feature.path.join("tracked")).unwrap(),
        "baseline"
    );
    std::fs::write(feature.path.join("integrated"), "feature tip").unwrap();
    git(&feature.path, &["add", "."]);
    git(&feature.path, &["commit", "-m", "advance feature"]);
    let tip = git(&feature.path, &["rev-parse", "HEAD"]);
    assert!(
        repository.current_feature(&feature).is_err(),
        "unexpected clean tip cannot become dispatch authority"
    );
    let mut recorded = feature.clone();
    recorded.commit = tip.clone();
    let current = repository.current_feature(&recorded).unwrap();
    assert_eq!(current.commit, tip);
    assert_ne!(current.commit, start.commit);
    let child = repository
        .create_child(&current, &current.commit, "child/FG-57", &dir.path().join("child"))
        .unwrap();
    assert_ne!(feature.reference, child.reference);
    assert_ne!(feature.path, child.path);
    assert_eq!(git(&child.path, &["rev-parse", "HEAD"]), tip);
    assert_eq!(git(original, &["rev-parse", "refs/heads/child/FG-57"]), tip);
    assert_eq!(
        std::fs::read_to_string(child.path.join("integrated")).unwrap(),
        "feature tip"
    );
    std::fs::write(feature.path.join("uncommitted"), "unexpected change").unwrap();
    assert!(
        repository.current_feature(&feature).is_err(),
        "dispatch must verify the managed feature worktree, not just resolve its ref"
    );
    assert_eq!(git(original, &["symbolic-ref", "HEAD"]), "refs/heads/main");
    assert_eq!(git(original, &["status", "--porcelain=v1"]), status);
    assert_eq!(std::fs::read_to_string(original.join("tracked")).unwrap(), "dirty");
    assert_eq!(std::fs::read_to_string(original.join("untracked")).unwrap(), "keep");
    assert_eq!(git(original, &["rev-parse", "HEAD"]), start.commit);
    assert_eq!(
        git(original, &["worktree", "list", "--porcelain"])
            .matches("worktree ")
            .count(),
        3
    );
}

#[test]
fn workspaces_reject_stale_start_and_invalid_or_occupied_targets() {
    let (dir, selection) = fixture();
    let repo = Path::new(&selection.repository);
    let start = git::prepare(&selection).unwrap();
    let repository = workspaces::revalidate(&selection, &start, None).unwrap();
    git(repo, &["commit", "--allow-empty", "-m", "advance"]);
    assert!(workspaces::revalidate(&selection, &start, None).is_err());
    let path = dir.path().join("feature");
    assert!(repository.create_feature(&path).unwrap_err().effect_free);
    assert!(!path.exists());
    let start = git::prepare(&selection).unwrap();
    let repository = workspaces::revalidate(&selection, &start, None).unwrap();
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("keep"), "existing").unwrap();
    assert!(repository.create_feature(&path).is_err());
    assert_eq!(std::fs::read_to_string(path.join("keep")).unwrap(), "existing");
    let feature = repository.create_feature(&dir.path().join("fresh")).unwrap();
    assert!(repository.create_feature(&dir.path().join("duplicate")).is_err());
    for branch in [
        "",
        "HEAD",
        "-flag",
        "bad name",
        "../escape",
        "x.lock",
        "feature//nested",
        "feature/FG-56",
    ] {
        assert!(
            repository
                .create_child(&feature, &start.commit, branch, &dir.path().join("child"))
                .is_err(),
            "{branch}"
        );
    }
    for tip in ["HEAD", "--all", "123", "0000000000000000000000000000000000000000"] {
        assert!(
            repository
                .create_child(&feature, tip, "child/new", &dir.path().join("child"))
                .is_err(),
            "{tip}"
        );
    }
    git(&feature.path, &["commit", "--allow-empty", "-m", "advance feature"]);
    assert!(
        repository
            .create_child(&feature, &start.commit, "child/new", &dir.path().join("child"))
            .is_err()
    );
    let tip = git(&feature.path, &["rev-parse", "HEAD"]);
    std::fs::write(feature.path.join("untracked"), "do not copy").unwrap();
    assert!(
        repository
            .create_child(&feature, &tip, "child/new", &dir.path().join("child"))
            .is_err()
    );
    assert!(!dir.path().join("child").exists());
    assert_eq!(
        git(repo, &["for-each-ref", "--format=%(refname)", "refs/heads/child/"]),
        ""
    );
}

/// A tip whose checkout fails after `worktree add -b` created the branch; the smudge filter runs `filter`.
fn failing_checkout(filter: &str) -> (TempDir, GitSelection, String) {
    let (dir, selection) = fixture();
    let repo = Path::new(&selection.repository);
    let baseline = git(repo, &["rev-parse", "HEAD"]);
    std::fs::write(repo.join(".gitattributes"), "tracked filter=fail\n").unwrap();
    git(repo, &["add", ".gitattributes"]);
    git(repo, &["commit", "-m", "checkout filter"]);
    git(repo, &["config", "filter.fail.smudge", filter]);
    git(repo, &["config", "filter.fail.required", "true"]);
    (dir, selection, baseline)
}

#[test]
fn a_failed_checkout_removes_its_new_branch_and_reserved_path_and_is_effect_free() {
    let (dir, selection, _) = failing_checkout("false");
    let repo = Path::new(&selection.repository);
    let start = git::prepare(&selection).unwrap();
    let repository = workspaces::revalidate(&selection, &start, None).unwrap();
    let path = dir.path().join("partial");
    let failure = repository.create_feature(&path).unwrap_err();
    assert!(failure.effect_free, "{failure:?}");
    assert!(
        failure.message.contains("setup failed") && failure.message.contains("smudge"),
        "{failure:?}"
    );
    assert_eq!(failure.reference, "refs/heads/feature/FG-56");
    assert_eq!(failure.observed.reference.unwrap(), None);
    assert!(!path.exists());
    assert!(!git(repo, &["worktree", "list", "--porcelain"]).contains("partial"));
    assert_eq!(std::fs::read_to_string(repo.join("tracked")).unwrap(), "baseline");
    assert_eq!(git(repo, &["symbolic-ref", "HEAD"]), "refs/heads/main");
}

#[test]
fn a_failed_checkout_rollback_skips_the_operators_ref_hooks() {
    let (dir, selection, _) = failing_checkout("false");
    let repo = Path::new(&selection.repository);
    let hooks = dir.path().join("hooks");
    std::fs::create_dir(&hooks).unwrap();
    let hook = hooks.join("reference-transaction");
    // Rejects any branch deletion, so the rollback only succeeds when hooks are bypassed.
    std::fs::write(
        &hook,
        "#!/bin/sh\ngrep -q ' 0000000000000000000000000000000000000000 ' && exit 1\nexit 0\n",
    )
    .unwrap();
    std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    git(repo, &["config", "core.hooksPath", hooks.to_str().unwrap()]);
    let start = git::prepare(&selection).unwrap();
    let repository = workspaces::revalidate(&selection, &start, None).unwrap();
    let failure = repository.create_feature(&dir.path().join("partial")).unwrap_err();
    assert!(failure.effect_free, "{failure:?}");
}

#[test]
fn a_failed_checkout_whose_branch_moved_deletes_nothing_and_names_the_leftovers() {
    let (dir, selection, baseline) = failing_checkout("");
    let repo = Path::new(&selection.repository);
    git(
        repo,
        &[
            "config",
            "filter.fail.smudge",
            &format!("git update-ref refs/heads/feature/FG-56 {baseline}; false"),
        ],
    );
    let start = git::prepare(&selection).unwrap();
    let repository = workspaces::revalidate(&selection, &start, None).unwrap();
    let path = dir.path().join("partial");
    let failure = repository.create_feature(&path).unwrap_err();
    assert!(!failure.effect_free, "{failure:?}");
    assert!(
        failure.message.contains("branch feature/FG-56") && failure.message.contains(&path.display().to_string()),
        "{failure:?}"
    );
    assert_eq!(failure.observed.reference.unwrap(), Some(baseline.clone()));
    assert_eq!(git(repo, &["rev-parse", "refs/heads/feature/FG-56"]), baseline);
    assert!(repository.create_feature(&path).is_err());
}

#[test]
fn a_ticket_worktree_is_refused_when_the_feature_tip_moves_while_it_is_created() {
    let (dir, selection, baseline) = failing_checkout("cat");
    let repo = Path::new(&selection.repository);
    git(repo, &["config", "filter.fail.clean", "cat"]);
    let start = git::prepare(&selection).unwrap();
    let repository = workspaces::revalidate(&selection, &start, None).unwrap();
    let feature = repository.create_feature(&dir.path().join("feature")).unwrap();
    let smudge = format!("git update-ref refs/heads/feature/FG-56 {baseline}; cat");
    git(repo, &["config", "filter.fail.smudge", &smudge]);
    let path = dir.path().join("child");
    let failure = repository
        .create_child(&feature, &start.commit, "child/FG-57", &path)
        .unwrap_err();
    assert!(!failure.effect_free, "{failure:?}");
    assert!(failure.message.contains("Feature ref changed"), "{failure:?}");
    assert!(path.join("tracked").is_file());
}

#[test]
fn a_checkout_that_fails_before_creating_its_branch_is_effect_free() {
    let (dir, selection) = fixture();
    let repo = Path::new(&selection.repository);
    let start = git::prepare(&selection).unwrap();
    let repository = workspaces::revalidate(&selection, &start, None).unwrap();
    // A read-only refs/heads fails the ref write inside `worktree add`, after Forge's preflight.
    let heads = repo.join(".git/refs/heads");
    let mode = |m| std::fs::set_permissions(&heads, std::os::unix::fs::PermissionsExt::from_mode(m)).unwrap();
    mode(0o555);
    let path = dir.path().join("partial");
    let failure = repository.create_feature(&path).unwrap_err();
    mode(0o755);
    assert!(failure.effect_free, "{failure:?}");
    assert!(failure.message.contains("cannot lock ref"), "{failure:?}");
    assert_eq!(failure.observed.reference.unwrap(), None);
    assert!(!path.exists());
}

#[test]
fn workspaces_neutralize_inherited_git_overrides() {
    const CHILD: &str = "FG56_GIT_ENV_CHILD";
    if std::env::var_os(CHILD).is_some() {
        workspaces_use_exact_commits_and_preserve_dirty_original();
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "orchestration::workspaces_tests::workspaces_neutralize_inherited_git_overrides",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .env("GIT_DIR", dir.path().join("wrong.git"))
        .env("GIT_WORK_TREE", dir.path())
        .env("GIT_INDEX_FILE", dir.path().join("index"))
        .env("GIT_OBJECT_DIRECTORY", dir.path().join("objects"))
        .env("GIT_COMMON_DIR", dir.path().join("common"))
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "core.bare")
        .env("GIT_CONFIG_VALUE_0", "true")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn workspaces_do_not_nest_managed_work_in_operator_checkout() {
    let (_dir, selection) = fixture();
    let repo = Path::new(&selection.repository);
    let start = git::prepare(&selection).unwrap();
    let repository = workspaces::revalidate(&selection, &start, None).unwrap();
    let before = git(repo, &["status", "--porcelain=v1"]);
    assert!(repository.create_feature(&repo.join("managed")).is_err());
    assert!(!repo.join("managed").exists());
    assert_eq!(git(repo, &["status", "--porcelain=v1"]), before);
    assert_eq!(
        git(repo, &["for-each-ref", "--format=%(refname)", "refs/heads/feature/"]),
        ""
    );
}

#[test]
fn workspaces_revalidate_explicit_repository_and_commit_identity() {
    let (dir, mut selection) = fixture();
    let expected = git::prepare(&selection).unwrap();
    let (_other_dir, other) = fixture();
    selection.repository = other.repository;
    assert!(workspaces::revalidate(&selection, &expected, None).is_err());
    selection.repository = expected.repository.clone();
    let mut invalid = expected.clone();
    invalid.commit = "HEAD".into();
    assert!(workspaces::revalidate(&selection, &invalid, None).is_err());
    selection.starting_ref = "missing".into();
    assert!(workspaces::revalidate(&selection, &expected, None).is_err());
    selection.starting_ref = "HEAD".into();
    let repository = workspaces::revalidate(&selection, &expected, None).unwrap();
    let feature = repository.create_feature(&dir.path().join("feature")).unwrap();
    let blob = git(&feature.path, &["rev-parse", "HEAD:tracked"]);
    assert!(
        repository
            .create_child(&feature, &blob, "child/blob", &dir.path().join("child"))
            .is_err()
    );
    git(&feature.path, &["checkout", "--detach"]);
    assert!(
        repository
            .create_child(&feature, &expected.commit, "child/detached", &dir.path().join("child"))
            .is_err()
    );
    assert!(!dir.path().join("child").exists());
}

#[cfg(unix)]
#[test]
fn workspaces_do_not_run_operator_checkout_hooks() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, selection) = fixture();
    let hook = Path::new(&selection.repository).join(".git/hooks/post-checkout");
    std::fs::write(&hook, "#!/bin/sh\nprintf unexpected > hook-ran\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let start = git::prepare(&selection).unwrap();
    let repository = workspaces::revalidate(&selection, &start, None).unwrap();
    let feature = repository.create_feature(&dir.path().join("feature")).unwrap();
    assert!(!feature.path.join("hook-ran").exists());
    assert!(!Path::new(&selection.repository).join("hook-ran").exists());
}

#[test]
fn workspaces_report_unknown_git_observations_after_repository_replacement() {
    let (dir, selection) = fixture();
    let original = Path::new(&selection.repository);
    let start = git::prepare(&selection).unwrap();
    std::fs::write(original.join("tracked"), "dirty original").unwrap();
    std::fs::write(original.join("untracked"), "keep original").unwrap();
    let repository = workspaces::revalidate(&selection, &start, None).unwrap();
    let feature = repository.create_feature(&dir.path().join("feature")).unwrap();
    let refs = git(original, &["show-ref"]);
    let worktree_link = std::fs::read(feature.path.join(".git")).unwrap();
    let moved = dir.path().join("moved-original");
    std::fs::rename(original, &moved).unwrap();
    let (_replacement_dir, replacement) = fixture();
    std::fs::rename(&replacement.repository, original).unwrap();
    let replacement_refs = git(original, &["show-ref"]);
    let replacement_worktrees = git(original, &["worktree", "list", "--porcelain"]);

    let failure = repository.create_feature(&feature.path).unwrap_err();
    assert!(failure.observed.reference.is_err(), "{failure:?}");
    assert!(failure.observed.worktrees.is_err(), "{failure:?}");
    assert!(failure.message.contains("identity changed"), "{failure:?}");
    assert!(failure.observed.path_exists.unwrap());
    assert_eq!(git(&moved, &["show-ref"]), refs);
    assert!(git(&moved, &["worktree", "list", "--porcelain"]).contains(&feature.reference));
    assert_eq!(
        std::fs::read_to_string(moved.join("tracked")).unwrap(),
        "dirty original"
    );
    assert_eq!(
        std::fs::read_to_string(moved.join("untracked")).unwrap(),
        "keep original"
    );
    assert_eq!(
        std::fs::read_to_string(feature.path.join("tracked")).unwrap(),
        "baseline"
    );
    assert_eq!(std::fs::read(feature.path.join(".git")).unwrap(), worktree_link);
    assert_eq!(git(original, &["show-ref"]), replacement_refs);
    assert_eq!(
        git(original, &["worktree", "list", "--porcelain"]),
        replacement_worktrees
    );
}

#[test]
fn workspaces_reject_trailing_whitespace_targets_before_git_effects() {
    let (dir, selection) = fixture();
    let original = Path::new(&selection.repository);
    let start = git::prepare(&selection).unwrap();
    let repository = workspaces::revalidate(&selection, &start, None).unwrap();
    let refs = git(original, &["show-ref"]);
    let worktrees = git(original, &["worktree", "list", "--porcelain"]);
    for name in ["feature ", "feature\t", "feature\n", "feature\r", "feature\u{2003}"] {
        let target = dir.path().join(name);
        let failure = repository.create_feature(&target).unwrap_err();
        assert!(failure.message.contains("trailing whitespace"), "{failure:?}");
        assert!(!target.exists());
        assert_eq!(failure.observed.reference.unwrap(), None);
        assert!(!failure.observed.path_exists.unwrap());
        assert_eq!(failure.observed.worktrees.unwrap(), worktrees);
        assert_eq!(git(original, &["show-ref"]), refs);
        assert_eq!(git(original, &["worktree", "list", "--porcelain"]), worktrees);
    }
}

#[cfg(unix)]
#[test]
fn child_reservation_preserves_an_existing_directory_and_never_removes_a_replacement() {
    use std::os::unix::fs::MetadataExt;
    let (dir, selection) = fixture();
    let start = git::prepare(&selection).unwrap();
    let repository = workspaces::revalidate(&selection, &start, None).unwrap();
    let feature = repository.create_feature(&dir.path().join("feature")).unwrap();
    let occupied = dir.path().join("preexisting-empty");
    std::fs::create_dir(&occupied).unwrap();
    let inode = occupied.metadata().unwrap().ino();
    assert!(
        repository
            .create_child(&feature, &start.commit, "child/new", &occupied)
            .is_err()
    );
    assert_eq!(occupied.metadata().unwrap().ino(), inode);
    assert_eq!(std::fs::read_dir(&occupied).unwrap().count(), 0);
    assert!(git(Path::new(&selection.repository), &["branch", "--list", "child/new"]).is_empty());
    let child = repository
        .create_child(&feature, &start.commit, "child/new", &dir.path().join("child"))
        .unwrap();
    assert_eq!(child.path.metadata().unwrap().mode() & 0o777, 0o700);
    let moved = dir.path().join("original-child");
    std::fs::rename(&child.path, &moved).unwrap();
    std::fs::create_dir(&child.path).unwrap();
    std::fs::write(child.path.join("operator"), "retain").unwrap();
    assert!(repository.dispose(&child, None).is_err());
    assert_eq!(std::fs::read_to_string(child.path.join("operator")).unwrap(), "retain");
    assert!(moved.join("tracked").is_file());
}

#[test]
fn ambiguous_starting_ref_requires_a_full_ref() {
    let (_dir, mut selection) = fixture();
    let repo = Path::new(&selection.repository);
    git(repo, &["tag", "release"]);
    git(repo, &["commit", "--allow-empty", "-m", "advance"]);
    git(repo, &["branch", "release"]);
    selection.starting_ref = "release".into();
    let error = git::prepare(&selection).unwrap_err();
    for full in ["refs/tags/release", "refs/heads/release"] {
        assert!(error.contains(full), "{error}");
        selection.starting_ref = full.into();
        assert_eq!(
            git::prepare(&selection).unwrap().commit,
            git(repo, &["rev-parse", full])
        );
    }
}

#[test]
fn named_source_and_new_branch_can_share_a_name_using_the_full_ref() {
    for (short, full) in [
        ("release", "refs/tags/release"),
        ("origin/topic", "refs/remotes/origin/topic"),
        ("review", "refs/review"),
    ] {
        let (dir, mut selection) = fixture();
        let repo = Path::new(&selection.repository);
        git(repo, &["update-ref", full, "HEAD"]);
        selection.starting_ref = short.into();
        selection.feature_branch = short.into();
        assert!(git::prepare(&selection).unwrap_err().contains(full));
        selection.starting_ref = full.into();
        let start = git::prepare(&selection).unwrap();
        let feature = workspaces::revalidate(&selection, &start, None)
            .unwrap()
            .create_feature(&dir.path().join("feature"))
            .unwrap();
        assert_eq!(feature.commit, git(repo, &["rev-parse", full]));
        assert_eq!(feature.reference, format!("refs/heads/{short}"));
    }
}

#[test]
fn occupied_branch_or_reflog_rejects_before_checkout_reservation() {
    use std::os::unix::fs::MetadataExt;
    for kind in ["branch", "reflog", "lock"] {
        let (dir, selection) = fixture();
        let repo = Path::new(&selection.repository);
        let start = git::prepare(&selection).unwrap();
        let repository = workspaces::revalidate(&selection, &start, None).unwrap();
        let checkout = dir.path().join("checkout");
        let mut occupied = repo
            .join(if kind == "reflog" {
                ".git/logs/refs/heads"
            } else {
                ".git/refs/heads"
            })
            .join(&selection.feature_branch);
        if kind == "lock" {
            occupied = occupied.with_extension("lock");
        }
        std::fs::create_dir_all(occupied.parent().unwrap()).unwrap();
        if kind != "branch" {
            std::fs::write(&occupied, b"operator data\n").unwrap();
        } else {
            std::fs::create_dir(&occupied).unwrap();
        }
        #[cfg(target_os = "macos")]
        assert!(
            Command::new("/usr/bin/xattr")
                .args(["-w", "com.forge.test-note", "retain"])
                .arg(&occupied)
                .status()
                .unwrap()
                .success()
        );
        let original = occupied.metadata().unwrap();
        assert!(repository.create_feature(&checkout).is_err());
        assert!(!checkout.exists());
        assert_eq!(occupied.metadata().unwrap().ino(), original.ino());
        #[cfg(target_os = "macos")]
        assert_eq!(
            Command::new("/usr/bin/xattr")
                .args(["-p", "com.forge.test-note"])
                .arg(&occupied)
                .output()
                .unwrap()
                .stdout,
            b"retain\n"
        );
        if kind != "branch" {
            assert_eq!(std::fs::read(&occupied).unwrap(), b"operator data\n");
        } else {
            assert!(occupied.is_dir());
        }
    }
}

#[test]
fn packed_branch_and_short_source_follow_ref_store_equivalence() {
    let (dir, mut selection) = fixture();
    let repo = std::path::PathBuf::from(&selection.repository);
    let aliases = repo.join(".git/refs/heads/MAIN").is_file();
    git(&repo, &["-c", "core.logAllRefUpdates=false", "branch", "CAFÉ/topic"]);
    git(&repo, &["pack-refs", "--all"]);
    git(&repo, &["tag", "Release"]);
    for (source, branch) in [("HEAD", "café"), ("Release", "release")] {
        selection.starting_ref = source.into();
        selection.feature_branch = branch.into();
        assert_eq!(git::prepare(&selection).is_err(), aliases, "{branch}");
        assert!(!repo.join(".git/refs/heads").join(branch).exists());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}

#[test]
fn prepare_records_the_base_branch_only_for_branch_starting_refs() {
    let (_dir, mut selection) = fixture();
    let repo = Path::new(&selection.repository);
    let commit = git(repo, &["rev-parse", "HEAD"]);
    git(repo, &["update-ref", "refs/remotes/origin/main", &commit]);
    git(repo, &["tag", "light"]);
    git(repo, &["tag", "-a", "annotated", "-m", "a"]);
    let base = |selection: &GitSelection| git::prepare(selection).unwrap().base_branch;
    for starting_ref in [
        "HEAD",
        "main",
        "refs/heads/main",
        "origin/main",
        "refs/remotes/origin/main",
    ] {
        selection.starting_ref = starting_ref.into();
        assert_eq!(base(&selection).as_deref(), Some("main"), "{starting_ref}");
    }
    for starting_ref in ["light", "annotated", commit.as_str()] {
        selection.starting_ref = starting_ref.into();
        assert_eq!(base(&selection), None, "{starting_ref}");
    }
    git(repo, &["checkout", "--detach"]);
    selection.starting_ref = "HEAD".into();
    assert_eq!(base(&selection), None, "detached HEAD");
}

#[test]
fn a_branch_switch_at_the_same_commit_makes_start_stale() {
    let (_dir, selection) = fixture();
    let repo = Path::new(&selection.repository);
    let start = git::prepare(&selection).unwrap();
    git(repo, &["checkout", "-b", "other"]);
    let error = workspaces::revalidate(&selection, &start, None).err().unwrap();
    assert!(error.to_string().contains("Prepare again"), "{error}");
}

fn marked_feature(marker: &str) -> (TempDir, workspaces::Repository, workspaces::Workspace) {
    let (dir, selection) = fixture();
    let start = git::prepare(&selection).unwrap();
    let repository = workspaces::revalidate(&selection, &start, None).unwrap();
    let feature = repository.create_feature(&dir.path().join("feature")).unwrap();
    let path = git(
        &feature.path,
        &["rev-parse", "--path-format=absolute", "--git-path", marker],
    );
    if marker.starts_with("rebase") {
        std::fs::create_dir(&path).unwrap();
    } else {
        std::fs::write(&path, &start.commit).unwrap();
    }
    (dir, repository, feature)
}

#[test]
fn managed_linked_worktree_markers_fail_naming_the_marker() {
    for marker in ["CHERRY_PICK_HEAD", "rebase-merge"] {
        let (_dir, repository, feature) = marked_feature(marker);
        let error = repository.current_feature(&feature).unwrap_err();
        assert!(
            error.contains(&format!("Unfinished Git operation ({marker})")),
            "{error}"
        );
    }
}

#[test]
fn pending_merge_skips_only_merge_head() {
    let (_dir, repository, feature) = marked_feature("MERGE_HEAD");
    repository
        .verify_workspace_state(&feature, &feature.commit, true)
        .unwrap();
    let error = repository
        .verify_workspace_state(&feature, &feature.commit, false)
        .unwrap_err();
    assert!(error.contains("Unfinished Git operation (MERGE_HEAD)"), "{error}");
}

#[test]
fn a_worktree_whose_branch_is_missing_or_moved_is_refused() {
    let (dir, selection) = fixture();
    let original = Path::new(&selection.repository);
    let start = git::prepare(&selection).unwrap();
    let repository = workspaces::revalidate(&selection, &start, None).unwrap();
    let feature = repository.create_feature(&dir.path().join("feature")).unwrap();
    let refused = || {
        let error = repository.current_feature(&feature).unwrap_err();
        assert!(error.contains("identity, tip or clean state changed"), "{error}");
    };
    git(original, &["update-ref", "-d", &feature.reference]);
    refused();
    git(original, &["update-ref", &feature.reference, &start.commit]);
    repository.current_feature(&feature).unwrap();
    git(&feature.path, &["commit", "--allow-empty", "-m", "moved"]);
    refused();
}

#[test]
fn marker_path_count_mismatch_fails_closed() {
    let markers = ["MERGE_HEAD", "CHERRY_PICK_HEAD"];
    assert!(workspaces::marker_paths(&markers, &["/a"]).is_err());
    assert!(workspaces::marker_paths(&markers, &["/a", "/b", "/c"]).is_err());
    assert_eq!(
        workspaces::marker_paths(&markers, &["/a", "/b"]).unwrap(),
        vec![("MERGE_HEAD", "/a"), ("CHERRY_PICK_HEAD", "/b")]
    );
}
