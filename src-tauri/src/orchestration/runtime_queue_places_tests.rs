//! Paused and stopped work groups keep their place in the work group limit (ADR 0020).
use super::super::scripted_session::ScriptedWire;
use super::super::session_protocol::*;
use super::idle_groups::{ask, until_idle, window_fixture};
use super::queue::{
    add, add_request, deliver, implementer, live, queue_fixture, request, root, set_stage, stop, stop_and_dismiss,
    until, waiting,
};
use super::workflow::{Engine, input};
use super::*;

/// Long enough for the queue to have started a group it should not start.
const SETTLE: Duration = Duration::from_millis(300);

fn target(group: &GroupSnapshot) -> GroupTarget {
    GroupTarget {
        group_id: group.id.clone(),
    }
}

#[track_caller]
fn stopped(f: &Engine, group: &GroupSnapshot, agent: &ScriptedWire) {
    stop(f, group);
    agent.exit();
    until(f, "the group ends", || live(f).is_empty());
}

#[test]
fn a_stopped_group_keeps_its_place_until_it_is_dismissed() {
    let f = queue_fixture();
    let (one, two) = (root(&f, "RT", "One"), root(&f, "RT", "Two"));
    let (first_agent, second_agent) = (implementer(&f, &one), implementer(&f, &two));
    let first = add(&f, &one).unwrap();
    input(&first_agent);
    assert!(add(&f, &two).is_none());

    stopped(&f, &first, &first_agent);
    assert!(!f.runtime.work_group_queue("RT").unwrap().starts_at_once);
    std::thread::sleep(SETTLE);
    assert_eq!(waiting(&f, "RT"), [two.as_str()]);

    f.runtime.dismiss_result(target(&first)).unwrap();
    until(&f, "the second group starts", || live(&f) == [two.clone()]);
    input(&second_agent);
}

#[test]
fn a_group_paused_after_its_answer_window_counts_again_and_resumes_past_the_limit_of_a_held_queue() {
    let f = window_fixture(Duration::ZERO);
    let (one, two) = (root(&f, "RT", "One"), root(&f, "RT", "Two"));
    let (first_agent, second_agent) = (implementer(&f, &one), implementer(&f, &two));
    let first = add(&f, &one).unwrap();
    ask(&first_agent, "");
    until_idle(&f, &one);
    until(&f, "its window ran out", || {
        f.runtime.work_group_queue("RT").unwrap().starts_at_once
    });

    f.runtime.pause_group(target(&first)).unwrap();
    assert_eq!(first_agent.command(), SessionCommand::CloseInput);
    first_agent.exit();
    until(&f, "the group is paused", || {
        f.runtime.live_groups()[0].status == GroupStatus::Paused
    });
    assert!(add(&f, &two).is_none());
    std::thread::sleep(SETTLE);
    assert_eq!(waiting(&f, "RT"), [two.as_str()]);

    f.runtime.set_work_group_limit("RT", 2).unwrap();
    until(&f, "the second group starts", || live(&f) == [one.clone(), two.clone()]);
    input(&second_agent);
    f.runtime.set_work_group_limit("RT", 1).unwrap();
    f.runtime.set_work_group_queue_held("RT", true).unwrap();
    let _reopened = implementer(&f, &one);
    let resumed = f.runtime.resume_group(target(&first)).unwrap();
    assert_eq!(resumed.status, GroupStatus::Attention);
}

#[test]
fn a_stopped_groups_ticket_queued_afresh_takes_over_its_place() {
    let f = queue_fixture();
    let [one, two] = ["One", "Two"].map(|t| root(&f, "RT", t));
    let first_agent = implementer(&f, &one);
    let first = add(&f, &one).unwrap();
    input(&first_agent);
    assert!(add(&f, &two).is_none());
    stopped(&f, &first, &first_agent);

    set_stage(&f, &one, Stage::Todo);
    let queue = f.runtime.work_group_queue("RT").unwrap();
    assert!(!queue.starts_at_once);
    assert_eq!(queue.starts_in_place, [one.as_str()]);
    let (again_agent, second_agent) = (implementer(&f, &one), implementer(&f, &two));
    let mut again = request(&f, &one);
    again.scope.git.as_mut().unwrap().feature_branch = "feature/again".into();
    let fresh = add_request(&f, again).unwrap().expect("it starts with a limit of 1");
    assert_ne!(fresh.id, first.id);
    let earlier = f.runtime.retained_results().remove(0);
    assert!(earlier.superseded && earlier.id == first.id);
    assert_eq!(waiting(&f, "RT"), [two.as_str()]);

    deliver(&again_agent, "one.txt");
    until(&f, "the earlier group no longer counts", || live(&f) == [two.clone()]);
    input(&second_agent);
}

#[test]
fn a_waiting_entry_takes_over_its_tickets_stopped_place_ahead_of_one_without_room() {
    let f = queue_fixture();
    let [one, two] = ["One", "Two"].map(|t| root(&f, "RT", t));
    let first_agent = implementer(&f, &one);
    let first = add(&f, &one).unwrap();
    input(&first_agent);
    assert!(add(&f, &two).is_none());
    stopped(&f, &first, &first_agent);
    set_stage(&f, &one, Stage::Todo);

    f.runtime.set_work_group_queue_held("RT", true).unwrap();
    let mut again = request(&f, &one);
    again.scope.git.as_mut().unwrap().feature_branch = "feature/again".into();
    assert!(add_request(&f, again).unwrap().is_none());
    let again_agent = implementer(&f, &one);
    f.runtime.set_work_group_queue_held("RT", false).unwrap();
    until(&f, "the stopped group's ticket starts", || live(&f) == [one.clone()]);
    input(&again_agent);
    std::thread::sleep(SETTLE);
    assert_eq!(waiting(&f, "RT"), [two]);
}

#[test]
fn a_continued_group_takes_over_the_stopped_ones_place() {
    let f = queue_fixture();
    let [one, two] = ["One", "Two"].map(|t| root(&f, "RT", t));
    let first_agent = implementer(&f, &one);
    let first = add(&f, &one).unwrap();
    input(&first_agent);
    assert!(add(&f, &two).is_none());
    stopped(&f, &first, &first_agent);

    let (continued_agent, second_agent) = (implementer(&f, &one), implementer(&f, &two));
    let plan = f.runtime.inspect_retained_work(target(&first)).unwrap();
    let continued = f.runtime.continue_retained_work(target(&first), plan).unwrap();
    assert!(!continued.superseded);
    input(&continued_agent);
    // The continued group took the place over, so ending it leaves room.
    stop_and_dismiss(&f, &continued, &continued_agent);
    until(&f, "the second group starts", || live(&f) == [two.clone()]);
    input(&second_agent);
}
