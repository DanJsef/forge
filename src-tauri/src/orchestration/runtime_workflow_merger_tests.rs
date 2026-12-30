//! Workflow engine Integration: the Merger resolves Forge's conflicted merge in place, keeps the slot while paused,
//! never starts after Stop, and a ticket without commits integrates as a no-op.
use super::super::scripted_session::{ScriptedWire, events};
use super::workflow::{Engine, commit, input, inspect_attention, play, released, report, step, stop, turn, worktree};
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

fn head(worktree: &Path) -> String {
    git(worktree, &["rev-parse", "HEAD"])
}

/// Two tickets editing the same file: RT-2 integrates first, then the sibling's integration conflicts. Returns
/// the sibling's ref, its still-open session and worktree, and the feature tip it conflicts with.
pub(super) fn conflicting_sibling(f: &Engine) -> (String, ScriptedWire, std::path::PathBuf, String) {
    let third = f.add_child("Sibling");
    let second = f.agents.wire(Some("RT-2:Implement"));
    let sibling = f.agents.wire(Some(&format!("{third}:Implement")));
    f.start();
    let second_input = input(&second);
    let sibling_input = input(&sibling);
    play(&second, second_input, "", Some(report("done", "a")), |w| {
        commit(w, "shared.txt", "from RT-2\n")
    });
    f.until(|s| s.integrated.len() == 1);
    released(&second);
    let tip = f.feature_tip();
    let briefing = play(&sibling, sibling_input, "", Some(report("done", "b")), |w| {
        commit(w, "shared.txt", "from sibling\n")
    });
    (third, sibling, worktree(&briefing), tip)
}

/// Resolves the in-progress merge keeping both sides and commits it.
pub(super) fn resolve(w: &Path) {
    std::fs::write(w.join("shared.txt"), "from RT-2\nfrom sibling\n").unwrap();
    git(w, &["add", "shared.txt"]);
    git(w, &["commit", "-q", "--no-edit"]);
}

#[test]
fn a_conflicting_integration_starts_the_merger_on_the_merge_in_progress_and_publishes_its_merge() {
    let f = Engine::new(implement_only());
    let merger = f.agents.wire(Some("RT-3:Merger"));
    let (third, sibling, sibling_worktree, tip) = conflicting_sibling(&f);
    assert_eq!(third, "RT-3");
    let sibling_head = head(&sibling_worktree);

    let briefing = turn(&merger, "", Some(report("merged", "Kept both lines.")), |w| {
        assert_eq!(w, sibling_worktree, "the Merger runs in the ticket's worktree");
        assert_eq!(
            git(w, &["rev-parse", "MERGE_HEAD"]),
            tip,
            "Forge's conflicted merge of the integration tip is in progress"
        );
        resolve(w);
    });
    for expected in [
        "Step: Merger",
        "Ticket: RT-3",
        "Resolve the conflicts, keeping both sides' intent.",
        "- merged:",
        "- needs_attention:",
    ] {
        assert!(briefing.contains(expected), "missing {expected:?} in {briefing}");
    }
    assert!(!briefing.contains("merge_conflict"), "{briefing}");
    assert!(
        briefing.contains(&format!("Forge is merging feature/runtime at {tip} into forge/"))
            && briefing.contains(&format!(
                "/RT-3 at {sibling_head}; the merge conflicted; if no merge is in progress here, merge the feature tip again and resolve it."
            )),
        "the briefing names both commits of the merge: {briefing}"
    );
    assert_eq!(
        *merger.reports.lock().unwrap(),
        [json!({"outcomes": ["merged", "needs_attention"]})]
    );
    let merge = head(&sibling_worktree);
    released(&merger);
    released(&sibling);

    let done = f.disposed();
    assert_eq!(done.integrated.len(), 2);
    assert!(!sibling_worktree.exists(), "the Merger-resolved ticket is disposed");
    assert_eq!(f.feature_tip(), merge, "the Merger's merge is published");
    assert_eq!(
        git(
            f.repository(),
            &["rev-list", "--parents", "-n1", &done.feature.unwrap().reference]
        ),
        format!("{merge} {sibling_head} {tip}")
    );
    assert_eq!(f.store.get_ticket("RT-3").unwrap().ticket.stage, Stage::Done);
}

#[test]
fn a_merger_reporting_needs_attention_keeps_the_slot_and_a_message_continues_it_to_publication() {
    let f = Engine::new(implement_only());
    let merger = f.agents.wire(Some("RT-3:Merger"));
    let (_, sibling, _, tip) = conflicting_sibling(&f);
    let briefing = turn(
        &merger,
        "",
        Some(report("needs_attention", "Both sides rename the same API; which wins?")),
        |_| {},
    );

    let group = f.until(|s| s.status == GroupStatus::Attention);
    assert_eq!(group.integrated.len(), 1, "nothing more is integrated");
    let id = group.integration_slot.expect("the Merger keeps the slot").assignment_id;
    assert_eq!(f.feature_tip(), tip);
    let (attention, revision) = f.runtime.current_worker().read_group(|g| {
        let a = g.assignment_by_id(&id).unwrap();
        (a.attention.clone(), a.input_revision)
    });
    assert!(attention.iter().any(|m| m.contains("which wins?")), "{attention:?}");
    let target = AssignmentTarget {
        group_id: group.id,
        assignment_id: id,
    };
    assert!(
        f.runtime
            .choose_outcome(ChooseOutcome {
                target: target.clone(),
                expected_input_revision: revision,
                outcome: "merged".into(),
                note: None,
            })
            .is_err(),
        "only a merge passing Git observation is published"
    );
    f.runtime
        .send_message(SendMessage {
            target,
            expected_input_revision: revision,
            message: "Keep both.".into(),
        })
        .unwrap();
    play(
        &merger,
        input(&merger),
        &briefing,
        Some(report("merged", "Kept both.")),
        resolve,
    );
    released(&merger);
    released(&sibling);
    let done = f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(done.integrated.len(), 2);
    assert_eq!(f.agents.launches().len(), 3, "no second Merger starts");
}

#[test]
fn a_merger_result_without_a_merge_commit_is_continued_until_git_observation_accepts_it() {
    let f = Engine::new(implement_only());
    let merger = f.agents.wire(Some("RT-3:Merger"));
    let (_, sibling, _, tip) = conflicting_sibling(&f);
    let briefing = turn(&merger, "", Some(report("merged", "Resolved.")), |w| {
        // Abandons the merge and commits the resolution as an ordinary commit.
        git(w, &["merge", "--abort"]);
        commit(w, "shared.txt", "from RT-2\nfrom sibling\n");
    });
    let continuation = turn(&merger, &briefing, Some(report("merged", "Merged properly.")), |w| {
        let _ = super::super::test_git::git_status(w, &["merge", "--no-edit", &tip]);
        resolve(w);
    });
    assert!(
        continuation.starts_with("Forge automatic continuation 1 of 2"),
        "{continuation}"
    );
    assert!(
        continuation.contains("merge commit containing both the ticket tip and the integration tip"),
        "{continuation}"
    );
    released(&merger);
    released(&sibling);
    let done = f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(done.integrated.len(), 2);
}

#[test]
fn a_merger_rejected_after_its_automatic_continuations_keeps_the_slot_and_an_additional_attempt_starts_a_fresh_one() {
    let f = Engine::new(implement_only());
    let merger = f.agents.wire(Some("RT-3:Merger"));
    let fresh = f.agents.wire(Some("RT-3:Merger"));
    let (_, sibling, _, tip) = conflicting_sibling(&f);
    let briefing = turn(&merger, "", Some(report("merged", "Resolved.")), |w| {
        git(w, &["merge", "--abort"]);
    });
    for _ in 0..2 {
        turn(&merger, &briefing, Some(report("merged", "Resolved.")), |_| {});
    }
    let group = f.until(|s| s.status == GroupStatus::Attention);
    let id = group.integration_slot.expect("the Merger keeps the slot").assignment_id;
    assert_eq!(group.integrated.len(), 1);
    assert_eq!(f.feature_tip(), tip);
    let revision = f
        .runtime
        .current_worker()
        .read_group(|g| g.assignment_by_id(&id).unwrap().input_revision);
    f.runtime
        .authorize_attempt(AuthorizeAttempt {
            target: AssignmentTarget {
                group_id: group.id,
                assignment_id: id,
            },
            expected_input_revision: revision,
        })
        .unwrap();
    released(&merger);

    turn(&fresh, "", Some(report("merged", "Merged again.")), |w| {
        let _ = super::super::test_git::git_status(w, &["merge", "--no-edit", &tip]);
        resolve(w);
    });
    released(&fresh);
    released(&sibling);
    let done = f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(done.integrated.len(), 2);
}

#[test]
fn a_ticket_whose_workflow_added_no_commits_integrates_as_a_no_op() {
    let f = Engine::new(implement_only());
    let third = f.add_child("Sibling");
    let second = f.agents.wire(Some("RT-2:Implement"));
    let sibling = f.agents.wire(Some(&format!("{third}:Implement")));
    f.start();
    let second_input = input(&second);
    let sibling_input = input(&sibling);
    play(&second, second_input, "", Some(report("done", "a")), |w| {
        commit(w, "a.txt", "a\n")
    });
    f.until(|s| s.integrated.len() == 1);
    released(&second);
    let tip = f.feature_tip();
    play(
        &sibling,
        sibling_input,
        "",
        Some(report("done", "Already implemented.")),
        |_| {},
    );
    released(&sibling);

    let done = f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(done.integrated.len(), 2);
    assert!(done.integrated[1].no_change, "{:?}", done.integrated);
    assert_eq!(f.feature_tip(), tip, "the feature branch is unchanged");
    assert_eq!(f.store.get_ticket(&third).unwrap().ticket.stage, Stage::Done);
}

/// The parallel target that settles last routes the step and holds the done ticket until integration; which one
/// that is depends on settlement order. Waits for the other's release and returns the router.
fn released_target(targets: [&ScriptedWire; 2]) -> &ScriptedWire {
    let deadline = std::time::Instant::now() + super::scripted_session::HANG_GUARD;
    loop {
        for (i, target) in targets.iter().enumerate() {
            if let Some(command) = target.try_command() {
                assert_eq!(
                    command,
                    SessionCommand::CancelQueued {
                        request: "clear".into()
                    }
                );
                assert_eq!(
                    target.command(),
                    SessionCommand::Interrupt {
                        request: "abort".into()
                    }
                );
                assert_eq!(target.command(), SessionCommand::CloseInput);
                target.exit();
                return targets[1 - i];
            }
        }
        assert!(std::time::Instant::now() < deadline, "no parallel target released");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_merger_after_a_parallel_review_leaves_the_idle_targets_in_its_worktree_alone() {
    let mut review = step("Review", StepRole::Reviewer, "", &[("approved", None)]);
    review.targets = ["Standards", "Spec"]
        .map(|name| forge_core::StepTarget {
            name: name.into(),
            target: format!("Check the {name}."),
            agent: None,
        })
        .into();
    let mut steps = implement_only();
    steps[0].outcomes[0].next = Some("Review".into());
    let f = Engine::new(vec![steps.remove(0), review]);
    let third = f.add_child("Sibling");
    let wires = |ticket: &str| {
        ["Implement", "Review · Standards", "Review · Spec"].map(|r| f.agents.wire(Some(&format!("{ticket}:{r}"))))
    };
    let [second, second_standards, second_spec] = wires("RT-2");
    let [sibling, standards, spec] = wires(&third);
    let merger = f.agents.wire(Some("RT-3:Merger"));
    f.start();
    let (second_input, sibling_input) = (input(&second), input(&sibling));
    play(&second, second_input, "", Some(report("done", "a")), |w| {
        commit(w, "shared.txt", "from RT-2\n")
    });
    turn(&second_standards, "", Some(report("approved", "Clean.")), |_| {});
    turn(&second_spec, "", Some(report("approved", "Matches.")), |_| {});
    f.until(|s| s.integrated.len() == 1);
    released(&second);
    released(&second_standards);
    released(&second_spec);
    play(&sibling, sibling_input, "", Some(report("done", "b")), |w| {
        commit(w, "shared.txt", "from sibling\n")
    });
    turn(&standards, "", Some(report("approved", "Clean.")), |_| {});
    turn(&spec, "", Some(report("approved", "Matches.")), |_| {});
    // The workflow is done: the kept Implementer and every target but the routing one are released.
    released(&sibling);
    let router = released_target([&standards, &spec]);

    turn(&merger, "", Some(report("merged", "Kept both lines.")), |w| {
        // Longer than the idle targets' one-second Git check, with the conflicted merge in progress.
        std::thread::sleep(Duration::from_millis(2500));
        resolve(w);
    });
    f.until(|s| s.integrated.len() == 2);
    for agent in [&merger, router] {
        released(agent);
    }
    f.until(|s| s.status == GroupStatus::Completed);
    let attention: Vec<String> = f
        .runtime
        .current_worker()
        .read_group(|g| g.iter_assignments().flat_map(|a| a.attention.clone()).collect());
    // Only the drift check is under test; a starved test thread can also trip the disposal deadline.
    assert!(
        !attention.iter().any(|m| m.contains("Candidate/comparison changed")),
        "{attention:?}"
    );
}

#[test]
fn a_paused_merger_keeps_the_integration_slot_and_resumes_to_publication() {
    let f = Engine::new(implement_only());
    let merger = f.agents.wire(Some("RT-3:Merger"));
    let (_, sibling, sibling_worktree, _) = conflicting_sibling(&f);
    let (first, _) = input(&merger);
    merger.emit(events::ack(&first, Disposition::Started));
    let id = f.runtime.snapshot().unwrap().integration_slot.unwrap().assignment_id;
    let current = |f: &Engine| {
        let state = f.runtime.live.lock().unwrap();
        state.current().unwrap().snapshot.assignment_by_id(&id).unwrap().clone()
    };
    f.until(|_| current(&f).input == InputState::Accepted);
    let target = AssignmentTarget {
        group_id: f.runtime.snapshot().unwrap().id,
        assignment_id: id.clone(),
    };
    f.runtime
        .pause_assignment(PauseAssignment {
            target: target.clone(),
            expected_input_revision: current(&f).input_revision,
        })
        .unwrap();
    let SessionCommand::InterruptCancellingQueue { request } = merger.command() else {
        panic!("pause must interrupt the Merger")
    };
    merger.emit(events::ack(&request, Disposition::Unsupported));
    let SessionCommand::QueryState { request } = merger.command() else {
        panic!("pause must reconcile idle state")
    };
    merger.emit(events::idle(&request));
    f.until(|_| current(&f).pause == Some(PauseState::Paused));
    // Let the engine observe the paused Merger.
    std::thread::sleep(std::time::Duration::from_millis(250));
    assert!(merger.try_command().is_none(), "Pause must not dispose the Merger");
    let paused = f.runtime.snapshot().unwrap();
    assert_eq!(paused.integration_slot.unwrap().assignment_id, id);
    assert_eq!(paused.integrated.len(), 1, "only the first ticket integrated");

    f.runtime
        .resume_assignment(SendMessage {
            target,
            expected_input_revision: current(&f).input_revision,
            message: String::new(),
        })
        .unwrap();
    let SessionCommand::QueryState { request } = merger.command() else {
        panic!("Resume must reconcile idle state")
    };
    merger.emit(events::idle(&request));
    let briefing = format!("Worktree: {}", sibling_worktree.display());
    play(
        &merger,
        input(&merger),
        &briefing,
        Some(report("merged", "Kept both lines.")),
        resolve,
    );
    released(&merger);
    released(&sibling);
    let done = f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(done.integrated.len(), 2);
}

#[test]
fn stop_during_forges_conflicted_merge_starts_no_merger_and_leaves_the_branch() {
    let f = Engine::new(implement_only());
    let third = f.add_child("Sibling");
    let merger = f.agents.wire(Some(&format!("{third}:Merger")));
    let second = f.agents.wire(Some("RT-2:Implement"));
    let sibling = f.agents.wire(Some(&format!("{third}:Implement")));
    f.start();
    let second_input = input(&second);
    let sibling_input = input(&sibling);
    play(&second, second_input, "", Some(report("done", "a")), |w| {
        commit(w, "shared.txt", "from RT-2\n")
    });
    f.until(|s| s.integrated.len() == 1);
    released(&second);
    // Stop lands after admission, while Forge merges the tip and finds the conflict.
    let runtime = f.runtime.clone();
    let group_id = f.runtime.snapshot().unwrap().id;
    f.runtime.live.lock().unwrap().publication_probe = Some(Arc::new(super::super::runtime::PublicationProbe {
        admitted: Some(Box::new(move || {
            runtime
                .stop_group(GroupTarget {
                    group_id: group_id.clone(),
                })
                .unwrap();
        })),
        ..Default::default()
    }));
    let candidate = std::sync::Mutex::new(String::new());
    let briefing = play(&sibling, sibling_input, "", Some(report("done", "b")), |w| {
        commit(w, "shared.txt", "from sibling\n");
        *candidate.lock().unwrap() = head(w);
    });
    released(&sibling);
    let stopped = f.until(|s| s.status == GroupStatus::Stopped);
    assert!(
        stopped.assignments.iter().all(|a| a.label != "Merger"),
        "no Merger after Stop"
    );
    assert!(stopped.integration_slot.is_none());
    assert!(merger.try_command().is_none(), "no Merger session launched");
    assert_eq!(
        head(&worktree(&briefing)),
        *candidate.lock().unwrap(),
        "the ticket branch is unchanged"
    );
    f.runtime.live.lock().unwrap().publication_probe = None;
    let w = worktree(&briefing);
    let conflicted = std::fs::read_to_string(w.join("shared.txt")).unwrap();
    assert_blocked_and_untouched(&f, &third, &w, group(&f), "shared.txt", &conflicted);
    abort_and_restart_completes(&f, &third, &w, group(&f), &merger);
}

#[test]
fn a_recorded_rerere_resolution_does_not_hide_the_conflict_from_the_merger() {
    let f = Engine::new(implement_only());
    let third = f.add_child("Sibling");
    let merger = f.agents.wire(Some(&format!("{third}:Merger")));
    let second = f.agents.wire(Some("RT-2:Implement"));
    let sibling = f.agents.wire(Some(&format!("{third}:Implement")));
    f.start();
    let second_input = input(&second);
    let sibling_input = input(&sibling);
    play(&second, second_input, "", Some(report("done", "a")), |w| {
        commit(w, "shared.txt", "from RT-2\n")
    });
    f.until(|s| s.integrated.len() == 1);
    released(&second);
    let tip = f.feature_tip();
    let candidate = std::sync::Mutex::new(String::new());
    play(&sibling, sibling_input, "", Some(report("done", "b")), |w| {
        commit(w, "shared.txt", "from sibling\n");
        let head = head(w);
        // rerere auto-update would stage the replayed resolution, leaving no unmerged paths.
        git(w, &["config", "rerere.enabled", "true"]);
        git(w, &["config", "rerere.autoUpdate", "true"]);
        assert!(
            !crate::orchestration::test_git::fixture_git(w)
                .args(["merge", "-q", &tip])
                .output()
                .unwrap()
                .status
                .success()
        );
        std::fs::write(w.join("shared.txt"), "from RT-2\nfrom sibling\n").unwrap();
        git(w, &["commit", "-qam", "recorded resolution"]);
        git(w, &["reset", "-q", "--hard", &head]);
        *candidate.lock().unwrap() = head;
    });
    let (_, briefing) = input(&merger);
    let w = worktree(&briefing);
    assert_eq!(
        head(&w),
        *candidate.lock().unwrap(),
        "the branch exactly as the implementer left it"
    );
    assert_eq!(
        git(&w, &["rev-parse", "MERGE_HEAD"]),
        tip,
        "Forge's conflicted merge is in progress"
    );
    assert!(
        !git(&w, &["ls-files", "--unmerged"]).is_empty(),
        "the replayed resolution stays unstaged for the Merger"
    );
    let s = f.runtime.snapshot().unwrap();
    assert_eq!(s.integrated.len(), 1, "the conflicted ticket is not published");
    stop(&f, &[&merger, &sibling]);
}

#[test]
fn a_done_run_ending_while_its_merger_works_still_integrates_through_the_merger() {
    let f = Engine::new(implement_only());
    let merger = f.agents.wire(Some("RT-3:Merger"));
    let (third, sibling, _, _) = conflicting_sibling(&f);
    let merger_input = input(&merger);
    sibling.exit();
    let s = f.until(|s| {
        s.assignments
            .iter()
            .any(|a| a.ticket_ref == third && a.label == "Implement" && a.root == RootState::Exited)
    });
    let attention = inspect_attention(&f);
    assert!(
        attention.is_empty(),
        "the done run's result is already handed to integration: {attention:?}"
    );
    assert_ne!(s.status, GroupStatus::Attention);
    play(
        &merger,
        merger_input,
        "",
        Some(report("merged", "Kept both lines.")),
        resolve,
    );
    released(&merger);
    let done = f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(done.integrated.len(), 2, "{third} integrates");
}

/// An Attempt request on the assignment that `pick` finds, at its current input revision.
fn attempt(f: &Engine, pick: impl Fn(&AssignmentSnapshot) -> bool) -> forge_core::Result<GroupSnapshot> {
    let group_id = f.runtime.snapshot().unwrap().id;
    let (assignment_id, revision) = f.runtime.current_worker().read_group(|g| {
        let a = g.iter_assignments().find(|a| pick(a)).unwrap();
        (a.id.clone(), a.input_revision)
    });
    f.runtime.authorize_attempt(AuthorizeAttempt {
        target: AssignmentTarget {
            group_id,
            assignment_id,
        },
        expected_input_revision: revision,
    })
}

#[test]
fn a_done_run_at_attention_cannot_be_rerun_while_its_ticket_holds_the_integration_slot() {
    let f = Engine::new(implement_only());
    let merger = f.agents.wire(Some("RT-3:Merger"));
    let (third, sibling, _, _) = conflicting_sibling(&f);
    let writer = |a: &AssignmentSnapshot| a.ticket_ref == third && a.step.as_ref().is_some_and(|r| !r.merger);
    turn(&merger, "", Some(report("needs_attention", "Which side wins?")), |_| {});
    f.until(|s| s.status == GroupStatus::Attention);
    // Activity after its result puts the idle done run at attention.
    sibling.emit(events::assistant("Still here."));
    f.until(|s| {
        s.assignments
            .iter()
            .any(|a| a.ticket_ref == third && a.label == "Implement" && !a.attention.is_empty())
    });
    released(&sibling);
    f.until(|s| {
        s.assignments
            .iter()
            .any(|a| a.ticket_ref == third && a.label == "Implement" && a.root == RootState::Exited)
    });
    // The Merger's Additional attempt hands the slot back to the done run, which cannot start a fresh Merger.
    attempt(&f, |a| a.step.as_ref().is_some_and(|r| r.merger)).unwrap();
    released(&merger);

    let rerun = attempt(&f, writer);
    assert!(
        rerun
            .as_ref()
            .is_err_and(|e| e.to_string().contains("integration cannot finish")),
        "{rerun:?}"
    );
    stop(&f, &[]);
}

/// Restart never touches a merge in progress: the ticket is blocked with how to recover, the merge and `file` stay.
fn assert_blocked_and_untouched(f: &Engine, third: &str, w: &Path, target: GroupTarget, file: &str, content: &str) {
    let plan = f.runtime.inspect_retained_work(target.clone()).unwrap();
    assert!(
        plan.blocked.get(third).is_some_and(|r| r.contains(&format!(
            "A merge is still in progress in {}. Run `git merge --abort` there",
            w.display()
        ))),
        "{plan:?}"
    );
    assert!(
        f.runtime.continue_retained_work(target, plan).is_err(),
        "nothing else to restart"
    );
    assert!(
        !git(w, &["rev-parse", "MERGE_HEAD"]).is_empty(),
        "the merge stays in progress"
    );
    assert_eq!(std::fs::read_to_string(w.join(file)).unwrap(), content);
}

/// The operator discards the merge; restart then reruns the ticket and its fresh `merger` integrates it.
fn abort_and_restart_completes(f: &Engine, third: &str, w: &Path, target: GroupTarget, merger: &ScriptedWire) {
    git(w, &["merge", "--abort"]);
    let plan = f.runtime.inspect_retained_work(target.clone()).unwrap();
    assert!(plan.problems.is_empty() && plan.blocked.is_empty(), "{plan:?}");
    let rerun = f.agents.wire(Some(&format!("{third}:Implement")));
    f.runtime.continue_retained_work(target, plan).unwrap();
    turn(&rerun, "", Some(report("done", "Again.")), |_| {});
    turn(merger, "", Some(report("merged", "Kept both lines.")), resolve);
    released(merger);
    released(&rerun);
    let done = f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(done.integrated.len(), 2, "restart on retained work recovers");
}

fn group(f: &Engine) -> GroupTarget {
    GroupTarget {
        group_id: f.runtime.snapshot().unwrap().id,
    }
}

#[test]
fn a_retained_merge_of_another_commit_stays_blocked_and_untouched() {
    let f = Engine::new(implement_only());
    let merger = f.agents.wire(Some("RT-3:Merger"));
    let (third, sibling, w, _) = conflicting_sibling(&f);
    input(&merger);
    stop(&f, &[&merger, &sibling]);
    git(&w, &["merge", "--abort"]);
    let other = git(&w, &["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "not Forge's"]);
    git(&w, &["merge", "-q", "--no-ff", "--no-commit", &other]);

    assert_blocked_and_untouched(&f, &third, &w, group(&f), "shared.txt", "from sibling\n");
    assert_eq!(git(&w, &["rev-parse", "MERGE_HEAD"]), other);
}

#[test]
fn restart_after_stop_during_the_merger_stays_blocked_until_the_operator_aborts_the_merge() {
    let f = Engine::new(implement_only());
    let merger = f.agents.wire(Some("RT-3:Merger"));
    let (third, sibling, w, _) = conflicting_sibling(&f);
    input(&merger);
    stop(&f, &[&merger, &sibling]);
    let conflicted = std::fs::read_to_string(w.join("shared.txt")).unwrap();

    assert_blocked_and_untouched(&f, &third, &w, group(&f), "shared.txt", &conflicted);
    let fresh_merger = f.agents.wire(Some(&format!("{third}:Merger")));
    abort_and_restart_completes(&f, &third, &w, group(&f), &fresh_merger);
}

#[test]
fn a_hand_resolution_staged_while_the_merger_needs_attention_survives_stop_and_restart() {
    let f = Engine::new(implement_only());
    let merger = f.agents.wire(Some("RT-3:Merger"));
    let (third, sibling, w, _) = conflicting_sibling(&f);
    turn(&merger, "", Some(report("needs_attention", "Which side wins?")), |_| {});
    f.until(|s| s.status == GroupStatus::Attention);
    std::fs::write(w.join("shared.txt"), "by hand\n").unwrap();
    git(&w, &["add", "shared.txt"]);
    stop(&f, &[&merger, &sibling]);

    assert_blocked_and_untouched(&f, &third, &w, group(&f), "shared.txt", "by hand\n");
    assert!(
        git(&w, &["ls-files", "--unmerged"]).is_empty(),
        "the resolution stays staged"
    );
}

#[test]
fn a_file_added_by_hand_to_forges_merge_stays_blocked_and_untouched() {
    let f = Engine::new(implement_only());
    let merger = f.agents.wire(Some("RT-3:Merger"));
    let (third, sibling, w, _) = conflicting_sibling(&f);
    input(&merger);
    stop(&f, &[&merger, &sibling]);
    std::fs::write(w.join("notes.txt"), "mine\n").unwrap();

    assert_blocked_and_untouched(&f, &third, &w, group(&f), "notes.txt", "mine\n");
}

const DRIFT: &str = "Candidate/comparison changed; its evidence is invalidated.";

/// A done run waiting idle for the integration slot a sibling's Merger holds: the session loop's drift check applies.
/// Commits in its worktree so the check reads a moved head, and lands `change` between that Git read and the locked
/// decision (given the moved head). Returns the run's attention after the decision.
fn drift_after(change: impl Fn(&mut GroupSnapshot, &str, &str) + Send + Sync + 'static) -> Vec<String> {
    let f = Engine::new(implement_only());
    let waiting_ref = f.add_child("Waiting");
    let waiting = f.agents.wire(Some(&format!("{waiting_ref}:Implement")));
    let merger = f.agents.wire(Some("RT-4:Merger"));
    let (_, sibling, _, _) = conflicting_sibling(&f);
    f.until(|s| s.integration_slot.is_some());
    let briefing = play(&waiting, input(&waiting), "", Some(report("done", "c")), |w| {
        commit(w, "waiting.txt", "c\n")
    });
    let worker = f.runtime.current_worker();
    let ready = || {
        worker.read_group(|g| {
            g.iter_assignments()
                .find(|a| a.ticket_ref == waiting_ref && a.result.as_ref().is_some_and(|r| r.candidate_ready))
                .map(|a| a.id.clone())
        })
    };
    f.until(|_| ready().is_some());
    let id = ready().unwrap();
    let (probed, ran) = std::sync::mpsc::channel::<()>();
    let probed = std::sync::Mutex::new(probed);
    let path = worktree(&briefing);
    let (probe_worker, probe_id, probe_path) = (worker.clone(), id.clone(), path.clone());
    f.runtime.live.lock().unwrap().drift_check_probe = Some(Arc::new(move || {
        let moved = git(&probe_path, &["rev-parse", "HEAD"]);
        probe_worker.update(|g| change(g, &probe_id, &moved));
        let _ = probed.lock().unwrap().send(());
    }));
    git(&path, &["commit", "-q", "--allow-empty", "-m", "moved"]);
    ran.recv_timeout(Duration::from_secs(20)).unwrap();
    // Past the next one-second drift check, so any decision it makes has landed.
    std::thread::sleep(Duration::from_millis(1500));
    let attention = worker.read_assignment(&id, |a| a.attention.clone());
    input(&merger);
    stop(&f, &[&waiting, &sibling, &merger]);
    attention
}

#[test]
fn idle_drift_flags_a_moved_head_with_no_intervening_change() {
    assert_eq!(drift_after(|_, _, _| {}), [DRIFT]);
}

#[test]
fn idle_drift_is_dropped_when_the_head_was_re_observed_after_the_git_read() {
    let attention = drift_after(|g, id, moved| {
        let result = g.assignment_mut(id).result.as_mut().unwrap();
        result.observed_git.as_mut().unwrap().head = moved.into();
    });
    assert!(attention.is_empty(), "{attention:?}");
}

#[test]
fn idle_drift_is_dropped_when_the_ticket_integrated_after_the_git_read() {
    let attention = drift_after(|g, id, _| {
        let ticket_ref = g.assignment_by_id(id).unwrap().ticket_ref.clone();
        g.integrated.push(IntegratedOutcome {
            tracking_discrepancy: None,
            ticket_ref,
            assignment_id: id.into(),
            base: String::new(),
            head: String::new(),
            no_change: false,
        });
    });
    assert!(attention.is_empty(), "{attention:?}");
}
