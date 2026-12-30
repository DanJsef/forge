use std::{
    sync::{Arc, Barrier},
    thread,
};

use forge_core::{
    ArchiveProject, CreateLabel, CreateProject, CreateTicket, DeleteLabel, ForgeStore, LabelDeletionScope, LabelInput,
    ListTickets, RenameLabel, Stage, TrashTicket, UpdateTicket, UpdateTicketInput,
};
use tempfile::TempDir;

fn store() -> (TempDir, ForgeStore) {
    let dir = TempDir::new().unwrap();
    let store = ForgeStore::initialize(dir.path().join("forge.sqlite3")).unwrap();
    store
        .create_project(CreateProject {
            request_key: "atlas-project".into(),
            name: "Atlas".into(),
            prefix: "AT".into(),
        })
        .unwrap();
    (dir, store)
}

fn create_label(store: &ForgeStore, key: &str, project: &str, name: &str) -> forge_core::LabelMutation {
    store
        .create_label(CreateLabel {
            request_key: key.into(),
            project_prefix: project.into(),
            input: LabelInput { name: name.into() },
        })
        .unwrap()
}

#[test]
fn labels_are_trimmed_case_unique_per_project_and_replay_by_key() {
    let (_dir, store) = store();
    let first = create_label(&store, "label-one", "at", "  Urgent  ");
    assert!(first.changed);
    assert!(!first.replayed);
    assert_eq!(first.label.name, "Urgent");
    assert_eq!(first.label.project_prefix, "AT");

    let replay = create_label(&store, "label-one", "AT", "Urgent");
    assert!(replay.replayed);
    assert_eq!(replay.label, first.label);
    assert!(
        store
            .create_label(CreateLabel {
                request_key: "duplicate".into(),
                project_prefix: "AT".into(),
                input: LabelInput { name: "urgent".into() },
            })
            .is_err()
    );
    assert!(
        store
            .create_label(CreateLabel {
                request_key: "unicode".into(),
                project_prefix: "AT".into(),
                input: LabelInput {
                    name: "Ångström".into()
                },
            })
            .is_ok()
    );
    assert!(
        store
            .create_label(CreateLabel {
                request_key: "unicode-duplicate".into(),
                project_prefix: "AT".into(),
                input: LabelInput {
                    name: "ångström".into()
                },
            })
            .is_err()
    );
    assert!(
        store
            .create_label(CreateLabel {
                request_key: "blank".into(),
                project_prefix: "AT".into(),
                input: LabelInput { name: "  ".into() },
            })
            .is_err()
    );

    store
        .create_project(CreateProject {
            request_key: "beta-project".into(),
            name: "Beta".into(),
            prefix: "BT".into(),
        })
        .unwrap();
    assert_eq!(create_label(&store, "beta-label", "BT", "urgent").label.name, "urgent");
}

#[test]
fn duplicate_label_rename_reports_the_requested_name_and_preserves_the_label() {
    let (_dir, store) = store();
    create_label(&store, "taken", "AT", "Taken");
    let label = create_label(&store, "other", "AT", "Other").label;
    let error = store
        .rename_label(RenameLabel {
            request_key: None,
            project_prefix: "AT".into(),
            id: label.id.clone(),
            expected_revision: label.revision.clone(),
            input: LabelInput { name: " taken ".into() },
        })
        .unwrap_err();
    assert_eq!(error.code(), forge_core::ErrorCode::InvalidInput);
    assert_eq!(error.message, "A label with that name already exists in this project.");
    assert_eq!(error.details, serde_json::json!({ "field": "name", "name": "taken" }));
    assert_eq!(store.get_label("AT", &label.id).unwrap(), label);
}

#[test]
fn label_reads_and_guarded_rename_use_stable_ids_and_do_not_revise_tickets() {
    let (_dir, store) = store();
    let created = create_label(&store, "label", "AT", "Backend");
    let ticket = store
        .create_ticket(CreateTicket {
            request_key: "ticket".into(),
            project_prefix: "AT".into(),
            title: "Build API".into(),
            stage: Some(Stage::Todo),
            description: None,
            parent_ref: None,
            label_ids: Some(vec![created.label.id.clone()]),
        })
        .unwrap()
        .ticket;

    let renamed = store
        .rename_label(RenameLabel {
            request_key: Some("rename-label".into()),
            project_prefix: "AT".into(),
            id: created.label.id.clone(),
            expected_revision: created.label.revision.clone(),
            input: LabelInput {
                name: "Platform".into(),
            },
        })
        .unwrap();
    assert!(renamed.changed);
    assert_eq!(renamed.label.id, created.label.id);
    assert_ne!(renamed.label.revision, created.label.revision);
    let after = store.get_ticket("AT-1").unwrap().ticket;
    assert_eq!(after.revision, ticket.revision);
    assert_eq!(after.updated_at, ticket.updated_at);
    assert_eq!(
        after.labels,
        vec![forge_core::TicketLabel {
            id: created.label.id.clone(),
            name: "Platform".into()
        }]
    );
    let page = store
        .list_tickets(ListTickets {
            project_prefix: "AT".into(),
            cursor: None,
            limit: None,
        })
        .unwrap();
    assert_eq!(page.tickets[0].labels, after.labels);
    assert_eq!(store.get_label("AT", &created.label.id).unwrap(), renamed.label);
    assert_eq!(store.list_labels("AT").unwrap(), vec![renamed.label.clone()]);

    let no_op = store
        .rename_label(RenameLabel {
            request_key: None,
            project_prefix: "AT".into(),
            id: renamed.label.id.clone(),
            expected_revision: renamed.label.revision.clone(),
            input: LabelInput {
                name: "Platform".into(),
            },
        })
        .unwrap();
    assert!(!no_op.changed);
    assert_eq!(no_op.label.revision, renamed.label.revision);
    assert_eq!(no_op.label.updated_at, renamed.label.updated_at);
}

#[test]
#[expect(clippy::too_many_lines)]
fn ticket_label_assignment_replaces_clears_omits_and_validates_atomically() {
    let (_dir, store) = store();
    let first = create_label(&store, "first", "AT", "First").label;
    let second = create_label(&store, "second", "AT", "Second").label;
    let original = store
        .create_ticket(CreateTicket {
            request_key: "ticket".into(),
            project_prefix: "AT".into(),
            title: "Original".into(),
            stage: None,
            description: None,
            parent_ref: None,
            label_ids: Some(vec![first.id.clone()]),
        })
        .unwrap()
        .ticket;
    assert_eq!(original.labels[0].id, first.id);

    let omitted = store
        .update_ticket(UpdateTicket {
            request_key: None,
            reference: "AT-1".into(),
            expected_revision: original.revision.clone(),
            input: UpdateTicketInput {
                title: Some("Renamed".into()),
                stage: None,
                description: None,
                parent_ref: None,
                label_ids: None,
            },
        })
        .unwrap();
    assert_eq!(omitted.ticket.labels[0].id, first.id);

    let replaced = store
        .update_ticket(UpdateTicket {
            request_key: None,
            reference: "AT-1".into(),
            expected_revision: omitted.ticket.revision,
            input: UpdateTicketInput {
                title: None,
                stage: None,
                description: None,
                parent_ref: None,
                label_ids: Some(vec![second.id.clone()]),
            },
        })
        .unwrap();
    assert!(replaced.changed);
    assert_eq!(replaced.ticket.labels[0].id, second.id);

    let no_op = store
        .update_ticket(UpdateTicket {
            request_key: None,
            reference: "AT-1".into(),
            expected_revision: replaced.ticket.revision.clone(),
            input: UpdateTicketInput {
                title: None,
                stage: None,
                description: None,
                parent_ref: None,
                label_ids: Some(vec![second.id.clone()]),
            },
        })
        .unwrap();
    assert!(!no_op.changed);
    assert_eq!(no_op.ticket.revision, replaced.ticket.revision);

    let invalid = store
        .update_ticket(UpdateTicket {
            request_key: None,
            reference: "AT-1".into(),
            expected_revision: no_op.ticket.revision.clone(),
            input: UpdateTicketInput {
                title: Some("Must roll back".into()),
                stage: None,
                description: None,
                parent_ref: None,
                label_ids: Some(vec!["missing-label".into()]),
            },
        })
        .unwrap_err();
    assert_eq!(invalid.details["field"], "label_ids");
    assert_eq!(store.get_ticket("AT-1").unwrap().ticket.title, "Renamed");

    let cleared = store
        .update_ticket(UpdateTicket {
            request_key: None,
            reference: "AT-1".into(),
            expected_revision: no_op.ticket.revision,
            input: UpdateTicketInput {
                title: None,
                stage: None,
                description: None,
                parent_ref: None,
                label_ids: Some(vec![]),
            },
        })
        .unwrap();
    assert!(cleared.ticket.labels.is_empty());
    assert!(
        store
            .list_tickets(ListTickets {
                project_prefix: "AT".into(),
                cursor: None,
                limit: None
            })
            .unwrap()
            .tickets[0]
            .labels
            .is_empty()
    );
}

#[test]
fn label_id_patch_rejects_null_instead_of_treating_it_as_omission() {
    assert!(serde_json::from_str::<UpdateTicketInput>(r#"{"label_ids":null}"#).is_err());
    assert_eq!(
        serde_json::from_str::<UpdateTicketInput>(r#"{"label_ids":[]}"#)
            .unwrap()
            .label_ids,
        Some(vec![]),
    );
    assert!(serde_json::from_str::<forge_core::CreateTicketInput>(r#"{"title":"Ticket","label_ids":null}"#,).is_err());
}

#[test]
fn label_delete_covers_active_and_trashed_assignments_and_revises_only_affected_tickets() {
    let (_dir, store) = store();
    let label = create_label(&store, "label", "AT", "Backend").label;
    let active = store
        .create_ticket(CreateTicket {
            request_key: "active".into(),
            project_prefix: "AT".into(),
            title: "Active".into(),
            stage: Some(Stage::Todo),
            description: None,
            parent_ref: None,
            label_ids: Some(vec![label.id.clone()]),
        })
        .unwrap()
        .ticket;
    let trashed = store
        .create_ticket(CreateTicket {
            request_key: "trashed".into(),
            project_prefix: "AT".into(),
            title: "Trashed".into(),
            stage: Some(Stage::Done),
            description: None,
            parent_ref: None,
            label_ids: Some(vec![label.id.clone()]),
        })
        .unwrap()
        .ticket;
    let untouched = store
        .create_ticket(CreateTicket {
            request_key: "untouched".into(),
            project_prefix: "AT".into(),
            title: "Untouched".into(),
            stage: None,
            description: None,
            parent_ref: None,
            label_ids: None,
        })
        .unwrap()
        .ticket;
    store
        .trash_ticket(TrashTicket {
            request_key: Some("trash".into()),
            reference: trashed.reference.clone(),
            expected_revision: trashed.revision.clone(),
            expected_scope: None,
        })
        .unwrap();
    let trashed_before = store.get_ticket_including_trash(&trashed.reference).unwrap().ticket;

    let preview = store.preview_delete_label("AT", &label.id, &label.revision).unwrap();
    assert_eq!(preview.affected_count, 2);
    assert_eq!(
        preview.scope.affected_refs,
        vec![active.reference.clone(), trashed.reference.clone()]
    );
    assert_eq!(store.get_label("AT", &label.id).unwrap(), label);

    let result = store
        .delete_label(DeleteLabel {
            request_key: Some("delete".into()),
            project_prefix: "AT".into(),
            id: label.id.clone(),
            expected_revision: label.revision.clone(),
            expected_scope: Some(LabelDeletionScope {
                affected_refs: vec![
                    trashed.reference.to_lowercase(),
                    active.reference.clone(),
                    trashed.reference.clone(),
                ],
            }),
        })
        .unwrap();
    assert!(result.changed);
    assert!(!result.replayed);
    assert_eq!(result.affected_count, preview.affected_count);
    assert_eq!(result.scope, preview.scope);
    assert_eq!(result.label, preview.label);
    assert!(store.get_label("AT", &label.id).is_err());

    let active_after = store.get_ticket(&active.reference).unwrap().ticket;
    let trashed_after = store.get_ticket_including_trash(&trashed.reference).unwrap().ticket;
    let untouched_after = store.get_ticket(&untouched.reference).unwrap().ticket;
    assert!(active_after.labels.is_empty());
    assert!(trashed_after.labels.is_empty());
    assert_ne!(active_after.revision, active.revision);
    assert_ne!(trashed_after.revision, trashed_before.revision);
    assert_eq!(active_after.created_at, active.created_at);
    assert_eq!(trashed_after.created_at, trashed.created_at);
    assert_eq!(active_after.stage, active.stage);
    assert_eq!(trashed_after.stage, trashed.stage);
    assert_eq!(untouched_after, untouched);
}

#[test]
fn label_delete_requires_exact_scope_but_current_scope_execution_includes_later_assignments() {
    let (_dir, store) = store();
    let label = create_label(&store, "label", "AT", "Backend").label;
    let first = store
        .create_ticket(CreateTicket {
            request_key: "first-ticket".into(),
            project_prefix: "AT".into(),
            title: "First".into(),
            stage: None,
            description: None,
            parent_ref: None,
            label_ids: Some(vec![label.id.clone()]),
        })
        .unwrap()
        .ticket;
    let preview = store.preview_delete_label("AT", &label.id, &label.revision).unwrap();
    let second = store
        .create_ticket(CreateTicket {
            request_key: "second-ticket".into(),
            project_prefix: "AT".into(),
            title: "Second".into(),
            stage: None,
            description: None,
            parent_ref: None,
            label_ids: None,
        })
        .unwrap()
        .ticket;
    store
        .update_ticket(UpdateTicket {
            request_key: None,
            reference: first.reference.clone(),
            expected_revision: first.revision,
            input: UpdateTicketInput {
                title: None,
                stage: None,
                description: None,
                parent_ref: None,
                label_ids: Some(vec![]),
            },
        })
        .unwrap();
    store
        .update_ticket(UpdateTicket {
            request_key: None,
            reference: second.reference.clone(),
            expected_revision: second.revision,
            input: UpdateTicketInput {
                title: None,
                stage: None,
                description: None,
                parent_ref: None,
                label_ids: Some(vec![label.id.clone()]),
            },
        })
        .unwrap();
    let error = store
        .delete_label(DeleteLabel {
            request_key: Some("desktop-delete".into()),
            project_prefix: "AT".into(),
            id: label.id.clone(),
            expected_revision: label.revision.clone(),
            expected_scope: Some(preview.scope),
        })
        .unwrap_err();
    assert_eq!(error.code(), forge_core::ErrorCode::RevisionConflict);
    assert_eq!(
        error.details["current_scope"]["affected_refs"],
        serde_json::json!([second.reference])
    );
    assert!(store.get_label("AT", &label.id).is_ok());

    let result = store
        .delete_label(DeleteLabel {
            request_key: Some("cli-delete".into()),
            project_prefix: "AT".into(),
            id: label.id.clone(),
            expected_revision: label.revision.clone(),
            expected_scope: None,
        })
        .unwrap();
    assert_eq!(result.affected_count, 1);
}

#[test]
fn label_delete_replays_after_disappearance_and_rolls_back_on_storage_failure() {
    let (dir, store) = store();
    let label = create_label(&store, "label", "AT", "Backend").label;
    store
        .create_ticket(CreateTicket {
            request_key: "ticket".into(),
            project_prefix: "AT".into(),
            title: "Ticket".into(),
            stage: None,
            description: None,
            parent_ref: None,
            label_ids: Some(vec![label.id.clone()]),
        })
        .unwrap();
    let request = DeleteLabel {
        request_key: Some("delete".into()),
        project_prefix: "AT".into(),
        id: label.id.clone(),
        expected_revision: label.revision.clone(),
        expected_scope: None,
    };
    let first = store.delete_label(request.clone()).unwrap();
    let replay = store.delete_label(request).unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.label, first.label);

    let other = create_label(&store, "other", "AT", "Other").label;
    let ticket = store
        .create_ticket(CreateTicket {
            request_key: "other-ticket".into(),
            project_prefix: "AT".into(),
            title: "Other ticket".into(),
            stage: None,
            description: None,
            parent_ref: None,
            label_ids: Some(vec![other.id.clone()]),
        })
        .unwrap()
        .ticket;
    let connection = rusqlite::Connection::open(dir.path().join("forge.sqlite3")).unwrap();
    connection.execute_batch("CREATE TRIGGER fail_label_assignment_delete BEFORE DELETE ON task_labels BEGIN SELECT RAISE(ABORT, 'injected'); END;").unwrap();
    assert!(
        store
            .delete_label(DeleteLabel {
                request_key: Some("failed-delete".into()),
                project_prefix: "AT".into(),
                id: other.id.clone(),
                expected_revision: other.revision.clone(),
                expected_scope: None,
            })
            .is_err()
    );
    drop(connection);
    assert_eq!(store.get_label("AT", &other.id).unwrap(), other);
    assert_eq!(store.get_ticket(&ticket.reference).unwrap().ticket, ticket);
}

#[test]
fn deleting_an_unassigned_label_removes_no_tickets() {
    let (_dir, store) = store();
    let label = create_label(&store, "label", "AT", "Unused").label;
    let result = store
        .delete_label(DeleteLabel {
            request_key: None,
            project_prefix: "AT".into(),
            id: label.id,
            expected_revision: label.revision,
            expected_scope: Some(LabelDeletionScope { affected_refs: vec![] }),
        })
        .unwrap();
    assert!(result.changed);
    assert_eq!(result.affected_count, 0);
    assert!(
        store
            .list_tickets(ListTickets {
                project_prefix: "AT".into(),
                cursor: None,
                limit: None
            })
            .unwrap()
            .tickets
            .is_empty()
    );
}

#[test]
fn label_delete_rejects_stale_guards_and_archived_projects_without_effects() {
    let (dir, store) = store();
    let label = create_label(&store, "label", "AT", "Backend").label;
    let renamed = store
        .rename_label(RenameLabel {
            request_key: None,
            project_prefix: "AT".into(),
            id: label.id.clone(),
            expected_revision: label.revision.clone(),
            input: LabelInput {
                name: "Platform".into(),
            },
        })
        .unwrap()
        .label;
    let stale = store
        .delete_label(DeleteLabel {
            request_key: Some("stale".into()),
            project_prefix: "AT".into(),
            id: label.id.clone(),
            expected_revision: label.revision.clone(),
            expected_scope: None,
        })
        .unwrap_err();
    assert_eq!(stale.code(), forge_core::ErrorCode::RevisionConflict);
    assert_eq!(stale.message, "The label changed since it was loaded.");
    assert_eq!(
        stale.details,
        serde_json::json!({
            "expected_revision": label.revision,
            "current_revision": renamed.revision,
            "current": renamed,
        })
    );
    assert_eq!(store.get_label("AT", &label.id).unwrap(), renamed);

    let connection = rusqlite::Connection::open(dir.path().join("forge.sqlite3")).unwrap();
    connection
        .execute("UPDATE projects SET archived = 1 WHERE prefix = 'AT'", [])
        .unwrap();
    drop(connection);
    let archived = store
        .delete_label(DeleteLabel {
            request_key: Some("archived".into()),
            project_prefix: "AT".into(),
            id: renamed.id.clone(),
            expected_revision: renamed.revision.clone(),
            expected_scope: None,
        })
        .unwrap_err();
    assert_eq!(archived.code(), forge_core::ErrorCode::DomainRestriction);
    assert_eq!(store.get_label("AT", &renamed.id).unwrap(), renamed);
}

#[test]
fn concurrent_assignment_and_current_scope_delete_leave_no_assignment_or_partial_ticket_change() {
    let (dir, store) = store();
    let label = create_label(&store, "label", "AT", "Backend").label;
    let ticket = store
        .create_ticket(CreateTicket {
            request_key: "ticket".into(),
            project_prefix: "AT".into(),
            title: "Ticket".into(),
            stage: Some(Stage::Todo),
            description: None,
            parent_ref: None,
            label_ids: None,
        })
        .unwrap()
        .ticket;
    drop(store);

    let barrier = Arc::new(Barrier::new(3));
    let assignment_path = dir.path().join("forge.sqlite3");
    let assignment_barrier = barrier.clone();
    let assignment_label_id = label.id.clone();
    let assignment_ticket = ticket.clone();
    let assignment = thread::spawn(move || {
        let store = ForgeStore::open(assignment_path).unwrap();
        assignment_barrier.wait();
        store.update_ticket(UpdateTicket {
            request_key: Some("concurrent-assignment".into()),
            reference: assignment_ticket.reference,
            expected_revision: assignment_ticket.revision,
            input: UpdateTicketInput {
                title: None,
                stage: None,
                description: None,
                parent_ref: None,
                label_ids: Some(vec![assignment_label_id]),
            },
        })
    });
    let deletion_path = dir.path().join("forge.sqlite3");
    let deletion_barrier = barrier.clone();
    let deletion_label = label.clone();
    let deletion = thread::spawn(move || {
        let store = ForgeStore::open(deletion_path).unwrap();
        deletion_barrier.wait();
        store.delete_label(DeleteLabel {
            request_key: Some("concurrent-delete".into()),
            project_prefix: "AT".into(),
            id: deletion_label.id,
            expected_revision: deletion_label.revision,
            expected_scope: None,
        })
    });
    barrier.wait();
    let assignment_result = assignment.join().unwrap();
    let deletion_result = deletion.join().unwrap().unwrap();

    let store = ForgeStore::open(dir.path().join("forge.sqlite3")).unwrap();
    assert!(store.get_label("AT", &label.id).is_err());
    let current = store.get_ticket(&ticket.reference).unwrap().ticket;
    assert!(current.labels.is_empty());
    assert_eq!(current.title, ticket.title);
    assert_eq!(current.stage, ticket.stage);
    if assignment_result.is_ok() {
        assert_eq!(deletion_result.affected_count, 1);
        assert_ne!(current.revision, ticket.revision);
    } else {
        assert_eq!(deletion_result.affected_count, 0);
        assert_eq!(current, ticket);
    }
}

#[test]
fn concurrent_duplicate_label_creation_commits_only_one() {
    let (dir, _store) = store();
    let barrier = Arc::new(Barrier::new(3));
    let handles: Vec<_> = ["one", "two"]
        .into_iter()
        .map(|key| {
            let path = dir.path().join("forge.sqlite3");
            let barrier = barrier.clone();
            thread::spawn(move || {
                let store = ForgeStore::open(path).unwrap();
                barrier.wait();
                store.create_label(CreateLabel {
                    request_key: key.into(),
                    project_prefix: "AT".into(),
                    input: LabelInput {
                        name: "Duplicate".into(),
                    },
                })
            })
        })
        .collect();
    barrier.wait();
    let results: Vec<_> = handles.into_iter().map(|handle| handle.join().unwrap()).collect();
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    assert_eq!(results.iter().filter(|result| result.is_err()).count(), 1);
}

#[test]
fn label_settings_count_the_tickets_using_each_label_including_trash_and_archived_projects() {
    let (_dir, store) = store();
    let used = create_label(&store, "used", "AT", "Backend").label;
    let unused = create_label(&store, "unused", "AT", "Unused").label;
    let tickets: Vec<_> = ["one", "two"]
        .into_iter()
        .map(|key| {
            store
                .create_ticket(CreateTicket {
                    request_key: key.into(),
                    project_prefix: "AT".into(),
                    title: key.into(),
                    stage: Some(Stage::Todo),
                    description: None,
                    parent_ref: None,
                    label_ids: Some(vec![used.id.clone()]),
                })
                .unwrap()
                .ticket
        })
        .collect();
    store
        .trash_ticket(TrashTicket {
            request_key: Some("trash".into()),
            reference: tickets[1].reference.clone(),
            expected_revision: tickets[1].revision.clone(),
            expected_scope: None,
        })
        .unwrap();
    let counts = || {
        let settings = store.label_settings("at").unwrap();
        settings
            .labels
            .into_iter()
            .map(|usage| (usage.label, usage.ticket_count))
            .collect::<Vec<_>>()
    };
    let expected = vec![(used, 2), (unused, 0)];
    assert_eq!(counts(), expected);

    let project = store.get_project("AT").unwrap();
    store
        .archive_project(ArchiveProject {
            request_key: "archive".into(),
            prefix: "AT".into(),
            expected_revision: project.revision,
        })
        .unwrap();
    assert_eq!(counts(), expected);
}
