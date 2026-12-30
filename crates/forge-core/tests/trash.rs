use forge_core::{
    ChangeDependency, CreateProject, CreateTicket, ErrorCode, ForgeStore, Stage, TrashScope, TrashTicket,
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

fn create(store: &ForgeStore, key: &str, title: &str, parent_ref: Option<&str>) -> forge_core::TicketListItem {
    store
        .create_ticket(CreateTicket {
            request_key: key.into(),
            project_prefix: "AT".into(),
            title: title.into(),
            stage: Some(Stage::Todo),
            description: Some(format!("Description for {title}")),
            parent_ref: parent_ref.map(str::to_owned),
            label_ids: None,
        })
        .unwrap()
        .ticket
}

fn link(store: &ForgeStore, key: &str, blocker: &str, dependent: &str) {
    let blocker_ticket = store.get_ticket_including_trash(blocker).unwrap().ticket;
    let dependent_ticket = store.get_ticket_including_trash(dependent).unwrap().ticket;
    store
        .add_dependency(ChangeDependency {
            request_key: Some(key.into()),
            blocker_ref: blocker.into(),
            dependent_ref: dependent.into(),
            expected_blocker_revision: blocker_ticket.revision,
            expected_dependent_revision: dependent_ticket.revision,
        })
        .unwrap();
}

#[test]
fn trashes_the_current_active_subtree_and_permanently_removes_touching_links() {
    let (_dir, store) = store();
    let root = create(&store, "root", "Root", None);
    let child = create(&store, "child", "Child", Some("AT-1"));
    let leaf = create(&store, "leaf", "Leaf", Some("AT-2"));
    let _survivor = create(&store, "survivor", "Survivor", None);
    link(&store, "root-child", "AT-1", "AT-2");
    link(&store, "child-leaf", "AT-2", "AT-3");
    link(&store, "leaf-survivor", "AT-3", "AT-4");

    let before_root = store.get_ticket("AT-1").unwrap().ticket;
    let before_child = store.get_ticket("AT-2").unwrap().ticket;
    let before_leaf = store.get_ticket("AT-3").unwrap().ticket;
    let before_survivor = store.get_ticket("AT-4").unwrap().ticket;
    let preview = store.preview_trash_ticket("AT-2", &before_child.revision).unwrap();
    assert_eq!(preview.scope.affected_refs, ["AT-2", "AT-3"]);
    assert_eq!(
        preview.scope.removed_links,
        [
            forge_core::DependencyLink {
                blocker_ref: "AT-1".into(),
                dependent_ref: "AT-2".into()
            },
            forge_core::DependencyLink {
                blocker_ref: "AT-2".into(),
                dependent_ref: "AT-3".into()
            },
            forge_core::DependencyLink {
                blocker_ref: "AT-3".into(),
                dependent_ref: "AT-4".into()
            },
        ]
    );
    assert_eq!(preview.subtree_count, 2);
    assert_eq!(preview.removed_link_count, 3);

    let result = store
        .trash_ticket(TrashTicket {
            request_key: Some("trash-child".into()),
            reference: "AT-2".into(),
            expected_revision: before_child.revision.clone(),
            expected_scope: Some(preview.scope.clone()),
        })
        .unwrap();
    assert!(result.changed);
    assert!(!result.replayed);
    assert_eq!(result.scope, preview.scope);
    let trashed = store.list_trashed_tickets("AT").unwrap().tickets;
    assert_eq!(trashed.len(), 2);
    assert!(trashed.iter().all(|ticket| ticket.trashed_at.is_some()));
    assert_eq!(
        store
            .list_tickets(forge_core::ListTickets {
                project_prefix: "AT".into(),
                cursor: None,
                limit: None
            })
            .unwrap()
            .tickets
            .len(),
        2
    );

    assert_eq!(store.get_ticket("AT-2").unwrap_err().code(), ErrorCode::TicketTrashed);
    let trashed_child = store.get_ticket_including_trash("AT-2").unwrap();
    let trashed_leaf = store.get_ticket_including_trash("AT-3").unwrap();
    assert_eq!(trashed_child.description.as_deref(), Some("Description for Child"));
    assert_eq!(trashed_child.ticket.parent_ref.as_deref(), Some("AT-1"));
    assert_eq!(trashed_child.ticket.created_at, child.created_at);
    assert_eq!(trashed_leaf.ticket.created_at, leaf.created_at);
    assert!(trashed_child.blocker_refs.is_empty());
    assert!(trashed_child.dependent_refs.is_empty());
    assert_ne!(trashed_child.ticket.revision, before_child.revision);
    assert_ne!(trashed_leaf.ticket.revision, before_leaf.revision);
    assert_ne!(store.get_ticket("AT-1").unwrap().ticket.revision, before_root.revision);
    assert_ne!(
        store.get_ticket("AT-4").unwrap().ticket.revision,
        before_survivor.revision
    );
    assert_eq!(root.created_at, store.get_ticket("AT-1").unwrap().ticket.created_at);
    assert!(store.get_ticket("AT-4").unwrap().blocker_refs.is_empty());

    let replay = store
        .trash_ticket(TrashTicket {
            request_key: Some("trash-child".into()),
            reference: "AT-2".into(),
            expected_revision: result.root.revision.clone(),
            expected_scope: Some(TrashScope {
                affected_refs: vec![],
                removed_links: vec![],
            }),
        })
        .unwrap_err();
    assert_eq!(replay.code(), ErrorCode::RequestConflict);

    let replay = store
        .trash_ticket(TrashTicket {
            request_key: Some("trash-child".into()),
            reference: "AT-2".into(),
            expected_revision: preview.root.revision,
            expected_scope: Some(preview.scope),
        })
        .unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.scope, result.scope);
}

#[test]
fn desktop_scope_guard_rejects_equal_count_membership_changes_without_partial_effects() {
    let (dir, store) = store();
    let root = create(&store, "root", "Root", None);
    create(&store, "first", "First child", Some("AT-1"));
    create(&store, "replacement", "Replacement", None);
    let preview = store.preview_trash_ticket("AT-1", &root.revision).unwrap();
    assert_eq!(preview.scope.affected_refs, ["AT-1", "AT-2"]);

    let connection = Connection::open(dir.path().join("forge.sqlite3")).unwrap();
    connection
        .execute("UPDATE tasks SET parent_number = NULL WHERE number = 2", [])
        .unwrap();
    connection
        .execute("UPDATE tasks SET parent_number = 1 WHERE number = 3", [])
        .unwrap();
    connection.close().unwrap();

    let error = store
        .trash_ticket(TrashTicket {
            request_key: Some("stale-scope".into()),
            reference: "AT-1".into(),
            expected_revision: root.revision,
            expected_scope: Some(preview.scope),
        })
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::RevisionConflict);
    assert_eq!(
        error.details["current_scope"]["affected_refs"],
        serde_json::json!(["AT-1", "AT-3"])
    );
    for reference in ["AT-1", "AT-2", "AT-3"] {
        assert!(store.get_ticket(reference).unwrap().ticket.trashed_at.is_none());
    }
}

#[test]
fn cli_style_trash_uses_current_scope_while_already_trashed_root_is_guarded_no_op() {
    let (dir, store) = store();
    let root = create(&store, "root", "Root", None);
    create(&store, "first", "First child", Some("AT-1"));
    let preview = store.preview_trash_ticket("AT-1", &root.revision).unwrap();
    create(&store, "late", "Late child", Some("AT-1"));

    let result = store
        .trash_ticket(TrashTicket {
            request_key: None,
            reference: "AT-1".into(),
            expected_revision: root.revision,
            expected_scope: None,
        })
        .unwrap();
    assert_eq!(result.scope.affected_refs, ["AT-1", "AT-2", "AT-3"]);
    assert_ne!(result.scope, preview.scope);

    let stale = store
        .trash_ticket(TrashTicket {
            request_key: None,
            reference: "AT-1".into(),
            expected_revision: "stale".into(),
            expected_scope: None,
        })
        .unwrap_err();
    assert_eq!(stale.code(), ErrorCode::RevisionConflict);

    let connection = Connection::open(dir.path().join("forge.sqlite3")).unwrap();
    connection.execute(
        "INSERT INTO tasks (project_id, number, title, description, stage, revision, created_at, updated_at, trashed_at, parent_number)
         SELECT project_id, 4, 'Future child', NULL, 'backlog', 'future-revision', created_at, updated_at, NULL, 1 FROM tasks WHERE number = 1",
        [],
    ).unwrap();
    connection.close().unwrap();

    let current = store.get_ticket_including_trash("AT-1").unwrap().ticket;
    let no_op = store
        .trash_ticket(TrashTicket {
            request_key: Some("no-op".into()),
            reference: "AT-1".into(),
            expected_revision: current.revision.clone(),
            expected_scope: None,
        })
        .unwrap();
    assert!(!no_op.changed);
    assert!(no_op.scope.affected_refs.is_empty());
    assert_eq!(no_op.root.revision, current.revision);
    assert!(store.get_ticket("AT-4").is_ok());
}

#[test]
fn missing_ticket_and_missing_project_report_the_requested_ticket() {
    let (_dir, store) = store();
    for reference in ["AT-1", "OTHER-1"] {
        let error = store.preview_trash_ticket(reference, "revision").unwrap_err();
        assert_eq!(error.code(), ErrorCode::NotFound);
        assert_eq!(error.message, "Ticket not found.");
        assert_eq!(error.details, serde_json::json!({ "ref": reference }));
    }
}
