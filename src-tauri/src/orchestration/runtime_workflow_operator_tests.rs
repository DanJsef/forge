//! Workflow engine operator actions at Needs attention: Choose outcome, Additional attempt and Send message, each
//! targeting one assignment at its current input revision.
use super::workflow::{
    Engine, commit, implement_and_review, input, inspect_attention, play, released, report, step, stop, turn, worktree,
};
use super::*;

/// The assignment needing attention, at its current input revision.
fn at_attention(f: &Engine) -> (AssignmentTarget, u32) {
    let group = f.until(|s| s.status == GroupStatus::Attention);
    f.runtime.current_worker().read_group(|g| {
        let a = g.iter_assignments().find(|a| !a.attention.is_empty()).unwrap();
        (
            AssignmentTarget {
                group_id: group.id.clone(),
                assignment_id: a.id.clone(),
            },
            a.input_revision,
        )
    })
}

fn choose(target: &AssignmentTarget, revision: u32, outcome: &str, note: Option<&str>) -> ChooseOutcome {
    ChooseOutcome {
        target: target.clone(),
        expected_input_revision: revision,
        outcome: outcome.into(),
        note: note.map(Into::into),
    }
}

fn attempt(target: &AssignmentTarget, revision: u32) -> AuthorizeAttempt {
    AuthorizeAttempt {
        target: target.clone(),
        expected_input_revision: revision,
    }
}

fn runs(f: &Engine, step: &str) -> u32 {
    f.runtime
        .current_worker()
        .read_group(|g| g.workflow_instances[0].runs[step])
}

#[test]
fn choose_outcome_routes_the_step_as_if_it_had_reported_and_forwards_the_note_as_the_summary() {
    let f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    turn(
        &implementer,
        "",
        Some(report("needs_attention", "Which seam may I test at?")),
        |w| commit(w, "feature.txt", "feature\n"),
    );
    let (target, revision) = at_attention(&f);

    for (outcome, revision) in [
        ("done", revision + 1),
        ("approved", revision),
        ("needs_attention", revision),
    ] {
        assert!(
            f.runtime
                .choose_outcome(choose(&target, revision, outcome, None))
                .is_err(),
            "a stale revision or an outcome the step does not declare is refused: {outcome}"
        );
    }
    let group = f
        .runtime
        .choose_outcome(choose(&target, revision, "done", Some("Test at the API seam.")))
        .unwrap();
    assert_eq!(group.status, GroupStatus::Running, "nothing else needs attention");
    assert!(
        f.runtime
            .choose_outcome(choose(&target, revision, "done", None))
            .is_err(),
        "a routed step cannot be chosen again"
    );

    let review = turn(&reviewer, "", Some(report("approved", "Fine.")), |_| {});
    assert!(
        review.contains("Summary from the previous step:\nTest at the API seam.\n"),
        "{review}"
    );
    released(&implementer);
    released(&reviewer);
    let done = f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(done.integrated.len(), 1);
}

#[test]
fn choose_outcome_overrules_a_reviewer_and_the_ticket_integrates() {
    let f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    turn(&implementer, "", Some(report("done", "Added it.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    turn(
        &reviewer,
        "",
        Some(report("needs_attention", "Is the flaky test acceptable?")),
        |_| {},
    );
    let (target, revision) = at_attention(&f);
    f.runtime
        .choose_outcome(choose(&target, revision, "approved", None))
        .unwrap();
    released(&reviewer);
    released(&implementer);
    let done = f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(done.integrated.len(), 1);
    assert_eq!(f.agents.launches().len(), 2, "nothing is rerun");
}

#[test]
fn additional_attempt_reruns_the_step_in_a_fresh_session_past_its_max_runs() {
    let mut steps = implement_and_review();
    steps[0].max_runs = 1;
    let f = Engine::new(steps);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let retry = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    turn(
        &implementer,
        "",
        Some(report("needs_attention", "The fixture server is down.")),
        |_| {},
    );
    let (target, revision) = at_attention(&f);
    assert!(f.runtime.authorize_attempt(attempt(&target, revision + 1)).is_err());
    f.runtime.authorize_attempt(attempt(&target, revision)).unwrap();
    assert!(
        f.runtime.authorize_attempt(attempt(&target, revision)).is_err(),
        "one action per run"
    );
    released(&implementer);

    let briefing = turn(&retry, "", Some(report("done", "Done now.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    assert!(briefing.contains("Step: Implement"), "a fresh briefing: {briefing}");
    assert_eq!(runs(&f, "Implement"), 2, "one run past max runs (1)");
    turn(&reviewer, "", Some(report("approved", "Fine.")), |_| {});
    released(&retry);
    released(&reviewer);
    f.until(|s| s.status == GroupStatus::Completed);
}

#[test]
fn additional_attempt_after_a_route_exceeded_max_runs_runs_that_step_once_more() {
    let mut steps = implement_and_review();
    steps[0].max_runs = 1;
    let f = Engine::new(steps);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    let fix = f.agents.wire(Some("RT-2:Implement"));
    let second_review = f.agents.wire(Some("RT-2:Review"));
    f.start();
    turn(&implementer, "", Some(report("done", "First try.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    turn(&reviewer, "", Some(report("changes_required", "Rename it.")), |_| {});
    let (target, revision) = at_attention(&f);
    f.runtime.authorize_attempt(attempt(&target, revision)).unwrap();
    released(&reviewer);
    released(&implementer);

    let briefing = turn(&fix, "", Some(report("done", "Renamed.")), |w| {
        commit(w, "renamed.txt", "feature\n")
    });
    assert!(
        briefing.contains("Step: Implement") && briefing.contains("Rename it."),
        "the exceeded step runs fresh with the routed summary: {briefing}"
    );
    turn(&second_review, "", Some(report("approved", "Fine.")), |_| {});
    released(&fix);
    released(&second_review);
    f.until(|s| s.status == GroupStatus::Completed);
}

#[test]
fn send_message_at_needs_attention_continues_the_conversation_and_the_next_report_routes() {
    let f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    let briefing = turn(
        &implementer,
        "",
        Some(report("needs_attention", "Which seam may I test at?")),
        |_| {},
    );
    let (target, revision) = at_attention(&f);
    let message = |expected_input_revision| SendMessage {
        target: target.clone(),
        expected_input_revision,
        message: "Test at the API seam.".into(),
    };
    assert!(f.runtime.send_message(message(revision + 1)).is_err());
    f.runtime.send_message(message(revision)).unwrap();

    let answer = play(
        &implementer,
        input(&implementer),
        &briefing,
        Some(report("done", "Tested at the API.")),
        |w| commit(w, "feature.txt", "feature\n"),
    );
    assert_eq!(answer, "Test at the API seam.");
    let review = turn(&reviewer, "", Some(report("approved", "Fine.")), |_| {});
    assert!(review.contains("Tested at the API."), "{review}");
    released(&implementer);
    released(&reviewer);
    f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(f.agents.launches().len(), 2, "the conversation continued");
}

#[test]
fn choose_outcome_after_the_session_ended_observes_git_now_and_the_ticket_integrates() {
    let f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    turn(&implementer, "", Some(report("done", "Added it.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    input(&reviewer);
    reviewer.exit();
    let (target, revision) = at_attention(&f);
    f.until(|s| {
        s.assignments
            .iter()
            .any(|a| a.id == target.assignment_id && a.root == RootState::Exited)
    });

    f.runtime
        .choose_outcome(choose(&target, revision, "approved", Some("Reviewed by hand.")))
        .unwrap();
    released(&implementer);
    let done = f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(done.integrated.len(), 1);
    assert_eq!(f.agents.launches().len(), 2, "nothing is rerun");
}

#[test]
fn choose_outcome_without_an_observed_head_refuses_until_the_worktree_passes_the_step_role() {
    let f = Engine::new(implement_and_review());
    f.runtime.live.lock().unwrap().automatic_continuation_limit = Some(0);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    let briefing = turn(&implementer, "", Some(report("done", "Added it.")), |w| {
        std::fs::write(w.join("feature.txt"), "feature\n").unwrap();
    });
    let (target, revision) = at_attention(&f);

    let refused = f
        .runtime
        .choose_outcome(choose(&target, revision, "done", None))
        .unwrap_err();
    assert!(
        refused.to_string().contains("uncommitted changes") && refused.to_string().contains("run the step again"),
        "{refused}"
    );
    let w = worktree(&briefing);
    git(&w, &["add", "feature.txt"]);
    git(&w, &["commit", "-qm", "feature"]);
    f.runtime
        .choose_outcome(choose(&target, revision, "done", None))
        .unwrap();
    let review = turn(&reviewer, "", Some(report("approved", "Fine.")), |_| {});
    assert!(review.contains("The operator chose “done”."), "{review}");
    released(&implementer);
    released(&reviewer);
    let done = f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(done.integrated.len(), 1);
}

#[test]
fn choose_outcome_after_the_operator_stopped_the_session_integrates_the_ticket() {
    let f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    turn(&implementer, "", Some(report("done", "Added it.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    input(&reviewer);
    let target = f.runtime.current_worker().read_group(|g| AssignmentTarget {
        group_id: g.id.clone(),
        assignment_id: g.workflow_instances[0].run_id.clone().unwrap(),
    });
    f.runtime.stop_assignment(target.clone()).unwrap();
    released(&reviewer);
    let (target, revision) = at_attention(&f);
    f.until(|s| {
        s.assignments
            .iter()
            .any(|a| a.id == target.assignment_id && a.root.is_released())
    });

    f.runtime
        .choose_outcome(choose(&target, revision, "approved", Some("Reviewed by hand.")))
        .unwrap();
    released(&implementer);
    let done = f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(done.integrated.len(), 1);
}

#[test]
fn additional_attempt_reruns_a_step_whose_report_failed_git_observation_even_when_its_route_exceeded() {
    let mut steps = implement_and_review();
    steps[1].max_runs = 1;
    let f = Engine::new(steps);
    f.runtime.live.lock().unwrap().automatic_continuation_limit = Some(0);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    let fix = f.agents.wire(Some("RT-2:Implement"));
    let retry = f.agents.wire(Some("RT-2:Implement"));
    f.start();
    turn(&implementer, "", Some(report("done", "First try.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    turn(&reviewer, "", Some(report("changes_required", "Rename it.")), |_| {});
    released(&reviewer);
    released(&implementer);
    // Review already used its max runs, and this run's uncommitted change fails Git observation.
    let briefing = turn(&fix, "", Some(report("done", "Renamed.")), |w| {
        std::fs::write(w.join("renamed.txt"), "feature\n").unwrap();
    });
    let (target, revision) = at_attention(&f);
    f.runtime.authorize_attempt(attempt(&target, revision)).unwrap();
    released(&fix);

    let rerun = input(&retry).1;
    assert!(rerun.contains("Step: Implement"), "the rejected step reruns: {rerun}");
    assert_eq!(worktree(&rerun), worktree(&briefing));
    assert_eq!(runs(&f, "Review"), 1, "Review is not run past its max runs");
    stop(&f, &[&retry]);
}

#[test]
fn choose_outcome_after_the_operator_committed_in_a_live_session_routes_from_the_new_head() {
    let f = Engine::new(vec![step(
        "Implement",
        forge_core::StepRole::Implementer,
        "Implement the ticket.",
        &[("done", None)],
    )]);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    f.start();
    let briefing = turn(
        &implementer,
        "",
        Some(report("needs_attention", "Which constant?")),
        |w| commit(w, "feature.txt", "feature\n"),
    );
    let (target, revision) = at_attention(&f);
    let w = worktree(&briefing);
    commit(&w, "answer.txt", "the operator's answer\n");
    let answered = git(&w, &["rev-parse", "HEAD"]);

    f.runtime
        .choose_outcome(choose(&target, revision, "done", None))
        .unwrap();
    let ended = f.until(|s| s.integrated.len() == 1 || s.status == GroupStatus::Attention);
    assert_eq!(ended.integrated.len(), 1, "{:?}", inspect_attention(&f));
    assert_eq!(f.feature_tip(), answered, "the operator's commit is published");
    released(&implementer);
    f.until(|s| s.status == GroupStatus::Completed);
}

#[test]
fn additional_attempt_on_a_reviewer_after_the_operator_committed_reruns_from_the_new_head() {
    let f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    let retry = f.agents.wire(Some("RT-2:Review"));
    f.start();
    turn(&implementer, "", Some(report("done", "Added it.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    let briefing = turn(
        &reviewer,
        "",
        Some(report("needs_attention", "The fixture is missing.")),
        |_| {},
    );
    let (target, revision) = at_attention(&f);
    let w = worktree(&briefing);
    commit(&w, "fixture.txt", "the operator's fixture\n");
    let fixed = git(&w, &["rev-parse", "HEAD"]);

    f.runtime.authorize_attempt(attempt(&target, revision)).unwrap();
    released(&reviewer);
    turn(&retry, "", Some(report("approved", "Fine now.")), |_| {});
    let ended = f.until(|s| s.integrated.len() == 1 || s.status == GroupStatus::Attention);
    assert_eq!(ended.integrated.len(), 1, "{:?}", inspect_attention(&f));
    assert_eq!(f.feature_tip(), fixed, "the operator's commit is published");
    released(&implementer);
    released(&retry);
    f.until(|s| s.status == GroupStatus::Completed);
}

#[test]
fn additional_attempt_on_a_reviewer_that_ended_without_a_report_reruns_from_the_operators_commit() {
    let f = Engine::new(implement_and_review());
    f.runtime.live.lock().unwrap().automatic_continuation_limit = Some(0);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    let retry = f.agents.wire(Some("RT-2:Review"));
    f.start();
    turn(&implementer, "", Some(report("done", "Added it.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    let briefing = turn(&reviewer, "", None, |_| {});
    let (target, revision) = at_attention(&f);
    let w = worktree(&briefing);
    commit(&w, "fixture.txt", "the operator's fixture\n");
    let fixed = git(&w, &["rev-parse", "HEAD"]);

    f.runtime.authorize_attempt(attempt(&target, revision)).unwrap();
    released(&reviewer);
    turn(&retry, "", Some(report("approved", "Fine now.")), |_| {});
    let ended = f.until(|s| s.integrated.len() == 1 || s.status == GroupStatus::Attention);
    assert_eq!(ended.integrated.len(), 1, "{:?}", inspect_attention(&f));
    assert_eq!(f.feature_tip(), fixed, "the operator's commit is published");
    released(&implementer);
    released(&retry);
    f.until(|s| s.status == GroupStatus::Completed);
}

#[test]
fn send_message_to_a_reviewer_after_the_operator_committed_judges_its_next_report_from_the_new_head() {
    let f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    turn(&implementer, "", Some(report("done", "Added it.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    let briefing = turn(
        &reviewer,
        "",
        Some(report("needs_attention", "The fixture is missing.")),
        |_| {},
    );
    let (target, revision) = at_attention(&f);
    let w = worktree(&briefing);
    commit(&w, "fixture.txt", "the operator's fixture\n");
    let fixed = git(&w, &["rev-parse", "HEAD"]);
    // Past the 1 s Git drift check, which must not invalidate a report already at Needs attention.
    std::thread::sleep(Duration::from_millis(1500));

    f.runtime
        .send_message(SendMessage {
            target: target.clone(),
            expected_input_revision: revision,
            message: "I committed the fixture.".into(),
        })
        .unwrap();
    play(
        &reviewer,
        input(&reviewer),
        &briefing,
        Some(report("approved", "Fine now.")),
        |_| {},
    );
    let ended = f.until(|s| s.integrated.len() == 1 || s.status == GroupStatus::Attention);
    assert_eq!(ended.integrated.len(), 1, "{:?}", inspect_attention(&f));
    assert_eq!(f.feature_tip(), fixed, "the operator's commit is published");
    released(&implementer);
    released(&reviewer);
    f.until(|s| s.status == GroupStatus::Completed);
}

#[test]
fn additional_attempt_on_a_reviewer_after_the_operator_dropped_the_recorded_commit_is_refused_at_its_report() {
    let f = Engine::new(implement_and_review());
    f.runtime.live.lock().unwrap().automatic_continuation_limit = Some(0);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    let retry = f.agents.wire(Some("RT-2:Review"));
    f.start();
    turn(&implementer, "", Some(report("done", "Added it.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    let briefing = turn(
        &reviewer,
        "",
        Some(report("needs_attention", "The fixture is missing.")),
        |_| {},
    );
    let (target, revision) = at_attention(&f);
    git(&worktree(&briefing), &["reset", "-q", "--hard", "HEAD~1"]);

    f.runtime.authorize_attempt(attempt(&target, revision)).unwrap();
    released(&reviewer);
    turn(&retry, "", Some(report("approved", "Fine.")), |_| {});
    let (_, _) = at_attention(&f);
    let attention = inspect_attention(&f);
    assert!(
        attention.iter().any(|a| a.contains("does not contain")),
        "{attention:?}"
    );
    assert!(f.runtime.current_worker().read_group(|g| g.integrated.is_empty()));
    stop(&f, &[&implementer, &retry]);
}

#[test]
fn additional_attempt_on_a_reviewer_git_observation_rejected_for_its_own_commit_does_not_adopt_that_commit() {
    let f = Engine::new(implement_and_review());
    f.runtime.live.lock().unwrap().automatic_continuation_limit = Some(0);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    let retry = f.agents.wire(Some("RT-2:Review"));
    f.start();
    turn(&implementer, "", Some(report("done", "Added it.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    // A Reviewer may not move HEAD: Git observation rejects its "fix".
    turn(&reviewer, "", Some(report("approved", "Fixed it myself.")), |w| {
        commit(w, "fix.txt", "the reviewer's fix\n")
    });
    let (target, revision) = at_attention(&f);

    f.runtime.authorize_attempt(attempt(&target, revision)).unwrap();
    released(&reviewer);
    turn(&retry, "", Some(report("approved", "Fine.")), |_| {});
    let (_, _) = at_attention(&f);
    let attention = inspect_attention(&f);
    assert!(attention.iter().any(|a| a.contains("HEAD moved")), "{attention:?}");
    assert!(
        f.runtime.current_worker().read_group(|g| g.integrated.is_empty()),
        "the reviewer's own commit is not published"
    );
    stop(&f, &[&implementer, &retry]);
}

#[test]
fn additional_attempt_on_a_reviewer_that_committed_after_its_report_and_exited_does_not_adopt_that_commit() {
    let f = Engine::new(implement_and_review());
    f.runtime.live.lock().unwrap().automatic_continuation_limit = Some(0);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    let retry = f.agents.wire(Some("RT-2:Review"));
    f.start();
    turn(&implementer, "", Some(report("done", "Added it.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    let briefing = turn(
        &reviewer,
        "",
        Some(report("needs_attention", "The fixture is missing.")),
        |_| {},
    );
    at_attention(&f);
    // After its accepted report the agent commits a "fix" itself and exits, which invalidates that report.
    commit(&worktree(&briefing), "fix.txt", "the reviewer's late fix\n");
    reviewer.exit();
    f.until(|s| {
        s.assignments
            .iter()
            .any(|a| a.root == RootState::Exited && a.label == "Review")
    });
    let (target, revision) = at_attention(&f);

    f.runtime.authorize_attempt(attempt(&target, revision)).unwrap();
    turn(&retry, "", Some(report("approved", "Fine.")), |_| {});
    at_attention(&f);
    let attention = inspect_attention(&f);
    assert!(attention.iter().any(|a| a.contains("HEAD moved")), "{attention:?}");
    assert!(
        f.runtime.current_worker().read_group(|g| g.integrated.is_empty()),
        "the reviewer's late commit is not published"
    );
    stop(&f, &[&implementer, &retry]);
}

#[test]
fn additional_attempt_after_a_chosen_outcome_exceeded_max_runs_runs_the_step_it_led_to() {
    let mut steps = implement_and_review();
    steps[0].max_runs = 1;
    let f = Engine::new(steps);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    let fix = f.agents.wire(Some("RT-2:Implement"));
    let second_review = f.agents.wire(Some("RT-2:Review"));
    f.start();
    turn(&implementer, "", Some(report("done", "First try.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    turn(
        &reviewer,
        "",
        Some(report("needs_attention", "Is the naming OK?")),
        |_| {},
    );
    let (target, revision) = at_attention(&f);
    f.runtime
        .choose_outcome(choose(&target, revision, "changes_required", Some("Rename it.")))
        .unwrap();
    let (target, revision) = at_attention(&f);
    let choice = f.runtime.current_worker().read_group(|g| {
        let a = g.assignment_by_id(&target.assignment_id).unwrap();
        a.operator_choice.clone().map(|c| (c.input_revision, c.report))
    });
    assert_eq!(
        choice,
        Some((
            revision,
            AssignmentReport {
                outcome: "changes_required".into(),
                summary: "Rename it.".into()
            }
        )),
        "the live view shows the chosen outcome and note"
    );
    f.runtime.authorize_attempt(attempt(&target, revision)).unwrap();
    released(&reviewer);
    released(&implementer);

    let briefing = turn(&fix, "", Some(report("done", "Renamed.")), |w| {
        commit(w, "renamed.txt", "feature\n")
    });
    assert!(
        briefing.contains("Step: Implement") && briefing.contains("Rename it."),
        "the step the chosen outcome led to runs with the note: {briefing}"
    );
    assert_eq!(runs(&f, "Implement"), 2, "one run past max runs (1)");
    turn(&second_review, "", Some(report("approved", "Fine.")), |_| {});
    released(&fix);
    released(&second_review);
    f.until(|s| s.status == GroupStatus::Completed);
}

#[test]
fn additional_attempt_after_a_later_report_ignores_the_stale_chosen_outcome() {
    let mut steps = implement_and_review();
    steps[0].max_runs = 1;
    let f = Engine::new(steps);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    // Keyed by ticket so a stale-choice launch of Implement takes this turn and fails the Step assertion below.
    let retry = f.agents.wire(Some("RT-2"));
    f.start();
    turn(&implementer, "", Some(report("done", "First try.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    let briefing = turn(
        &reviewer,
        "",
        Some(report("needs_attention", "Is the naming OK?")),
        |_| {},
    );
    let (target, revision) = at_attention(&f);
    f.runtime
        .choose_outcome(choose(&target, revision, "changes_required", Some("Rename it.")))
        .unwrap();
    let (target, revision) = at_attention(&f);
    f.runtime
        .send_message(SendMessage {
            target: target.clone(),
            expected_input_revision: revision,
            message: "Look again.".into(),
        })
        .unwrap();
    play(
        &reviewer,
        input(&reviewer),
        &briefing,
        Some(report("needs_attention", "Still unsure.")),
        |_| {},
    );
    let (target, revision) = at_attention(&f);
    f.runtime.authorize_attempt(attempt(&target, revision)).unwrap();
    released(&reviewer);

    let rerun = turn(&retry, "", Some(report("approved", "Fine.")), |_| {});
    assert!(
        rerun.contains("Step: Review"),
        "the later report, not the stale choice, decides what runs: {rerun}"
    );
    assert_eq!(runs(&f, "Implement"), 1, "Implement did not rerun");
    released(&implementer);
    released(&retry);
    f.until(|s| s.status == GroupStatus::Completed);
}

#[test]
fn choose_outcome_on_a_reviewer_after_the_operator_committed_publishes_that_commit() {
    let f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    turn(&implementer, "", Some(report("done", "Added it.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    let briefing = turn(
        &reviewer,
        "",
        Some(report("needs_attention", "The fixture is missing.")),
        |_| {},
    );
    let (target, revision) = at_attention(&f);
    let w = worktree(&briefing);
    commit(&w, "fixture.txt", "the operator's fixture\n");
    let fixed = git(&w, &["rev-parse", "HEAD"]);

    f.runtime
        .choose_outcome(choose(&target, revision, "approved", None))
        .unwrap();
    released(&reviewer);
    let ended = f.until(|s| s.integrated.len() == 1 || s.status == GroupStatus::Attention);
    assert_eq!(ended.integrated.len(), 1, "{:?}", inspect_attention(&f));
    assert_eq!(f.feature_tip(), fixed, "the operator's commit is published");
    released(&implementer);
    f.until(|s| s.status == GroupStatus::Completed);
}

#[test]
fn additional_attempt_recognises_a_missing_report_by_state_not_by_its_problem_text() {
    let f = Engine::new(implement_and_review());
    f.runtime.live.lock().unwrap().automatic_continuation_limit = Some(0);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    let retry = f.agents.wire(Some("RT-2:Review"));
    f.start();
    turn(&implementer, "", Some(report("done", "Added it.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    let briefing = turn(&reviewer, "", None, |_| {});
    let (target, revision) = at_attention(&f);
    // The missing report's display text may be reworded; the operator's commit must still be adopted.
    f.runtime
        .live
        .lock()
        .unwrap()
        .group_mut(&target.group_id)
        .snapshot
        .assignment_mut(&target.assignment_id)
        .result
        .as_mut()
        .unwrap()
        .problems = vec!["No report this time.".into()];
    let w = worktree(&briefing);
    commit(&w, "fixture.txt", "the operator's fixture\n");
    let fixed = git(&w, &["rev-parse", "HEAD"]);

    f.runtime.authorize_attempt(attempt(&target, revision)).unwrap();
    released(&reviewer);
    turn(&retry, "", Some(report("approved", "Fine now.")), |_| {});
    let ended = f.until(|s| s.integrated.len() == 1 || s.status == GroupStatus::Attention);
    assert_eq!(ended.integrated.len(), 1, "{:?}", inspect_attention(&f));
    assert_eq!(f.feature_tip(), fixed, "the operator's commit is published");
    released(&implementer);
    released(&retry);
    f.until(|s| s.status == GroupStatus::Completed);
}

#[test]
fn additional_attempt_on_a_reviewer_without_a_report_whose_result_was_invalidated_does_not_adopt_that_commit() {
    let f = Engine::new(implement_and_review());
    f.runtime.live.lock().unwrap().automatic_continuation_limit = Some(0);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    let retry = f.agents.wire(Some("RT-2:Review"));
    f.start();
    turn(&implementer, "", Some(report("done", "Added it.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    let briefing = turn(&reviewer, "", None, |_| {});
    at_attention(&f);
    // Missing report plus an invalidation reason: the problem count exceeds the flag, so the head is untrusted.
    commit(&worktree(&briefing), "fix.txt", "the reviewer's late fix\n");
    reviewer.exit();
    f.until(|s| {
        s.assignments
            .iter()
            .any(|a| a.root == RootState::Exited && a.label == "Review")
    });
    let (target, revision) = at_attention(&f);

    f.runtime.authorize_attempt(attempt(&target, revision)).unwrap();
    turn(&retry, "", Some(report("approved", "Fine.")), |_| {});
    at_attention(&f);
    let attention = inspect_attention(&f);
    assert!(attention.iter().any(|a| a.contains("HEAD moved")), "{attention:?}");
    assert!(
        f.runtime.current_worker().read_group(|g| g.integrated.is_empty()),
        "the reviewer's late commit is not published"
    );
    stop(&f, &[&implementer, &retry]);
}
