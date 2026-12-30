use std::{
    sync::{Arc, Barrier},
    thread,
};

use forge_core::{
    ChangeDependency, CountTicketsByStage, CreateLabel, CreateProject, CreateTicket, ErrorCode, FindTickets,
    ForgeStore, LabelInput, ListTickets, SortDirection, Stage, StageTotals, TicketSort, TrashTicket, UpdateTicket,
    UpdateTicketInput,
};
use rusqlite::Connection;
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

fn find(project_prefix: &str) -> FindTickets {
    FindTickets::for_project(project_prefix)
}

#[test]
fn project_query_defaults_match_the_minimal_wire_request() {
    let wire: FindTickets = serde_json::from_value(serde_json::json!({"project_prefix": "AT"})).unwrap();
    assert_eq!(
        serde_json::to_value(find("AT")).unwrap(),
        serde_json::to_value(wire).unwrap()
    );
}

fn create(store: &ForgeStore, key: &str, title: &str, stage: Option<Stage>) -> forge_core::TicketCreateResult {
    store
        .create_ticket(CreateTicket {
            request_key: key.into(),
            project_prefix: "at".into(),
            title: title.into(),
            stage,
            description: None,
            parent_ref: None,
            label_ids: None,
        })
        .unwrap()
}

#[test]
fn creates_duplicate_titles_in_every_stage_with_project_local_refs() {
    let (_dir, store) = store();
    let stages = [
        Stage::Backlog,
        Stage::Todo,
        Stage::InProgress,
        Stage::Done,
        Stage::Canceled,
    ];
    for (index, stage) in stages.into_iter().enumerate() {
        let result = create(&store, &format!("ticket-{index}"), "Same title", Some(stage));
        assert_eq!(result.ticket.reference, format!("AT-{}", index + 1));
        assert_eq!(result.ticket.project_prefix, "AT");
        assert_eq!(result.ticket.stage, stage);
        assert!(!result.replayed);
    }

    let defaulted = create(&store, "default", "  Default backlog  ", None);
    assert_eq!(defaulted.ticket.title, "Default backlog");
    assert_eq!(defaulted.ticket.stage, Stage::Backlog);
    assert_eq!(defaulted.ticket.parent_ref, None);
    assert!(defaulted.ticket.labels.is_empty());
    assert!(!defaulted.ticket.ready);
    assert!(!defaulted.ticket.blocked);
    assert_eq!(defaulted.ticket.trashed_at, None);
}

#[test]
fn rejects_blank_multiline_and_unknown_project_without_consuming_the_key() {
    let (_dir, store) = store();
    for title in ["", "   ", "first\nsecond", "first\rsecond"] {
        let error = store
            .create_ticket(CreateTicket {
                request_key: format!("bad-{title:?}"),
                project_prefix: "AT".into(),
                title: title.into(),
                stage: None,
                description: None,
                parent_ref: None,
                label_ids: None,
            })
            .unwrap_err();
        assert_eq!(error.code(), ErrorCode::InvalidInput);
    }

    let request = CreateTicket {
        request_key: "retry-missing".into(),
        project_prefix: "NEW".into(),
        title: "Will work later".into(),
        stage: None,
        description: None,
        parent_ref: None,
        label_ids: None,
    };
    assert_eq!(
        store.create_ticket(request.clone()).unwrap_err().code(),
        ErrorCode::NotFound
    );
    store
        .create_project(CreateProject {
            request_key: "new-project".into(),
            name: "New".into(),
            prefix: "NEW".into(),
        })
        .unwrap();
    assert_eq!(store.create_ticket(request).unwrap().ticket.reference, "NEW-1");
}

#[test]
fn get_and_list_expose_the_complete_baseline_read_shapes() {
    let (_dir, store) = store();
    create(&store, "one", "Older", Some(Stage::Todo));
    create(&store, "two", "Newer", Some(Stage::Done));

    let page = store
        .list_tickets(ListTickets {
            project_prefix: "at".into(),
            cursor: None,
            limit: Some(1),
        })
        .unwrap();
    assert_eq!(page.tickets.len(), 1);
    assert_eq!(page.tickets[0].reference, "AT-2");
    assert!(page.next_cursor.is_some());

    let second = store
        .list_tickets(ListTickets {
            project_prefix: "AT".into(),
            cursor: page.next_cursor,
            limit: Some(200),
        })
        .unwrap();
    assert_eq!(
        second
            .tickets
            .iter()
            .map(|ticket| ticket.reference.as_str())
            .collect::<Vec<_>>(),
        ["AT-1"]
    );
    assert!(second.tickets[0].ready);

    let ticket = store.get_ticket("at-1").unwrap();
    assert_eq!(ticket.ticket.reference, "AT-1");
    assert_eq!(ticket.description, None);
    assert!(ticket.blocker_refs.is_empty());
    assert!(ticket.dependent_refs.is_empty());
    assert!(ticket.unmet_blocker_refs.is_empty());

    assert_eq!(store.get_ticket("1").unwrap_err().code(), ErrorCode::InvalidInput);
    assert_eq!(store.get_ticket("AT").unwrap_err().code(), ErrorCode::InvalidInput);
    let error = store.get_ticket("at-999").unwrap_err();
    assert_eq!(error.code(), ErrorCode::NotFound);
    assert_eq!(error.details["ref"], "AT-999");
    assert_eq!(
        store
            .list_tickets(ListTickets {
                project_prefix: "AT".into(),
                cursor: None,
                limit: Some(201)
            })
            .unwrap_err()
            .code(),
        ErrorCode::InvalidInput
    );
}

#[test]
fn guarded_update_changes_only_supplied_fields_and_no_op_preserves_metadata() {
    let (_dir, store) = store();
    let original = create(&store, "original", "Original", Some(Stage::Backlog)).ticket;

    let title_update = store
        .update_ticket(UpdateTicket {
            request_key: Some("title-update".into()),
            reference: "at-1".into(),
            expected_revision: original.revision.clone(),
            input: UpdateTicketInput {
                title: Some("  Revised  ".into()),
                stage: None,
                description: None,
                parent_ref: None,
                label_ids: None,
            },
        })
        .unwrap();
    assert!(title_update.changed);
    assert!(!title_update.replayed);
    assert_eq!(title_update.ticket.title, "Revised");
    assert_eq!(title_update.ticket.stage, Stage::Backlog);
    assert_eq!(title_update.ticket.created_at, original.created_at);
    assert_ne!(title_update.ticket.revision, original.revision);

    let no_op = store
        .update_ticket(UpdateTicket {
            request_key: None,
            reference: "AT-1".into(),
            expected_revision: title_update.ticket.revision.clone(),
            input: UpdateTicketInput {
                title: Some("Revised".into()),
                stage: Some(Stage::Backlog),
                description: None,
                parent_ref: None,
                label_ids: None,
            },
        })
        .unwrap();
    assert!(!no_op.changed);
    assert_eq!(no_op.ticket.revision, title_update.ticket.revision);
    assert_eq!(no_op.ticket.updated_at, title_update.ticket.updated_at);
}

#[test]
fn every_stage_can_transition_to_every_other_stage() {
    let (_dir, store) = store();
    let mut ticket = create(&store, "original", "Original", Some(Stage::Backlog)).ticket;
    let stages = [
        Stage::Backlog,
        Stage::Todo,
        Stage::InProgress,
        Stage::Done,
        Stage::Canceled,
    ];
    for from in stages {
        if ticket.stage != from {
            ticket = store
                .update_ticket(UpdateTicket {
                    request_key: None,
                    reference: ticket.reference.clone(),
                    expected_revision: ticket.revision.clone(),
                    input: UpdateTicketInput {
                        title: None,
                        stage: Some(from),
                        description: None,
                        parent_ref: None,
                        label_ids: None,
                    },
                })
                .unwrap()
                .ticket;
        }
        for to in stages {
            let result = store
                .update_ticket(UpdateTicket {
                    request_key: None,
                    reference: ticket.reference.clone(),
                    expected_revision: ticket.revision.clone(),
                    input: UpdateTicketInput {
                        title: None,
                        stage: Some(to),
                        description: None,
                        parent_ref: None,
                        label_ids: None,
                    },
                })
                .unwrap();
            assert_eq!(result.ticket.stage, to);
            ticket = result.ticket;
        }
    }
}

#[test]
fn guarded_update_rejects_stale_revision_and_replays_keyed_result() {
    let (_dir, store) = store();
    let original = create(&store, "original", "Original", None).ticket;
    let request = UpdateTicket {
        request_key: Some("update".into()),
        reference: "AT-1".into(),
        expected_revision: original.revision.clone(),
        input: UpdateTicketInput {
            title: None,
            stage: Some(Stage::Done),
            description: None,
            parent_ref: None,
            label_ids: None,
        },
    };
    let first = store.update_ticket(request.clone()).unwrap();
    assert_eq!(first.ticket.stage, Stage::Done);

    let replay = store.update_ticket(request).unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.ticket, first.ticket);

    let stale = store
        .update_ticket(UpdateTicket {
            request_key: None,
            reference: "AT-1".into(),
            expected_revision: original.revision,
            input: UpdateTicketInput {
                title: Some("Stale".into()),
                stage: None,
                description: None,
                parent_ref: None,
                label_ids: None,
            },
        })
        .unwrap_err();
    assert_eq!(stale.code(), ErrorCode::RevisionConflict);
    assert_eq!(stale.details["current_revision"], first.ticket.revision);
    assert_eq!(store.get_ticket("AT-1").unwrap().ticket.title, "Original");
}

#[test]
fn guarded_update_rejects_empty_patch_and_invalid_titles_without_consuming_key() {
    let (_dir, store) = store();
    let original = create(&store, "original", "Original", None).ticket;
    for input in [
        UpdateTicketInput {
            title: None,
            stage: None,
            description: None,
            parent_ref: None,
            label_ids: None,
        },
        UpdateTicketInput {
            title: Some("   ".into()),
            stage: None,
            description: None,
            parent_ref: None,
            label_ids: None,
        },
        UpdateTicketInput {
            title: Some("two\nlines".into()),
            stage: None,
            description: None,
            parent_ref: None,
            label_ids: None,
        },
    ] {
        let error = store
            .update_ticket(UpdateTicket {
                request_key: Some("reusable".into()),
                reference: "AT-1".into(),
                expected_revision: original.revision.clone(),
                input,
            })
            .unwrap_err();
        assert_eq!(error.code(), ErrorCode::InvalidInput);
    }

    assert!(
        store
            .update_ticket(UpdateTicket {
                request_key: Some("reusable".into()),
                reference: "AT-1".into(),
                expected_revision: original.revision,
                input: UpdateTicketInput {
                    title: Some("Valid".into()),
                    stage: None,
                    description: None,
                    parent_ref: None,
                    label_ids: None,
                },
            })
            .unwrap()
            .changed
    );
}

#[test]
fn identical_request_replays_original_result_after_restart() {
    let (dir, store) = store();
    let request = CreateTicket {
        request_key: "stable-ticket".into(),
        project_prefix: "AT".into(),
        title: "Stable".into(),
        stage: Some(Stage::InProgress),
        description: None,
        parent_ref: None,
        label_ids: None,
    };
    let first = store.create_ticket(request.clone()).unwrap();
    drop(store);

    let reopened = ForgeStore::open(dir.path().join("forge.sqlite3")).unwrap();
    assert_eq!(reopened.get_ticket("AT-1").unwrap().ticket, first.ticket);
    let replay = reopened
        .create_ticket(CreateTicket {
            project_prefix: "at".into(),
            title: " Stable ".into(),
            ..request
        })
        .unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.ticket, first.ticket);

    let changed = reopened
        .create_ticket(CreateTicket {
            request_key: "stable-ticket".into(),
            project_prefix: "AT".into(),
            title: "Different".into(),
            stage: Some(Stage::InProgress),
            description: None,
            parent_ref: None,
            label_ids: None,
        })
        .unwrap_err();
    assert_eq!(changed.code(), ErrorCode::RequestConflict);
}

#[test]
fn trashed_to_do_ticket_is_not_ready_when_read_directly() {
    let (dir, store) = store();
    create(&store, "todo", "Selected work", Some(Stage::Todo));
    drop(store);
    let path = dir.path().join("forge.sqlite3");
    let connection = Connection::open(&path).unwrap();
    connection
        .execute("UPDATE tasks SET trashed_at = '2026-09-20T01:00:00.000Z'", [])
        .unwrap();
    connection.close().unwrap();

    let store = ForgeStore::open(path).unwrap();
    let error = store.get_ticket("at-1").unwrap_err();
    assert_eq!(error.code(), ErrorCode::TicketTrashed);
    assert_eq!(error.details["ref"], "AT-1");
    let ticket = store.get_ticket_including_trash("AT-1").unwrap();
    assert!(!ticket.ticket.ready);
    assert_eq!(ticket.ticket.trashed_at.as_deref(), Some("2026-09-20T01:00:00.000Z"));
}

#[test]
fn archived_projects_reject_ticket_creation() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("forge.sqlite3");
    let store = ForgeStore::initialize(&path).unwrap();
    store
        .create_project(CreateProject {
            request_key: "project".into(),
            name: "Atlas".into(),
            prefix: "AT".into(),
        })
        .unwrap();
    drop(store);
    let connection = Connection::open(&path).unwrap();
    connection
        .execute("UPDATE projects SET archived = 1 WHERE prefix = 'AT'", [])
        .unwrap();
    connection.close().unwrap();

    let store = ForgeStore::open(&path).unwrap();
    let error = store
        .create_ticket(CreateTicket {
            request_key: "archived-ticket".into(),
            project_prefix: "AT".into(),
            title: "Must not be created".into(),
            stage: None,
            description: None,
            parent_ref: None,
            label_ids: None,
        })
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::DomainRestriction);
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
fn opening_the_previous_project_store_migrates_it_without_losing_data() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("forge.sqlite3");
    let connection = Connection::open(&path).unwrap();
    connection.execute_batch(
        "PRAGMA application_id = 1179603527;
         PRAGMA user_version = 1;
         CREATE TABLE projects (
            id TEXT PRIMARY KEY NOT NULL,
            name TEXT NOT NULL,
            prefix TEXT NOT NULL COLLATE NOCASE UNIQUE,
            revision TEXT NOT NULL,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            archived INTEGER NOT NULL DEFAULT 0 CHECK (archived IN (0, 1))
         );
         CREATE TABLE receipts (
            request_key TEXT PRIMARY KEY NOT NULL,
            fingerprint TEXT NOT NULL,
            result_json TEXT NOT NULL,
            committed_at TEXT NOT NULL
         );
         INSERT INTO projects VALUES ('project-id', 'Atlas', 'AT', 'revision', '2026-09-20T00:00:00.000Z', '2026-09-20T00:00:00.000Z', 0);"
    ).unwrap();
    connection.close().unwrap();

    let store = ForgeStore::open(&path).unwrap();
    assert_eq!(store.get_project("AT").unwrap().name, "Atlas");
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
    assert_eq!(
        create(&store, "migrated-ticket", "After migration", None)
            .ticket
            .reference,
        "AT-1"
    );
}

#[test]
fn opening_a_ticket_store_without_descriptions_preserves_tickets() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("forge.sqlite3");
    let connection = Connection::open(&path).unwrap();
    connection.execute_batch(
        "PRAGMA application_id = 1179603527;
         PRAGMA user_version = 2;
         CREATE TABLE projects (
            id TEXT PRIMARY KEY NOT NULL,
            name TEXT NOT NULL,
            prefix TEXT NOT NULL COLLATE NOCASE UNIQUE,
            revision TEXT NOT NULL,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            archived INTEGER NOT NULL DEFAULT 0 CHECK (archived IN (0, 1))
         );
         CREATE TABLE receipts (
            request_key TEXT PRIMARY KEY NOT NULL,
            fingerprint TEXT NOT NULL,
            result_json TEXT NOT NULL,
            committed_at TEXT NOT NULL
         );
         CREATE TABLE task_sequences (
            project_id TEXT PRIMARY KEY NOT NULL REFERENCES projects(id),
            next_number INTEGER NOT NULL CHECK (next_number > 0)
         );
         CREATE TABLE tasks (
            project_id TEXT NOT NULL REFERENCES projects(id),
            number INTEGER NOT NULL CHECK (number > 0),
            title TEXT NOT NULL,
            stage TEXT NOT NULL CHECK (stage IN ('backlog', 'to-do', 'in-progress', 'done', 'canceled')),
            revision TEXT NOT NULL,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            trashed_at TEXT,
            PRIMARY KEY (project_id, number)
         );
         INSERT INTO projects VALUES ('project-id', 'Atlas', 'AT', 'project-revision', '2026-09-20T00:00:00.000Z', '2026-09-20T00:00:00.000Z', 0);
         INSERT INTO task_sequences VALUES ('project-id', 2);
         INSERT INTO tasks VALUES ('project-id', 1, 'Existing task', 'to-do', 'task-revision', '2026-09-20T00:00:00.000Z', '2026-09-20T00:00:00.000Z', NULL);"
    ).unwrap();
    connection.close().unwrap();

    let store = ForgeStore::open(path).unwrap();
    let existing = store.get_ticket("AT-1").unwrap();
    assert_eq!(existing.ticket.title, "Existing task");
    assert_eq!(existing.description, None);
    let updated = store
        .update_ticket(UpdateTicket {
            request_key: None,
            reference: "AT-1".into(),
            expected_revision: existing.ticket.revision,
            input: UpdateTicketInput {
                title: None,
                stage: None,
                description: Some(Some("Added after migration".into())),
                parent_ref: None,
                label_ids: None,
            },
        })
        .unwrap();
    assert_eq!(updated.description.as_deref(), Some("Added after migration"));
}

#[test]
fn opening_a_ticket_store_without_hierarchy_preserves_existing_tickets() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("forge.sqlite3");
    let connection = Connection::open(&path).unwrap();
    connection.execute_batch(
        "PRAGMA application_id = 1179603527;
         PRAGMA user_version = 3;
         CREATE TABLE projects (
            id TEXT PRIMARY KEY NOT NULL, name TEXT NOT NULL, prefix TEXT NOT NULL COLLATE NOCASE UNIQUE,
            revision TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
            archived INTEGER NOT NULL DEFAULT 0 CHECK (archived IN (0, 1))
         );
         CREATE TABLE receipts (
            request_key TEXT PRIMARY KEY NOT NULL, fingerprint TEXT NOT NULL,
            result_json TEXT NOT NULL, committed_at TEXT NOT NULL
         );
         CREATE TABLE task_sequences (
            project_id TEXT PRIMARY KEY NOT NULL REFERENCES projects(id),
            next_number INTEGER NOT NULL CHECK (next_number > 0)
         );
         CREATE TABLE tasks (
            project_id TEXT NOT NULL REFERENCES projects(id), number INTEGER NOT NULL CHECK (number > 0),
            title TEXT NOT NULL, description TEXT,
            stage TEXT NOT NULL CHECK (stage IN ('backlog', 'to-do', 'in-progress', 'done', 'canceled')),
            revision TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL, trashed_at TEXT,
            PRIMARY KEY (project_id, number)
         );
         INSERT INTO projects VALUES ('project-id', 'Atlas', 'AT', 'project-revision', '2026-09-20T00:00:00.000Z', '2026-09-20T00:00:00.000Z', 0);
         INSERT INTO task_sequences VALUES ('project-id', 2);
         INSERT INTO tasks VALUES ('project-id', 1, 'Existing task', 'Existing description', 'to-do', 'task-revision', '2026-09-20T00:00:00.000Z', '2026-09-20T00:00:00.000Z', NULL);",
    ).unwrap();
    connection.close().unwrap();

    let store = ForgeStore::open(path).unwrap();
    let existing = store.get_ticket("AT-1").unwrap();
    assert_eq!(existing.ticket.title, "Existing task");
    assert_eq!(existing.description.as_deref(), Some("Existing description"));
    assert_eq!(existing.ticket.parent_ref, None);
    let child = store
        .create_ticket(CreateTicket {
            request_key: "post-migration-child".into(),
            project_prefix: "AT".into(),
            title: "Child".into(),
            stage: None,
            description: None,
            parent_ref: Some("AT-1".into()),
            label_ids: None,
        })
        .unwrap();
    assert_eq!(child.ticket.parent_ref.as_deref(), Some("AT-1"));
}

#[test]
fn description_round_trips_clears_and_shares_guarded_update_semantics() {
    let (_dir, store) = store();
    let original = store
        .create_ticket(CreateTicket {
            request_key: "described-ticket".into(),
            project_prefix: "AT".into(),
            title: "Document behavior".into(),
            stage: None,
            description: Some("First line\n\n- item\n\n```rs\nlet safe = true;\n```".into()),
            parent_ref: None,
            label_ids: None,
        })
        .unwrap()
        .ticket;
    let created = store.get_ticket("AT-1").unwrap();
    assert_eq!(
        created.description.as_deref(),
        Some("First line\n\n- item\n\n```rs\nlet safe = true;\n```")
    );

    let omitted = store
        .update_ticket(UpdateTicket {
            request_key: None,
            reference: "AT-1".into(),
            expected_revision: original.revision,
            input: UpdateTicketInput {
                title: Some("Document behavior precisely".into()),
                stage: None,
                description: None,
                parent_ref: None,
                label_ids: None,
            },
        })
        .unwrap();
    assert_eq!(omitted.description, created.description);

    let cleared = store
        .update_ticket(UpdateTicket {
            request_key: Some("clear-description".into()),
            reference: "AT-1".into(),
            expected_revision: omitted.ticket.revision.clone(),
            input: UpdateTicketInput {
                title: None,
                stage: None,
                description: Some(None),
                parent_ref: None,
                label_ids: None,
            },
        })
        .unwrap();
    assert!(cleared.changed);
    assert_eq!(cleared.description, None);
    assert_ne!(cleared.ticket.revision, omitted.ticket.revision);

    let no_op = store
        .update_ticket(UpdateTicket {
            request_key: None,
            reference: "AT-1".into(),
            expected_revision: cleared.ticket.revision.clone(),
            input: UpdateTicketInput {
                title: None,
                stage: None,
                description: Some(None),
                parent_ref: None,
                label_ids: None,
            },
        })
        .unwrap();
    assert!(!no_op.changed);
    assert_eq!(no_op.ticket.revision, cleared.ticket.revision);
    assert_eq!(no_op.ticket.updated_at, cleared.ticket.updated_at);
}

#[test]
fn description_patch_json_distinguishes_omission_from_null_and_rejects_unknown_fields() {
    let omitted = UpdateTicketInput {
        title: Some("Changed".into()),
        stage: None,
        description: None,
        parent_ref: None,
        label_ids: None,
    };
    let json = serde_json::to_value(&omitted).unwrap();
    assert!(json.get("description").is_none());
    assert_eq!(
        serde_json::from_value::<UpdateTicketInput>(json).unwrap().description,
        None
    );
    assert_eq!(
        serde_json::from_str::<UpdateTicketInput>("{\"description\":null}")
            .unwrap()
            .description,
        Some(None)
    );
    assert!(
        serde_json::from_str::<CreateTicket>(
            "{\"request_key\":\"key\",\"project_prefix\":\"AT\",\"title\":\"Ticket\",\"stage\":null,\"descriptino\":\"typo\"}"
        )
        .is_err()
    );
    assert!(
        serde_json::from_str::<UpdateTicket>(
            "{\"request_key\":null,\"reference\":\"AT-1\",\"expected_revision\":\"rev\",\"input\":{\"title\":null,\"stage\":null},\"unexpected\":true}"
        )
        .is_err()
    );
}

#[test]
fn recursive_subtickets_preserve_identity_and_expose_ancestry() {
    let (_dir, store) = store();
    let root = create(&store, "root", "Root", Some(Stage::Done)).ticket;
    let mut parent = root.clone();
    let mut chain = vec![root.clone()];
    for depth in 1..=12 {
        parent = store
            .create_ticket(CreateTicket {
                request_key: format!("child-{depth}"),
                project_prefix: "AT".into(),
                title: format!("Level {depth}"),
                stage: Some(if depth == 12 { Stage::Todo } else { Stage::Canceled }),
                description: None,
                parent_ref: Some(parent.reference.clone()),
                label_ids: None,
            })
            .unwrap()
            .ticket;
        chain.push(parent.clone());
    }

    let moved_before = chain[5].clone();
    let descendant_before = chain.last().unwrap().clone();
    let moved = store
        .update_ticket(UpdateTicket {
            request_key: Some("move-subtree".into()),
            reference: moved_before.reference.clone(),
            expected_revision: moved_before.revision,
            input: UpdateTicketInput {
                title: None,
                stage: None,
                description: None,
                parent_ref: Some(Some(root.reference.clone())),
                label_ids: None,
            },
        })
        .unwrap();
    assert_eq!(moved.ticket.parent_ref.as_deref(), Some("AT-1"));
    assert_eq!(moved.ticket.parent_title.as_deref(), Some("Root"));
    assert_eq!(moved.ticket.stage, Stage::Canceled);
    assert_eq!(moved.ticket.created_at, moved_before.created_at);
    assert_eq!(store.get_ticket("AT-1").unwrap().ticket.stage, Stage::Done);
    assert_eq!(
        store.get_ticket(&moved.ticket.reference).unwrap().ancestor_refs,
        ["AT-1"]
    );
    assert_eq!(store.get_ticket("AT-1").unwrap().ticket.direct_subticket_count, 2);
    assert_eq!(
        store.get_ticket(&descendant_before.reference).unwrap().ticket,
        descendant_before
    );
    assert_eq!(
        store
            .get_ticket(&descendant_before.reference)
            .unwrap()
            .ancestor_refs
            .len(),
        8
    );
}

#[test]
fn parent_patch_distinguishes_omission_and_null_and_rejects_cycles_atomically() {
    let (_dir, store) = store();
    let root = create(&store, "root", "Root", None).ticket;
    let child = store
        .create_ticket(CreateTicket {
            request_key: "child".into(),
            project_prefix: "AT".into(),
            title: "Child".into(),
            stage: Some(Stage::InProgress),
            description: None,
            parent_ref: Some(root.reference.clone()),
            label_ids: None,
        })
        .unwrap()
        .ticket;

    assert_eq!(child.parent_title.as_deref(), Some("Root"));
    let renamed = store
        .update_ticket(UpdateTicket {
            request_key: None,
            reference: child.reference.clone(),
            expected_revision: child.revision,
            input: UpdateTicketInput {
                title: Some("Child renamed".into()),
                stage: None,
                description: None,
                parent_ref: None,
                label_ids: None,
            },
        })
        .unwrap();
    assert_eq!(renamed.ticket.parent_ref.as_deref(), Some("AT-1"));
    assert_eq!(renamed.ticket.parent_title.as_deref(), Some("Root"));

    let error = store
        .update_ticket(UpdateTicket {
            request_key: None,
            reference: root.reference.clone(),
            expected_revision: root.revision.clone(),
            input: UpdateTicketInput {
                title: Some("Must roll back".into()),
                stage: None,
                description: None,
                parent_ref: Some(Some(renamed.ticket.reference.clone())),
                label_ids: None,
            },
        })
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::InvalidInput);
    assert_eq!(error.details["cycle_path"], serde_json::json!(["AT-1", "AT-2", "AT-1"]));
    assert_eq!(store.get_ticket("AT-1").unwrap().ticket.title, "Root");

    let top_level = store
        .update_ticket(UpdateTicket {
            request_key: None,
            reference: renamed.ticket.reference,
            expected_revision: renamed.ticket.revision,
            input: UpdateTicketInput {
                title: None,
                stage: None,
                description: None,
                parent_ref: Some(None),
                label_ids: None,
            },
        })
        .unwrap();
    assert_eq!(top_level.ticket.parent_ref, None);
    assert_eq!(top_level.ticket.parent_title, None);
}

#[test]
fn rejects_cross_project_and_trashed_parents_before_creation() {
    let (dir, store) = store();
    let root = create(&store, "root", "Root", None).ticket;
    store
        .create_project(CreateProject {
            request_key: "beta".into(),
            name: "Beta".into(),
            prefix: "BT".into(),
        })
        .unwrap();
    let existing_child = store
        .create_ticket(CreateTicket {
            request_key: "existing-child".into(),
            project_prefix: "AT".into(),
            title: "Existing child".into(),
            stage: None,
            description: None,
            parent_ref: Some(root.reference.clone()),
            label_ids: None,
        })
        .unwrap()
        .ticket;
    let cross = store
        .create_ticket(CreateTicket {
            request_key: "cross".into(),
            project_prefix: "BT".into(),
            title: "Cross".into(),
            stage: None,
            description: None,
            parent_ref: Some(root.reference.clone()),
            label_ids: None,
        })
        .unwrap_err();
    assert_eq!(cross.code(), ErrorCode::InvalidInput);

    drop(store);
    let path = dir.path().join("forge.sqlite3");
    let connection = Connection::open(&path).unwrap();
    connection
        .execute("UPDATE tasks SET trashed_at = 'now' WHERE number = 1", [])
        .unwrap();
    connection.close().unwrap();
    let store = ForgeStore::open(path).unwrap();
    let edited_child = store
        .update_ticket(UpdateTicket {
            request_key: None,
            reference: existing_child.reference,
            expected_revision: existing_child.revision,
            input: UpdateTicketInput {
                title: Some("Edited below trashed parent".into()),
                stage: None,
                description: None,
                parent_ref: None,
                label_ids: None,
            },
        })
        .unwrap();
    assert_eq!(edited_child.ticket.parent_ref.as_deref(), Some("AT-1"));
    let trashed = store
        .create_ticket(CreateTicket {
            request_key: "trashed-parent".into(),
            project_prefix: "AT".into(),
            title: "Blocked child".into(),
            stage: None,
            description: None,
            parent_ref: Some("AT-1".into()),
            label_ids: None,
        })
        .unwrap_err();
    assert_eq!(trashed.code(), ErrorCode::InvalidInput);
}

#[test]
fn parent_and_child_stage_transitions_never_roll_up_or_cascade() {
    let (_dir, store) = store();
    let mut parent = create(&store, "parent", "Parent", Some(Stage::Done)).ticket;
    let mut child = store
        .create_ticket(CreateTicket {
            request_key: "stage-child".into(),
            project_prefix: "AT".into(),
            title: "Child".into(),
            stage: Some(Stage::Canceled),
            description: None,
            parent_ref: Some(parent.reference.clone()),
            label_ids: None,
        })
        .unwrap()
        .ticket;
    let stages = [
        Stage::Backlog,
        Stage::Todo,
        Stage::InProgress,
        Stage::Done,
        Stage::Canceled,
    ];

    for stage in stages {
        let unchanged_child = child.clone();
        parent = store
            .update_ticket(UpdateTicket {
                request_key: None,
                reference: parent.reference.clone(),
                expected_revision: parent.revision,
                input: UpdateTicketInput {
                    title: None,
                    stage: Some(stage),
                    description: None,
                    parent_ref: None,
                    label_ids: None,
                },
            })
            .unwrap()
            .ticket;
        assert_eq!(store.get_ticket(&child.reference).unwrap().ticket, unchanged_child);

        let unchanged_parent = parent.clone();
        child = store
            .update_ticket(UpdateTicket {
                request_key: None,
                reference: child.reference.clone(),
                expected_revision: child.revision,
                input: UpdateTicketInput {
                    title: None,
                    stage: Some(stage),
                    description: None,
                    parent_ref: None,
                    label_ids: None,
                },
            })
            .unwrap()
            .ticket;
        assert_eq!(store.get_ticket(&parent.reference).unwrap().ticket, unchanged_parent);
    }
}

#[test]
fn concurrent_opposite_reparents_commit_at_most_one_direction() {
    let (dir, store) = store();
    let left = create(&store, "left", "Left", None).ticket;
    let right = create(&store, "right", "Right", None).ticket;
    drop(store);

    let barrier = Arc::new(Barrier::new(3));
    let handles: Vec<_> = [(left, "AT-2"), (right, "AT-1")]
        .into_iter()
        .map(|(ticket, parent_ref)| {
            let path = dir.path().join("forge.sqlite3");
            let barrier = barrier.clone();
            thread::spawn(move || {
                let store = ForgeStore::open(path).unwrap();
                barrier.wait();
                store.update_ticket(UpdateTicket {
                    request_key: None,
                    reference: ticket.reference,
                    expected_revision: ticket.revision,
                    input: UpdateTicketInput {
                        title: None,
                        stage: None,
                        description: None,
                        parent_ref: Some(Some(parent_ref.into())),
                        label_ids: None,
                    },
                })
            })
        })
        .collect();
    barrier.wait();
    let results: Vec<_> = handles.into_iter().map(|handle| handle.join().unwrap()).collect();
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    assert_eq!(results.iter().filter(|result| result.is_err()).count(), 1);

    let store = ForgeStore::open(dir.path().join("forge.sqlite3")).unwrap();
    let left = store.get_ticket("AT-1").unwrap().ticket;
    let right = store.get_ticket("AT-2").unwrap().ticket;
    assert_ne!(
        (left.parent_ref.as_deref(), right.parent_ref.as_deref()),
        (Some("AT-2"), Some("AT-1"))
    );
}

#[test]
fn direct_dependencies_derive_readiness_without_changing_dependents() {
    let (_dir, store) = store();
    let first = create(&store, "first", "First blocker", Some(Stage::Backlog)).ticket;
    let second = create(&store, "second", "Second blocker", Some(Stage::Done)).ticket;
    let dependent = create(&store, "dependent", "Dependent", Some(Stage::Todo)).ticket;

    let added = store
        .add_dependency(ChangeDependency {
            request_key: Some("add-first".into()),
            blocker_ref: first.reference.clone(),
            dependent_ref: dependent.reference.clone(),
            expected_blocker_revision: first.revision,
            expected_dependent_revision: dependent.revision,
        })
        .unwrap();
    let added = store
        .add_dependency(ChangeDependency {
            request_key: Some("add-second".into()),
            blocker_ref: second.reference.clone(),
            dependent_ref: dependent.reference.clone(),
            expected_blocker_revision: second.revision,
            expected_dependent_revision: added.dependent.revision,
        })
        .unwrap();
    assert!(added.dependent.blocked);
    assert!(!added.dependent.ready);
    let details = store.get_ticket("AT-3").unwrap();
    assert_eq!(details.blocker_refs, ["AT-1", "AT-2"]);
    assert_eq!(details.unmet_blocker_refs, ["AT-1"]);
    assert_eq!(store.get_ticket("AT-1").unwrap().dependent_refs, ["AT-3"]);

    let dependent_before = store.get_ticket("AT-3").unwrap().ticket;
    let first = store.get_ticket("AT-1").unwrap().ticket;
    let completed = store
        .update_ticket(UpdateTicket {
            request_key: Some("complete-first".into()),
            reference: first.reference,
            expected_revision: first.revision,
            input: UpdateTicketInput {
                title: None,
                stage: Some(Stage::Done),
                description: None,
                parent_ref: None,
                label_ids: None,
            },
        })
        .unwrap();
    let now_ready = store.get_ticket("AT-3").unwrap();
    assert!(now_ready.ticket.ready);
    assert!(!now_ready.ticket.blocked);
    assert!(now_ready.unmet_blocker_refs.is_empty());
    assert_eq!(now_ready.ticket.revision, dependent_before.revision);
    assert_eq!(now_ready.ticket.updated_at, dependent_before.updated_at);

    store
        .update_ticket(UpdateTicket {
            request_key: Some("reopen-first".into()),
            reference: completed.ticket.reference,
            expected_revision: completed.ticket.revision,
            input: UpdateTicketInput {
                title: None,
                stage: Some(Stage::InProgress),
                description: None,
                parent_ref: None,
                label_ids: None,
            },
        })
        .unwrap();
    let blocked_again = store.get_ticket("AT-3").unwrap().ticket;
    assert!(blocked_again.blocked);
    assert!(!blocked_again.ready);
    assert_eq!(blocked_again.revision, dependent_before.revision);
    assert_eq!(blocked_again.updated_at, dependent_before.updated_at);
}

#[test]
fn desktop_blocker_counts_reflect_only_unmet_direct_dependencies() {
    let (_dir, store) = store();
    let first = create(&store, "first", "First", Some(Stage::Backlog)).ticket;
    let second = create(&store, "second", "Second", Some(Stage::Done)).ticket;
    let third = create(&store, "third", "Third", Some(Stage::InProgress)).ticket;
    let dependent = create(&store, "dependent", "Dependent", Some(Stage::Todo)).ticket;
    let mut revision = dependent.revision;
    for blocker in [&first, &second, &third] {
        revision = store
            .add_dependency(ChangeDependency {
                request_key: Some(format!("link-{}", blocker.reference)),
                blocker_ref: blocker.reference.clone(),
                dependent_ref: dependent.reference.clone(),
                expected_blocker_revision: blocker.revision.clone(),
                expected_dependent_revision: revision,
            })
            .unwrap()
            .dependent
            .revision;
    }
    let counts = store.ticket_blocker_counts("AT").unwrap();
    assert_eq!(counts.get("AT-4"), Some(&2));
    assert!(!counts.contains_key("AT-2"));
    store
        .update_ticket(UpdateTicket {
            request_key: Some("finish-first".into()),
            reference: first.reference.clone(),
            expected_revision: store.get_ticket(&first.reference).unwrap().ticket.revision,
            input: UpdateTicketInput {
                title: None,
                stage: Some(Stage::Canceled),
                description: None,
                parent_ref: None,
                label_ids: None,
            },
        })
        .unwrap();
    assert_eq!(store.ticket_blocker_counts("AT").unwrap().get("AT-4"), Some(&1));
    let summary = store.ticket_summary("AT").unwrap();
    assert_eq!(summary.ticket_count, 4);
    assert_eq!(summary.ready_count, 0);
}

#[test]
fn dependency_changes_are_guarded_idempotent_and_update_both_endpoints() {
    let (_dir, store) = store();
    let blocker = create(&store, "blocker", "Blocker", None).ticket;
    let dependent = create(&store, "dependent", "Dependent", Some(Stage::Todo)).ticket;
    let blocker_created = blocker.created_at.clone();
    let dependent_created = dependent.created_at.clone();
    let request = ChangeDependency {
        request_key: Some("add".into()),
        blocker_ref: blocker.reference.clone(),
        dependent_ref: dependent.reference.clone(),
        expected_blocker_revision: blocker.revision.clone(),
        expected_dependent_revision: dependent.revision.clone(),
    };
    let added = store.add_dependency(request.clone()).unwrap();
    assert!(added.changed);
    assert_ne!(added.blocker.revision, blocker.revision);
    assert_ne!(added.dependent.revision, dependent.revision);
    assert_ne!(added.blocker.revision, added.dependent.revision);
    assert_eq!(added.blocker.updated_at, added.dependent.updated_at);
    assert_eq!(added.blocker.created_at, blocker_created);
    assert_eq!(added.dependent.created_at, dependent_created);

    let replay = store.add_dependency(request).unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.blocker, added.blocker);
    assert_eq!(replay.dependent, added.dependent);

    let no_op = store
        .add_dependency(ChangeDependency {
            request_key: None,
            blocker_ref: "AT-1".into(),
            dependent_ref: "AT-2".into(),
            expected_blocker_revision: added.blocker.revision.clone(),
            expected_dependent_revision: added.dependent.revision.clone(),
        })
        .unwrap();
    assert!(!no_op.changed);
    assert_eq!(no_op.blocker, added.blocker);
    assert_eq!(no_op.dependent, added.dependent);

    let stale = store
        .remove_dependency(ChangeDependency {
            request_key: None,
            blocker_ref: "at-1".into(),
            dependent_ref: "AT-2".into(),
            expected_blocker_revision: blocker.revision,
            expected_dependent_revision: added.dependent.revision,
        })
        .unwrap_err();
    assert_eq!(stale.code(), ErrorCode::RevisionConflict);
    assert_eq!(stale.details["ref"], "AT-1");
    assert_eq!(stale.details["ref"], stale.details["current"]["ref"]);

    let current_blocker = store.get_ticket("AT-1").unwrap().ticket;
    let current_dependent = store.get_ticket("AT-2").unwrap().ticket;
    let removed = store
        .remove_dependency(ChangeDependency {
            request_key: Some("remove".into()),
            blocker_ref: "AT-1".into(),
            dependent_ref: "AT-2".into(),
            expected_blocker_revision: current_blocker.revision,
            expected_dependent_revision: current_dependent.revision,
        })
        .unwrap();
    assert!(removed.changed);
    assert!(removed.dependent.ready);
    assert!(store.get_ticket("AT-2").unwrap().blocker_refs.is_empty());

    let absent = store
        .remove_dependency(ChangeDependency {
            request_key: None,
            blocker_ref: "AT-1".into(),
            dependent_ref: "AT-2".into(),
            expected_blocker_revision: removed.blocker.revision.clone(),
            expected_dependent_revision: removed.dependent.revision.clone(),
        })
        .unwrap();
    assert!(!absent.changed);
    assert_eq!(absent.blocker, removed.blocker);
    assert_eq!(absent.dependent, removed.dependent);
}

#[test]
fn dependencies_allow_hierarchy_edges_but_reject_every_directed_cycle() {
    let (_dir, store) = store();
    let root = create(&store, "root", "Root", Some(Stage::Done)).ticket;
    let child = store
        .create_ticket(CreateTicket {
            request_key: "child".into(),
            project_prefix: "AT".into(),
            title: "Child".into(),
            stage: Some(Stage::Canceled),
            description: None,
            parent_ref: Some(root.reference.clone()),
            label_ids: None,
        })
        .unwrap()
        .ticket;
    let leaf = create(&store, "leaf", "Leaf", Some(Stage::Done)).ticket;
    let first = store
        .add_dependency(ChangeDependency {
            request_key: None,
            blocker_ref: root.reference,
            dependent_ref: child.reference,
            expected_blocker_revision: root.revision,
            expected_dependent_revision: child.revision,
        })
        .unwrap();
    let second = store
        .add_dependency(ChangeDependency {
            request_key: None,
            blocker_ref: "AT-2".into(),
            dependent_ref: leaf.reference,
            expected_blocker_revision: first.dependent.revision,
            expected_dependent_revision: leaf.revision,
        })
        .unwrap();
    let cycle = store
        .add_dependency(ChangeDependency {
            request_key: Some("cycle-key".into()),
            blocker_ref: "AT-3".into(),
            dependent_ref: "AT-1".into(),
            expected_blocker_revision: second.dependent.revision,
            expected_dependent_revision: first.blocker.revision,
        })
        .unwrap_err();
    assert_eq!(cycle.code(), ErrorCode::InvalidInput);
    assert_eq!(
        cycle.details["cycle_path"],
        serde_json::json!(["AT-3", "AT-1", "AT-2", "AT-3"])
    );
    assert!(store.get_ticket("AT-1").unwrap().blocker_refs.is_empty());
}

#[test]
fn dependency_cycle_path_keeps_the_first_parent_of_a_shared_dependent() {
    let (_dir, store) = store();
    for key in ["root", "left", "right", "leaf"] {
        create(&store, key, key, None);
    }
    let add = |blocker: &str, dependent: &str| {
        store.add_dependency(ChangeDependency {
            request_key: None,
            blocker_ref: blocker.into(),
            dependent_ref: dependent.into(),
            expected_blocker_revision: store.get_ticket(blocker).unwrap().ticket.revision,
            expected_dependent_revision: store.get_ticket(dependent).unwrap().ticket.revision,
        })
    };
    add("AT-1", "AT-3").unwrap();
    add("AT-1", "AT-2").unwrap();
    add("AT-3", "AT-4").unwrap();
    add("AT-2", "AT-4").unwrap();
    let cycle = add("AT-4", "AT-1").unwrap_err();
    assert_eq!(
        cycle.details["cycle_path"],
        serde_json::json!(["AT-4", "AT-1", "AT-2", "AT-4"])
    );
}

#[test]
fn readiness_uses_only_unmet_direct_blockers_and_never_gates_stage_changes() {
    let (_dir, store) = store();
    let first = create(&store, "chain-first", "First", Some(Stage::Backlog)).ticket;
    let middle = create(&store, "chain-middle", "Middle", Some(Stage::Done)).ticket;
    let last = create(&store, "chain-last", "Last", Some(Stage::Todo)).ticket;
    let first_edge = store
        .add_dependency(ChangeDependency {
            request_key: None,
            blocker_ref: first.reference,
            dependent_ref: middle.reference,
            expected_blocker_revision: first.revision,
            expected_dependent_revision: middle.revision,
        })
        .unwrap();
    let second_edge = store
        .add_dependency(ChangeDependency {
            request_key: None,
            blocker_ref: "AT-2".into(),
            dependent_ref: last.reference,
            expected_blocker_revision: first_edge.dependent.revision,
            expected_dependent_revision: last.revision,
        })
        .unwrap();
    assert!(second_edge.dependent.ready);
    assert!(!second_edge.dependent.blocked);
    assert!(store.get_ticket("AT-3").unwrap().unmet_blocker_refs.is_empty());

    let direct = create(&store, "direct-blocker", "Direct blocker", Some(Stage::Backlog)).ticket;
    let blocked = store
        .add_dependency(ChangeDependency {
            request_key: None,
            blocker_ref: direct.reference,
            dependent_ref: "AT-3".into(),
            expected_blocker_revision: direct.revision,
            expected_dependent_revision: second_edge.dependent.revision,
        })
        .unwrap();
    assert!(blocked.dependent.blocked);
    assert!(!blocked.dependent.ready);

    let changed_stage = store
        .update_ticket(UpdateTicket {
            request_key: None,
            reference: "AT-3".into(),
            expected_revision: blocked.dependent.revision,
            input: UpdateTicketInput {
                title: None,
                stage: Some(Stage::Done),
                description: None,
                parent_ref: None,
                label_ids: None,
            },
        })
        .unwrap();
    assert_eq!(changed_stage.ticket.stage, Stage::Done);
}

#[test]
fn dependency_restrictions_reject_self_cross_project_trash_and_archives() {
    let (dir, store) = store();
    let left = create(&store, "restricted-left", "Left", None).ticket;
    let right = create(&store, "restricted-right", "Right", None).ticket;
    let self_link = store
        .add_dependency(ChangeDependency {
            request_key: None,
            blocker_ref: left.reference.clone(),
            dependent_ref: left.reference.clone(),
            expected_blocker_revision: left.revision.clone(),
            expected_dependent_revision: left.revision.clone(),
        })
        .unwrap_err();
    assert_eq!(self_link.code(), ErrorCode::InvalidInput);

    store
        .create_project(CreateProject {
            request_key: "restricted-project".into(),
            name: "Beta".into(),
            prefix: "BT".into(),
        })
        .unwrap();
    let other = store
        .create_ticket(CreateTicket {
            request_key: "restricted-other".into(),
            project_prefix: "BT".into(),
            title: "Other".into(),
            stage: None,
            description: None,
            parent_ref: None,
            label_ids: None,
        })
        .unwrap()
        .ticket;
    let cross = store
        .add_dependency(ChangeDependency {
            request_key: None,
            blocker_ref: left.reference.clone(),
            dependent_ref: other.reference,
            expected_blocker_revision: left.revision.clone(),
            expected_dependent_revision: other.revision,
        })
        .unwrap_err();
    assert_eq!(cross.code(), ErrorCode::InvalidInput);
    drop(store);

    let path = dir.path().join("forge.sqlite3");
    let connection = Connection::open(&path).unwrap();
    connection.execute("UPDATE tasks SET trashed_at = 'now' WHERE number = 2 AND project_id = (SELECT id FROM projects WHERE prefix = 'AT')", []).unwrap();
    connection.close().unwrap();
    let store = ForgeStore::open(&path).unwrap();
    let trashed = store
        .remove_dependency(ChangeDependency {
            request_key: None,
            blocker_ref: left.reference.clone(),
            dependent_ref: right.reference,
            expected_blocker_revision: left.revision.clone(),
            expected_dependent_revision: right.revision,
        })
        .unwrap_err();
    assert_eq!(trashed.code(), ErrorCode::InvalidInput);
    drop(store);

    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch("UPDATE tasks SET trashed_at = NULL; UPDATE projects SET archived = 1 WHERE prefix = 'AT';")
        .unwrap();
    connection.close().unwrap();
    let store = ForgeStore::open(path).unwrap();
    let archived = store
        .add_dependency(ChangeDependency {
            request_key: None,
            blocker_ref: "AT-1".into(),
            dependent_ref: "AT-2".into(),
            expected_blocker_revision: left.revision,
            expected_dependent_revision: store.get_ticket("AT-2").unwrap().ticket.revision,
        })
        .unwrap_err();
    assert_eq!(archived.code(), ErrorCode::DomainRestriction);
}

#[test]
fn concurrent_opposite_dependency_writes_cannot_create_a_cycle() {
    let (dir, store) = store();
    let left = create(&store, "left-dependency", "Left", None).ticket;
    let right = create(&store, "right-dependency", "Right", None).ticket;
    drop(store);
    let barrier = Arc::new(Barrier::new(3));
    let handles: Vec<_> = [(left.clone(), right.clone()), (right, left)]
        .into_iter()
        .map(|(blocker, dependent)| {
            let path = dir.path().join("forge.sqlite3");
            let barrier = barrier.clone();
            thread::spawn(move || {
                let store = ForgeStore::open(path).unwrap();
                barrier.wait();
                store.add_dependency(ChangeDependency {
                    request_key: None,
                    blocker_ref: blocker.reference,
                    dependent_ref: dependent.reference,
                    expected_blocker_revision: blocker.revision,
                    expected_dependent_revision: dependent.revision,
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
fn concurrent_creation_allocates_distinct_increasing_numbers() {
    let (dir, _) = store();
    let path = dir.path().join("forge.sqlite3");
    let barrier = Arc::new(Barrier::new(9));
    let handles: Vec<_> = (0..8)
        .map(|index| {
            let path = path.clone();
            let barrier = barrier.clone();
            thread::spawn(move || {
                let store = ForgeStore::open(path).unwrap();
                barrier.wait();
                create(&store, &format!("parallel-{index}"), "Parallel", None)
                    .ticket
                    .reference
            })
        })
        .collect();
    barrier.wait();
    let mut refs: Vec<_> = handles.into_iter().map(|handle| handle.join().unwrap()).collect();
    refs.sort_by_key(|reference| reference.split('-').nth(1).unwrap().parse::<u64>().unwrap());
    assert_eq!(refs, (1..=8).map(|number| format!("AT-{number}")).collect::<Vec<_>>());
}

#[test]
fn exact_ticket_filters_combine_with_documented_or_and_algebra() {
    let (_dir, store) = store();
    let backend = store
        .create_label(CreateLabel {
            request_key: "backend-label".into(),
            project_prefix: "AT".into(),
            input: LabelInput { name: "Backend".into() },
        })
        .unwrap()
        .label;
    let urgent = store
        .create_label(CreateLabel {
            request_key: "urgent-label".into(),
            project_prefix: "AT".into(),
            input: LabelInput { name: "Urgent".into() },
        })
        .unwrap()
        .label;
    let matching = store
        .create_ticket(CreateTicket {
            request_key: "matching".into(),
            project_prefix: "AT".into(),
            title: "Ship 100%_literal".into(),
            stage: Some(Stage::Todo),
            description: Some("Contains [brackets] and CASE".into()),
            parent_ref: None,
            label_ids: Some(vec![backend.id.clone(), urgent.id.clone()]),
        })
        .unwrap()
        .ticket;
    let other = store
        .create_ticket(CreateTicket {
            request_key: "other".into(),
            project_prefix: "AT".into(),
            title: "Other".into(),
            stage: Some(Stage::Done),
            description: Some("ordinary".into()),
            parent_ref: None,
            label_ids: Some(vec![backend.id.clone()]),
        })
        .unwrap()
        .ticket;
    let blocker = create(&store, "blocker", "Block first", Some(Stage::InProgress)).ticket;
    store
        .add_dependency(ChangeDependency {
            request_key: Some("edge".into()),
            blocker_ref: blocker.reference,
            dependent_ref: matching.reference.clone(),
            expected_blocker_revision: blocker.revision,
            expected_dependent_revision: matching.revision,
        })
        .unwrap();

    let mut labels_only = find("AT");
    labels_only.label_ids = vec![urgent.id.clone(), backend.id.clone(), urgent.id.clone()];
    let page = store.find_tickets(labels_only).unwrap();
    assert_eq!(page.tickets.len(), 1);
    assert_eq!(page.tickets[0].reference, matching.reference);

    let mut query = find("at");
    query.search = Some("%_LITERAL".into());
    query.stages = vec![Stage::Todo, Stage::Done];
    query.label_ids = vec![backend.id, urgent.id];
    query.ready = Some(false);
    query.blocked = Some(true);
    let page = store.find_tickets(query).unwrap();
    assert_eq!(
        page.tickets
            .iter()
            .map(|ticket| ticket.reference.as_str())
            .collect::<Vec<_>>(),
        ["AT-1"]
    );

    let mut description_search = find("AT");
    description_search.search = Some("[BRACKETS]".into());
    assert_eq!(
        store.find_tickets(description_search).unwrap().tickets[0].reference,
        "AT-1"
    );

    let mut cli_reference_search = find("AT");
    cli_reference_search.search = Some("AT-1".into());
    assert!(store.find_tickets(cli_reference_search).unwrap().tickets.is_empty());
    let mut desktop_reference_search = find("AT");
    desktop_reference_search.search = Some("at-1".into());
    desktop_reference_search.search_references = true;
    assert_eq!(
        store.find_tickets(desktop_reference_search).unwrap().tickets[0].reference,
        "AT-1"
    );

    let mut stage_or = find("AT");
    stage_or.stages = vec![Stage::Todo, Stage::Done];
    assert_eq!(
        store
            .find_tickets(stage_or)
            .unwrap()
            .tickets
            .into_iter()
            .map(|ticket| ticket.reference)
            .collect::<Vec<_>>(),
        vec![other.reference, matching.reference]
    );
}

#[test]
fn hierarchy_filters_and_generated_sorts_are_deterministic() {
    let (_dir, store) = store();
    let root = create(&store, "root", "zulu", Some(Stage::Backlog)).ticket;
    let child = store
        .create_ticket(CreateTicket {
            request_key: "child".into(),
            project_prefix: "AT".into(),
            title: "Alpha".into(),
            stage: Some(Stage::Todo),
            description: None,
            parent_ref: Some(root.reference.clone()),
            label_ids: None,
        })
        .unwrap()
        .ticket;
    let grandchild = store
        .create_ticket(CreateTicket {
            request_key: "grandchild".into(),
            project_prefix: "AT".into(),
            title: "bravo".into(),
            stage: Some(Stage::Done),
            description: None,
            parent_ref: Some(child.reference.clone()),
            label_ids: None,
        })
        .unwrap()
        .ticket;

    let mut direct = find("AT");
    direct.parent_ref = Some(root.reference.clone());
    assert_eq!(
        store.find_tickets(direct).unwrap().tickets[0].reference,
        child.reference
    );

    let mut descendants = find("AT");
    descendants.descendants_of = Some(root.reference.clone());
    descendants.sort = TicketSort::Title;
    descendants.direction = SortDirection::Asc;
    assert_eq!(
        store
            .find_tickets(descendants)
            .unwrap()
            .tickets
            .into_iter()
            .map(|ticket| ticket.reference)
            .collect::<Vec<_>>(),
        vec![child.reference.clone(), grandchild.reference.clone()]
    );

    store
        .trash_ticket(TrashTicket {
            request_key: Some("trash-grandchild".into()),
            reference: grandchild.reference.clone(),
            expected_revision: grandchild.revision,
            expected_scope: None,
        })
        .unwrap();
    let mut trashed_descendants = find("AT");
    trashed_descendants.trash = true;
    trashed_descendants.descendants_of = Some(root.reference.clone());
    assert_eq!(
        store.find_tickets(trashed_descendants).unwrap().tickets[0].reference,
        grandchild.reference
    );

    let mut roots = find("AT");
    roots.roots = true;
    assert_eq!(store.find_tickets(roots).unwrap().tickets[0].reference, root.reference);

    let mut invalid = find("AT");
    invalid.roots = true;
    invalid.parent_ref = Some(child.reference);
    assert_eq!(store.find_tickets(invalid).unwrap_err().code(), ErrorCode::InvalidInput);
}

#[test]
fn ticket_pages_break_sort_ties_by_number_in_both_directions() {
    let (dir, store) = store();
    create(&store, "one", "Straße", Some(Stage::Done));
    create(&store, "two", "STRASSE", Some(Stage::Backlog));
    create(&store, "three", "alpha", Some(Stage::Todo));
    create(&store, "four", "zulu", Some(Stage::Todo));
    let connection = Connection::open(dir.path().join("forge.sqlite3")).unwrap();
    connection
        .execute(
            "UPDATE tasks SET created_at = '2026-01-01T00:00:00Z', updated_at = CASE number
         WHEN 1 THEN '2026-01-03T00:00:00Z' WHEN 3 THEN '2026-01-01T00:00:00Z'
         ELSE '2026-01-02T00:00:00Z' END",
            [],
        )
        .unwrap();
    drop(connection);

    for (sort, ascending) in [
        (TicketSort::CreatedAt, ["AT-1", "AT-2", "AT-3", "AT-4"]),
        (TicketSort::UpdatedAt, ["AT-3", "AT-2", "AT-4", "AT-1"]),
        (TicketSort::Title, ["AT-3", "AT-1", "AT-2", "AT-4"]),
        (TicketSort::Stage, ["AT-2", "AT-3", "AT-4", "AT-1"]),
    ] {
        for direction in [SortDirection::Asc, SortDirection::Desc] {
            let mut expected = ascending;
            if direction == SortDirection::Desc {
                expected.reverse();
            }
            let mut query = find("AT");
            query.sort = sort;
            query.direction = direction;
            query.limit = Some(1);
            for reference in expected {
                let page = store.find_tickets(query.clone()).unwrap();
                assert_eq!(page.tickets.len(), 1);
                assert_eq!(page.tickets[0].reference, reference, "{sort:?} {direction:?}");
                query.cursor = page.next_cursor;
            }
            assert!(query.cursor.is_none(), "{sort:?} {direction:?}");
        }
    }
}

#[test]
fn opaque_cursor_rejects_query_changes_and_continues_against_live_state() {
    let (_dir, store) = store();
    let first = create(&store, "first", "Alpha", Some(Stage::Backlog)).ticket;
    create(&store, "second", "Bravo", Some(Stage::Backlog));
    create(&store, "third", "Charlie", Some(Stage::Backlog));
    let mut query = find("AT");
    query.sort = TicketSort::Title;
    query.direction = SortDirection::Asc;
    query.limit = Some(1);
    let first_page = store.find_tickets(query).unwrap();
    assert_eq!(first_page.tickets[0].reference, first.reference);

    let mut mismatch = find("AT");
    mismatch.sort = TicketSort::Title;
    mismatch.direction = SortDirection::Desc;
    mismatch.limit = Some(1);
    mismatch.cursor = first_page.next_cursor.clone();
    let error = store.find_tickets(mismatch).unwrap_err();
    assert_eq!(error.code(), ErrorCode::InvalidInput);
    assert_eq!(error.details["reason"], "query_mismatch");

    create(&store, "inserted-before-cursor", "Aardvark", Some(Stage::Backlog));
    store
        .trash_ticket(TrashTicket {
            request_key: Some("remove-first-page".into()),
            reference: first.reference,
            expected_revision: first.revision,
            expected_scope: None,
        })
        .unwrap();

    let mut continuation = find("AT");
    continuation.sort = TicketSort::Title;
    continuation.direction = SortDirection::Asc;
    continuation.limit = Some(1);
    continuation.cursor = first_page.next_cursor;
    let page = store.find_tickets(continuation).unwrap();
    assert_eq!(page.tickets[0].title, "Bravo");
}

fn assert_totals_match_query(store: &ForgeStore, query: FindTickets) {
    let totals = store
        .count_tickets_by_stage(CountTicketsByStage {
            project_prefix: query.project_prefix.clone(),
            search: query.search.clone(),
            stages: query.stages.clone(),
            label_ids: query.label_ids.clone(),
            parent_ref: query.parent_ref.clone(),
            descendants_of: query.descendants_of.clone(),
            roots: query.roots,
            ready: query.ready,
            blocked: query.blocked,
            trash: query.trash,
            search_references: query.search_references,
        })
        .unwrap();
    let mut expected = StageTotals::default();
    for ticket in store
        .find_tickets(FindTickets {
            limit: Some(200),
            ..query
        })
        .unwrap()
        .tickets
    {
        *match ticket.stage {
            Stage::Backlog => &mut expected.backlog,
            Stage::Todo => &mut expected.todo,
            Stage::InProgress => &mut expected.in_progress,
            Stage::Done => &mut expected.done,
            Stage::Canceled => &mut expected.canceled,
        } += 1;
    }
    assert_eq!(totals, expected);
}

#[test]
fn stage_totals_equal_the_ticket_query_per_stage_for_every_filter() {
    let (_dir, store) = store();
    let label = store
        .create_label(CreateLabel {
            request_key: "totals-label".into(),
            project_prefix: "AT".into(),
            input: LabelInput { name: "Backend".into() },
        })
        .unwrap()
        .label;
    let root = create(&store, "root", "Root search", Some(Stage::Backlog)).ticket;
    let child = store
        .create_ticket(CreateTicket {
            request_key: "child".into(),
            project_prefix: "AT".into(),
            title: "Child".into(),
            stage: Some(Stage::Todo),
            description: Some("search me".into()),
            parent_ref: Some(root.reference.clone()),
            label_ids: Some(vec![label.id.clone()]),
        })
        .unwrap()
        .ticket;
    store
        .create_ticket(CreateTicket {
            request_key: "grandchild".into(),
            project_prefix: "AT".into(),
            title: "Grandchild".into(),
            stage: Some(Stage::Done),
            description: None,
            parent_ref: Some(child.reference.clone()),
            label_ids: None,
        })
        .unwrap();
    let blocker = create(&store, "blocker", "Blocker", Some(Stage::InProgress)).ticket;
    for (key, stage) in [("c1", Stage::Canceled), ("c2", Stage::Canceled), ("t2", Stage::Todo)] {
        create(&store, key, "Filler", Some(stage));
    }
    let child = store.get_ticket(&child.reference).unwrap().ticket;
    store
        .add_dependency(ChangeDependency {
            request_key: Some("edge".into()),
            blocker_ref: blocker.reference.clone(),
            dependent_ref: child.reference.clone(),
            expected_blocker_revision: blocker.revision,
            expected_dependent_revision: child.revision,
        })
        .unwrap();
    let trashed = create(&store, "trashed", "Trashed search", Some(Stage::Done)).ticket;
    store
        .trash_ticket(TrashTicket {
            request_key: Some("trash".into()),
            reference: trashed.reference,
            expected_revision: trashed.revision,
            expected_scope: None,
        })
        .unwrap();

    let all = store
        .count_tickets_by_stage(CountTicketsByStage::for_project("AT"))
        .unwrap();
    assert_eq!(
        serde_json::to_value(all).unwrap(),
        serde_json::json!({"backlog": 1, "to-do": 2, "in-progress": 1, "done": 1, "canceled": 2})
    );
    let variants: Vec<fn(&mut FindTickets)> = vec![
        |_| {},
        |query| query.trash = true,
        |query| {
            query.trash = true;
            query.search = Some("SEARCH".into());
        },
        |query| query.search = Some("search".into()),
        |query| {
            query.search = Some("at-2".into());
            query.search_references = true;
        },
        |query| query.stages = vec![Stage::Todo, Stage::Canceled],
        |query| query.label_ids = vec![],
        |query| query.parent_ref = Some("AT-1".into()),
        |query| query.descendants_of = Some("AT-1".into()),
        |query| query.roots = true,
        |query| query.ready = Some(true),
        |query| query.ready = Some(false),
        |query| query.blocked = Some(true),
        |query| query.blocked = Some(false),
    ];
    for variant in variants {
        let mut query = find("AT");
        variant(&mut query);
        assert_totals_match_query(&store, query);
    }
    let mut labelled = find("AT");
    labelled.label_ids = vec![label.id];
    assert_totals_match_query(&store, labelled);
}
