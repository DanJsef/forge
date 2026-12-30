//! Workflow engine: the preparation workflow before the tickets and the combined workflow after the last
//! integration, both in the feature worktree.
use super::workflow::{Engine, commit, input, play, released, report, step, turn, worktree};
use super::*;
use forge_core::{StepRole, Workflow, WorkflowStep};

fn implement_only() -> Vec<WorkflowStep> {
    vec![step(
        "Implement",
        StepRole::Implementer,
        "Implement the ticket.",
        &[("done", None)],
    )]
}

/// An engine whose workflow has the given preparation and combined parts around `implement_only`.
pub(super) fn engine(preparation: Vec<WorkflowStep>, combined: Vec<WorkflowStep>) -> Engine {
    let f = Engine::new(implement_only());
    let settings = f.store.project_execution_settings("RT").unwrap();
    f.store
        .update_project_execution_settings(forge_core::UpdateProjectExecutionSettings {
            project_prefix: "RT".into(),
            workflow_id: f.store.default_workflow("RT").unwrap().id,
            request_key: super::super::runtime::identity(),
            expected_revision: settings.revision,
            workflow: Workflow {
                preparation,
                ticket: implement_only(),
                combined,
                ..Workflow::default()
            },
        })
        .unwrap();
    f
}

pub(super) fn prepare() -> Vec<WorkflowStep> {
    vec![step(
        "Prepare",
        StepRole::Implementer,
        "Add the shared scaffolding.",
        &[("done", None)],
    )]
}

#[test]
fn preparation_runs_first_in_the_feature_worktree_and_every_ticket_starts_from_its_commits_and_summary() {
    let f = engine(prepare(), vec![]);
    let third = f.add_child("Sibling");
    let preparation = f.agents.wire(Some("feature:Prepare"));
    let second = f.agents.wire(Some("RT-2:Implement"));
    let sibling = f.agents.wire(Some(&format!("{third}:Implement")));
    f.start();

    let prepared = turn(
        &preparation,
        "",
        Some(report("done", "Scaffolding is in shared.txt.")),
        |w| commit(w, "shared.txt", "shared\n"),
    );
    assert_eq!(f.agents.launches().len(), 1, "no ticket starts while preparation runs");
    let group = f.runtime.snapshot().unwrap();
    assert_eq!(
        worktree(&prepared),
        Path::new(&group.feature.unwrap().path),
        "preparation runs in the feature worktree"
    );
    assert!(prepared.contains("Ticket: RT-1"), "{prepared}");
    released(&preparation);

    for agent in [&second, &sibling] {
        let briefing = play(agent, input(agent), "", Some(report("done", "Built on it.")), |w| {
            assert_eq!(
                std::fs::read_to_string(w.join("shared.txt")).unwrap(),
                "shared\n",
                "the ticket branch is cut after preparation"
            );
            commit(
                w,
                &format!("{}.txt", w.file_name().unwrap().to_str().unwrap()),
                "work\n",
            )
        });
        assert!(
            briefing.contains("Summary from the previous step:\nScaffolding is in shared.txt.\n"),
            "{briefing}"
        );
        f.until(|s| s.integrated.iter().any(|o| briefing.contains(&o.ticket_ref)));
        released(agent);
    }
    let done = f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(done.integrated.len(), 2);
    assert_eq!(
        f.agents
            .launches()
            .iter()
            .map(|(_, role)| role.as_str())
            .collect::<Vec<_>>(),
        ["Prepare", "Implement", "Implement"]
    );
}

#[test]
fn an_empty_preparation_is_skipped() {
    let f = engine(vec![], vec![]);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    f.start();
    let briefing = turn(&implementer, "", Some(report("done", "Done.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    assert!(!briefing.contains("Summary from the previous step"), "{briefing}");
    released(&implementer);
    f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(f.agents.launches().len(), 1, "the ticket starts first");
}

#[test]
fn preparation_needs_attention_holds_every_ticket_back() {
    let f = engine(prepare(), vec![]);
    let preparation = f.agents.wire(Some("feature:Prepare"));
    f.start();
    turn(
        &preparation,
        "",
        Some(report("needs_attention", "Which framework?")),
        |_| {},
    );
    f.until(|s| s.status == GroupStatus::Attention);
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(f.agents.launches().len(), 1, "no ticket starts");
    f.stop(&preparation);
}

pub(super) fn combined() -> Vec<WorkflowStep> {
    vec![
        step(
            "Polish",
            StepRole::Implementer,
            "Polish the combined result.",
            &[("done", Some("Verify"))],
        ),
        step(
            "Verify",
            StepRole::Reviewer,
            "Run the full suites.",
            &[("passed", None)],
        ),
    ]
}

#[test]
fn combined_starts_after_the_last_integration_on_the_feature_tip_and_its_done_completes_the_group() {
    let f = engine(vec![], combined());
    let third = f.add_child("Sibling");
    let second = f.agents.wire(Some("RT-2:Implement"));
    let sibling = f.agents.wire(Some(&format!("{third}:Implement")));
    let polish = f.agents.wire(Some("feature:Polish"));
    let verify = f.agents.wire(Some("feature:Verify"));
    f.start();
    let second_input = input(&second);
    let sibling_input = input(&sibling);
    play(&second, second_input, "", Some(report("done", "a")), |w| {
        commit(w, "a.txt", "a\n")
    });
    f.until(|s| s.integrated.len() == 1);
    released(&second);
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(f.agents.launches().len(), 2, "combined waits for every ticket");
    play(&sibling, sibling_input, "", Some(report("done", "b")), |w| {
        commit(w, "b.txt", "b\n")
    });
    released(&sibling);

    let tip = f.until(|s| s.integrated.len() == 2);
    let feature = Path::new(&tip.feature.unwrap().path).to_owned();
    let polished = turn(&polish, "", Some(report("done", "Polished.")), |w| {
        assert_eq!(w, feature, "combined runs in the feature worktree");
        assert!(
            w.join("a.txt").exists() && w.join("b.txt").exists(),
            "on the feature tip"
        );
        commit(w, "polish.txt", "polish\n")
    });
    for expected in ["Ticket: RT-1", "RT-2", third.as_str()] {
        assert!(polished.contains(expected), "missing {expected:?} in {polished}");
    }
    assert_eq!(
        f.runtime.snapshot().unwrap().status,
        GroupStatus::Running,
        "combined has not reached done"
    );
    let verified = turn(&verify, "", Some(report("passed", "Green.")), |_| {});
    assert!(verified.contains("Polished."), "{verified}");
    released(&polish);
    released(&verify);

    let done = f.disposed();
    assert_eq!(Path::new(&done.feature.unwrap().path), feature);
    assert!(
        f.feature_has("polish.txt"),
        "combined commits stay on the feature branch"
    );
}

#[test]
fn combined_needs_attention_puts_the_group_in_needs_attention() {
    let f = engine(vec![], combined());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let polish = f.agents.wire(Some("feature:Polish"));
    f.start();
    turn(&implementer, "", Some(report("done", "a")), |w| {
        commit(w, "a.txt", "a\n")
    });
    released(&implementer);
    turn(&polish, "", Some(report("needs_attention", "Unsure.")), |_| {});
    let attention = f.until(|s| s.status == GroupStatus::Attention);
    assert_eq!(attention.integrated.len(), 1);
    f.stop(&polish);
}

#[test]
fn a_parallel_reviewer_ending_the_combined_workflow_releases_every_target_and_completes_the_group() {
    let mut verify = step("Verify", StepRole::Reviewer, "", &[("passed", None)]);
    verify.targets = ["Standards", "Spec"]
        .map(|name| forge_core::StepTarget {
            name: name.into(),
            target: format!("Check the {name}."),
            agent: None,
        })
        .into();
    let f = engine(vec![], vec![verify]);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let standards = f.agents.wire(Some("feature:Verify · Standards"));
    let spec = f.agents.wire(Some("feature:Verify · Spec"));
    f.start();
    turn(&implementer, "", Some(report("done", "a")), |w| {
        commit(w, "a.txt", "a\n")
    });
    released(&implementer);
    let (standards_input, spec_input) = (input(&standards), input(&spec));
    play(
        &standards,
        standards_input,
        "",
        Some(report("passed", "Clean.")),
        |_| {},
    );
    play(&spec, spec_input, "", Some(report("passed", "Matches.")), |_| {});
    released(&standards);
    released(&spec);
    f.until(|s| s.status == GroupStatus::Completed);
}

#[test]
fn an_empty_combined_completes_the_group_right_after_the_last_integration() {
    let f = engine(vec![], vec![]);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    f.start();
    turn(&implementer, "", Some(report("done", "a")), |w| {
        commit(w, "a.txt", "a\n")
    });
    released(&implementer);
    f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(f.agents.launches().len(), 1);
}

#[test]
fn a_feature_worktree_changed_after_the_combined_workflow_needs_attention_until_it_is_clean() {
    let polish_only = vec![step(
        "Polish",
        StepRole::Implementer,
        "Polish the combined result.",
        &[("done", None)],
    )];
    let f = engine(vec![], polish_only);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let polish = f.agents.wire(Some("feature:Polish"));
    f.start();
    turn(&implementer, "", Some(report("done", "a")), |w| {
        commit(w, "a.txt", "a\n")
    });
    released(&implementer);
    let briefing = turn(&polish, "", Some(report("done", "Polished.")), |_| {});
    f.until(|s| {
        s.assignments
            .iter()
            .any(|a| a.label == "Polish" && a.activity == "workflow done")
    });
    let stray = worktree(&briefing).join("watcher.log");
    std::fs::write(&stray, "left running\n").unwrap();
    released(&polish);

    let stalled = f.until(|s| s.status == GroupStatus::Attention);
    assert_eq!(stalled.attention.len(), 1, "{:?}", stalled.attention);
    assert!(
        stalled.attention[0].contains("cannot complete"),
        "{:?}",
        stalled.attention
    );
    std::fs::remove_file(stray).unwrap();
    let done = f.until(|s| s.status == GroupStatus::Completed);
    assert!(done.attention.is_empty(), "{:?}", done.attention);
}
