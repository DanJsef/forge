//! Each queued group runs the workflow it was queued with, and depends on no other (ADR 0021).
use super::queue::{
    add_request, deliver, entry_state, implementer, live, queue_fixture, reject_next_start, request, root,
    stop_and_dismiss, until, waiting,
};
use super::workflow::{Engine, input, step};
use super::*;
use forge_core::{
    CreateWorkflow, DeleteWorkflow, MakeDefaultWorkflow, ProjectWorkflow, RenameWorkflow, StepRole, Workflow,
};

/// One ticket step, named so that its agent can be told from another workflow's.
pub(super) fn steps(name: &str) -> Workflow {
    Workflow {
        ticket: vec![step(name, StepRole::Implementer, "Do it.", &[("done", None)])],
        combined: vec![],
        ..Workflow::default()
    }
}

pub(super) fn save(f: &Engine, id: &str, workflow: Workflow) {
    let request = forge_core::UpdateProjectExecutionSettings {
        project_prefix: "RT".into(),
        workflow_id: id.into(),
        request_key: super::super::runtime::identity(),
        expected_revision: f.store.workflow("RT", id).unwrap().revision,
        workflow,
    };
    f.store.update_project_execution_settings(request).unwrap();
}

/// Another workflow of the project, whose only ticket step is `step`.
pub(super) fn workflow(f: &Engine, name: &str, step: &str) -> ProjectWorkflow {
    let request = CreateWorkflow {
        project_prefix: "RT".into(),
        request_key: name.into(),
        name: name.into(),
        source_workflow_id: None,
    };
    let id = f.store.create_workflow(request).unwrap().workflow.id;
    save(f, &id, steps(step));
    f.store.workflow("RT", &id).unwrap()
}

fn rename(f: &Engine, id: &str, name: &str) {
    let request = RenameWorkflow {
        project_prefix: "RT".into(),
        workflow_id: id.into(),
        request_key: super::super::runtime::identity(),
        name: name.into(),
    };
    f.store.rename_workflow(request).unwrap();
}

fn make_default(f: &Engine, id: &str) {
    let request = MakeDefaultWorkflow {
        project_prefix: "RT".into(),
        workflow_id: id.into(),
        request_key: super::super::runtime::identity(),
    };
    f.store.make_default_workflow(request).unwrap();
}

pub(super) fn delete(runtime: &Orchestration, id: &str) -> forge_core::Result<()> {
    let request = DeleteWorkflow {
        project_prefix: "RT".into(),
        workflow_id: id.into(),
        request_key: super::super::runtime::identity(),
    };
    runtime.delete_workflow(request).map(drop)
}

pub(super) fn on(f: &Engine, ticket: &str, workflow_id: &str) -> PrepareLaunch {
    PrepareLaunch {
        workflow_id: workflow_id.into(),
        ..request(f, ticket)
    }
}

pub(super) fn agent(f: &Engine, ticket: &str, step: &str) -> super::super::scripted_session::ScriptedWire {
    f.agents.wire(Some(&format!("{ticket}:{step}")))
}

/// Steps no agent can run: their reasoning is unsupported.
fn broken(name: &str) -> Workflow {
    let mut workflow = steps(name);
    workflow.ticket[0].reasoning = Some("max".into());
    workflow
}

#[test]
fn a_group_runs_the_workflow_it_was_queued_with_at_once_and_after_waiting_with_the_steps_saved_by_then() {
    let f = queue_fixture();
    let (one, two) = (root(&f, "RT", "One"), root(&f, "RT", "Two"));
    let small = workflow(&f, "Small fix", "Patch");
    let first_agent = agent(&f, &one, "Patch");
    let first = add_request(&f, on(&f, &one, &small.id)).unwrap().unwrap();
    assert_eq!(
        (&first.workflow_id, &first.workflow_name),
        (&small.id, &"Small fix".to_owned())
    );
    input(&first_agent);

    assert!(add_request(&f, on(&f, &two, &small.id)).unwrap().is_none());
    let queue = f.runtime.work_group_queue("RT").unwrap();
    assert_eq!(queue.entries[0].group.workflow_id, small.id);
    let named: Vec<_> = queue.workflows.iter().map(|w| w.name.as_str()).collect();
    assert_eq!(named, ["Standard", "Small fix"]);
    save(&f, &small.id, steps("Polish"));
    let second_agent = agent(&f, &two, "Polish");
    stop_and_dismiss(&f, &first, &first_agent);
    until(&f, "the waiting group starts", || live(&f) == [two.clone()]);
    input(&second_agent);
    assert_eq!(f.runtime.live_groups()[0].workflow_id, small.id);
}

#[test]
fn the_setup_check_reports_only_the_chosen_workflows_problems() {
    let f = queue_fixture();
    let one = root(&f, "RT", "One");
    let small = workflow(&f, "Small fix", "Patch");
    let standard = f.store.default_workflow("RT").unwrap();
    save(&f, &small.id, broken("Patch"));
    let chosen = f.runtime.prepare_launch(on(&f, &one, &small.id)).unwrap();
    assert!(chosen.problems.join(" ").contains("'max' is unsupported"));
    let other = f.runtime.prepare_launch(on(&f, &one, &standard.id)).unwrap();
    assert!(other.problems.is_empty(), "{:?}", other.problems);
}

#[test]
fn an_edit_changes_the_entrys_workflow_and_keeps_its_place() {
    let f = queue_fixture();
    let [one, two, three] = ["One", "Two", "Three"].map(|t| root(&f, "RT", t));
    let small = workflow(&f, "Small fix", "Patch");
    let first_agent = implementer(&f, &one);
    let first = add_request(&f, request(&f, &one)).unwrap().unwrap();
    input(&first_agent);
    add_request(&f, request(&f, &two)).unwrap();
    add_request(&f, request(&f, &three)).unwrap();
    let prepared = f.runtime.prepare_launch(on(&f, &two, &small.id)).unwrap();
    f.runtime
        .edit_queued_work_group(StartGroup {
            preparation_id: prepared.id,
        })
        .unwrap();
    assert_eq!(waiting(&f, "RT"), [two.clone(), three]);

    let second_agent = agent(&f, &two, "Patch");
    stop_and_dismiss(&f, &first, &first_agent);
    until(&f, "the edited group starts", || live(&f) == [two.clone()]);
    input(&second_agent);
}

#[test]
fn saving_another_workflow_leaves_a_start_alone_and_saving_its_own_rejects_it() {
    for own in [false, true] {
        let f = queue_fixture();
        let one = root(&f, "RT", "One");
        let small = workflow(&f, "Small fix", "Patch");
        let first_agent = agent(&f, &one, "Patch");
        let saved = if own {
            small.id.clone()
        } else {
            f.store.default_workflow("RT").unwrap().id
        };
        let prepared = f.runtime.prepare_launch(on(&f, &one, &small.id)).unwrap();
        save(&f, &saved, steps("Polish"));
        let second_agent = agent(&f, &one, "Polish");
        let started = f
            .runtime
            .queue_work_group(StartGroup {
                preparation_id: prepared.id.clone(),
            })
            .unwrap()
            .unwrap();
        if own {
            until(&f, "the group starts again with the saved steps", || {
                f.runtime.advance_queues();
                live(&f) == [one.clone()] && f.runtime.live_groups()[0].id != started.id
            });
            input(&second_agent);
        } else {
            input(&first_agent);
            assert_eq!(f.runtime.live_groups()[0].id, started.id);
        }
    }
}

#[test]
fn an_entry_that_could_not_start_is_tried_again_when_its_own_workflow_is_saved_and_not_another() {
    let f = queue_fixture();
    let one = root(&f, "RT", "One");
    let small = workflow(&f, "Small fix", "Patch");
    save(&f, &small.id, broken("Patch"));
    f.store
        .queue_work_group(forge_core::QueueWorkGroup {
            ticket_ref: one.clone(),
            starting_ref: "HEAD".into(),
            feature_branch: "feature/one".into(),
            workflow_id: small.id.clone(),
        })
        .unwrap();
    f.runtime.advance_queues();
    until(&f, "the entry cannot start", || entry_state(&f, &one).1.is_some());

    let checked = *f.agents.checks.lock().unwrap();
    save(&f, &f.store.default_workflow("RT").unwrap().id, steps("Polish"));
    f.runtime.advance_queues();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(*f.agents.checks.lock().unwrap(), checked);

    let agent = agent(&f, &one, "Patch");
    save(&f, &small.id, steps("Patch"));
    f.runtime.advance_queues();
    until(&f, "the entry starts", || live(&f) == [one.clone()]);
    input(&agent);
}

#[test]
fn a_rejected_start_returns_with_its_workflow_and_is_not_tried_again_for_another() {
    let f = queue_fixture();
    let one = root(&f, "RT", "One");
    let small = workflow(&f, "Small fix", "Patch");
    let lock = reject_next_start(&f, &format!("feature/{one}"));
    add_request(&f, on(&f, &one, &small.id)).unwrap();
    until(&f, "the start is rejected", || entry_state(&f, &one).1.is_some());
    let returned = f.runtime.work_group_queue("RT").unwrap().entries.remove(0).group;
    assert_eq!(returned.workflow_id, small.id);

    // The cause is gone, but nothing Forge watches for this entry has changed.
    std::fs::remove_file(lock).unwrap();
    save(&f, &f.store.default_workflow("RT").unwrap().id, steps("Polish"));
    f.runtime.advance_queues();
    std::thread::sleep(Duration::from_millis(500));
    assert!(live(&f).is_empty());

    let agent = agent(&f, &one, "Build");
    save(&f, &small.id, steps("Build"));
    f.runtime.advance_queues();
    until(&f, "the entry starts", || live(&f) == [one.clone()]);
    input(&agent);
}

#[test]
fn a_missing_workflow_or_one_of_another_project_is_refused_with_a_message_to_choose_another() {
    let f = queue_fixture();
    let one = root(&f, "RT", "One");
    f.store
        .create_project(CreateProject {
            request_key: "other project".into(),
            prefix: "OT".into(),
            name: "Other".into(),
        })
        .unwrap();
    let foreign = f.store.default_workflow("OT").unwrap().id;
    for id in ["gone", &foreign] {
        let refused = f.runtime.prepare_launch(on(&f, &one, id)).unwrap_err();
        assert!(
            refused.message.contains("Choose another workflow"),
            "{}",
            refused.message
        );
    }
    assert!(waiting(&f, "RT").is_empty());
}

#[test]
fn renaming_or_making_default_during_a_start_leaves_it_alone_and_a_running_group_keeps_its_name() {
    let f = queue_fixture();
    let one = root(&f, "RT", "One");
    let small = workflow(&f, "Small fix", "Patch");
    let agent = agent(&f, &one, "Patch");
    let prepared = f.runtime.prepare_launch(on(&f, &one, &small.id)).unwrap();
    make_default(&f, &small.id);
    rename(&f, &small.id, "Hotfix");
    let started = f
        .runtime
        .queue_work_group(StartGroup {
            preparation_id: prepared.id,
        })
        .unwrap()
        .unwrap();
    input(&agent);
    rename(&f, &small.id, "Quick");
    let group = f.runtime.live_groups().remove(0);
    assert_eq!((group.id, group.workflow_name), (started.id, started.workflow_name));
    assert_eq!(f.runtime.work_group_queue("RT").unwrap().workflows[0].name, "Quick");
}

#[test]
fn a_waiting_entry_runs_the_workflow_it_was_queued_with_after_the_default_changes() {
    let f = queue_fixture();
    let (one, two) = (root(&f, "RT", "One"), root(&f, "RT", "Two"));
    let standard = f.store.default_workflow("RT").unwrap();
    let small = workflow(&f, "Small fix", "Patch");
    let first_agent = implementer(&f, &one);
    let first = add_request(&f, request(&f, &one)).unwrap().unwrap();
    input(&first_agent);
    assert!(add_request(&f, on(&f, &two, &standard.id)).unwrap().is_none());
    make_default(&f, &small.id);
    let queue = f.runtime.work_group_queue("RT").unwrap();
    assert_eq!(queue.workflows[0].id, small.id);
    assert_eq!(queue.entries[0].group.workflow_id, standard.id);

    let second_agent = implementer(&f, &two);
    stop_and_dismiss(&f, &first, &first_agent);
    until(&f, "the waiting group starts", || live(&f) == [two.clone()]);
    input(&second_agent);
    assert_eq!(f.runtime.live_groups()[0].workflow_id, standard.id);
}

#[test]
fn a_workflow_is_not_deleted_while_a_group_starts_on_it_and_a_rejected_start_returns_with_it() {
    let f = queue_fixture();
    let (one, two) = (root(&f, "RT", "One"), root(&f, "RT", "Two"));
    let small = workflow(&f, "Small fix", "Patch");
    reject_next_start(&f, &format!("feature/{one}"));
    let reject = f.runtime.live.lock().unwrap().before_feature_creation.take().unwrap();
    let (runtime, id, second) = (f.runtime.clone(), small.id.clone(), on(&f, &two, &small.id));
    let refusals = Arc::new(Mutex::new(vec![]));
    let seen = refusals.clone();
    f.runtime.live.lock().unwrap().before_feature_creation = Some(Arc::new(move || {
        let refused = || seen.lock().unwrap().push(delete(&runtime, &id).unwrap_err().message);
        refused();
        let prepared = runtime.prepare_launch(second.clone()).unwrap();
        runtime
            .queue_work_group(StartGroup {
                preparation_id: prepared.id,
            })
            .unwrap();
        refused();
        // Leaves the returning entry the only one that could start.
        runtime.set_work_group_queue_held("RT", true).unwrap();
        reject();
    }));
    add_request(&f, on(&f, &one, &small.id)).unwrap().unwrap();
    until(&f, "the start is rejected", || entry_state(&f, &one).1.is_some());
    let refusals = refusals.lock().unwrap();
    assert!(refusals[0].contains(&format!("use Small fix: {one}.")), "{refusals:?}");
    assert!(
        refusals[1].contains(&format!("use Small fix: {one}, {two}.")),
        "{refusals:?}"
    );
    assert_eq!(waiting(&f, "RT"), [one.clone(), two]);
    let returned = f.runtime.work_group_queue("RT").unwrap().entries.remove(0).group;
    assert_eq!(returned.workflow_id, small.id);
    assert!(delete(&f.runtime, &small.id).unwrap_err().message.contains(&one));
}

#[test]
fn a_running_group_completes_on_its_own_steps_and_keeps_its_workflows_name_after_a_deletion() {
    let f = queue_fixture();
    let one = root(&f, "RT", "One");
    let small = workflow(&f, "Small fix", "Patch");
    let agent = agent(&f, &one, "Patch");
    add_request(&f, on(&f, &one, &small.id)).unwrap().unwrap();
    until(&f, "the group runs", || {
        f.runtime.live_groups()[0].status == GroupStatus::Running
    });
    delete(&f.runtime, &small.id).unwrap();
    deliver(&agent, "a.txt");
    until(&f, "the group completes", || live(&f).is_empty());
    let group = f.runtime.current_groups().remove(0);
    assert_eq!(group.status, GroupStatus::Completed);
    assert_eq!((group.workflow_id, &*group.workflow_name), (small.id, "Small fix"));
}

#[test]
fn a_group_prepared_on_a_workflow_deleted_since_is_not_queued() {
    let f = queue_fixture();
    let one = root(&f, "RT", "One");
    let small = workflow(&f, "Small fix", "Patch");
    let prepared = f.runtime.prepare_launch(on(&f, &one, &small.id)).unwrap();
    delete(&f.runtime, &small.id).unwrap();
    let refused = f.runtime.queue_work_group(StartGroup {
        preparation_id: prepared.id,
    });
    assert!(refused.unwrap_err().message.contains("Choose another workflow"));
    assert!(waiting(&f, "RT").is_empty() && live(&f).is_empty());
}
