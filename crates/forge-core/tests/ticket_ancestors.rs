use forge_core::{CreateProject, CreateTicket, ForgeStore, Stage, TicketAncestors};
use tempfile::TempDir;

fn store() -> (TempDir, ForgeStore) {
    let dir = TempDir::new().unwrap();
    let store = ForgeStore::initialize(dir.path().join("forge.sqlite3")).unwrap();
    store
        .create_project(CreateProject {
            request_key: "project".into(),
            name: "Atlas".into(),
            prefix: "AT".into(),
        })
        .unwrap();
    (dir, store)
}

fn create(store: &ForgeStore, title: &str, stage: Stage, parent: Option<&str>) {
    store
        .create_ticket(CreateTicket {
            request_key: title.into(),
            project_prefix: "AT".into(),
            title: title.into(),
            stage: Some(stage),
            description: None,
            parent_ref: parent.map(str::to_owned),
            label_ids: None,
        })
        .unwrap();
}

fn ancestors(refs: &[&str]) -> TicketAncestors {
    TicketAncestors {
        project_prefix: "at".into(),
        ticket_refs: refs.iter().map(|reference| (*reference).into()).collect(),
    }
}

#[test]
fn returns_complete_deduplicated_committed_ancestor_paths_without_unrelated_tickets() {
    let (_dir, store) = store();
    create(&store, "Done root", Stage::Done, None); // AT-1
    create(&store, "Parent", Stage::InProgress, Some("AT-1")); // AT-2
    create(&store, "Grandchild", Stage::Todo, Some("AT-2")); // AT-3
    create(&store, "Sibling", Stage::Todo, Some("AT-2")); // AT-4
    create(&store, "Unrelated", Stage::Backlog, None); // AT-5
    create(&store, "Other root", Stage::Canceled, None); // AT-6
    create(&store, "Other child", Stage::Todo, Some("AT-6")); // AT-7

    let context = store
        .ticket_ancestors(ancestors(&["AT-1", "at-3", "AT-4", "AT-3", "AT-2", "AT-7"]))
        .unwrap();
    assert_eq!(
        context
            .iter()
            .map(|ticket| ticket.reference.as_str())
            .collect::<Vec<_>>(),
        ["AT-1", "AT-2", "AT-6"]
    );
    for ticket in &context {
        assert_eq!(*ticket, store.get_ticket(&ticket.reference).unwrap().ticket);
    }
    assert_eq!(context[0].stage, Stage::Done);
    assert_eq!(context[1].parent_ref.as_deref(), Some("AT-1"));
    assert_eq!(context[1].direct_subticket_count, 2);
    assert!(store.ticket_ancestors(ancestors(&["AT-1"])).unwrap().is_empty());
    assert!(store.ticket_ancestors(ancestors(&[])).unwrap().is_empty());
}

#[test]
fn validates_project_scope_and_every_requested_reference_even_when_no_context_is_needed() {
    use forge_core::ErrorCode;

    let (_dir, store) = store();
    create(&store, "Root", Stage::Backlog, None);
    for reference in ["BT-1", "AT", "AT-0", "not-a-ref"] {
        let error = store.ticket_ancestors(ancestors(&["AT-1", reference])).unwrap_err();
        assert_eq!(error.code(), ErrorCode::InvalidInput, "{reference}");
    }
    let error = store.ticket_ancestors(ancestors(&["AT-1", "at-999"])).unwrap_err();
    assert_eq!(error.code(), ErrorCode::NotFound);
    assert_eq!(error.details["ref"], "AT-999");
    for prefix in ["BT", "invalid-prefix"] {
        let error = store
            .ticket_ancestors(TicketAncestors {
                project_prefix: prefix.into(),
                ticket_refs: vec![],
            })
            .unwrap_err();
        assert_eq!(
            error.code(),
            if prefix == "BT" {
                ErrorCode::NotFound
            } else {
                ErrorCode::InvalidInput
            }
        );
    }
}

#[test]
fn rejects_trashed_requested_tickets_instead_of_returning_their_ancestors() {
    use forge_core::{ErrorCode, TrashTicket};

    let (_dir, store) = store();
    create(&store, "Root", Stage::Backlog, None);
    create(&store, "Child", Stage::Todo, Some("AT-1"));
    let child = store.get_ticket("AT-2").unwrap().ticket;
    store
        .trash_ticket(TrashTicket {
            request_key: None,
            reference: child.reference,
            expected_revision: child.revision,
            expected_scope: None,
        })
        .unwrap();
    let error = store.ticket_ancestors(ancestors(&["at-2"])).unwrap_err();
    assert_eq!(error.code(), ErrorCode::TicketTrashed);
    assert_eq!(error.details["ref"], "AT-2");
    assert!(store.ticket_ancestors(ancestors(&["AT-1"])).unwrap().is_empty());
}

#[test]
fn fails_the_whole_read_for_missing_trashed_or_cyclic_ancestor_paths() {
    use forge_core::ErrorCode;
    use rusqlite::Connection;

    for (sql, code, missing_ref) in [
        (
            "UPDATE tasks SET parent_number = 999 WHERE number = 1",
            ErrorCode::NotFound,
            Some("AT-999"),
        ),
        (
            "UPDATE tasks SET trashed_at = 'now' WHERE number = 1",
            ErrorCode::TicketTrashed,
            Some("AT-1"),
        ),
        (
            "UPDATE tasks SET parent_number = 2 WHERE number = 1",
            ErrorCode::StorageIncompatible,
            None,
        ),
    ] {
        let (dir, store) = store();
        create(&store, "Root", Stage::Done, None);
        create(&store, "Parent", Stage::InProgress, Some("AT-1"));
        create(&store, "Grandchild", Stage::Todo, Some("AT-2"));
        // Arrange legacy/corrupt paths that cannot be created by current mutations.
        let connection = Connection::open(dir.path().join("forge.sqlite3")).unwrap();
        connection.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
        connection.execute(sql, []).unwrap();
        drop(connection);

        let error = store.ticket_ancestors(ancestors(&["AT-3"])).unwrap_err();
        assert_eq!(error.code(), code);
        if let Some(reference) = missing_ref {
            assert_eq!(error.details["ref"], reference);
        }
    }
}

#[test]
fn returns_current_metadata_and_paths_including_read_only_archived_projects() {
    use forge_core::{ArchiveProject, ChangeDependency, CreateLabel, UpdateTicket, UpdateTicketInput};

    let (_dir, store) = store();
    create(&store, "Root", Stage::Todo, None); // AT-1
    create(&store, "Child", Stage::Todo, Some("AT-1")); // AT-2
    create(&store, "Other root", Stage::Todo, None); // AT-3
    create(&store, "Blocker", Stage::InProgress, None); // AT-4
    let label = store
        .create_label(CreateLabel {
            request_key: "label".into(),
            project_prefix: "AT".into(),
            input: forge_core::LabelInput { name: "Backend".into() },
        })
        .unwrap()
        .label;
    let root = store.get_ticket("AT-1").unwrap().ticket;
    store
        .update_ticket(UpdateTicket {
            request_key: None,
            reference: root.reference,
            expected_revision: root.revision,
            input: UpdateTicketInput {
                title: Some("Renamed root".into()),
                stage: None,
                description: None,
                parent_ref: Some(Some("AT-3".into())),
                label_ids: Some(vec![label.id.clone()]),
            },
        })
        .unwrap();
    store
        .add_dependency(ChangeDependency {
            request_key: None,
            blocker_ref: "AT-4".into(),
            dependent_ref: "AT-1".into(),
            expected_blocker_revision: store.get_ticket("AT-4").unwrap().ticket.revision,
            expected_dependent_revision: store.get_ticket("AT-1").unwrap().ticket.revision,
        })
        .unwrap();
    let context = store.ticket_ancestors(ancestors(&["AT-2"])).unwrap();
    assert_eq!(
        context
            .iter()
            .map(|ticket| ticket.reference.as_str())
            .collect::<Vec<_>>(),
        ["AT-1", "AT-3"]
    );
    assert_eq!(context[0].title, "Renamed root");
    assert_eq!(context[0].labels[0].id, label.id);
    assert!(context[0].blocked);
    assert!(!context[0].ready);
    assert_eq!(context[0], store.get_ticket("AT-1").unwrap().ticket);
    assert!(context[1].ready);

    let project = store.list_projects(false).unwrap().remove(0);
    store
        .archive_project(ArchiveProject {
            request_key: "archive".into(),
            prefix: "AT".into(),
            expected_revision: project.revision,
        })
        .unwrap();
    let archived = store.ticket_ancestors(ancestors(&["AT-2"])).unwrap();
    assert_eq!(archived[0], context[0]);
    assert!(!archived[1].ready);
    assert_eq!(archived[1], store.get_ticket("AT-3").unwrap().ticket);
}

#[test]
fn context_reads_do_not_consume_or_change_matching_list_pages() {
    use forge_core::ListTickets;

    let (_dir, store) = store();
    create(&store, "Root", Stage::Done, None);
    create(&store, "Parent", Stage::InProgress, Some("AT-1"));
    create(&store, "Grandchild", Stage::Todo, Some("AT-2"));
    let first = store
        .list_tickets(ListTickets {
            project_prefix: "AT".into(),
            cursor: None,
            limit: Some(1),
        })
        .unwrap();
    assert_eq!(first.tickets[0].reference, "AT-3");
    let context = store.ticket_ancestors(ancestors(&["AT-3"])).unwrap();
    assert_eq!(context.len(), 2);
    let next = ListTickets {
        project_prefix: "AT".into(),
        cursor: first.next_cursor,
        limit: Some(1),
    };
    assert_eq!(store.list_tickets(next.clone()).unwrap().tickets[0].reference, "AT-2");
    store.ticket_ancestors(ancestors(&["AT-2"])).unwrap();
    assert_eq!(store.list_tickets(next).unwrap().tickets[0].reference, "AT-2");
}

#[test]
fn resolves_only_the_selected_project_when_ticket_numbers_overlap() {
    let (_dir, store) = store();
    create(&store, "Atlas root", Stage::Done, None);
    create(&store, "Atlas child", Stage::Todo, Some("AT-1"));
    store
        .create_project(CreateProject {
            request_key: "beta".into(),
            name: "Beta".into(),
            prefix: "BT".into(),
        })
        .unwrap();
    for (title, parent_ref) in [("Beta root", None), ("Beta child", Some("BT-1"))] {
        store
            .create_ticket(CreateTicket {
                request_key: title.into(),
                project_prefix: "BT".into(),
                title: title.into(),
                stage: Some(Stage::Todo),
                description: None,
                parent_ref: parent_ref.map(str::to_owned),
                label_ids: None,
            })
            .unwrap();
    }
    let context = store
        .ticket_ancestors(TicketAncestors {
            project_prefix: "bt".into(),
            ticket_refs: vec!["bt-2".into()],
        })
        .unwrap();
    assert_eq!(context.len(), 1);
    assert_eq!(context[0].reference, "BT-1");
    assert_eq!(context[0].title, "Beta root");
    assert_eq!(context[0].project_prefix, "BT");
}
