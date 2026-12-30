//! FG-144 walkthrough 4: operator Git alongside a live desktop-managed assignment.
use super::neutral::NeutralFixture;
use super::*;
use crate::orchestration::{
    local_changes,
    operator_branches::{self, BranchOutcome, CreateBranch},
    repository_browser,
};

fn checkout(path: &Path) -> (String, String, String, String) {
    (
        git(path, &["rev-parse", "HEAD"]),
        git(path, &["symbolic-ref", "HEAD"]),
        git(path, &["ls-files", "--stage"]),
        git(path, &["status", "--porcelain=v1", "--untracked-files=all"]),
    )
}

#[test]
fn operator_commits_elsewhere_and_creates_a_ref_in_the_assignment_worktree_without_disturbing_the_agent() {
    let f = NeutralFixture::new();
    let agent = f.agents.wire(None);
    f.start();
    let SessionCommand::StartTurn { .. } = agent.command() else {
        panic!("assignment must start a turn")
    };
    let active = f.until(|s| {
        s.assignment
            .as_ref()
            .is_some_and(|a| a.input == InputState::Submitted && a.root == RootState::Owned)
    });
    let assignment = active.assignment.clone().unwrap();
    let workspace = assignment.workspace.clone().unwrap();
    let agent_path = std::path::PathBuf::from(&workspace.path);
    std::fs::write(agent_path.join("agent-draft.txt"), "agent work in progress\n").unwrap();
    let agent_before = checkout(&agent_path);

    let view = repository_browser::browse(&f.store, "RT").unwrap();
    let operator = view
        .worktrees
        .iter()
        .find(|w| Path::new(&w.path).canonicalize().unwrap() != agent_path.canonicalize().unwrap())
        .unwrap()
        .path
        .clone();
    let selected = view
        .worktrees
        .iter()
        .find(|w| Path::new(&w.path).canonicalize().unwrap() == agent_path.canonicalize().unwrap())
        .expect("the assignment worktree is selectable")
        .path
        .clone();

    std::fs::write(Path::new(&operator).join("operator.txt"), "operator fix\n").unwrap();
    local_changes::stage(&f.store, "RT", &operator, &["operator.txt"]).unwrap();
    let committed =
        crate::orchestration::local_changes_tests::commit_shown(&f.store, "RT", &operator, "Operator fix").unwrap();
    assert_eq!(
        git(Path::new(&operator), &["show", "--name-only", "--format=", "HEAD"]).trim(),
        "operator.txt"
    );

    let agent_head = git(&agent_path, &["rev-parse", "HEAD"]).trim().to_owned();
    let created = operator_branches::create_branch(
        &f.store,
        "RT",
        CreateBranch {
            name: "operator-mark".into(),
            commit: agent_head.clone(),
            upstream: None,
        },
    )
    .unwrap();
    assert!(matches!(created, BranchOutcome::Created { ref commit, .. } if *commit == agent_head));
    assert_eq!(
        git(&agent_path, &["rev-parse", "refs/heads/operator-mark"]).trim(),
        agent_head
    );
    assert_ne!(committed.commit, agent_head);
    assert_eq!(
        checkout(&agent_path),
        agent_before,
        "agent checkout, index and files unchanged"
    );
    let agent_branch = git(&agent_path, &["symbolic-ref", "--short", "HEAD"]).trim().to_owned();
    assert_eq!(
        local_changes::read(&f.store, "RT", &selected).unwrap().branch,
        Some(agent_branch),
        "selected without switching"
    );

    let after = f.runtime.snapshot().unwrap();
    assert_eq!(after.id, active.id);
    assert_eq!(after.status, active.status);
    let still = after.assignment.unwrap();
    let kept = still.workspace.unwrap();
    assert_eq!(
        (still.id, still.root),
        (assignment.id, RootState::Owned),
        "same assignment keeps managed writer ownership"
    );
    assert_eq!(
        (kept.reference, kept.path, kept.commit),
        (workspace.reference, workspace.path, workspace.commit)
    );
    f.stop(&agent);
}
