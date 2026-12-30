//! A project's named workflows (ADR 0021), through the store's public operations.
use forge_core::{
    CreateProject, CreateWorkflow, DeleteWorkflow, ErrorCode, ForgeStore, MakeDefaultWorkflow, ProjectWorkflow,
    RenameWorkflow, Result, UpdateProjectExecutionSettings, Workflow,
};
use std::path::{Path, PathBuf};

fn fixture(sql: &str) -> (tempfile::TempDir, PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("forge.sqlite3");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(sql).unwrap();
    (directory, path)
}

fn new_store() -> (tempfile::TempDir, PathBuf, ForgeStore) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("forge.sqlite3");
    let store = ForgeStore::initialize(&path).unwrap();
    store
        .create_project(CreateProject {
            request_key: "project".into(),
            name: "Atlas".into(),
            prefix: "AT".into(),
        })
        .unwrap();
    (directory, path, store)
}

#[test]
fn a_new_project_has_the_built_in_workflow_as_its_default_named_standard() {
    let (_directory, path, store) = new_store();
    let workflow = store.default_workflow("AT").unwrap();
    assert_eq!(workflow.name, "Standard");
    assert_eq!(workflow.workflow, Workflow::default());
    let reopened = ForgeStore::open(path).unwrap();
    assert_eq!(reopened.default_workflow("AT").unwrap(), workflow);
}

#[test]
fn saving_a_workflows_steps_changes_its_revision_and_keeps_its_identity() {
    let (_directory, _path, store) = new_store();
    let before = store.default_workflow("AT").unwrap();
    let mut steps = before.workflow.clone();
    steps.merger.model = Some("provider/merge".into());
    let saved = store
        .update_project_execution_settings(UpdateProjectExecutionSettings {
            project_prefix: "AT".into(),
            workflow_id: before.id.clone(),
            request_key: "save".into(),
            expected_revision: before.revision.clone(),
            workflow: steps.clone(),
        })
        .unwrap()
        .settings;
    let after = store.default_workflow("AT").unwrap();
    assert_eq!((&after.id, &after.name), (&before.id, &before.name));
    assert_eq!((&after.revision, &after.workflow), (&saved.revision, &steps));
    assert_ne!(after.revision, before.revision);
}

#[test]
fn upgrading_keeps_each_projects_steps_and_revision_and_points_its_queue_at_standard() {
    let (_directory, path) = fixture(include_str!("fixtures/storage-v18.sql"));
    let store = ForgeStore::open(&path).unwrap();
    let at = store.default_workflow("AT").unwrap();
    let bc = store.default_workflow("BC").unwrap();
    assert_eq!((&*at.name, &*bc.name), ("Standard", "Standard"));
    assert_ne!(at.id, bc.id);
    assert_eq!(at.revision, "dd510489-3deb-4d9e-9430-4ab41e37ebaa");
    assert_eq!(bc.revision, "4ebc4ccf-bcc3-4ba4-b6f4-4f82590837e8");
    // The store dates from when the built-in workflow had Repair last; an upgrade never reorders stored steps.
    let mut stored = Workflow::default();
    let repair = stored.combined.remove(1);
    stored.combined.push(repair);
    let mut customized = stored.clone();
    customized.ticket[0].targets[0].target = "Custom implement".into();
    customized.merger.model = Some("provider/merge".into());
    assert_eq!(at.workflow, customized);
    assert_eq!(bc.workflow, stored);

    let entries = |prefix: &str| -> Vec<_> {
        let queue = store.work_group_queue(prefix).unwrap();
        let entries = queue.entries.into_iter();
        entries
            .map(|e| (e.ticket_ref, e.starting_ref, e.feature_branch, e.workflow_id))
            .collect()
    };
    let entry =
        |ticket: &str, start: &str, branch: &str, id: &str| (ticket.into(), start.into(), branch.into(), id.into());
    assert_eq!(
        entries("AT"),
        [
            entry("AT-3", "develop", "feature/three", &at.id),
            entry("AT-1", "main", "Feature/One", &at.id),
        ]
    );
    assert_eq!(entries("BC"), [entry("BC-2", "main", "feature/two", &bc.id)]);
    assert_eq!(store.work_group_queue("AT").unwrap().limit, 2);
    assert_eq!(ForgeStore::open(&path).unwrap().default_workflow("AT").unwrap(), at);
}

#[test]
fn every_older_store_upgrades_to_one_default_workflow_named_standard() {
    for (version, sql) in [
        (4, include_str!("fixtures/storage-v4.sql")),
        (5, include_str!("fixtures/storage-v5.sql")),
        (6, include_str!("fixtures/storage-v6.sql")),
        (7, include_str!("fixtures/storage-v7.sql")),
        (9, include_str!("fixtures/storage-v9.sql")),
        (11, include_str!("fixtures/storage-v11.sql")),
        (14, include_str!("fixtures/storage-v14.sql")),
        (18, include_str!("fixtures/storage-v18.sql")),
    ] {
        let (_directory, path) = fixture(sql);
        let store = ForgeStore::open(&path).unwrap();
        for project in store.list_projects(true).unwrap() {
            let workflow = store.default_workflow(&project.prefix).unwrap();
            assert_eq!(workflow.name, "Standard", "version {version}");
        }
        drop(store);
        assert_store_enforces_names_and_one_default(&path);
    }
}

#[test]
fn a_new_store_enforces_names_and_one_default() {
    let (_directory, path, store) = new_store();
    drop(store);
    assert_store_enforces_names_and_one_default(&path);
}

/// Goes to the database, the last guard behind the public operations.
fn assert_store_enforces_names_and_one_default(path: &Path) {
    let db = rusqlite::Connection::open(path).unwrap();
    let add = |id: &str, name: &str, is_default: bool| {
        db.execute(
            "INSERT INTO workflows (id, project_id, name, name_key, is_default, revision, workflow_json)
             SELECT ?1, project_id, ?2, lower(?2), ?3, 'revision', workflow_json FROM workflows
             WHERE project_id = (SELECT id FROM projects WHERE prefix = 'AT') AND is_default = 1",
            rusqlite::params![id, name, is_default],
        )
    };
    for (name, is_default) in [("STANDARD", false), ("", false), (" Quick", false), ("Quick", true)] {
        assert!(
            add("refused", name, is_default).is_err(),
            "{name:?}, default {is_default}"
        );
    }
    assert_eq!(add("quick", "Quick", false).unwrap(), 1);
}

fn create(store: &ForgeStore, prefix: &str, name: &str, source: Option<&str>) -> Result<ProjectWorkflow> {
    let request = CreateWorkflow {
        project_prefix: prefix.into(),
        request_key: uuid::Uuid::new_v4().to_string(),
        name: name.into(),
        source_workflow_id: source.map(Into::into),
    };
    Ok(store.create_workflow(request)?.workflow)
}

fn save(store: &ForgeStore, workflow: &ProjectWorkflow, steps: &Workflow) -> Result<()> {
    store
        .update_project_execution_settings(UpdateProjectExecutionSettings {
            project_prefix: "AT".into(),
            workflow_id: workflow.id.clone(),
            request_key: uuid::Uuid::new_v4().to_string(),
            expected_revision: workflow.revision.clone(),
            workflow: steps.clone(),
        })
        .map(drop)
}

fn rename(store: &ForgeStore, id: &str, name: &str) -> Result<ProjectWorkflow> {
    let request = RenameWorkflow {
        project_prefix: "AT".into(),
        workflow_id: id.into(),
        request_key: uuid::Uuid::new_v4().to_string(),
        name: name.into(),
    };
    Ok(store.rename_workflow(request)?.workflow)
}

fn make_default(store: &ForgeStore, id: &str) -> Result<ProjectWorkflow> {
    let request = MakeDefaultWorkflow {
        project_prefix: "AT".into(),
        workflow_id: id.into(),
        request_key: uuid::Uuid::new_v4().to_string(),
    };
    Ok(store.make_default_workflow(request)?.workflow)
}

fn deletion(id: &str, key: &str) -> DeleteWorkflow {
    DeleteWorkflow {
        project_prefix: "AT".into(),
        workflow_id: id.into(),
        request_key: key.into(),
    }
}

fn delete(store: &ForgeStore, id: &str) -> Result<ProjectWorkflow> {
    let request = deletion(id, &uuid::Uuid::new_v4().to_string());
    Ok(store.delete_workflow(request, &[])?.workflow)
}

/// The built-in workflow with every kind of setting a copy has to keep.
fn customized() -> Workflow {
    let mut steps = Workflow::default();
    let mut command = steps.ticket[0].clone();
    command.name = "Format".into();
    command.role = forge_core::StepRole::Command;
    command.targets.clear();
    command.command = Some("npm run format".into());
    command.outcomes[0].name = "succeeded".into();
    command.outcomes[0].next = None;
    steps.preparation.push(command);
    steps.ticket[0].targets[0].target = "Custom implement".into();
    steps.ticket[0].runtime = forge_core::AgentRuntime::ClaudeCode;
    steps.ticket[0].model = Some("sonnet".into());
    steps.ticket[0].reasoning = Some("high".into());
    steps
}

#[test]
fn a_new_workflow_copies_the_saved_steps_of_its_source_and_leaves_the_default_alone() {
    let (_directory, path, store) = new_store();
    let standard = store.default_workflow("AT").unwrap();
    save(&store, &standard, &customized()).unwrap();
    let standard = store.default_workflow("AT").unwrap();

    let quick = create(&store, "AT", "  Quick fix ", Some(&standard.id)).unwrap();
    assert_eq!((&*quick.name, quick.is_default), ("Quick fix", false));
    assert_eq!(quick.workflow, customized());
    assert_ne!(quick.id, standard.id);
    let built_in = create(&store, "AT", "Built-in again", None).unwrap();
    assert_eq!(built_in.workflow, Workflow::default());

    assert_eq!(store.default_workflow("AT").unwrap(), standard);
    // The default first, then by name.
    assert_eq!(
        ForgeStore::open(path).unwrap().workflows("AT").unwrap(),
        [standard, built_in, quick]
    );
}

#[test]
fn saving_a_workflow_changes_neither_its_source_nor_its_copy() {
    let (_directory, _path, store) = new_store();
    let standard = store.default_workflow("AT").unwrap();
    let quick = create(&store, "AT", "Quick", Some(&standard.id)).unwrap();

    save(&store, &quick, &customized()).unwrap();
    assert_eq!(store.default_workflow("AT").unwrap(), standard);
    let mut other = Workflow::default();
    other.merger.target = "Merge with care".into();
    save(&store, &standard, &other).unwrap();
    let steps: Vec<_> = store.workflows("AT").unwrap().into_iter().map(|w| w.workflow).collect();
    assert_eq!(steps, [other, customized()]);

    // Each workflow's revision guards only its own steps.
    assert_eq!(
        save(&store, &quick, &customized()).unwrap_err().code(),
        ErrorCode::RevisionConflict
    );
}

#[test]
fn a_blank_or_used_name_is_refused_with_the_reason() {
    let (_directory, _path, store) = new_store();
    add_beacon(&store);
    create(&store, "AT", "Straße", None).unwrap();
    for (name, reason) in [
        ("  ", "Workflow name cannot be blank."),
        ("STANDARD", "A workflow with that name already exists in this project."),
        ("STRASSE", "A workflow with that name already exists in this project."),
    ] {
        let error = create(&store, "AT", name, None).unwrap_err();
        assert_eq!((error.code(), &*error.to_string()), (ErrorCode::InvalidInput, reason));
    }
    assert_eq!(store.workflows("AT").unwrap().len(), 2);
    assert_eq!(create(&store, "BC", "Straße", None).unwrap().name, "Straße");
}

fn add_beacon(store: &ForgeStore) {
    store
        .create_project(CreateProject {
            request_key: "other".into(),
            name: "Beacon".into(),
            prefix: "BC".into(),
        })
        .unwrap();
}

fn archive(store: &ForgeStore, prefix: &str) {
    store
        .archive_project(forge_core::ArchiveProject {
            request_key: format!("archive {prefix}"),
            prefix: prefix.into(),
            expected_revision: store.get_project(prefix).unwrap().revision,
        })
        .unwrap();
}

#[test]
fn a_workflow_is_only_saved_through_its_own_project() {
    let (_directory, _path, store) = new_store();
    add_beacon(&store);
    let foreign = store.default_workflow("BC").unwrap();
    assert_eq!(
        save(&store, &foreign, &customized()).unwrap_err().code(),
        ErrorCode::NotFound
    );
    assert_eq!(store.default_workflow("BC").unwrap(), foreign);
}

#[test]
fn a_copy_from_another_project_has_its_saved_steps_and_is_independent_of_it() {
    let (_directory, _path, store) = new_store();
    add_beacon(&store);
    let source = store.default_workflow("AT").unwrap();
    save(&store, &source, &customized()).unwrap();

    let copy = create(&store, "BC", "From Atlas", Some(&source.id)).unwrap();
    assert_eq!(copy.workflow, customized());
    assert_eq!(store.workflows("BC").unwrap()[1], copy);
    assert_eq!(store.workflows("AT").unwrap().len(), 1);

    let source = store.default_workflow("AT").unwrap();
    save(&store, &source, &Workflow::default()).unwrap();
    archive(&store, "AT");
    assert_eq!(store.workflows("BC").unwrap()[1], copy);

    let mut changed = customized();
    changed.merger.target = "Merge with care".into();
    store
        .update_project_execution_settings(UpdateProjectExecutionSettings {
            project_prefix: "BC".into(),
            workflow_id: copy.id,
            request_key: "change the copy".into(),
            expected_revision: copy.revision,
            workflow: changed,
        })
        .unwrap();
    assert_eq!(store.default_workflow("AT").unwrap().workflow, Workflow::default());
}

#[test]
fn a_source_that_is_archived_or_unknown_is_refused() {
    let (_directory, _path, store) = new_store();
    add_beacon(&store);
    let source = store.default_workflow("BC").unwrap();
    archive(&store, "BC");
    let archived = create(&store, "AT", "Copy", Some(&source.id)).unwrap_err();
    assert_eq!(archived.code(), ErrorCode::DomainRestriction);
    assert_eq!(
        archived.to_string(),
        "Beacon was archived. Choose another workflow to start from."
    );
    assert_eq!(
        create(&store, "AT", "Copy", Some("missing")).unwrap_err().code(),
        ErrorCode::NotFound
    );
    assert_eq!(store.workflows("AT").unwrap().len(), 1);
}

#[test]
fn starting_points_are_the_workflows_of_each_unarchived_project() {
    let (_directory, _path, store) = new_store();
    add_beacon(&store);
    store
        .create_project(CreateProject {
            request_key: "same name".into(),
            name: "Atlas".into(),
            prefix: "AA".into(),
        })
        .unwrap();
    create(&store, "BC", "Quick", None).unwrap();
    create(&store, "BC", "Audit", None).unwrap();
    let listed = || -> Vec<_> {
        let projects = store.workflow_starting_points().unwrap().into_iter();
        projects
            .map(|p| {
                let names: Vec<_> = p.workflows.into_iter().map(|w| w.name).collect();
                (p.project_prefix, p.project_name, names.join(", "))
            })
            .collect()
    };
    let project = |prefix: &str, name: &str, workflows: &str| (prefix.into(), name.into(), workflows.into());
    assert_eq!(
        listed(),
        [
            project("AA", "Atlas", "Standard"),
            project("AT", "Atlas", "Standard"),
            project("BC", "Beacon", "Standard, Audit, Quick"),
        ]
    );
    let beacon = store.workflow_starting_points().unwrap().remove(2);
    assert_eq!(beacon.workflows[0].id, store.default_workflow("BC").unwrap().id);
    archive(&store, "BC");
    assert_eq!(listed().len(), 2);
}

#[test]
fn a_repeated_create_request_adds_one_workflow() {
    let (_directory, _path, store) = new_store();
    let request = CreateWorkflow {
        project_prefix: "AT".into(),
        request_key: "create".into(),
        name: "Quick".into(),
        source_workflow_id: None,
    };
    let first = store.create_workflow(request.clone()).unwrap();
    let again = store.create_workflow(request).unwrap();
    assert_eq!((first.replayed, again.replayed), (false, true));
    assert_eq!(again.workflow, first.workflow);
    assert_eq!(store.workflows("AT").unwrap().len(), 2);
}

#[test]
fn an_archived_projects_workflows_can_be_read_but_not_changed_or_added_to() {
    let (_directory, _path, store) = new_store();
    let quick = create(&store, "AT", "Quick", None).unwrap();
    archive(&store, "AT");
    assert_eq!(store.workflows("AT").unwrap().len(), 2);
    for refused in [
        create(&store, "AT", "Another", None).map(drop),
        save(&store, &quick, &customized()),
        rename(&store, &quick.id, "Slow").map(drop),
        make_default(&store, &quick.id).map(drop),
        delete(&store, &quick.id).map(drop),
    ] {
        assert_eq!(refused.unwrap_err().code(), ErrorCode::DomainRestriction);
    }
    assert_eq!(store.workflow("AT", &quick.id).unwrap(), quick);
}

#[test]
fn renaming_changes_only_the_name_so_steps_edited_before_it_can_still_be_saved() {
    let (_directory, _path, store) = new_store();
    let quick = create(&store, "AT", "Quick", None).unwrap();
    let renamed = rename(&store, &quick.id, "  Small fix ").unwrap();
    let expected = ProjectWorkflow {
        name: "Small fix".into(),
        ..quick.clone()
    };
    assert_eq!(renamed, expected);
    assert_eq!(store.workflow("AT", &quick.id).unwrap(), expected);
    save(&store, &quick, &customized()).unwrap();
    // The old name is free again.
    create(&store, "AT", "Quick", None).unwrap();
}

#[test]
fn a_rename_follows_the_name_rules_and_may_change_only_the_letter_case() {
    let (_directory, _path, store) = new_store();
    add_beacon(&store);
    let quick = create(&store, "AT", "Quick", None).unwrap();
    for (name, reason) in [
        ("  ", "Workflow name cannot be blank."),
        ("STANDARD", "A workflow with that name already exists in this project."),
    ] {
        let error = rename(&store, &quick.id, name).unwrap_err();
        assert_eq!((error.code(), &*error.to_string()), (ErrorCode::InvalidInput, reason));
    }
    assert_eq!(store.workflow("AT", &quick.id).unwrap(), quick);
    assert_eq!(rename(&store, &quick.id, "QUICK").unwrap().name, "QUICK");
    let foreign = store.default_workflow("BC").unwrap();
    assert_eq!(
        rename(&store, &foreign.id, "Mine").unwrap_err().code(),
        ErrorCode::NotFound
    );
}

#[test]
fn making_a_workflow_the_default_moves_the_mark_and_keeps_every_revision() {
    let (_directory, _path, store) = new_store();
    add_beacon(&store);
    let beacon = store.default_workflow("BC").unwrap();
    let standard = store.default_workflow("AT").unwrap();
    let quick = create(&store, "AT", "Quick", None).unwrap();
    let expected = ProjectWorkflow {
        is_default: true,
        ..quick.clone()
    };
    // Making the default workflow the default again changes nothing.
    for _ in 0..2 {
        assert_eq!(make_default(&store, &quick.id).unwrap(), expected);
        let former = ProjectWorkflow {
            is_default: false,
            ..standard.clone()
        };
        assert_eq!(store.workflows("AT").unwrap(), [expected.clone(), former]);
    }
    save(&store, &quick, &customized()).unwrap();

    for id in [&*beacon.id, "missing"] {
        assert_eq!(make_default(&store, id).unwrap_err().code(), ErrorCode::NotFound);
    }
    assert_eq!(store.default_workflow("AT").unwrap().id, quick.id);
    assert_eq!(store.default_workflow("BC").unwrap(), beacon);
}

#[test]
fn a_repeated_rename_or_make_default_request_does_not_undo_a_later_one() {
    let (_directory, _path, store) = new_store();
    let standard = store.default_workflow("AT").unwrap();
    let quick = create(&store, "AT", "Quick", None).unwrap();
    let to_small = RenameWorkflow {
        project_prefix: "AT".into(),
        workflow_id: quick.id.clone(),
        request_key: "rename".into(),
        name: "Small".into(),
    };
    let to_default = MakeDefaultWorkflow {
        project_prefix: "AT".into(),
        workflow_id: quick.id.clone(),
        request_key: "default".into(),
    };
    assert!(!store.rename_workflow(to_small.clone()).unwrap().replayed);
    assert!(!store.make_default_workflow(to_default.clone()).unwrap().replayed);
    rename(&store, &quick.id, "Smaller").unwrap();
    make_default(&store, &standard.id).unwrap();
    assert!(store.rename_workflow(to_small).unwrap().replayed);
    assert!(store.make_default_workflow(to_default).unwrap().replayed);
    assert_eq!(store.workflow("AT", &quick.id).unwrap().name, "Smaller");
    assert_eq!(store.default_workflow("AT").unwrap().id, standard.id);
}

#[test]
fn deleting_a_workflow_removes_only_it_and_leaves_its_copies() {
    let (_directory, _path, store) = new_store();
    add_beacon(&store);
    let standard = store.default_workflow("AT").unwrap();
    let quick = create(&store, "AT", "Quick", None).unwrap();
    save(&store, &quick, &customized()).unwrap();
    let copy = create(&store, "AT", "Copy", Some(&quick.id)).unwrap();
    let elsewhere = create(&store, "BC", "Copy", Some(&quick.id)).unwrap();

    assert_eq!(delete(&store, &quick.id).unwrap().id, quick.id);
    assert_eq!(copy.workflow, customized());
    assert_eq!(store.workflows("AT").unwrap(), [standard, copy]);
    assert_eq!(store.workflow("BC", &elsewhere.id).unwrap(), elsewhere);
    let foreign = store.default_workflow("BC").unwrap();
    for id in [&quick.id, &foreign.id] {
        assert_eq!(delete(&store, id).unwrap_err().code(), ErrorCode::NotFound);
    }
    // Its name is free again.
    create(&store, "AT", "Quick", None).unwrap();
}

#[test]
fn the_default_workflow_can_be_deleted_only_after_another_is_the_default() {
    let (_directory, _path, store) = new_store();
    let standard = store.default_workflow("AT").unwrap();
    let quick = create(&store, "AT", "Quick", None).unwrap();
    let refused = delete(&store, &standard.id).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::DomainRestriction);
    assert_eq!(
        refused.to_string(),
        "Standard is the default workflow. Choose another default first."
    );
    make_default(&store, &quick.id).unwrap();
    delete(&store, &standard.id).unwrap();
    assert_eq!(store.default_workflow("AT").unwrap().id, quick.id);
}

#[test]
fn a_workflow_queued_groups_use_is_not_deleted_and_the_refusal_names_their_tickets() {
    let (_directory, _path, store) = new_store();
    let standard = store.default_workflow("AT").unwrap();
    let quick = create(&store, "AT", "Quick", None).unwrap();
    for (title, workflow) in [("One", &quick), ("Two", &standard), ("Three", &quick)] {
        let ticket = store
            .create_ticket(forge_core::CreateTicket {
                request_key: title.into(),
                project_prefix: "AT".into(),
                title: title.into(),
                description: None,
                stage: None,
                parent_ref: None,
                label_ids: None,
            })
            .unwrap()
            .ticket;
        store
            .queue_work_group(forge_core::QueueWorkGroup {
                ticket_ref: ticket.reference,
                starting_ref: "main".into(),
                feature_branch: title.into(),
                workflow_id: workflow.id.clone(),
            })
            .unwrap();
    }
    let refused = delete(&store, &quick.id).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::DomainRestriction);
    assert_eq!(
        refused.to_string(),
        "Queued work groups use Quick: AT-1, AT-3. Give them another workflow or remove them from the queue first."
    );
    store.remove_queued_work_group("AT-1").unwrap();
    store.remove_queued_work_group("AT-3").unwrap();
    delete(&store, &quick.id).unwrap();
}

#[test]
fn a_repeated_delete_request_reports_the_deletion_again() {
    let (_directory, _path, store) = new_store();
    let quick = create(&store, "AT", "Quick", None).unwrap();
    let first = store.delete_workflow(deletion(&quick.id, "delete"), &[]).unwrap();
    let again = store.delete_workflow(deletion(&quick.id, "delete"), &[]).unwrap();
    assert_eq!((first.replayed, again.replayed), (false, true));
    assert_eq!(again.workflow, first.workflow);
}
