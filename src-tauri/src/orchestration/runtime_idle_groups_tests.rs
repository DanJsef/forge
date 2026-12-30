//! An idle work group stops counting towards its project's limit once the answer window has passed (ADR 0018).
use super::super::scripted_session::{ScriptedWire, events};
use super::super::session_protocol::*;
use super::queue::{
    add, deliver, deliver_from, entry_state, implementer, live, queue_fixture, request, root, save_entry, until,
    waiting,
};
use super::workflow::{Engine, input, play, report};
use super::*;
use forge_core::{StepRole, WorkflowStep};

/// Long enough for the queue to have started a group it should not start.
const SETTLE: Duration = Duration::from_millis(300);

/// A minute of the default window of five lasts `minute`.
pub(super) fn window_fixture(minute: Duration) -> Engine {
    let f = queue_fixture();
    f.runtime.live.lock().unwrap().answer_minute = Some(minute);
    f
}

fn group(f: &Engine, ticket: &str) -> GroupSnapshot {
    let mut groups = f.runtime.current_groups().into_iter();
    groups.rfind(|g| g.scope.parent.ticket.reference == ticket).unwrap()
}

fn idle_since(f: &Engine, ticket: &str) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    let since = group(f, ticket).idle_since?;
    Some(chrono::DateTime::parse_from_rfc3339(&since).unwrap())
}

#[track_caller]
pub(super) fn until_idle(f: &Engine, ticket: &str) -> chrono::DateTime<chrono::FixedOffset> {
    until(f, "the group is idle", || idle_since(f, ticket).is_some());
    idle_since(f, ticket).unwrap()
}

/// The agent takes its next input and asks the operator; returns the worktree's briefing.
#[track_caller]
pub(super) fn ask(agent: &ScriptedWire, briefing: &str) -> String {
    let question = Some(report("needs_attention", "Which name?"));
    play(agent, input(agent), briefing, question, |_| {})
}

/// The agent of a ticket working alone in its group.
fn agent(f: &Engine, ticket: &str) -> (AssignmentTarget, AssignmentSnapshot) {
    let group = group(f, ticket);
    let id = &group.assignments[0].id;
    let target = AssignmentTarget {
        group_id: group.id.clone(),
        assignment_id: id.clone(),
    };
    let inspected = f.runtime.inspect_assignment(InspectAssignment {
        conversation_only: None,
        target: target.clone(),
        offset: Some(0),
        limit: 1,
    });
    (target, inspected.unwrap().assignment)
}

fn message(f: &Engine, ticket: &str) -> SendMessage {
    let (target, assignment) = agent(f, ticket);
    SendMessage {
        target,
        expected_input_revision: assignment.input_revision,
        message: "Call it Queue.".into(),
    }
}

#[test]
fn an_unanswered_group_makes_room_after_its_window_and_resumes_past_the_limit() {
    let f = window_fixture(Duration::from_millis(200));
    let refs = ["One", "Two", "Three"].map(|title| root(&f, "RT", title));
    let agents = refs.each_ref().map(|ticket| implementer(&f, ticket));
    for ticket in &refs {
        add(&f, ticket);
    }
    let briefing = ask(&agents[0], "");
    let idle = until_idle(&f, &refs[0]);
    assert_eq!(live(&f), refs[..1], "it keeps its place within the window");
    assert!(!f.runtime.work_group_queue("RT").unwrap().starts_at_once);

    until(&f, "the next group starts", || live(&f) == refs[..2]);
    let started = chrono::DateTime::parse_from_rfc3339(&group(&f, &refs[1]).started_at).unwrap();
    assert!((started - idle).to_std().unwrap() >= Duration::from_secs(1));
    let second_input = input(&agents[1]);

    let resumed = f.runtime.send_message(message(&f, &refs[0])).unwrap();
    assert_eq!(resumed.idle_since, None);
    let first_input = input(&agents[0]);
    assert_eq!(first_input.1, "Call it Queue.");
    // Two groups work past the limit of 1: one of them ending leaves no room.
    deliver_from(&agents[1], second_input, "two.txt");
    until(&f, "the second group ended", || live(&f) == refs[..1]);
    std::thread::sleep(SETTLE);
    assert_eq!(waiting(&f, "RT"), refs[2..]);
    play(
        &agents[0],
        first_input,
        &briefing,
        Some(report("done", "Named.")),
        |_| {},
    );
    super::workflow::released(&agents[0]);
    until(&f, "the third group starts", || live(&f) == refs[2..]);
    deliver(&agents[2], "three.txt");
}

#[test]
fn an_entry_that_cannot_start_is_tried_again_when_an_answer_window_runs_out() {
    let f = window_fixture(Duration::from_millis(300));
    let (one, two) = (root(&f, "RT", "One"), root(&f, "RT", "Two"));
    let (first_agent, second_agent) = (implementer(&f, &one), implementer(&f, &two));
    f.runtime.set_work_group_limit("RT", 2).unwrap();
    add(&f, &one).unwrap();
    save_entry(&f, &two, "later");
    f.runtime.advance_queues();
    until(&f, "the entry cannot start", || entry_state(&f, &two).1.is_some());
    // Fixing Git is nothing Forge watches.
    git(f.repository(), &["branch", "later"]);

    ask(&first_agent, "");
    until_idle(&f, &one);
    std::thread::sleep(SETTLE);
    assert_eq!(live(&f), [one.as_str()], "no room opens within the window");
    until(&f, "the entry starts", || live(&f) == [one.clone(), two.clone()]);
    input(&second_agent);
}

#[test]
fn a_window_that_runs_out_while_the_queues_cannot_be_read_does_not_keep_waking_the_app() {
    let f = window_fixture(Duration::from_millis(200));
    let one = root(&f, "RT", "One");
    let first_agent = implementer(&f, &one);
    add(&f, &one).unwrap();
    ask(&first_agent, "");
    until_idle(&f, &one);
    std::thread::sleep(SETTLE);
    // A newer Forge upgraded the data file while this one runs.
    let db = rusqlite::Connection::open(f.store.data_dir().unwrap().join("store.sqlite")).unwrap();
    db.pragma_update(None, "user_version", 99).unwrap();
    assert!(f.store.work_group_queue("RT").is_err());

    let hints = f.runtime.subscribe();
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    let mut count = 0;
    while let Ok(()) = hints.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
        count += 1;
    }
    assert_eq!(count, 1, "only the window running out is news");
}

#[test]
fn answering_within_the_window_starts_nothing_and_the_next_question_gets_a_new_one() {
    let f = window_fixture(Duration::from_millis(300));
    let (one, two) = (root(&f, "RT", "One"), root(&f, "RT", "Two"));
    let (first_agent, second_agent) = (implementer(&f, &one), implementer(&f, &two));
    add(&f, &one).unwrap();
    add(&f, &two);
    let briefing = ask(&first_agent, "");
    let first = until_idle(&f, &one);
    std::thread::sleep(SETTLE);
    f.runtime.send_message(message(&f, &one)).unwrap();
    let next = input(&first_agent);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(live(&f), [one.as_str()], "the first window no longer runs");

    play(
        &first_agent,
        next,
        &briefing,
        Some(report("needs_attention", "And?")),
        |_| {},
    );
    let second = until_idle(&f, &one);
    assert!((second - first).to_std().unwrap() > Duration::from_millis(1500));
    std::thread::sleep(SETTLE);
    assert_eq!(live(&f), [one.as_str()], "a new window runs");
    until(&f, "the next group starts", || live(&f) == [one.clone(), two.clone()]);
    input(&second_agent);
}

#[test]
fn a_group_needing_attention_counts_while_another_agent_in_it_works() {
    let f = window_fixture(Duration::ZERO);
    let child = f.add_child("Second child");
    let next = root(&f, "RT", "Next");
    let agents = [implementer(&f, "RT-2"), implementer(&f, &child)];
    let next_agent = implementer(&f, &next);
    let mut first = request(&f, "RT-1");
    first.scope.git.as_mut().unwrap().feature_branch = "feature/parent".into();
    super::queue::add_request(&f, first).unwrap().unwrap();
    add(&f, &next);

    let working = input(&agents[1]);
    ask(&agents[0], "");
    until(&f, "the group needs attention", || {
        group(&f, "RT-1").status == GroupStatus::Attention
    });
    std::thread::sleep(SETTLE);
    assert_eq!(idle_since(&f, "RT-1"), None);
    assert_eq!(waiting(&f, "RT"), [next.as_str()]);

    play(
        &agents[1],
        working,
        "",
        Some(report("needs_attention", "Me too?")),
        |_| {},
    );
    until(&f, "the next group starts", || waiting(&f, "RT").is_empty());
    input(&next_agent);
    assert!(idle_since(&f, "RT-1").is_some());
}

#[test]
fn a_group_counts_while_one_target_asks_and_another_works() {
    let f = window_fixture(Duration::ZERO);
    let mut review = super::workflow_parallel::parallel_review().remove(1);
    review.outcomes.remove(0);
    super::workflow::set_ticket_workflow(&f.store, vec![review]);
    let one = root(&f, "RT", "One");
    let targets = ["Standards", "Spec"].map(|name| f.agents.wire(Some(&format!("{one}:Review · {name}"))));
    add(&f, &one).unwrap();
    let working = input(&targets[0]);
    ask(&targets[1], "");
    until(&f, "the group needs attention", || {
        group(&f, &one).status == GroupStatus::Attention
    });
    std::thread::sleep(SETTLE);
    assert_eq!(idle_since(&f, &one), None);

    let approved = Some(report("approved", "Clean."));
    play(&targets[0], working, "", approved, |_| {});
    until_idle(&f, &one);
}

#[test]
fn a_running_command_counts_and_a_failed_one_waits_for_the_operator_with_its_dependents() {
    let f = window_fixture(Duration::ZERO);
    let slow = f.add_child("Slow");
    let dependent = f.add_child("Dependent");
    super::support::block(&f, "RT-2", &dependent);
    let gate = f.repository().parent().unwrap().join("fail-now");
    let command = format!(
        "[ $FORGE_TICKET = {slow} ] && while [ ! -e '{}' ]; do sleep 0.05; done; exit 3",
        gate.display()
    );
    super::workflow::set_ticket_workflow(&f.store, vec![WorkflowStep::command("Setup", &command, None)]);
    let mut first = request(&f, "RT-1");
    first.scope.git.as_mut().unwrap().feature_branch = "feature/parent".into();
    super::queue::add_request(&f, first).unwrap().unwrap();
    until(&f, "the first command failed", || {
        group(&f, "RT-1").status == GroupStatus::Attention
    });
    std::thread::sleep(SETTLE);
    assert_eq!(idle_since(&f, "RT-1"), None, "a command still runs");
    std::fs::write(&gate, "").unwrap();
    until_idle(&f, "RT-1");
}

#[test]
fn a_paused_group_makes_room_once_the_pause_is_confirmed_and_resumes_past_the_limit() {
    let f = window_fixture(Duration::ZERO);
    let (one, two) = (root(&f, "RT", "One"), root(&f, "RT", "Two"));
    let (first_agent, second_agent) = (implementer(&f, &one), implementer(&f, &two));
    add(&f, &one).unwrap();
    add(&f, &two);
    let (id, text) = input(&first_agent);
    first_agent.emit(events::ack(&id, Disposition::Started));
    first_agent.emit(SessionEvent::TurnStarted);
    first_agent.emit(events::user_input(&text));
    until(&f, "the turn runs", || agent(&f, &one).1.input == InputState::Accepted);
    let (target, assignment) = agent(&f, &one);
    f.runtime
        .pause_assignment(PauseAssignment {
            target,
            expected_input_revision: assignment.input_revision,
        })
        .unwrap();
    let SessionCommand::InterruptCancellingQueue { request } = first_agent.command() else {
        panic!("pause interrupts the turn")
    };
    std::thread::sleep(SETTLE);
    assert_eq!(live(&f), [one.as_str()], "an unconfirmed pause still counts");
    first_agent.emit(events::ack(&request, Disposition::Handled));
    first_agent.emit(SessionEvent::TurnEnded {
        aborted: true,
        reason: None,
    });
    let SessionCommand::QueryState { request } = first_agent.command() else {
        panic!("pause reconciles idle state")
    };
    first_agent.emit(events::idle(&request));
    until(&f, "the next group starts", || live(&f) == [one.clone(), two.clone()]);
    input(&second_agent);
    assert!(idle_since(&f, &one).is_some());

    let resumed = f.runtime.resume_assignment(message(&f, &one)).unwrap();
    assert_eq!(resumed.idle_since, None);
    assert!(matches!(first_agent.command(), SessionCommand::QueryState { .. }));
}

#[test]
fn a_changed_answer_window_applies_to_groups_already_idle() {
    let f = queue_fixture();
    let (one, two) = (root(&f, "RT", "One"), root(&f, "RT", "Two"));
    let (first_agent, second_agent) = (implementer(&f, &one), implementer(&f, &two));
    add(&f, &one).unwrap();
    add(&f, &two);
    ask(&first_agent, "");
    until_idle(&f, &one);
    std::thread::sleep(SETTLE);
    assert_eq!(live(&f), [one.as_str()], "five real minutes have not passed");

    let queue = f.runtime.set_answer_window("RT", 0).unwrap();
    assert_eq!(queue.answer_window_minutes, 0);
    until(&f, "the next group starts", || live(&f) == [one.clone(), two.clone()]);
    input(&second_agent);
}

#[test]
fn a_choice_that_leads_to_another_question_gets_a_new_window() {
    let f = queue_fixture();
    let mut again = super::workflow::step(
        "Implement",
        StepRole::Implementer,
        "Try.",
        &[("done", None), ("again", Some("Implement"))],
    );
    again.max_runs = 1;
    super::workflow::set_ticket_workflow(&f.store, vec![again]);
    let one = root(&f, "RT", "One");
    let first_agent = implementer(&f, &one);
    add(&f, &one).unwrap();
    ask(&first_agent, "");
    let first = until_idle(&f, &one);
    let (target, assignment) = agent(&f, &one);
    let chosen = f.runtime.choose_outcome(ChooseOutcome {
        target,
        expected_input_revision: assignment.input_revision,
        outcome: "again".into(),
        note: None,
    });
    assert_eq!(chosen.unwrap().status, GroupStatus::Attention);
    assert!(idle_since(&f, &one).unwrap() > first);
}
