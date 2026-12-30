//! Workflow engine: restarting a stopped group on its retained work skips integrated tickets, restarts every other
//! ticket workflow and the combined workflow from its first step, and never reruns a finished preparation.
use super::workflow::{Engine, commit, implement_and_review, input, play, released, report, stop, turn, worktree};
use super::workflow_parts::{combined, engine, prepare};
use super::*;

/// Inspects the stopped group and restarts it on its retained work.
#[track_caller]
pub(super) fn restart(f: &Engine) -> (RetainedWorkPlan, GroupSnapshot) {
    let target = GroupTarget {
        group_id: f.runtime.snapshot().unwrap().id,
    };
    let plan = f.runtime.inspect_retained_work(target.clone()).unwrap();
    assert!(plan.problems.is_empty(), "{plan:?}");
    let next = f.runtime.continue_retained_work(target, plan.clone()).unwrap();
    (plan, next)
}

fn roles(f: &Engine) -> Vec<String> {
    f.agents.launches().into_iter().map(|(_, role)| role).collect()
}

#[test]
fn restart_skips_integrated_tickets_and_restarts_every_other_ticket_workflow_fresh_on_its_retained_branch() {
    let f = Engine::new(implement_and_review());
    let third = f.add_child("Sibling");
    let second = f.agents.wire(Some("RT-2:Implement"));
    let second_review = f.agents.wire(Some("RT-2:Review"));
    let sibling = f.agents.wire(Some(&format!("{third}:Implement")));
    let sibling_review = f.agents.wire(Some(&format!("{third}:Review")));
    f.start();
    let (second_input, sibling_input) = (input(&second), input(&sibling));
    play(&second, second_input, "", Some(report("done", "a")), |w| {
        commit(w, "a.txt", "a\n")
    });
    turn(&second_review, "", Some(report("approved", "Fine.")), |_| {});
    f.until(|s| s.integrated.len() == 1);
    released(&second);
    released(&second_review);
    let first = play(&sibling, sibling_input, "", Some(report("done", "b")), |w| {
        commit(w, "b.txt", "b\n")
    });
    input(&sibling_review);
    stop(&f, &[&sibling, &sibling_review]);

    let implement = f.agents.wire(Some(&format!("{third}:Implement")));
    let review = f.agents.wire(Some(&format!("{third}:Review")));
    let (plan, next) = restart(&f);
    assert_eq!(plan.integrated, ["RT-2"]);
    let workflow = f.store.default_workflow("RT").unwrap();
    assert_eq!(
        (&next.workflow_id, &next.workflow_name),
        (&workflow.id, &workflow.name),
        "the continued group names its workflow"
    );
    assert!(plan.reusable.contains_key(&third), "{plan:?}");
    assert_eq!(
        next.native
            .profiles
            .iter()
            .map(|p| p.label.as_str())
            .collect::<Vec<_>>(),
        ["Ticket · Implement", "Ticket · Review", "Integration · Merger"],
        "restart checks every step"
    );
    let briefing = turn(&implement, "", Some(report("done", "Again.")), |w| {
        assert_eq!(
            std::fs::read_to_string(w.join("b.txt")).unwrap(),
            "b\n",
            "on its retained branch"
        );
        commit(w, "c.txt", "c\n")
    });
    assert!(briefing.starts_with("Step: Implement\n"), "{briefing}");
    assert_eq!(worktree(&briefing), worktree(&first), "in its retained worktree");
    turn(&review, "", Some(report("approved", "Fine.")), |_| {});
    released(&implement);
    released(&review);

    let done = f.disposed();
    assert_eq!(done.integrated.len(), 2);
    assert!(!worktree(&first).exists(), "the continued ticket is disposed");
    assert_eq!(
        roles(&f)[4..],
        ["Implement", "Review"],
        "the integrated ticket is skipped"
    );
    assert!(f.feature_has("c.txt"));
}

#[test]
fn restart_runs_the_combined_workflow_from_its_first_step() {
    let f = engine(vec![], combined());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let polish = f.agents.wire(Some("feature:Polish"));
    let verify = f.agents.wire(Some("feature:Verify"));
    f.start();
    turn(&implementer, "", Some(report("done", "a")), |w| {
        commit(w, "a.txt", "a\n")
    });
    released(&implementer);
    turn(&polish, "", Some(report("done", "Polished.")), |w| {
        commit(w, "polish.txt", "polish\n")
    });
    input(&verify);
    stop(&f, &[&polish, &verify]);

    let polish = f.agents.wire(Some("feature:Polish"));
    let verify = f.agents.wire(Some("feature:Verify"));
    let (plan, _) = restart(&f);
    assert!(plan.combined_verification && plan.reusable.is_empty(), "{plan:?}");
    let briefing = turn(&polish, "", Some(report("done", "Polished again.")), |w| {
        assert!(w.join("polish.txt").exists(), "on the recorded feature tip")
    });
    assert!(briefing.starts_with("Step: Polish\n"), "{briefing}");
    turn(&verify, "", Some(report("passed", "Green.")), |_| {});
    released(&polish);
    released(&verify);
    f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(roles(&f), ["Implement", "Polish", "Verify", "Polish", "Verify"]);
}

#[test]
fn restart_does_not_rerun_preparation_once_a_ticket_branch_exists() {
    let f = engine(prepare(), vec![]);
    let preparation = f.agents.wire(Some("feature:Prepare"));
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    f.start();
    turn(&preparation, "", Some(report("done", "Scaffolded.")), |w| {
        commit(w, "shared.txt", "shared\n")
    });
    released(&preparation);
    input(&implementer);
    stop(&f, &[&implementer]);

    let implementer = f.agents.wire(Some("RT-2:Implement"));
    restart(&f);
    turn(&implementer, "", Some(report("done", "Done.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    released(&implementer);
    let done = f.disposed();
    assert_eq!(roles(&f), ["Prepare", "Implement", "Implement"]);
    assert_eq!(
        git(
            f.repository(),
            &[
                "log",
                "--format=%s",
                &done.feature.unwrap().reference,
                "--",
                "shared.txt"
            ]
        ),
        "shared.txt",
        "preparation's commit is not duplicated"
    );
}

#[test]
fn restart_skips_a_preparation_added_after_ticket_branches_exist() {
    let f = engine(vec![], vec![]);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    f.start();
    input(&implementer);
    stop(&f, &[&implementer]);
    let settings = f.store.project_execution_settings("RT").unwrap();
    f.store
        .update_project_execution_settings(forge_core::UpdateProjectExecutionSettings {
            project_prefix: "RT".into(),
            workflow_id: f.store.default_workflow("RT").unwrap().id,
            request_key: super::super::runtime::identity(),
            expected_revision: settings.revision,
            workflow: forge_core::Workflow {
                preparation: prepare(),
                ..settings.workflow
            },
        })
        .unwrap();

    let implementer = f.agents.wire(Some("RT-2:Implement"));
    restart(&f);
    turn(&implementer, "", Some(report("done", "Done.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    released(&implementer);
    f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(
        roles(&f),
        ["Implement", "Implement"],
        "the ticket branch would never get its commits"
    );
}

#[test]
fn a_step_that_committed_before_stop_restarts_from_its_first_step_at_the_new_branch_head() {
    let f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let review = f.agents.wire(Some("RT-2:Review"));
    f.start();
    let (id, text) = input(&implementer);
    implementer.emit(super::super::scripted_session::events::ack(
        &id,
        super::super::session_protocol::Disposition::Started,
    ));
    let branch = worktree(&text);
    commit(&branch, "a.txt", "a\n");
    let head = git(&branch, &["rev-parse", "HEAD"]);
    stop(&f, &[&implementer]);

    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let (plan, _) = restart(&f);
    assert_eq!(plan.reusable.get("RT-2"), Some(&head), "{plan:?}");
    let briefing = turn(&implementer, "", Some(report("done", "Finished.")), |w| {
        assert_eq!(w, branch);
        assert!(w.join("a.txt").exists(), "the restart keeps the unsettled commit");
        commit(w, "b.txt", "b\n")
    });
    assert!(briefing.starts_with("Step: Implement\n"), "{briefing}");
    turn(&review, "", Some(report("approved", "Fine.")), |_| {});
    released(&implementer);
    released(&review);
    f.disposed();
    assert!(f.feature_has("a.txt") && f.feature_has("b.txt"));
}

#[test]
fn a_rewritten_retained_branch_stays_blocked() {
    let f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let review = f.agents.wire(Some("RT-2:Review"));
    f.start();
    let briefing = turn(&implementer, "", Some(report("done", "a")), |w| {
        commit(w, "a.txt", "a\n")
    });
    input(&review);
    stop(&f, &[&implementer, &review]);
    git(&worktree(&briefing), &["commit", "--amend", "-qm", "rewritten"]);

    let target = GroupTarget {
        group_id: f.runtime.snapshot().unwrap().id,
    };
    let plan = f.runtime.inspect_retained_work(target).unwrap();
    assert!(plan.reusable.is_empty(), "{plan:?}");
    assert!(plan.blocked["RT-2"].contains("diverged"), "{plan:?}");
}

#[test]
fn a_combined_step_that_committed_before_stop_restarts_at_the_new_feature_head() {
    let f = engine(vec![], combined());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let polish = f.agents.wire(Some("feature:Polish"));
    f.start();
    turn(&implementer, "", Some(report("done", "a")), |w| {
        commit(w, "a.txt", "a\n")
    });
    released(&implementer);
    turn(&polish, "", Some(report("needs_attention", "Which style?")), |w| {
        commit(w, "polish.txt", "polish\n")
    });
    f.until(|s| s.status == GroupStatus::Attention);
    stop(&f, &[&polish]);

    let polish = f.agents.wire(Some("feature:Polish"));
    let verify = f.agents.wire(Some("feature:Verify"));
    restart(&f);
    turn(&polish, "", Some(report("done", "Polished.")), |w| {
        assert!(w.join("polish.txt").exists(), "the restart keeps the unrouted commit")
    });
    turn(&verify, "", Some(report("passed", "Green.")), |_| {});
    released(&polish);
    released(&verify);
    f.disposed();
    assert!(f.feature_has("polish.txt"));
}

#[test]
fn a_restart_after_a_stop_before_any_ticket_started_moves_the_parent_to_in_progress() {
    let f = Engine::new(implement_and_review());
    let runtime = f.runtime.clone();
    f.runtime.live.lock().unwrap().before_feature_creation = Some(Arc::new(move || {
        let group_id = runtime.snapshot().unwrap().id;
        runtime.stop_group(GroupTarget { group_id }).unwrap();
    }));
    f.start();
    f.until(|s| s.status == GroupStatus::Stopped);
    assert_eq!(f.store.get_ticket("RT-1").unwrap().ticket.stage, Stage::Todo);

    let implementer = f.agents.wire(Some("RT-2:Implement"));
    restart(&f);
    input(&implementer);
    assert_eq!(f.store.get_ticket("RT-1").unwrap().ticket.stage, Stage::InProgress);
    stop(&f, &[&implementer]);
}

#[test]
fn continuing_uses_the_saved_steps_of_the_workflow_the_group_ran_and_only_saving_that_one_makes_the_plan_stale() {
    let f = queue::queue_fixture();
    let one = queue::root(&f, "RT", "One");
    let small = queue_workflow::workflow(&f, "Small fix", "Patch");
    let standard = f.store.default_workflow("RT").unwrap();
    let first = queue_workflow::agent(&f, &one, "Patch");
    queue::add_request(&f, queue_workflow::on(&f, &one, &small.id))
        .unwrap()
        .unwrap();
    input(&first);
    stop(&f, &[&first]);

    let target = GroupTarget {
        group_id: f.runtime.snapshot().unwrap().id,
    };
    let stale = f.runtime.inspect_retained_work(target.clone()).unwrap();
    assert_eq!(stale.workflow_name, "Small fix");
    queue_workflow::save(&f, &small.id, queue_workflow::steps("Polish"));
    assert!(f.runtime.continue_retained_work(target.clone(), stale).is_err());
    assert!(queue::live(&f).is_empty(), "nothing starts on a stale plan");

    let plan = f.runtime.inspect_retained_work(target.clone()).unwrap();
    queue_workflow::save(&f, &standard.id, queue_workflow::steps("Build"));
    let polish = queue_workflow::agent(&f, &one, "Polish");
    let next = f.runtime.continue_retained_work(target, plan).unwrap();
    assert_eq!((next.workflow_id, next.workflow_name), (small.id, "Small fix".into()));
    input(&polish);
    stop(&f, &[&polish]);
}

#[test]
fn continuing_after_the_workflow_was_deleted_uses_the_groups_own_copy_and_a_plan_from_before_is_stale() {
    let f = queue::queue_fixture();
    let one = queue::root(&f, "RT", "One");
    let small = queue_workflow::workflow(&f, "Small fix", "Patch");
    let first = queue_workflow::agent(&f, &one, "Patch");
    queue::add_request(&f, queue_workflow::on(&f, &one, &small.id))
        .unwrap()
        .unwrap();
    input(&first);
    stop(&f, &[&first]);

    let target = GroupTarget {
        group_id: f.runtime.snapshot().unwrap().id,
    };
    let stale = f.runtime.inspect_retained_work(target.clone()).unwrap();
    assert!(!stale.own_copy);
    queue_workflow::delete(&f.runtime, &small.id).unwrap();
    assert!(f.runtime.continue_retained_work(target.clone(), stale).is_err());
    assert!(queue::live(&f).is_empty(), "nothing starts on a stale plan");

    let plan = f.runtime.inspect_retained_work(target.clone()).unwrap();
    assert_eq!((&*plan.workflow_name, plan.own_copy), ("Small fix", true));
    assert!(plan.problems.is_empty(), "{plan:?}");
    // A new workflow under the free name is another workflow.
    queue_workflow::workflow(&f, "Small Fix", "Polish");
    let again = queue_workflow::agent(&f, &one, "Patch");
    let next = f.runtime.continue_retained_work(target, plan).unwrap();
    assert_eq!((next.workflow_id, next.workflow_name), (small.id, "Small fix".into()));
    input(&again);
    stop(&f, &[&again]);
}
