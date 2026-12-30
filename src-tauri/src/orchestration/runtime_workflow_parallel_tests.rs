//! Parallel Reviewer targets: one fresh agent per named target, joined into one step outcome.
use super::super::scripted_session::{ScriptedWire, events};
use super::super::session_protocol::*;
use super::workflow::{Engine, commit, input, inspect_attention, play, released, report, step, turn, worktree};
use super::*;
use forge_core::{StepRole, StepTarget, WorkflowStep};

const STANDARDS: &str = "RT-2:Review · Standards";
const SPEC: &str = "RT-2:Review · Spec";

/// Implement → Review with Standards and Spec targets; changes_required outranks approved by declaration order.
pub(super) fn parallel_review() -> Vec<WorkflowStep> {
    let mut review = step(
        "Review",
        StepRole::Reviewer,
        "",
        &[("changes_required", Some("Implement")), ("approved", None)],
    );
    review.targets = vec![
        StepTarget {
            name: "Standards".into(),
            target: "Review against the coding standards.".into(),
            agent: None,
        },
        StepTarget {
            name: "Spec".into(),
            target: "Review against the ticket.".into(),
            agent: None,
        },
    ];
    vec![
        step(
            "Implement",
            StepRole::Implementer,
            "Implement the ticket.",
            &[("done", Some("Review"))],
        ),
        review,
    ]
}

/// Waits until the named target is accepted and waits for its siblings.
fn settled(f: &Engine, role: &str) {
    f.until(|s| {
        s.assignments
            .iter()
            .any(|a| a.label == role && a.activity == "target settled; waiting for the other targets")
    });
}

/// Waits until the latest run of `label` needs attention and can be acted on.
#[track_caller]
fn asking(f: &Engine, label: &str) -> (AssignmentTarget, u32) {
    let latest = |g: &GroupSnapshot| {
        let a = g.iter_assignments().filter(|a| a.profile.label == label).last()?;
        (!a.attention.is_empty() && (a.settled || a.root.is_released())).then(|| {
            let target = AssignmentTarget {
                group_id: g.id.clone(),
                assignment_id: a.id.clone(),
            };
            (target, a.input_revision)
        })
    };
    super::queue::until(f, "the target asks", || {
        f.runtime.current_worker().read_group(latest).is_some()
    });
    f.runtime.current_worker().read_group(latest).unwrap()
}

fn answer(f: &Engine, (target, revision): (AssignmentTarget, u32), message: &str) -> GroupSnapshot {
    let request = SendMessage {
        target,
        expected_input_revision: revision,
        message: message.into(),
    };
    f.runtime.send_message(request).unwrap()
}

fn run_again(f: &Engine, (target, revision): (AssignmentTarget, u32)) -> GroupSnapshot {
    let request = AuthorizeAttempt {
        target,
        expected_input_revision: revision,
    };
    f.runtime.authorize_attempt(request).unwrap()
}

fn finish_as(
    f: &Engine,
    (target, revision): (AssignmentTarget, u32),
    outcome: &str,
    note: Option<&str>,
) -> GroupSnapshot {
    let request = ChooseOutcome {
        target,
        expected_input_revision: revision,
        outcome: outcome.into(),
        note: note.map(Into::into),
    };
    f.runtime.choose_outcome(request).unwrap()
}

/// Stops the group and lets every still-open agent exit.
fn stop_all(f: &Engine, agents: &[&ScriptedWire]) {
    let group_id = f.runtime.snapshot().unwrap().id;
    f.runtime.stop_group(GroupTarget { group_id }).unwrap();
    for agent in agents {
        released(agent);
    }
    f.until(|s| s.status == GroupStatus::Stopped);
}

/// Runs Implement once and takes both reviewers' briefings, delivered before either reports. Returns the
/// Implementer, whose session stays open until a fresh Implement run replaces it or the workflow ends.
fn implemented(
    f: &Engine,
    standards: &ScriptedWire,
    spec: &ScriptedWire,
) -> (ScriptedWire, (String, String), (String, String)) {
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    f.start();
    turn(&implementer, "", Some(report("done", "Added feature.txt.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    (implementer, input(standards), input(spec))
}

#[test]
fn parallel_targets_join_on_the_highest_priority_outcome_with_labelled_summaries_as_one_run() {
    let mut steps = parallel_review();
    steps[1].max_runs = 2;
    let f = Engine::new(steps);
    let standards = f.agents.wire(Some(STANDARDS));
    let spec = f.agents.wire(Some(SPEC));
    let (implementer, standards_input, spec_input) = implemented(&f, &standards, &spec);
    assert!(standards_input.1.contains("Review against the coding standards."));
    assert!(!standards_input.1.contains("Review against the ticket."));
    assert!(spec_input.1.contains("Review against the ticket."));
    assert_eq!(
        worktree(&standards_input.1),
        worktree(&spec_input.1),
        "targets share the ticket worktree"
    );
    for agent in [&standards, &spec] {
        assert_eq!(
            agent.reports.lock().unwrap()[0]["outcomes"],
            json!(["changes_required", "approved", "needs_attention"])
        );
    }

    play(
        &standards,
        standards_input,
        "",
        Some(report("approved", "Clean.")),
        |_| {},
    );
    settled(&f, "Review · Standards");
    assert!(
        standards.try_command().is_none(),
        "the step waits for every target before routing"
    );
    assert_eq!(f.agents.launches().len(), 3);

    let fixer = f.agents.wire(Some("RT-2:Implement"));
    play(
        &spec,
        spec_input,
        "",
        Some(report("changes_required", "Rename it.")),
        |_| {},
    );
    released(&standards);
    released(&spec);
    released(&implementer);
    let briefing = turn(&fixer, "", Some(report("done", "Renamed.")), |w| {
        commit(w, "renamed.txt", "renamed\n")
    });
    assert!(
        briefing.contains("Standards:\nClean.") && briefing.contains("Spec:\nRename it."),
        "every target's summary is forwarded under its name: {briefing}"
    );

    // The second Review run fits max runs 2 only if the first, with two targets, counted once.
    let standards = f.agents.wire(Some(STANDARDS));
    let spec = f.agents.wire(Some(SPEC));
    turn(&standards, "", Some(report("approved", "Clean.")), |_| {});
    turn(&spec, "", Some(report("approved", "Matches.")), |_| {});
    released(&fixer);
    released(&standards);
    released(&spec);
    let done = f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(done.integrated.len(), 1);
}

#[test]
fn a_target_failing_git_observation_is_continued_while_the_step_waits_for_it() {
    let f = Engine::new(parallel_review());
    let standards = f.agents.wire(Some(STANDARDS));
    let spec = f.agents.wire(Some(SPEC));
    let (implementer, standards_input, spec_input) = implemented(&f, &standards, &spec);
    // Targets share the worktree, so Standards works only after Spec restored HEAD.
    let review = play(&spec, spec_input, "", Some(report("approved", "Fine.")), |w| {
        commit(w, "review-notes.txt", "notes\n")
    });
    let continuation = turn(&spec, &review, Some(report("approved", "Fine, notes removed.")), |w| {
        git(w, &["reset", "-q", "--hard", "HEAD~1"]);
    });
    assert!(
        continuation.contains("a Reviewer must leave HEAD at the commit it started from"),
        "{continuation}"
    );
    settled(&f, "Review · Spec");
    assert!(
        f.runtime.snapshot().unwrap().integrated.is_empty(),
        "the step waits for Standards"
    );
    play(
        &standards,
        standards_input,
        "",
        Some(report("approved", "Clean.")),
        |_| {},
    );
    released(&implementer);
    released(&standards);
    released(&spec);
    let done = f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(done.integrated.len(), 1);
}

#[test]
fn a_continue_route_after_parallel_targets_releases_them_and_sends_the_joined_summary_to_the_kept_implementer() {
    let mut steps = parallel_review();
    steps[1].outcomes[0].session = forge_core::StepSession::Continue;
    let f = Engine::new(steps);
    let standards = f.agents.wire(Some(STANDARDS));
    let spec = f.agents.wire(Some(SPEC));
    let (implementer, standards_input, spec_input) = implemented(&f, &standards, &spec);
    // Targets share the Implementer's worktree, which a continued turn is not told again.
    let shared = standards_input.1.clone();
    play(
        &standards,
        standards_input,
        "",
        Some(report("approved", "Clean.")),
        |_| {},
    );
    play(
        &spec,
        spec_input,
        "",
        Some(report("changes_required", "Rename it.")),
        |_| {},
    );
    released(&standards);
    released(&spec);
    let standards = f.agents.wire(Some(STANDARDS));
    let spec = f.agents.wire(Some(SPEC));
    let continued = turn(&implementer, &shared, Some(report("done", "Renamed.")), |_| {});
    assert!(
        continued.contains("Standards:\nClean.") && continued.contains("Spec:\nRename it."),
        "the kept conversation gets every target's summary: {continued}"
    );
    turn(&standards, "", Some(report("approved", "Clean.")), |_| {});
    turn(&spec, "", Some(report("approved", "Matches.")), |_| {});
    released(&implementer);
    released(&standards);
    released(&spec);
    f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(f.agents.launches().len(), 5, "the Implementer is never relaunched");
}

#[test]
fn a_waiting_target_is_not_flagged_while_a_sibling_changes_the_shared_worktree() {
    let f = Engine::new(parallel_review());
    let standards = f.agents.wire(Some(STANDARDS));
    let spec = f.agents.wire(Some(SPEC));
    let (implementer, standards_input, spec_input) = implemented(&f, &standards, &spec);
    play(
        &standards,
        standards_input,
        "",
        Some(report("approved", "Clean.")),
        |_| {},
    );
    settled(&f, "Review · Standards");
    let review = play(&spec, spec_input, "", Some(report("approved", "Fine.")), |w| {
        commit(w, "review-notes.txt", "notes\n")
    });
    let continuation = input(&spec);
    // Longer than the one-second drift check of the waiting Standards session.
    std::thread::sleep(std::time::Duration::from_millis(1500));
    play(
        &spec,
        continuation,
        &review,
        Some(report("approved", "Fine, notes removed.")),
        |w| {
            git(w, &["reset", "-q", "--hard", "HEAD~1"]);
        },
    );
    let ended = f.until(|s| s.integrated.len() == 1 || s.status == GroupStatus::Attention);
    assert_eq!(ended.integrated.len(), 1, "{:?}", inspect_attention(&f));
    released(&implementer);
    released(&standards);
    released(&spec);
    f.until(|s| s.status == GroupStatus::Completed);
}

#[test]
fn targets_ask_while_others_work_and_are_answered_in_any_order() {
    let f = Engine::new(parallel_review());
    let standards = f.agents.wire(Some(STANDARDS));
    let spec = f.agents.wire(Some(SPEC));
    let (implementer, standards_input, spec_input) = implemented(&f, &standards, &spec);
    let question = Some(report("needs_attention", "Is the rename in scope?"));
    let spec_briefing = play(&spec, spec_input, "", question, |_| {});
    let spec_asks = asking(&f, "Review · Spec");
    assert_eq!(f.runtime.snapshot().unwrap().status, GroupStatus::Attention);
    assert_eq!(inspect_attention(&f).len(), 1);
    assert!(inspect_attention(&f)[0].contains("Review needs attention: Is the rename in scope?"));

    let question = Some(report("needs_attention", "Which standard?"));
    let standards_briefing = play(&standards, standards_input, "", question, |_| {});
    let standards_asks = asking(&f, "Review · Standards");
    assert_eq!(
        answer(&f, standards_asks, "The house style.").status,
        GroupStatus::Attention
    );
    let standards_input = input(&standards);
    assert_eq!(standards_input.1, "The house style.");
    assert!(spec.try_command().is_none(), "the other target is not disturbed");
    assert_eq!(answer(&f, spec_asks, "Yes.").status, GroupStatus::Running);
    let answered = turn(&spec, &spec_briefing, Some(report("approved", "Fine.")), |_| {});
    assert_eq!(answered, "Yes.");
    settled(&f, "Review · Spec");
    play(
        &standards,
        standards_input,
        &standards_briefing,
        Some(report("approved", "Clean.")),
        |_| {},
    );
    for agent in [&implementer, &standards, &spec] {
        released(agent);
    }
    f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(f.agents.launches().len(), 3, "no agent was replaced");
}

#[test]
fn run_again_reruns_only_the_asking_target_within_the_steps_run() {
    let mut steps = parallel_review();
    // A counted rerun would leave no run for the review after the fix.
    steps[1].max_runs = 2;
    let f = Engine::new(steps);
    let standards = f.agents.wire(Some(STANDARDS));
    let spec = f.agents.wire(Some(SPEC));
    let (implementer, standards_input, spec_input) = implemented(&f, &standards, &spec);
    let clean = Some(report("approved", "Clean."));
    play(&standards, standards_input, "", clean, |_| {});
    settled(&f, "Review · Standards");
    let question = Some(report("needs_attention", "Lost."));
    let first_briefing = play(&spec, spec_input, "", question, |_| {});
    let spec_retry = f.agents.wire(Some(SPEC));
    let asks = asking(&f, "Review · Spec");
    assert_eq!(run_again(&f, asks).status, GroupStatus::Running);
    released(&spec);
    let retry = input(&spec_retry);
    assert_eq!(retry.1, first_briefing, "a fresh agent gets the same briefing");
    assert!(
        standards.try_command().is_none(),
        "the finished target keeps its result"
    );

    let fixer = f.agents.wire(Some("RT-2:Implement"));
    let rename = Some(report("changes_required", "Rename it."));
    play(&spec_retry, retry, "", rename, |_| {});
    for agent in [&standards, &spec_retry, &implementer] {
        released(agent);
    }
    let briefing = turn(&fixer, "", Some(report("done", "Renamed.")), |_| {});
    assert!(
        briefing.contains("Standards:\nClean.\n\nSpec:\nRename it."),
        "{briefing}"
    );
    let standards = f.agents.wire(Some(STANDARDS));
    let spec = f.agents.wire(Some(SPEC));
    turn(&standards, "", Some(report("approved", "Clean.")), |_| {});
    turn(&spec, "", Some(report("approved", "Matches.")), |_| {});
    for agent in [&fixer, &standards, &spec] {
        released(agent);
    }
    f.until(|s| s.status == GroupStatus::Completed);
}

#[test]
fn run_again_after_the_operator_committed_stops_and_reruns_every_target_from_that_commit() {
    let mut steps = parallel_review();
    steps[1].max_runs = 1;
    let f = Engine::new(steps);
    let standards = f.agents.wire(Some(STANDARDS));
    let spec = f.agents.wire(Some(SPEC));
    let (implementer, standards_input, spec_input) = implemented(&f, &standards, &spec);
    let path = worktree(&spec_input.1);
    // Standards still works when the operator commits.
    standards.emit(events::ack(&standards_input.0, Disposition::Started));
    standards.emit(SessionEvent::TurnStarted);
    standards.emit(events::user_input(&standards_input.1));
    let question = Some(report("needs_attention", "Fix the name yourself?"));
    play(&spec, spec_input, "", question, |_| {});
    let asks = asking(&f, "Review · Spec");
    commit(&path, "fix.txt", "fix\n");
    let standards_retry = f.agents.wire(Some(STANDARDS));
    let spec_retry = f.agents.wire(Some(SPEC));
    run_again(&f, asks);
    released(&spec);
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(f.agents.launches().len(), 3, "the stopped targets exit first");
    // The interrupted turn is no new question.
    standards.emit(SessionEvent::TurnEnded {
        aborted: true,
        reason: None,
    });
    released(&standards);
    turn(&standards_retry, "", Some(report("approved", "Clean.")), |_| {});
    assert_eq!(inspect_attention(&f), Vec::<String>::new());
    assert_eq!(f.runtime.snapshot().unwrap().status, GroupStatus::Running);
    turn(&spec_retry, "", Some(report("approved", "Matches.")), |_| {});
    for agent in [&implementer, &standards_retry, &spec_retry] {
        released(agent);
    }
    f.until(|s| s.status == GroupStatus::Completed);
    assert!(f.feature_has("fix.txt"));
}

#[test]
fn run_again_on_a_target_rejected_for_the_operators_commit_reruns_every_target() {
    let f = Engine::new(parallel_review());
    f.runtime.live.lock().unwrap().automatic_continuation_limit = Some(0);
    let standards = f.agents.wire(Some(STANDARDS));
    let spec = f.agents.wire(Some(SPEC));
    let (implementer, standards_input, spec_input) = implemented(&f, &standards, &spec);
    play(
        &standards,
        standards_input,
        "",
        Some(report("approved", "Clean.")),
        |_| {},
    );
    settled(&f, "Review · Standards");
    // The operator commits while Spec works.
    play(&spec, spec_input, "", Some(report("approved", "Fine.")), |w| {
        commit(w, "fix.txt", "fix\n")
    });
    let asks = asking(&f, "Review · Spec");
    let standards_retry = f.agents.wire(Some(STANDARDS));
    let spec_retry = f.agents.wire(Some(SPEC));
    run_again(&f, asks);
    released(&standards);
    released(&spec);
    turn(&standards_retry, "", Some(report("approved", "Clean.")), |_| {});
    turn(&spec_retry, "", Some(report("approved", "Matches.")), |_| {});
    for agent in [&implementer, &standards_retry, &spec_retry] {
        released(agent);
    }
    f.until(|s| s.status == GroupStatus::Completed);
}

#[test]
fn finish_as_decides_only_the_chosen_target_and_forwards_its_note() {
    let f = Engine::new(parallel_review());
    let standards = f.agents.wire(Some(STANDARDS));
    let spec = f.agents.wire(Some(SPEC));
    let (implementer, standards_input, spec_input) = implemented(&f, &standards, &spec);
    let question = Some(report("needs_attention", "Is the rename in scope?"));
    play(&spec, spec_input, "", question, |_| {});
    let asks = asking(&f, "Review · Spec");
    let chosen = finish_as(&f, asks, "approved", Some("The rename is in scope."));
    assert_eq!(chosen.status, GroupStatus::Running);
    assert!(
        standards.try_command().is_none() && spec.try_command().is_none(),
        "the step waits for Standards"
    );

    let fixer = f.agents.wire(Some("RT-2:Implement"));
    play(
        &standards,
        standards_input,
        "",
        Some(report("changes_required", "Format it.")),
        |_| {},
    );
    for agent in [&standards, &spec, &implementer] {
        released(agent);
    }
    let (_, briefing) = input(&fixer);
    assert!(
        briefing.contains("Standards:\nFormat it.\n\nSpec:\nThe rename is in scope."),
        "{briefing}"
    );
    stop_all(&f, &[&fixer]);
}

#[test]
fn a_target_whose_agent_never_starts_asks_at_once_and_runs_again_alone() {
    let f = Engine::new(parallel_review());
    let standards = f.agents.wire(Some(STANDARDS));
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    f.start();
    turn(&implementer, "", Some(report("done", "Added feature.txt.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    let standards_input = input(&standards);
    // No scripted session for Spec: its agent never starts.
    let asks = asking(&f, "Review · Spec");
    let spec = f.agents.wire(Some(SPEC));
    run_again(&f, asks);
    turn(&spec, "", Some(report("approved", "Matches.")), |_| {});
    settled(&f, "Review · Spec");
    play(
        &standards,
        standards_input,
        "",
        Some(report("approved", "Clean.")),
        |_| {},
    );
    for agent in [&implementer, &standards, &spec] {
        released(agent);
    }
    f.until(|s| s.status == GroupStatus::Completed);
}

#[test]
fn finish_as_on_a_target_that_never_started_completes_the_step_when_the_others_have_outcomes() {
    let f = Engine::new(parallel_review());
    let spec = f.agents.wire(Some(SPEC));
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    f.start();
    turn(&implementer, "", Some(report("done", "Added feature.txt.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    // No scripted session for Standards: its agent never starts.
    turn(&spec, "", Some(report("approved", "Matches.")), |_| {});
    settled(&f, "Review · Spec");
    let asks = asking(&f, "Review · Standards");
    finish_as(&f, asks, "approved", None);
    released(&implementer);
    released(&spec);
    f.until(|s| s.status == GroupStatus::Completed);
}

/// A review whose fix step has no run left asks about the whole step, on the target that finished last: Spec, which
/// the operator finished as approved while Standards requires changes.
fn exceeded(f: &Engine) -> (ScriptedWire, ScriptedWire, ScriptedWire) {
    let standards = f.agents.wire(Some(STANDARDS));
    let spec = f.agents.wire(Some(SPEC));
    let (implementer, standards_input, spec_input) = implemented(f, &standards, &spec);
    let findings = Some(report("changes_required", "Format it."));
    play(&standards, standards_input, "", findings, |_| {});
    settled(f, "Review · Standards");
    let question = Some(report("needs_attention", "In scope?"));
    play(&spec, spec_input, "", question, |_| {});
    let chosen = finish_as(f, asking(f, "Review · Spec"), "approved", Some("In scope."));
    assert_eq!(chosen.status, GroupStatus::Attention);
    assert!(inspect_attention(f)[0].contains("already used its max runs"));
    (implementer, standards, spec)
}

fn one_implement_run() -> Vec<WorkflowStep> {
    let mut steps = parallel_review();
    steps[0].max_runs = 1;
    steps
}

#[test]
fn run_again_on_a_step_past_its_next_steps_max_runs_allows_that_step_one_more_run() {
    let f = Engine::new(one_implement_run());
    let (implementer, standards, spec) = exceeded(&f);
    let fixer = f.agents.wire(Some("RT-2:Implement"));
    run_again(&f, asking(&f, "Review · Spec"));
    for agent in [&standards, &spec, &implementer] {
        released(agent);
    }
    let (_, briefing) = input(&fixer);
    assert!(
        briefing.contains("Standards:\nFormat it.\n\nSpec:\nIn scope."),
        "{briefing}"
    );
    stop_all(&f, &[&fixer]);
}

#[test]
fn finish_as_on_a_step_past_its_next_steps_max_runs_decides_the_whole_step() {
    let f = Engine::new(one_implement_run());
    let (implementer, standards, spec) = exceeded(&f);
    finish_as(&f, asking(&f, "Review · Spec"), "approved", Some("Ship it."));
    for agent in [&implementer, &standards, &spec] {
        released(agent);
    }
    f.until(|s| s.status == GroupStatus::Completed);
}
