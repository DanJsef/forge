//! Workflow engine: continue vs fresh routes into Implementer steps, and when their sessions are released.
use super::super::scripted_session::{Script, events};
use super::super::session_protocol::*;
use super::workflow::{
    Engine, commit, implement_and_review, input, inspect_attention, play, released, report, step, stop, turn, worktree,
};
use super::workflow_controls::messages;
use super::*;
use forge_core::{StepRole, StepSession, WorkflowStep};

/// Implement → Review → done, with every route choosing `session`.
fn routes(session: StepSession) -> Vec<WorkflowStep> {
    let mut steps = implement_and_review();
    for outcome in steps.iter_mut().flat_map(|s| &mut s.outcomes) {
        outcome.session = session;
    }
    steps
}

fn implement_runs(f: &Engine) -> u32 {
    let state = f.runtime.live.lock().unwrap();
    state.current().unwrap().snapshot.workflow_instances[0].runs["Implement"]
}

#[test]
fn a_continue_route_reuses_the_implementer_conversation_while_reviewers_start_fresh() {
    let f = Engine::new(routes(StepSession::Continue));
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    let second_reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();

    let briefing = turn(&implementer, "", Some(report("done", "First try.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    turn(
        &reviewer,
        "",
        Some(report("changes_required", "Rename feature.txt.")),
        |_| {},
    );
    released(&reviewer);

    let continued = play(
        &implementer,
        input(&implementer),
        &briefing,
        Some(report("done", "Renamed.")),
        |w| {
            git(w, &["mv", "feature.txt", "renamed.txt"]);
            git(w, &["commit", "-qm", "rename"]);
        },
    );
    assert!(
        continued.contains("Rename feature.txt."),
        "the routed summary is the next message: {continued}"
    );
    assert!(
        !continued.contains("Worktree:"),
        "a continued conversation gets no new briefing: {continued}"
    );
    assert_eq!(implement_runs(&f), 2, "a continued run still counts");

    let review = turn(&second_reviewer, "", Some(report("approved", "Fine.")), |_| {});
    assert!(
        review.contains("Step: Review") && review.contains("Renamed."),
        "{review}"
    );
    released(&second_reviewer);
    released(&implementer);

    f.disposed();
    assert!(f.feature_has("renamed.txt"));
    assert_eq!(
        f.agents
            .launches()
            .iter()
            .map(|(_, role)| role.as_str())
            .collect::<Vec<_>>(),
        ["Implement", "Review", "Review"],
        "the Implementer keeps one conversation; each review launches its own"
    );
}

#[test]
fn an_implementer_session_stays_open_and_idle_until_its_workflow_instance_ends() {
    let f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    turn(&implementer, "", Some(report("done", "Done.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    let review = input(&reviewer);
    assert!(
        implementer.try_command().is_none(),
        "the reported Implementer stays open and idle"
    );
    play(&reviewer, review, "", Some(report("approved", "Fine.")), |_| {});
    released(&implementer);
    released(&reviewer);
    f.until(|s| s.status == GroupStatus::Completed);
}

#[test]
fn a_fresh_route_releases_the_earlier_session_and_launches_a_new_one() {
    let f = Engine::new(routes(StepSession::Fresh));
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    let fixer = f.agents.wire(Some("RT-2:Implement"));
    let second_reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    turn(&implementer, "", Some(report("done", "First try.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    turn(
        &reviewer,
        "",
        Some(report("changes_required", "Rename feature.txt.")),
        |_| {},
    );
    released(&reviewer);
    released(&implementer);

    let fresh = turn(&fixer, "", Some(report("done", "Renamed.")), |w| {
        commit(w, "renamed.txt", "renamed\n")
    });
    assert!(
        fresh.contains("Step: Implement") && fresh.contains("Summary from the previous step:\nRename feature.txt.\n"),
        "a fresh run gets the full briefing: {fresh}"
    );
    assert_eq!(implement_runs(&f), 2);
    turn(&second_reviewer, "", Some(report("approved", "Fine.")), |_| {});
    released(&second_reviewer);
    released(&fixer);
    f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(f.agents.launches().len(), 4);
}

#[test]
fn a_continue_route_launches_a_new_session_when_the_earlier_one_closed() {
    let f = Engine::new(routes(StepSession::Continue));
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    let replacement = f.agents.wire(Some("RT-2:Implement"));
    f.start();
    let briefing = turn(&implementer, "", Some(report("done", "First try.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    let review = input(&reviewer);
    // Real runtimes close output before the root exit is observed.
    implementer.script(Script::OutputClosed(OUTPUT_CLOSED.into()));
    implementer.exit();
    let exited = f.until(|s| {
        s.assignment
            .iter()
            .chain(&s.retained_assignments)
            .any(|a| a.profile.label == "Implement" && a.root == RootState::Exited)
    });
    assert_eq!(
        exited.status,
        GroupStatus::Running,
        "a kept idle session closing needs no attention: {:?}",
        inspect_attention(&f)
    );
    play(
        &reviewer,
        review,
        "",
        Some(report("changes_required", "Rename feature.txt.")),
        |_| {},
    );
    released(&reviewer);

    let fresh = turn(&replacement, "", Some(report("needs_attention", "Stop here.")), |_| {});
    assert!(
        fresh.contains("Step: Implement") && fresh.contains("Rename feature.txt."),
        "{fresh}"
    );
    assert_eq!(worktree(&fresh), worktree(&briefing));
    assert_eq!(f.agents.launches().len(), 3);
    f.stop(&replacement);
}

#[test]
fn a_continued_run_gets_its_own_automatic_continuation_budget() {
    let f = Engine::new(routes(StepSession::Continue));
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    let briefing = turn(&implementer, "", None, |_| {});
    turn(&implementer, &briefing, Some(report("done", "First try.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    turn(
        &reviewer,
        "",
        Some(report("changes_required", "Rename feature.txt.")),
        |_| {},
    );
    released(&reviewer);
    turn(&implementer, &briefing, None, |_| {});
    let continuation = turn(
        &implementer,
        &briefing,
        Some(report("needs_attention", "Stop here.")),
        |_| {},
    );
    assert!(
        continuation.starts_with("Forge automatic continuation 1 of 2"),
        "{continuation}"
    );
    let (group_id, assignment_id) = f.runtime.current_worker().read_group(|g| {
        let a = g.iter_assignments().find(|a| a.profile.label == "Implement").unwrap();
        (g.id.clone(), a.id.clone())
    });
    let sent = messages(
        &f,
        AssignmentTarget {
            group_id,
            assignment_id,
        },
    );
    assert_eq!(
        sent.iter()
            .map(|(text, origin)| (text.lines().next().unwrap(), *origin))
            .collect::<Vec<_>>(),
        [
            "Step: Implement",
            "Forge automatic continuation 1 of 2: this result is not ready for handoff.",
            "Summary from the previous step:",
            "Forge automatic continuation 1 of 2: this result is not ready for handoff.",
        ]
        .map(|text| (text, Some(MessageOrigin::Forge))),
        "Forge sent the instructions, the continued step's message and both automatic continuations"
    );
    f.stop(&implementer);
}

#[test]
fn a_kept_idle_session_is_not_drift_checked_when_a_later_implementer_commits() {
    let mut steps = vec![
        step(
            "Implement",
            StepRole::Implementer,
            "Implement the ticket.",
            &[("done", Some("Polish"))],
        ),
        step("Polish", StepRole::Implementer, "Polish the branch.", &[("done", None)]),
    ];
    steps[0].outcomes[0].session = StepSession::Continue;
    let f = Engine::new(steps);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let polisher = f.agents.wire(Some("RT-2:Polish"));
    f.start();
    turn(&implementer, "", Some(report("done", "Done.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    turn(&polisher, "", Some(report("done", "Polished.")), |w| {
        commit(w, "polish.txt", "polish\n");
        // Long enough for the kept session's once-a-second Git check to see the new head.
        std::thread::sleep(Duration::from_millis(2500));
    });
    assert!(
        inspect_attention(&f).is_empty(),
        "a routed run's result is consumed: {:?}",
        inspect_attention(&f)
    );
    released(&implementer);
    released(&polisher);
    f.until(|s| s.status == GroupStatus::Completed);
}

#[test]
fn the_operator_can_steer_a_continued_implementer_run() {
    let f = Engine::new(routes(StepSession::Continue));
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    turn(&implementer, "", Some(report("done", "First try.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    turn(&reviewer, "", Some(report("changes_required", "Rename it.")), |_| {});
    released(&reviewer);

    let (continued, text) = input(&implementer);
    implementer.emit(events::ack(&continued, Disposition::Started));
    implementer.emit(SessionEvent::TurnStarted);
    implementer.emit(events::user_input(&text));
    let (group_id, a) = f.runtime.current_worker().read_group(|g| {
        let a = g.iter_assignments().find(|a| a.profile.label == "Implement").unwrap();
        (g.id.clone(), a.clone())
    });
    f.runtime
        .send_message(SendMessage {
            target: AssignmentTarget {
                group_id,
                assignment_id: a.id,
            },
            expected_input_revision: a.input_revision,
            message: "Use the new helper.".into(),
        })
        .expect("steering keeps working in a continued run");
    let SessionCommand::Steer { text, .. } = implementer.command() else {
        panic!("steering must reach the continued session")
    };
    assert_eq!(text, "Use the new helper.");
    stop(&f, &[&implementer]);
}

#[test]
fn an_operator_message_worded_like_an_automatic_continuation_leaves_the_budget_alone() {
    let f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    f.start();
    let briefing = turn(&implementer, "", None, |_| {});
    let continuation = input(&implementer);
    assert!(
        continuation.1.starts_with("Forge automatic continuation 1 of 2"),
        "{continuation:?}"
    );

    let words = "Forge automatic continuation is noisy; just finish.";
    let a = f.runtime.snapshot().unwrap().assignment.unwrap();
    f.runtime
        .send_message(SendMessage {
            target: AssignmentTarget {
                group_id: f.runtime.snapshot().unwrap().id,
                assignment_id: a.id,
            },
            expected_input_revision: a.input_revision,
            message: words.into(),
        })
        .unwrap();
    let steered = input(&implementer);
    assert_eq!(steered.1, words);
    implementer.emit(events::ack(&continuation.0, Disposition::Started));
    implementer.emit(events::user_input(&continuation.1));
    play(&implementer, steered, &briefing, None, |_| {});

    let next = input(&implementer).1;
    assert!(next.starts_with("Forge automatic continuation 1 of 2"), "{next}");
    f.stop(&implementer);
}
