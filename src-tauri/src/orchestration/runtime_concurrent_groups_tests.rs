//! Concurrent work groups (FG-266): groups of different top-level tickets in one project run, pause, integrate,
//! continue and clean up independently.
use super::super::scripted_session::{ScriptedWire, events};
use super::workflow::{Engine, commit, input, play, released, report, step, turn};
use super::*;
use forge_core::{StepRole, WorkflowStep};

fn implement_only() -> Vec<WorkflowStep> {
    vec![step(
        "Implement",
        StepRole::Implementer,
        "Implement the ticket.",
        &[("done", None)],
    )]
}

/// A second labelled top-level ticket in the fixture's project and its launch request.
fn second_root(f: &Engine) -> PrepareLaunch {
    let label = f.store.list_labels("RT").unwrap()[0].id.clone();
    let root = f
        .store
        .create_ticket(CreateTicket {
            request_key: "second-root".into(),
            project_prefix: "RT".into(),
            title: "Second specification".into(),
            stage: Some(Stage::Todo),
            description: Some("Second requirements".into()),
            parent_ref: None,
            label_ids: Some(vec![label]),
        })
        .unwrap();
    let mut request = f.request.clone();
    request.scope.parent_ref = root.ticket.reference;
    request.scope.git.as_mut().unwrap().feature_branch = "feature/second".into();
    request
}

fn launch(f: &Engine, request: PrepareLaunch) -> GroupSnapshot {
    let prepared = f.runtime.prepare_launch(request).unwrap();
    assert!(prepared.problems.is_empty(), "{:?}", prepared.problems);
    f.runtime
        .start(StartGroup {
            preparation_id: prepared.id,
        })
        .unwrap()
}

fn target(id: &str) -> GroupTarget {
    GroupTarget { group_id: id.into() }
}

fn group(f: &Engine, id: &str) -> GroupSnapshot {
    f.runtime.snapshot_for_group(target(id)).unwrap()
}

/// Waits for `predicate` on the group `id`, whichever group is newest.
#[track_caller]
fn until(f: &Engine, id: &str, predicate: impl Fn(&GroupSnapshot) -> bool) -> GroupSnapshot {
    let hints = f.runtime.subscribe();
    loop {
        let snapshot = group(f, id);
        if predicate(&snapshot) {
            return snapshot;
        }
        hints
            .recv_timeout(super::scripted_session::HANG_GUARD)
            .unwrap_or_else(|error| panic!("runtime notification {error:?}; snapshot {snapshot:?}"));
    }
}

fn feature_tip(f: &Engine, id: &str) -> String {
    let feature = group(f, id).feature.unwrap();
    // The feature worktree is disposed at completion; the branch remains.
    git(
        Path::new(&f.request.scope.git.as_ref().unwrap().repository),
        &["rev-parse", &feature.reference],
    )
}

fn finish(f: &Engine, id: &str, agent: &ScriptedWire, file: &str) {
    turn(agent, "", Some(report("done", file)), |w| commit(w, file, "done\n"));
    until(f, id, |s| s.integrated.len() == 1);
    released(agent);
}

#[test]
fn two_groups_in_one_project_both_run_to_completion() {
    let f = Engine::new(implement_only());
    let second = second_root(&f);
    let first_agent = f.agents.wire(Some("RT-2:Implement"));
    let second_agent = f.agents.wire(Some(&format!("{}:Implement", second.scope.parent_ref)));
    let first = f.start();
    let other = launch(&f, second);

    finish(&f, &other.id, &second_agent, "second.txt");
    until(&f, &other.id, |s| s.status == GroupStatus::Completed);
    assert_eq!(
        group(&f, &first.id).status,
        GroupStatus::Running,
        "the first group keeps running"
    );

    finish(&f, &first.id, &first_agent, "first.txt");
    until(&f, &first.id, |s| s.status == GroupStatus::Completed);
    assert_ne!(feature_tip(&f, &first.id), feature_tip(&f, &other.id));
    assert!(f.runtime.live_groups().is_empty() || f.runtime.live_groups().iter().all(|g| g.finishing_cleanup));
}

#[test]
fn pausing_one_group_leaves_the_other_untouched() {
    let f = Engine::new(implement_only());
    let second = second_root(&f);
    let first_agent = f.agents.wire(Some("RT-2:Implement"));
    let second_agent = f.agents.wire(Some(&format!("{}:Implement", second.scope.parent_ref)));
    let first = f.start();
    let other = launch(&f, second);
    for agent in [&first_agent, &second_agent] {
        let (input, text) = input(agent);
        agent.emit(events::ack(&input, Disposition::Started));
        agent.emit(SessionEvent::TurnStarted);
        agent.emit(events::user_input(&text));
    }
    let accepted = |s: &GroupSnapshot| s.assignment.as_ref().is_some_and(|a| a.input == InputState::Accepted);
    until(&f, &first.id, accepted);
    until(&f, &other.id, accepted);
    let assignment = group(&f, &first.id).assignment.unwrap();
    f.runtime
        .pause_assignment(PauseAssignment {
            target: AssignmentTarget {
                group_id: first.id.clone(),
                assignment_id: assignment.id,
            },
            expected_input_revision: assignment.input_revision,
        })
        .unwrap();
    let SessionCommand::InterruptCancellingQueue { request } = first_agent.command() else {
        panic!("pause must interrupt the first group's session")
    };
    first_agent.emit(events::ack(&request, Disposition::Handled));
    first_agent.emit(SessionEvent::TurnEnded {
        aborted: true,
        reason: None,
    });
    let SessionCommand::QueryState { request } = first_agent.command() else {
        panic!("pause must reconcile idle state")
    };
    first_agent.emit(events::idle(&request));
    until(&f, &first.id, |s| {
        s.assignment.as_ref().unwrap().pause == Some(PauseState::Paused)
    });

    assert!(
        second_agent.try_command().is_none(),
        "the other group's agent was not interrupted"
    );
    let untouched = group(&f, &other.id);
    assert_eq!(untouched.status, GroupStatus::Running);
    assert_eq!(untouched.assignment.unwrap().pause, None);
}

#[test]
fn a_merger_at_needs_attention_does_not_hold_up_another_groups_integration() {
    let f = Engine::new(implement_only());
    let sibling_ref = f.add_child("Sibling");
    let second = second_root(&f);
    let first_agent = f.agents.wire(Some("RT-2:Implement"));
    let sibling = f.agents.wire(Some(&format!("{sibling_ref}:Implement")));
    let merger = f.agents.wire(Some(&format!("{sibling_ref}:Merger")));
    let second_agent = f.agents.wire(Some(&format!("{}:Implement", second.scope.parent_ref)));
    let first = f.start();
    let first_input = input(&first_agent);
    let sibling_input = input(&sibling);
    play(&first_agent, first_input, "", Some(report("done", "a")), |w| {
        commit(w, "shared.txt", "from RT-2\n")
    });
    until(&f, &first.id, |s| s.integrated.len() == 1);
    released(&first_agent);
    play(&sibling, sibling_input, "", Some(report("done", "b")), |w| {
        commit(w, "shared.txt", "from sibling\n")
    });
    turn(&merger, "", Some(report("needs_attention", "Which line wins?")), |_| {});
    let stuck = until(&f, &first.id, |s| s.status == GroupStatus::Attention);
    assert!(stuck.integration_slot.is_some(), "the Merger keeps its group's slot");

    let other = launch(&f, second);
    finish(&f, &other.id, &second_agent, "second.txt");
    until(&f, &other.id, |s| s.status == GroupStatus::Completed);
    assert_eq!(group(&f, &first.id).status, GroupStatus::Attention);
}

#[test]
fn continuing_retained_work_is_refused_while_its_ticket_has_a_live_group() {
    let f = Engine::new(implement_only());
    let second = second_root(&f);
    let first_agent = f.agents.wire(Some("RT-2:Implement"));
    let second_agent = f.agents.wire(Some(&format!("{}:Implement", second.scope.parent_ref)));
    let first = f.start();
    input(&first_agent);
    f.runtime.stop_group(target(&first.id)).unwrap();
    first_agent.exit();
    until(&f, &first.id, |s| {
        s.status == GroupStatus::Stopped && !s.finishing_cleanup
    });

    // Another ticket's live group does not hold up this ticket's continuation.
    let other = launch(&f, second);
    input(&second_agent);
    let plan = f.runtime.inspect_retained_work(target(&first.id)).unwrap();
    assert!(plan.problems.is_empty(), "{plan:?}");

    // Its own continuation makes the ticket live again; a second continuation of the same result is refused.
    let restart_agent = f.agents.wire(Some("RT-2:Implement"));
    let continued = f
        .runtime
        .continue_retained_work(target(&first.id), plan.clone())
        .unwrap();
    input(&restart_agent);
    assert_ne!(continued.id, first.id);
    let refused = f.runtime.inspect_retained_work(target(&first.id)).unwrap();
    assert!(!refused.problems.is_empty(), "{refused:?}");
    assert!(f.runtime.continue_retained_work(target(&first.id), plan).is_err());
    assert_eq!(group(&f, &other.id).status, GroupStatus::Running);
}

#[test]
fn continue_work_follows_the_required_label_through_a_rename_and_a_change() {
    use super::super::tests::{rename_required_label, require_label, set_labels};
    let f = Engine::new(implement_only());
    let required = rename_required_label(&f.store, "RT", "Prepared");
    let agent = f.agents.wire(Some("RT-2:Implement"));
    let stopped = f.start();
    input(&agent);
    f.runtime.stop_group(target(&stopped.id)).unwrap();
    agent.exit();
    until(&f, &stopped.id, |s| {
        s.status == GroupStatus::Stopped && !s.finishing_cleanup
    });
    let problems = || f.runtime.inspect_retained_work(target(&stopped.id)).unwrap().problems;
    assert!(problems().is_empty());

    set_labels(&f.store, "RT-1", vec![]);
    assert_eq!(
        problems(),
        ["Parent RT-1 scope, stage or prerequisites changed; confirm stage ownership before dispatch."]
    );
    require_label(&f.store, "RT", None);
    assert!(problems().is_empty());
    require_label(&f.store, "RT", Some(&required));
    assert_eq!(problems().len(), 1);
    set_labels(&f.store, "RT-1", vec![required]);
    assert!(problems().is_empty());
}

#[test]
fn another_groups_pending_cleanup_does_not_block_a_start() {
    let f = Engine::new(implement_only());
    let second = second_root(&f);
    let first_agent = f.agents.wire(Some("RT-2:Implement"));
    let second_agent = f.agents.wire(Some(&format!("{}:Implement", second.scope.parent_ref)));
    let first = f.start();
    input(&first_agent);
    f.runtime.stop_group(target(&first.id)).unwrap();
    // The first group's agent has not exited: its group still occupies its ticket while it cleans up.
    assert_eq!(group(&f, &first.id).status, GroupStatus::Stopping);
    let other = launch(&f, second);
    input(&second_agent);
    assert_eq!(group(&f, &other.id).status, GroupStatus::Running);
    first_agent.exit();
    until(&f, &first.id, |s| s.status == GroupStatus::Stopped);
}

#[test]
fn a_continued_group_keeps_its_base_branch_after_the_operator_switches_branches() {
    let f = Engine::new(implement_only());
    let first_agent = f.agents.wire(Some("RT-2:Implement"));
    let first = f.start();
    input(&first_agent);
    f.runtime.stop_group(target(&first.id)).unwrap();
    first_agent.exit();
    until(&f, &first.id, |s| {
        s.status == GroupStatus::Stopped && !s.finishing_cleanup
    });

    let repo = Path::new(&f.request.scope.git.as_ref().unwrap().repository);
    git(repo, &["checkout", "-qb", "elsewhere"]);
    let plan = f.runtime.inspect_retained_work(target(&first.id)).unwrap();
    let restart_agent = f.agents.wire(Some("RT-2:Implement"));
    let continued = f.runtime.continue_retained_work(target(&first.id), plan).unwrap();
    input(&restart_agent);
    let base = group(&f, &continued.id).scope.starting_point.unwrap().base_branch;
    assert_eq!(base.as_deref(), Some("main"));
}
