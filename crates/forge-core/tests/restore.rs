use forge_core::{
    ChangeDependency, CreateLabel, CreateProject, CreateTicket, ErrorCode, ForgeStore, LabelInput, RestoreTicket,
    RestoreTickets, Stage, TrashTicket,
};
use rusqlite::Connection;
use std::{thread, time::Duration};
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

fn create(
    store: &ForgeStore,
    key: &str,
    title: &str,
    stage: Stage,
    parent_ref: Option<&str>,
) -> forge_core::TicketListItem {
    store
        .create_ticket(CreateTicket {
            request_key: key.into(),
            project_prefix: "AT".into(),
            title: title.into(),
            stage: Some(stage),
            description: Some(format!("Description for {title}")),
            parent_ref: parent_ref.map(str::to_owned),
            label_ids: None,
        })
        .unwrap()
        .ticket
}

fn trash(store: &ForgeStore, reference: &str) {
    let ticket = store.get_ticket(reference).unwrap().ticket;
    store
        .trash_ticket(TrashTicket {
            request_key: Some(format!("trash-{reference}")),
            reference: reference.into(),
            expected_revision: ticket.revision,
            expected_scope: None,
        })
        .unwrap();
}

#[test]
fn restores_only_the_selected_parent_and_preserves_its_fields() {
    let (_dir, store) = store();
    let parent = create(&store, "parent", "Authentication", Stage::Done, None);
    let child = create(&store, "child", "Password reset", Stage::Backlog, Some("AT-1"));
    trash(&store, "AT-1");
    let trashed_parent = store.get_ticket_including_trash("AT-1").unwrap().ticket;
    let trashed_child = store.get_ticket_including_trash("AT-2").unwrap().ticket;

    let result = store
        .restore_tickets(RestoreTickets {
            request_key: Some("restore-parent".into()),
            tickets: vec![RestoreTicket {
                reference: "AT-1".into(),
                expected_revision: trashed_parent.revision.clone(),
            }],
        })
        .unwrap();

    assert!(result.changed);
    assert!(!result.replayed);
    assert_eq!(result.selected_refs, ["AT-1"]);
    assert_eq!(result.affected_refs, ["AT-1"]);
    assert_eq!(result.tickets.len(), 1);
    assert_eq!(result.tickets[0].stage, Stage::Done);
    assert_eq!(result.tickets[0].created_at, parent.created_at);
    assert_ne!(result.tickets[0].revision, trashed_parent.revision);
    assert!(result.tickets[0].trashed_at.is_none());

    let still_trashed = store.get_ticket_including_trash("AT-2").unwrap().ticket;
    assert_eq!(still_trashed.stage, Stage::Backlog);
    assert_eq!(still_trashed.created_at, child.created_at);
    assert_eq!(still_trashed.revision, trashed_child.revision);
    assert!(still_trashed.trashed_at.is_some());
}

#[test]
fn reports_every_missing_ancestor_and_restores_a_complete_selected_chain() {
    let (_dir, store) = store();
    create(&store, "root", "Authentication", Stage::Done, None);
    create(&store, "child", "Password reset", Stage::Todo, Some("AT-1"));
    create(&store, "leaf", "Email template", Stage::Backlog, Some("AT-2"));
    trash(&store, "AT-1");
    let root = store.get_ticket_including_trash("AT-1").unwrap().ticket;
    let child = store.get_ticket_including_trash("AT-2").unwrap().ticket;
    let leaf = store.get_ticket_including_trash("AT-3").unwrap().ticket;

    let error = store
        .restore_tickets(RestoreTickets {
            request_key: Some("missing-two".into()),
            tickets: vec![RestoreTicket {
                reference: "AT-3".into(),
                expected_revision: leaf.revision.clone(),
            }],
        })
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::DomainRestriction);
    assert_eq!(
        error.details["missing_ancestors"],
        serde_json::json!([
            { "ref": "AT-1", "title": "Authentication" },
            { "ref": "AT-2", "title": "Password reset" }
        ])
    );
    assert!(
        store
            .get_ticket_including_trash("AT-3")
            .unwrap()
            .ticket
            .trashed_at
            .is_some()
    );

    store
        .restore_tickets(RestoreTickets {
            request_key: Some("restore-root".into()),
            tickets: vec![RestoreTicket {
                reference: "AT-1".into(),
                expected_revision: root.revision,
            }],
        })
        .unwrap();
    let missing_parent = store
        .restore_tickets(RestoreTickets {
            request_key: None,
            tickets: vec![RestoreTicket {
                reference: "AT-3".into(),
                expected_revision: leaf.revision.clone(),
            }],
        })
        .unwrap_err();
    assert_eq!(
        missing_parent.details["missing_ancestors"],
        serde_json::json!([{ "ref": "AT-2", "title": "Password reset" }])
    );

    let restored = store
        .restore_tickets(RestoreTickets {
            request_key: Some("restore-branch".into()),
            tickets: vec![
                RestoreTicket {
                    reference: "AT-3".into(),
                    expected_revision: leaf.revision,
                },
                RestoreTicket {
                    reference: "AT-2".into(),
                    expected_revision: child.revision,
                },
            ],
        })
        .unwrap();
    assert_eq!(restored.selected_refs, ["AT-2", "AT-3"]);
    assert_eq!(restored.affected_refs, ["AT-2", "AT-3"]);
    assert_eq!(store.get_ticket("AT-2").unwrap().ticket.stage, Stage::Todo);
    assert_eq!(store.get_ticket("AT-3").unwrap().ticket.stage, Stage::Backlog);
}

#[test]
fn validates_mixed_active_and_trashed_selection_before_any_restore_and_replays_success() {
    let (_dir, store) = store();
    create(&store, "root", "Root", Stage::Done, None);
    create(&store, "child", "Child", Stage::Backlog, Some("AT-1"));
    trash(&store, "AT-1");
    let root = store.get_ticket_including_trash("AT-1").unwrap().ticket;
    let child = store.get_ticket_including_trash("AT-2").unwrap().ticket;
    let restored_root = store
        .restore_tickets(RestoreTickets {
            request_key: Some("root-only".into()),
            tickets: vec![RestoreTicket {
                reference: "AT-1".into(),
                expected_revision: root.revision,
            }],
        })
        .unwrap()
        .tickets
        .remove(0);

    let root_revision = restored_root.revision.clone();
    let child_revision = child.revision.clone();
    let stale = store
        .restore_tickets(RestoreTickets {
            request_key: Some("mixed".into()),
            tickets: vec![
                RestoreTicket {
                    reference: "AT-1".into(),
                    expected_revision: root_revision.clone(),
                },
                RestoreTicket {
                    reference: "AT-2".into(),
                    expected_revision: "stale".into(),
                },
            ],
        })
        .unwrap_err();
    assert_eq!(stale.code(), ErrorCode::RevisionConflict);
    assert!(
        store
            .get_ticket_including_trash("AT-2")
            .unwrap()
            .ticket
            .trashed_at
            .is_some()
    );

    let result = store
        .restore_tickets(RestoreTickets {
            request_key: Some("mixed".into()),
            tickets: vec![
                RestoreTicket {
                    reference: "AT-2".into(),
                    expected_revision: child_revision.clone(),
                },
                RestoreTicket {
                    reference: "AT-1".into(),
                    expected_revision: root_revision.clone(),
                },
            ],
        })
        .unwrap();
    assert!(result.changed);
    assert_eq!(result.affected_refs, ["AT-2"]);
    let replay = store
        .restore_tickets(RestoreTickets {
            request_key: Some("mixed".into()),
            tickets: vec![
                RestoreTicket {
                    reference: "AT-1".into(),
                    expected_revision: root_revision.clone(),
                },
                RestoreTicket {
                    reference: "at-2".into(),
                    expected_revision: child_revision,
                },
            ],
        })
        .unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.affected_refs, ["AT-2"]);

    let conflict = store
        .restore_tickets(RestoreTickets {
            request_key: Some("mixed".into()),
            tickets: vec![RestoreTicket {
                reference: "AT-1".into(),
                expected_revision: root_revision,
            }],
        })
        .unwrap_err();
    assert_eq!(conflict.code(), ErrorCode::RequestConflict);
}

#[test]
fn concurrent_project_restriction_is_validated_after_waiting_and_consumes_no_key() {
    let (dir, store) = store();
    create(&store, "root", "Root", Stage::Todo, None);
    trash(&store, "AT-1");
    let ticket = store.get_ticket_including_trash("AT-1").unwrap().ticket;
    let request = || RestoreTickets {
        request_key: Some("restore-after-project".into()),
        tickets: vec![RestoreTicket {
            reference: "AT-1".into(),
            expected_revision: ticket.revision.clone(),
        }],
    };

    let connection = Connection::open(dir.path().join("forge.sqlite3")).unwrap();
    connection.execute_batch("BEGIN IMMEDIATE").unwrap();
    connection
        .execute("UPDATE projects SET archived = 1 WHERE prefix = 'AT'", [])
        .unwrap();
    let waiting_store = store.clone();
    let waiting_request = request();
    let restore = thread::spawn(move || waiting_store.restore_tickets(waiting_request));
    thread::sleep(Duration::from_millis(50));
    connection.execute_batch("COMMIT").unwrap();
    assert_eq!(
        restore.join().unwrap().unwrap_err().code(),
        ErrorCode::DomainRestriction
    );
    assert!(
        store
            .get_ticket_including_trash("AT-1")
            .unwrap()
            .ticket
            .trashed_at
            .is_some()
    );

    connection
        .execute("UPDATE projects SET archived = 0 WHERE prefix = 'AT'", [])
        .unwrap();
    connection.close().unwrap();
    assert!(store.restore_tickets(request()).unwrap().changed);
}

#[test]
fn concurrent_ancestry_change_is_validated_after_waiting_without_partial_restore() {
    let (dir, store) = store();
    create(&store, "active-root", "Active root", Stage::Todo, None);
    create(&store, "leaf", "Leaf", Stage::Todo, Some("AT-1"));
    create(&store, "trashed-parent", "Trashed parent", Stage::Todo, None);
    trash(&store, "AT-2");
    trash(&store, "AT-3");
    let leaf = store.get_ticket_including_trash("AT-2").unwrap().ticket;

    let connection = Connection::open(dir.path().join("forge.sqlite3")).unwrap();
    connection.execute_batch("BEGIN IMMEDIATE").unwrap();
    connection
        .execute("UPDATE tasks SET parent_number = 3 WHERE number = 2", [])
        .unwrap();
    let waiting_store = store.clone();
    let restore = thread::spawn(move || {
        waiting_store.restore_tickets(RestoreTickets {
            request_key: Some("ancestry-race".into()),
            tickets: vec![RestoreTicket {
                reference: "AT-2".into(),
                expected_revision: leaf.revision,
            }],
        })
    });
    thread::sleep(Duration::from_millis(50));
    connection.execute_batch("COMMIT").unwrap();

    let error = restore.join().unwrap().unwrap_err();
    assert_eq!(error.code(), ErrorCode::DomainRestriction);
    assert_eq!(
        error.details["missing_ancestors"],
        serde_json::json!([{ "ref": "AT-3", "title": "Trashed parent" }])
    );
    assert!(
        store
            .get_ticket_including_trash("AT-2")
            .unwrap()
            .ticket
            .trashed_at
            .is_some()
    );
}

#[test]
fn restore_retains_labels_and_does_not_resurrect_removed_dependencies() {
    let (_dir, store) = store();
    let label = store
        .create_label(CreateLabel {
            request_key: "label".into(),
            project_prefix: "AT".into(),
            input: LabelInput { name: "Auth".into() },
        })
        .unwrap()
        .label;
    let first = store
        .create_ticket(CreateTicket {
            request_key: "first".into(),
            project_prefix: "AT".into(),
            title: "First".into(),
            stage: Some(Stage::Todo),
            description: None,
            parent_ref: None,
            label_ids: Some(vec![label.id.clone()]),
        })
        .unwrap()
        .ticket;
    let second = create(&store, "second", "Second", Stage::Todo, None);
    store
        .add_dependency(ChangeDependency {
            request_key: Some("link".into()),
            blocker_ref: first.reference.clone(),
            dependent_ref: second.reference.clone(),
            expected_blocker_revision: first.revision,
            expected_dependent_revision: second.revision,
        })
        .unwrap();
    trash(&store, "AT-1");
    let trashed = store.get_ticket_including_trash("AT-1").unwrap().ticket;

    store
        .restore_tickets(RestoreTickets {
            request_key: None,
            tickets: vec![RestoreTicket {
                reference: "AT-1".into(),
                expected_revision: trashed.revision,
            }],
        })
        .unwrap();
    let restored = store.get_ticket("AT-1").unwrap();
    assert_eq!(restored.ticket.labels[0].id, label.id);
    assert!(restored.dependent_refs.is_empty());
    assert!(store.get_ticket("AT-2").unwrap().blocker_refs.is_empty());
}
