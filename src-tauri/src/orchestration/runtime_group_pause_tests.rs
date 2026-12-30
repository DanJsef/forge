//! Pausing a whole work group and resuming it (ADR 0020): sessions close without a stop, and Resume reopens each
//! one by its session ID.
use super::super::group_pause::GROUP_RESUMED;
use super::super::scripted_session::{ScriptedWire, events};
use super::super::session_protocol::*;
use super::neutral::NeutralFixture;
use super::workflow::{Engine, commit, implement_and_review, input, play, released, report, turn, worktree};
use super::*;
use forge_core::{StepSession, WorkflowStep};
use std::time::Instant;

/// How a group comes to rest and goes on: paused and resumed, or paused by quitting Forge and resumed once it is open
/// again.
#[derive(Clone, Copy)]
enum Rest {
    Pause,
    Quit,
}

impl Rest {
    fn begin(self, runtime: &Orchestration) {
        match self {
            Self::Pause => {
                let group_id = runtime.snapshot().unwrap().id;
                runtime.pause_group(GroupTarget { group_id }).unwrap();
            }
            Self::Quit => runtime.begin_shutdown(),
        }
    }
    fn end(self, f: &mut NeutralFixture) -> GroupSnapshot {
        if matches!(self, Self::Quit) {
            super::saved_groups::reopen(f);
        }
        let group_id = f.runtime.snapshot().unwrap().id;
        f.runtime.resume_group(GroupTarget { group_id }).unwrap()
    }
}

/// Runs each case as a test of its own for a pause and for a quit.
macro_rules! at_rest {
    ($($case:ident,)*) => {
        mod by_pausing { $(#[test] fn $case() { super::$case(super::Rest::Pause); })* }
        mod by_quitting { $(#[test] fn $case() { super::$case(super::Rest::Quit); })* }
    };
}

at_rest! {
    an_agent_paused_mid_turn_continues_its_conversation_and_the_group_completes,
    a_group_paused_while_it_waits_for_an_answer_waits_for_it_again_after_resume,
    a_kept_implementer_conversation_and_the_step_after_it_both_continue,
    an_agent_still_starting_starts_over_after_resume,
    a_merge_that_conflicts_while_pausing_starts_its_merger_only_after_resume,
    a_group_paused_before_its_first_step_starts_it_only_after_resume_and_can_be_stopped,
    a_running_command_is_ended_with_its_processes_and_runs_again_as_the_same_run,
    parallel_targets_that_reported_keep_their_outcomes_and_only_the_others_continue,
    a_merger_continues_its_conversation_in_the_unfinished_merge_and_keeps_the_slot,
    an_agent_the_operator_had_paused_stays_paused_after_resume_until_it_is_resumed_itself,
    preparation_and_combined_workflows_continue_after_resume_and_integrated_tickets_stay_integrated,
    a_merge_already_begun_finishes_and_is_recorded_before_the_group_counts_as_paused,
}

pub(super) fn target(f: &NeutralFixture) -> GroupTarget {
    GroupTarget {
        group_id: f.runtime.snapshot().unwrap().id,
    }
}

/// The agent receives `sent` and works: it names its session, answers and runs a command.
pub(super) fn work(agent: &ScriptedWire, (input, text): &(String, String), session: &str) {
    agent.emit(events::ack(input, Disposition::Started));
    agent.emit(SessionEvent::SessionIdentity {
        session_id: session.into(),
    });
    agent.emit(SessionEvent::TurnStarted);
    agent.emit(events::user_input(text));
    agent.emit(events::assistant("Working on it."));
    agent.emit(SessionEvent::ToolStarted(events::tool(
        "build",
        "Bash",
        json!({"command": "make"}),
    )));
}

/// The loop interrupts the running turn, then closes the session once the turn ended; the agent exits.
#[track_caller]
pub(super) fn interrupted(agent: &ScriptedWire) {
    let SessionCommand::InterruptCancellingQueue { request } = agent.command() else {
        panic!("a running turn is interrupted")
    };
    agent.emit(events::ack(&request, Disposition::Unsupported));
    agent.emit(SessionEvent::TurnEnded {
        aborted: true,
        reason: Some("aborted_tools".into()),
    });
    assert_eq!(agent.command(), SessionCommand::CloseInput);
    agent.exit();
}

pub(super) fn paused(f: &NeutralFixture) -> GroupSnapshot {
    f.until(|s| s.status == GroupStatus::Paused)
}

fn an_agent_paused_mid_turn_continues_its_conversation_and_the_group_completes(rest: Rest) {
    let mut f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    f.start();
    let briefing = input(&implementer);
    work(&implementer, &briefing, "session-1");
    let tree = worktree(&briefing.1);
    std::fs::write(tree.join("half.txt"), "half").unwrap();
    f.until(|s| s.assignment.as_ref().unwrap().activity == "tool_started");

    rest.begin(&f.runtime);
    assert_eq!(f.runtime.snapshot().unwrap().status, GroupStatus::Pausing);
    interrupted(&implementer);
    let group = paused(&f);
    let run = group.assignment.as_ref().unwrap();
    assert_eq!(run.root, RootState::Exited);
    assert!(
        run.attention.is_empty() && group.attention.is_empty(),
        "{:?}",
        run.attention
    );
    assert!(run.result.is_none() && run.report_history.is_empty());
    assert_eq!(std::fs::read_to_string(tree.join("half.txt")).unwrap(), "half");

    let reopened = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    let resumed = rest.end(&mut f);
    assert_eq!(resumed.status, GroupStatus::Running);
    let told = play(
        &reopened,
        input(&reopened),
        &briefing.1,
        Some(report("done", "Built.")),
        |w| commit(w, "half.txt", "whole"),
    );
    assert_eq!(told, GROUP_RESUMED);
    assert_eq!(f.agents.sessions(), [None, Some("session-1".into())]);
    assert_eq!(
        *reopened.reports.lock().unwrap().last().unwrap(),
        json!({"outcomes": ["done", "needs_attention"]}),
        "the reopened session offers the same report tool"
    );

    turn(&reviewer, "", Some(report("approved", "Fine.")), |_| {});
    released(&reopened);
    released(&reviewer);
    f.disposed();
    assert!(f.feature_has("half.txt"));
}

/// Names the agent's session, which Forge needs to open it again.
pub(super) fn named(agent: &ScriptedWire, session: &str) {
    agent.emit(SessionEvent::SessionIdentity {
        session_id: session.into(),
    });
}

/// The loop closes an idle session without interrupting it; the agent exits.
#[track_caller]
pub(super) fn closed(agent: &ScriptedWire) {
    assert_eq!(agent.command(), SessionCommand::CloseInput);
    agent.exit();
}

pub(super) fn pause(f: &NeutralFixture) {
    f.runtime.pause_group(target(f)).unwrap();
}

fn resume(f: &Engine) -> GroupSnapshot {
    f.runtime.resume_group(target(f)).unwrap()
}

pub(super) fn implement_only() -> Vec<WorkflowStep> {
    let mut steps = implement_and_review();
    steps.truncate(1);
    steps[0].outcomes[0].next = None;
    steps
}

/// The first run, as a target at its current input.
fn run(f: &Engine) -> (AssignmentTarget, u32) {
    let group = f.runtime.snapshot().unwrap();
    let a = group.assignment.unwrap();
    let target = AssignmentTarget {
        group_id: group.id,
        assignment_id: a.id,
    };
    (target, a.input_revision)
}

fn a_group_paused_while_it_waits_for_an_answer_waits_for_it_again_after_resume(rest: Rest) {
    let mut f = Engine::new(implement_only());
    let agent = f.agents.wire(None);
    f.start();
    named(&agent, "session-1");
    let briefing = turn(&agent, "", Some(report("needs_attention", "Which colour?")), |_| {});
    let asked = f.until(|s| s.status == GroupStatus::Attention);
    let question = asked.assignment.as_ref().unwrap().attention.clone();

    rest.begin(&f.runtime);
    closed(&agent);
    let group = paused(&f);
    let a = group.assignment.as_ref().unwrap();
    assert_eq!(a.attention, question);
    assert!(a.settled && a.report_history.iter().all(|r| r.invalidated.is_none()));
    assert!(group.idle_since.is_none(), "a paused group is not idle");
    assert!(
        a.resume_command.is_none(),
        "its agent continues in Forge, not in a terminal"
    );

    let (target, expected_input_revision) = run(&f);
    let answer = SendMessage {
        target: target.clone(),
        expected_input_revision,
        message: "Blue.".into(),
    };
    assert!(f.runtime.send_message(answer.clone()).is_err());
    assert!(f.runtime.stop_assignment(target.clone()).is_err());
    assert!(
        f.runtime
            .authorize_attempt(AuthorizeAttempt {
                target: target.clone(),
                expected_input_revision,
            })
            .is_err()
    );
    assert!(
        f.runtime
            .choose_outcome(ChooseOutcome {
                target,
                expected_input_revision,
                outcome: "done".into(),
                note: None,
            })
            .is_err()
    );
    assert_eq!(
        paused(&f).assignment.unwrap().attention,
        question,
        "a refusal changes nothing"
    );

    let reopened = f.agents.wire(None);
    assert_eq!(rest.end(&mut f).status, GroupStatus::Attention);
    let waiting = f.until(|s| s.assignment.as_ref().unwrap().root == RootState::Owned);
    assert_eq!(waiting.assignment.unwrap().attention, question);
    assert_eq!(f.agents.sessions(), [None, Some("session-1".into())]);
    // Its first input is the answer: an agent that was not interrupted is told nothing.
    f.runtime.send_message(answer).unwrap();
    let told = turn(&reopened, &briefing, Some(report("done", "Blue it is.")), |w| {
        commit(w, "blue.txt", "blue")
    });
    assert_eq!(told, "Blue.");
    released(&reopened);
    f.disposed();
}

#[test]
fn an_agent_that_does_not_stop_is_killed_and_the_group_pauses_only_once_it_exited() {
    let f = Engine::new(implement_only());
    let agent = f.agents.wire(None);
    f.start();
    work(&agent, &input(&agent), "session-1");
    pause(&f);
    assert!(matches!(
        agent.command(),
        SessionCommand::InterruptCancellingQueue { .. }
    ));
    assert_eq!(agent.command(), SessionCommand::Kill);
    f.until(|s| s.native_cleanup_pending);
    assert_eq!(f.runtime.snapshot().unwrap().status, GroupStatus::Pausing);
    agent.exit();
    let group = paused(&f);
    assert!(!group.native_cleanup_pending);
    assert!(group.assignment.unwrap().attention.is_empty());
    f.runtime.stop_group(target(&f)).unwrap();
    f.until(|s| s.status == GroupStatus::Stopped);
}

#[test]
fn resuming_uses_up_no_automatic_continuation() {
    let f = Engine::new(implement_only());
    let agent = f.agents.wire(None);
    f.start();
    named(&agent, "session-1");
    let briefing = turn(&agent, "", None, |_| {});
    let first = input(&agent);
    assert!(
        first.1.starts_with("Forge automatic continuation 1 of 2"),
        "{}",
        first.1
    );
    work(&agent, &first, "session-1");
    f.until(|s| s.assignment.as_ref().unwrap().activity == "tool_started");
    pause(&f);
    interrupted(&agent);
    paused(&f);

    let reopened = f.agents.wire(None);
    resume(&f);
    assert_eq!(turn(&reopened, &briefing, None, |_| {}), GROUP_RESUMED);
    let second = turn(&reopened, &briefing, None, |_| {});
    assert!(second.starts_with("Forge automatic continuation 2 of 2"), "{second}");
    f.until(|s| s.status == GroupStatus::Attention);
    let page = f
        .runtime
        .inspect_assignment(InspectAssignment {
            target: run(&f).0,
            offset: Some(0),
            limit: 100,
            conversation_only: Some(true),
        })
        .unwrap();
    let notice = page
        .assignment
        .conversation
        .iter()
        .find(|e| e.text == GROUP_RESUMED)
        .unwrap();
    assert_eq!(notice.origin, Some(MessageOrigin::Forge));
    super::workflow::stop(&f, &[&reopened]);
}

#[test]
fn a_message_from_forge_the_agent_never_received_is_sent_after_resume_and_the_operators_is_not() {
    let f = Engine::new(implement_only());
    let agent = f.agents.wire(None);
    f.start();
    named(&agent, "session-1");
    agent.emit(events::assistant("I looked around."));
    let briefing = turn(&agent, "", None, |_| {});
    let (_, continuation) = input(&agent);
    pause(&f);
    interrupted(&agent);
    paused(&f);

    let reopened = f.agents.wire(None);
    resume(&f);
    let again = input(&reopened);
    assert_eq!(
        again.1, continuation,
        "it was not interrupted, so it is told only what it missed"
    );
    work(&reopened, &again, "session-1");
    f.until(|s| s.assignment.as_ref().unwrap().activity == "tool_started");
    let (target, expected_input_revision) = run(&f);
    f.runtime
        .send_message(SendMessage {
            target,
            expected_input_revision,
            message: "Never received.".into(),
        })
        .unwrap();
    input(&reopened);
    pause(&f);
    interrupted(&reopened);
    let messages = paused(&f).assignment.unwrap().steering_messages;
    assert_eq!(messages.last().unwrap().state, SteeringState::Cleared);

    let last = f.agents.wire(None);
    resume(&f);
    let told = turn(&last, &briefing, Some(report("done", "Done.")), |w| {
        commit(w, "a.txt", "a")
    });
    assert_eq!(told, GROUP_RESUMED);
    released(&last);
    f.disposed();
}

fn a_kept_implementer_conversation_and_the_step_after_it_both_continue(rest: Rest) {
    let mut steps = implement_and_review();
    for outcome in steps.iter_mut().flat_map(|s| &mut s.outcomes) {
        outcome.session = StepSession::Continue;
    }
    let mut f = Engine::new(steps);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    named(&implementer, "implementer");
    let briefing = turn(&implementer, "", Some(report("done", "First.")), |w| {
        commit(w, "a.txt", "a")
    });
    work(&reviewer, &input(&reviewer), "reviewer");
    rest.begin(&f.runtime);
    closed(&implementer);
    interrupted(&reviewer);
    paused(&f);

    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    rest.end(&mut f);
    turn(
        &reviewer,
        &briefing,
        Some(report("changes_required", "Add b.txt.")),
        |_| {},
    );
    released(&reviewer);
    let second = f.agents.wire(Some("RT-2:Review"));
    let told = turn(&implementer, &briefing, Some(report("done", "Added.")), |w| {
        commit(w, "b.txt", "b")
    });
    assert!(told.contains("Add b.txt.") && !told.contains("Worktree:"), "{told}");
    turn(&second, "", Some(report("approved", "Fine.")), |_| {});
    released(&second);
    released(&implementer);
    f.disposed();
    let mut sessions = f.agents.sessions();
    sessions.sort();
    assert_eq!(
        sessions,
        [None, None, None, Some("implementer".into()), Some("reviewer".into())]
    );
}

fn an_agent_still_starting_starts_over_after_resume(rest: Rest) {
    let mut f = super::support::Loop::new();
    let (entered, release) = super::support::arm(&f.hooks.launch_gate);
    f.start();
    entered.recv().unwrap();
    rest.begin(&f.runtime);
    release.send(()).unwrap();
    closed(&f.agent);
    let group = f.until(|s| s.status == GroupStatus::Paused);
    assert!(group.assignment.unwrap().attention.is_empty());

    let agent = f.agents.wire(None);
    rest.end(&mut f);
    let (_, text) = input(&agent);
    assert!(text.starts_with("Step: Implement"), "{text}");
    assert_eq!(f.agents.sessions(), [None, None]);
    f.runtime
        .stop_group(GroupTarget {
            group_id: f.runtime.snapshot().unwrap().id,
        })
        .unwrap();
    released(&agent);
    f.until(|s| s.status == GroupStatus::Stopped);
}

fn a_merge_that_conflicts_while_pausing_starts_its_merger_only_after_resume(rest: Rest) {
    let mut f = Engine::new(implement_only());
    let third = f.add_child("Sibling");
    let second = f.agents.wire(Some("RT-2:Implement"));
    let sibling = f.agents.wire(Some(&format!("{third}:Implement")));
    f.start();
    named(&sibling, "sibling");
    let (second_input, sibling_input) = (input(&second), input(&sibling));
    play(&second, second_input, "", Some(report("done", "a")), |w| {
        commit(w, "shared.txt", "a")
    });
    f.until(|s| s.integrated.len() == 1);
    released(&second);
    let runtime = f.runtime.clone();
    f.runtime.live.lock().unwrap().publication_probe = Some(Arc::new(super::super::runtime::PublicationProbe {
        admitted: Some(Box::new(move || {
            rest.begin(&runtime);
        })),
        ..Default::default()
    }));
    let briefing = play(&sibling, sibling_input, "", Some(report("done", "b")), |w| {
        commit(w, "shared.txt", "b")
    });
    closed(&sibling);
    paused(&f);
    f.runtime.live.lock().unwrap().publication_probe = None;
    assert_eq!(f.agents.launches().len(), 2, "no Merger starts in a pausing group");

    let sibling = f.agents.wire(Some(&format!("{third}:Implement")));
    let merger = f.agents.wire(Some(&format!("{third}:Merger")));
    rest.end(&mut f);
    let told = turn(&merger, "", Some(report("merged", "Both.")), |w| {
        assert_eq!(w, worktree(&briefing));
        std::fs::write(w.join("shared.txt"), "ab").unwrap();
        git(w, &["commit", "-qam", "merge"]);
    });
    assert!(told.contains("Step: Merger"), "{told}");
    released(&merger);
    released(&sibling);
    assert_eq!(f.disposed().integrated.len(), 2);
}

fn a_group_paused_before_its_first_step_starts_it_only_after_resume_and_can_be_stopped(rest: Rest) {
    let mut f = Engine::new(implement_only());
    let runtime = f.runtime.clone();
    f.runtime.live.lock().unwrap().before_feature_creation = Some(Arc::new(move || {
        rest.begin(&runtime);
    }));
    f.start();
    let group = paused(&f);
    assert!(
        Path::new(&group.feature.unwrap().path).exists(),
        "a worktree creation under way finishes"
    );
    assert!(group.assignments.is_empty() && group.workflow_lanes.is_empty());
    assert!(f.runtime.pause_group(target(&f)).is_err(), "it is already paused");

    let agent = f.agents.wire(None);
    rest.end(&mut f);
    assert!(f.runtime.resume_group(target(&f)).is_err(), "it already runs");
    work(&agent, &input(&agent), "session-1");
    rest.begin(&f.runtime);
    interrupted(&agent);
    paused(&f);
    f.runtime.stop_group(target(&f)).unwrap();
    let stopped = f.until(|s| s.status == GroupStatus::Stopped);
    assert!(
        stopped.assignment.unwrap().resume_command.is_some(),
        "a stopped run can continue in a terminal"
    );
    assert!(f.runtime.resume_group(target(&f)).is_err());
    f.runtime.dismiss_result(target(&f)).unwrap();
}

#[test]
fn a_session_that_does_not_open_again_needs_attention_and_later_resumes_leave_it_alone() {
    let f = Engine::new(implement_only());
    let agent = f.agents.wire(None);
    f.start();
    work(&agent, &input(&agent), "session-1");
    pause(&f);
    interrupted(&agent);
    paused(&f);
    // No session is scripted, so opening it again fails.
    resume(&f);
    let failed = f.until(|s| s.status == GroupStatus::Attention);
    assert!(!failed.assignment.unwrap().attention.is_empty());
    assert!(!failed.assignments[0].suspended);

    pause(&f);
    paused(&f);
    assert_eq!(resume(&f).status, GroupStatus::Attention);
    let fresh = f.agents.wire(None);
    let (target, expected_input_revision) = run(&f);
    f.runtime
        .authorize_attempt(AuthorizeAttempt {
            target,
            expected_input_revision,
        })
        .unwrap();
    let briefing = input(&fresh);
    assert!(briefing.1.starts_with("Step: Implement"), "{}", briefing.1);
    assert_eq!(f.agents.sessions(), [None, Some("session-1".into()), None]);
    super::workflow::stop(&f, &[&fresh]);
}

/// A command that notes each start in `runs`, then waits on a child process until `flag` exists.
pub(super) struct BlockingCommand(tempfile::TempDir);

impl BlockingCommand {
    pub(super) fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }
    pub(super) fn line(&self) -> String {
        let dir = self.0.path().display();
        format!("echo started; test -f '{dir}/flag' || {{ sleep 600 & echo $! >> '{dir}/runs'; wait; }}")
    }
    /// Waits for start `n` of the command and returns its child's process ID.
    #[track_caller]
    pub(super) fn child(&self, n: usize) -> i32 {
        let deadline = Instant::now() + super::super::scripted_session::HANG_GUARD;
        loop {
            let runs = std::fs::read_to_string(self.0.path().join("runs")).unwrap_or_default();
            if let Some(pid) = runs.lines().nth(n - 1).and_then(|l| l.parse().ok()) {
                return pid;
            }
            assert!(Instant::now() < deadline, "the command started");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    pub(super) fn release(&self) {
        std::fs::write(self.0.path().join("flag"), "").unwrap();
    }
}

/// Whether the process still runs; a killed one waiting to be reaped does not, though signal 0 still finds it.
fn alive(pid: i32) -> bool {
    let ps = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    let state = String::from_utf8(ps.stdout).unwrap();
    !state.trim().is_empty() && !state.trim().starts_with('Z')
}

fn a_running_command_is_ended_with_its_processes_and_runs_again_as_the_same_run(rest: Rest) {
    let command = BlockingCommand::new();
    let mut setup = WorkflowStep::command("Setup", &command.line(), Some("Implement"));
    setup.max_runs = 1;
    let mut steps = implement_only();
    steps.insert(0, setup);
    let mut f = Engine::new(steps);
    f.start();
    for n in 1..=2 {
        let child = command.child(n);
        rest.begin(&f.runtime);
        let group = paused(&f);
        assert!(!alive(child), "the command's child was ended");
        let a = group.assignment.unwrap();
        assert!(a.attention.is_empty() && a.warnings.is_empty(), "{a:?}");
        assert!(group.assignments[0].suspended);
        if n == 2 {
            command.release();
        }
        assert_eq!(rest.end(&mut f).status, GroupStatus::Running);
    }
    let agent = f.agents.wire(None);
    turn(&agent, "", Some(report("done", "Done.")), |w| commit(w, "a.txt", "a"));
    released(&agent);
    let done = f.disposed();
    let runs: Vec<_> = done.assignments.iter().map(|a| a.label.as_str()).collect();
    assert_eq!(runs, ["Setup", "Implement"], "the command stays one run");
    let (end, output) = f
        .runtime
        .current_worker()
        .read_assignment(&done.assignments[0].id, |a| {
            let output: Vec<_> = a.conversation.iter().map(|e| e.text.clone()).collect();
            (a.command_end, output)
        });
    assert_eq!(end, Some(CommandEnd::Success));
    assert_eq!(output, ["started\n"], "only the last start's output is shown");
}

#[test]
fn a_command_ended_by_a_pause_can_be_stopped_with_its_group() {
    let command = BlockingCommand::new();
    let f = Engine::new(vec![WorkflowStep::command("Setup", &command.line(), None)]);
    f.start();
    command.child(1);
    pause(&f);
    paused(&f);
    f.runtime.stop_group(target(&f)).unwrap();
    let stopped = f.until(|s| s.status == GroupStatus::Stopped);
    assert_eq!(stopped.assignment.unwrap().command_end, Some(CommandEnd::Stopped));
}

#[test]
fn a_command_that_ended_by_itself_is_settled_before_its_group_counts_as_paused() {
    let f = Engine::new(vec![WorkflowStep::command("Setup", "exit 3", None)]);
    let runtime = f.runtime.clone();
    f.runtime.live.lock().unwrap().command_exited = Some(Arc::new(move || {
        let group_id = runtime.snapshot().unwrap().id;
        runtime.pause_group(GroupTarget { group_id }).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(runtime.snapshot().unwrap().status, GroupStatus::Pausing);
    }));
    f.start();
    let group = paused(&f);
    assert!(!group.assignments[0].suspended);
    assert!(group.assignment.unwrap().attention[0].contains("exited with status 3"));
    assert_eq!(
        resume(&f).status,
        GroupStatus::Attention,
        "it does not run again by itself"
    );
}

fn parallel_targets_that_reported_keep_their_outcomes_and_only_the_others_continue(rest: Rest) {
    let mut steps = super::workflow_parallel::parallel_review();
    steps[1].max_runs = 1;
    let mut f = Engine::new(steps);
    let (standards_role, spec_role) = ("RT-2:Review · Standards", "RT-2:Review · Spec");
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let standards = f.agents.wire(Some(standards_role));
    let spec = f.agents.wire(Some(spec_role));
    f.start();
    named(&implementer, "implementer");
    named(&standards, "standards");
    turn(&implementer, "", Some(report("done", "First.")), |w| {
        commit(w, "a.txt", "a")
    });
    let (standards_input, spec_input) = (input(&standards), input(&spec));
    play(
        &standards,
        standards_input,
        "",
        Some(report("approved", "Clean.")),
        |_| {},
    );
    work(&spec, &spec_input, "spec");
    f.until(|s| s.assignments.iter().any(|a| a.waits_for_targets));
    f.until(|s| s.assignments.iter().any(|a| a.activity == "tool_started"));
    rest.begin(&f.runtime);
    closed(&implementer);
    closed(&standards);
    interrupted(&spec);
    paused(&f);

    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let standards = f.agents.wire(Some(standards_role));
    let spec = f.agents.wire(Some(spec_role));
    let fixer = f.agents.wire(Some("RT-2:Implement"));
    rest.end(&mut f);
    let told = turn(
        &spec,
        &spec_input.1,
        Some(report("changes_required", "Rename it.")),
        |_| {},
    );
    assert_eq!(told, GROUP_RESUMED);
    // The target that had reported gets no input, only its release.
    released(&standards);
    released(&spec);
    released(&implementer);
    let (_, briefing) = input(&fixer);
    assert!(
        briefing.contains("Standards:\nClean.") && briefing.contains("Spec:\nRename it."),
        "{briefing}"
    );
    super::workflow::stop(&f, &[&fixer]);
}

fn a_merger_continues_its_conversation_in_the_unfinished_merge_and_keeps_the_slot(rest: Rest) {
    let mut f = Engine::new(implement_only());
    let merger = f.agents.wire(Some("RT-3:Merger"));
    let (_, sibling, tree, tip) = super::workflow_merger::conflicting_sibling(&f);
    named(&sibling, "sibling");
    let briefing = input(&merger);
    work(&merger, &briefing, "merger");
    f.until(|s| s.assignments.iter().any(|a| a.activity == "tool_started"));
    let slot = f.runtime.snapshot().unwrap().integration_slot.unwrap().assignment_id;
    rest.begin(&f.runtime);
    closed(&sibling);
    interrupted(&merger);
    let group = paused(&f);
    assert_eq!(group.integration_slot.unwrap().assignment_id, slot);
    assert_eq!(
        git(&tree, &["rev-parse", "MERGE_HEAD"]),
        tip,
        "the merge stays unfinished"
    );
    assert_eq!(group.integrated.len(), 1);

    let sibling = f.agents.wire(Some("RT-3:Implement"));
    let merger = f.agents.wire(Some("RT-3:Merger"));
    rest.end(&mut f);
    let told = turn(&merger, &briefing.1, Some(report("merged", "Both.")), |w| {
        super::workflow_merger::resolve(w)
    });
    assert_eq!(told, GROUP_RESUMED);
    released(&merger);
    released(&sibling);
    let done = f.disposed();
    assert_eq!(done.integrated.len(), 2);
    assert_eq!(done.integrated[1].assignment_id, slot, "no second Merger ran");
}

fn an_agent_the_operator_had_paused_stays_paused_after_resume_until_it_is_resumed_itself(rest: Rest) {
    let mut f = Engine::new(implement_only());
    let agent = f.agents.wire(None);
    f.start();
    let briefing = input(&agent);
    agent.emit(events::ack(&briefing.0, Disposition::Started));
    named(&agent, "session-1");
    agent.emit(SessionEvent::TurnStarted);
    agent.emit(events::user_input(&briefing.1));
    agent.emit(events::assistant("Working on it."));
    f.until(|s| s.assignment.as_ref().unwrap().input == InputState::Accepted);
    let (target, expected_input_revision) = run(&f);
    f.runtime
        .pause_assignment(PauseAssignment {
            target,
            expected_input_revision,
        })
        .unwrap();
    let SessionCommand::InterruptCancellingQueue { request } = agent.command() else {
        panic!("an agent pause interrupts the turn")
    };
    agent.emit(events::ack(&request, Disposition::Handled));
    agent.emit(SessionEvent::TurnEnded {
        aborted: true,
        reason: None,
    });
    let SessionCommand::QueryState { request } = agent.command() else {
        panic!("an agent pause confirms the session is idle")
    };
    agent.emit(events::idle(&request));
    f.until(|s| s.assignment.as_ref().unwrap().pause == Some(PauseState::Paused));
    rest.begin(&f.runtime);
    closed(&agent);
    paused(&f);

    let reopened = f.agents.wire(None);
    assert_eq!(rest.end(&mut f).status, GroupStatus::Attention);
    let group = f.until(|s| s.assignment.as_ref().unwrap().root == RootState::Owned);
    assert_eq!(group.assignment.unwrap().pause, Some(PauseState::Paused));
    f.until(|_| {
        !f.runtime
            .current_worker()
            .read_group(|g| g.assignment.as_ref().unwrap().suspended)
    });
    std::thread::sleep(Duration::from_millis(100));
    assert!(reopened.try_command().is_none(), "it is told nothing");

    let (target, expected_input_revision) = run(&f);
    f.runtime
        .resume_assignment(SendMessage {
            target,
            expected_input_revision,
            message: "Go on.".into(),
        })
        .unwrap();
    let SessionCommand::QueryState { request } = reopened.command() else {
        panic!("an agent resume confirms the session is idle")
    };
    reopened.emit(events::idle(&request));
    let told = turn(&reopened, &briefing.1, Some(report("done", "Done.")), |w| {
        commit(w, "a.txt", "a")
    });
    assert_eq!(told, "Go on.");
    released(&reopened);
    f.disposed();
}

fn preparation_and_combined_workflows_continue_after_resume_and_integrated_tickets_stay_integrated(rest: Rest) {
    use super::workflow_parts::{combined, engine, prepare};
    let mut f = engine(prepare(), combined());
    let pause_and_reopen = |f: &mut Engine, role: &str, agent: &ScriptedWire, session: &str| {
        let briefing = input(agent);
        work(agent, &briefing, session);
        f.until(|s| s.assignments.iter().any(|a| a.activity == "tool_started"));
        rest.begin(&f.runtime);
        interrupted(agent);
        let group = paused(f);
        let reopened = f.agents.wire(Some(role));
        rest.end(f);
        (group, reopened, briefing.1)
    };
    let preparation = f.agents.wire(Some("feature:Prepare"));
    f.start();
    let (group, preparation, briefing) = pause_and_reopen(&mut f, "feature:Prepare", &preparation, "prepare");
    assert!(group.integrated.is_empty());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let told = turn(&preparation, &briefing, Some(report("done", "Scaffolded.")), |w| {
        commit(w, "shared.txt", "shared")
    });
    assert_eq!(told, GROUP_RESUMED);
    released(&preparation);
    let polish = f.agents.wire(Some("feature:Polish"));
    let briefing = turn(&implementer, "", Some(report("done", "Built.")), |w| {
        assert!(w.join("shared.txt").exists());
        commit(w, "a.txt", "a")
    });
    assert!(briefing.contains("Scaffolded."), "{briefing}");
    released(&implementer);

    let (group, polish, briefing) = pause_and_reopen(&mut f, "feature:Polish", &polish, "polish");
    assert_eq!(group.integrated.len(), 1);
    let verify = f.agents.wire(Some("feature:Verify"));
    turn(&polish, &briefing, Some(report("done", "Polished.")), |w| {
        commit(w, "polish.txt", "polish")
    });
    turn(&verify, "", Some(report("passed", "Green.")), |_| {});
    released(&polish);
    released(&verify);
    assert_eq!(f.disposed().integrated.len(), 1);
    assert!(f.feature_has("a.txt") && f.feature_has("polish.txt"));
    let steps: Vec<_> = f.agents.launches().into_iter().map(|(_, step)| step).collect();
    assert_eq!(steps, ["Prepare", "Prepare", "Implement", "Polish", "Polish", "Verify"]);
}

fn a_merge_already_begun_finishes_and_is_recorded_before_the_group_counts_as_paused(rest: Rest) {
    let mut f = Engine::new(implement_only());
    let agent = f.agents.wire(None);
    f.start();
    named(&agent, "session-1");
    let runtime = f.runtime.clone();
    f.runtime.live.lock().unwrap().publication_probe = Some(Arc::new(super::super::runtime::PublicationProbe {
        admitted: Some(Box::new(move || {
            rest.begin(&runtime);
        })),
        ..Default::default()
    }));
    turn(&agent, "", Some(report("done", "Done.")), |w| commit(w, "a.txt", "a"));
    released(&agent);
    let group = paused(&f);
    f.runtime.live.lock().unwrap().publication_probe = None;
    assert_eq!(group.integrated.len(), 1);
    assert!(group.integration_slot.is_none());
    assert!(f.feature_has("a.txt"));
    assert_eq!(f.store.get_ticket("RT-2").unwrap().ticket.stage, Stage::Done);
    rest.end(&mut f);
    f.disposed();
    assert_eq!(f.agents.launches().len(), 1, "integrated work opens no session again");
}
