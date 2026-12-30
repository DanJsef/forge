use forge_core::{
    BulkChangeTicket, ChangeDependency, CreateProject, CreateTicket, ErrorCode, ForgeStore, Stage, TicketListItem,
    TrashTicket, TrashTickets,
};
use tempfile::TempDir;

fn store() -> (TempDir, ForgeStore) {
    let dir = TempDir::new().unwrap();
    let store = ForgeStore::initialize(dir.path().join("forge.sqlite3")).unwrap();
    for (key, name, prefix) in [("at", "Atlas", "AT"), ("bo", "Borealis", "BO")] {
        store
            .create_project(CreateProject {
                request_key: key.into(),
                name: name.into(),
                prefix: prefix.into(),
            })
            .unwrap();
    }
    (dir, store)
}

fn create(store: &ForgeStore, prefix: &str, title: &str, parent_ref: Option<&str>) -> TicketListItem {
    store
        .create_ticket(CreateTicket {
            request_key: format!("{prefix}-{title}"),
            project_prefix: prefix.into(),
            title: title.into(),
            stage: Some(Stage::Backlog),
            description: None,
            parent_ref: parent_ref.map(str::to_owned),
            label_ids: None,
        })
        .unwrap()
        .ticket
}

fn block(store: &ForgeStore, blocker: &str, dependent: &str) {
    store
        .add_dependency(ChangeDependency {
            request_key: None,
            blocker_ref: blocker.into(),
            dependent_ref: dependent.into(),
            expected_blocker_revision: store.get_ticket(blocker).unwrap().ticket.revision,
            expected_dependent_revision: store.get_ticket(dependent).unwrap().ticket.revision,
        })
        .unwrap();
}

fn current(store: &ForgeStore, refs: &[&str]) -> Vec<BulkChangeTicket> {
    refs.iter()
        .map(|reference| BulkChangeTicket {
            reference: (*reference).into(),
            expected_revision: store.get_ticket(reference).unwrap().ticket.revision,
        })
        .collect()
}

#[test]
fn preview_combines_subtrees_and_links_once() {
    let (_dir, store) = store();
    create(&store, "AT", "Parent", None); // AT-1
    create(&store, "AT", "Child", Some("AT-1")); // AT-2
    create(&store, "AT", "Grandchild", Some("AT-2")); // AT-3
    create(&store, "AT", "Other", None); // AT-4
    create(&store, "AT", "Outside", None); // AT-5
    block(&store, "AT-2", "AT-4");
    block(&store, "AT-5", "AT-3");

    let preview = store
        .preview_trash_tickets(current(&store, &["AT-4", "AT-2", "AT-1"]))
        .unwrap();

    assert_eq!(preview.scope.affected_refs, ["AT-1", "AT-2", "AT-3", "AT-4"]);
    let links = preview
        .scope
        .removed_links
        .iter()
        .map(|link| (link.blocker_ref.as_str(), link.dependent_ref.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(links, [("AT-2", "AT-4"), ("AT-5", "AT-3")]);
    assert_eq!(
        (
            preview.selected_count,
            preview.subticket_count,
            preview.removed_link_count
        ),
        (3, 1, 2)
    );
}

#[test]
fn trash_applies_the_confirmed_scope_and_replays() {
    let (_dir, store) = store();
    create(&store, "AT", "Parent", None);
    create(&store, "AT", "Child", Some("AT-1"));
    create(&store, "AT", "Other", None);
    create(&store, "AT", "Outside", None);
    block(&store, "AT-4", "AT-3");
    let tickets = current(&store, &["AT-1", "AT-3"]);
    let preview = store.preview_trash_tickets(tickets.clone()).unwrap();
    let request = TrashTickets {
        request_key: "trash".into(),
        tickets,
        expected_scope: preview.scope.clone(),
    };

    let result = store.trash_tickets(request.clone()).unwrap();

    assert!(!result.replayed);
    assert_eq!(result.scope, preview.scope);
    for reference in ["AT-1", "AT-2", "AT-3"] {
        assert!(
            store
                .get_ticket_including_trash(reference)
                .unwrap()
                .ticket
                .trashed_at
                .is_some()
        );
    }
    let outside = store.get_ticket("AT-4").unwrap();
    assert!(outside.ticket.trashed_at.is_none());
    assert!(outside.dependent_refs.is_empty());
    assert!(store.trash_tickets(request).unwrap().replayed);
}

#[test]
fn trash_rejects_a_changed_scope_without_changes() {
    let (_dir, store) = store();
    create(&store, "AT", "Parent", None);
    create(&store, "AT", "Other", None);
    let tickets = current(&store, &["AT-1", "AT-2"]);
    let preview = store.preview_trash_tickets(tickets.clone()).unwrap();
    create(&store, "AT", "Late child", Some("AT-1"));

    let error = store
        .trash_tickets(TrashTickets {
            request_key: "trash".into(),
            tickets,
            expected_scope: preview.scope,
        })
        .unwrap_err();

    assert_eq!(error.code, ErrorCode::RevisionConflict);
    assert!(
        error.details["current_scope"]["affected_refs"]
            .as_array()
            .unwrap()
            .len()
            == 3
    );
    assert!(store.get_ticket("AT-1").unwrap().ticket.trashed_at.is_none());
}

#[test]
fn rejects_invalid_selections_before_writing() {
    let (_dir, store) = store();
    create(&store, "AT", "First", None);
    let mut stale = current(&store, &["AT-1"]);
    stale[0].expected_revision = "stale".into();
    create(&store, "BO", "Elsewhere", None);

    assert_eq!(
        store.preview_trash_tickets(vec![]).unwrap_err().code,
        ErrorCode::InvalidInput
    );
    let duplicate = [current(&store, &["AT-1"]), current(&store, &["at-1"])].concat();
    assert_eq!(
        store.preview_trash_tickets(duplicate).unwrap_err().code,
        ErrorCode::InvalidInput
    );
    let mixed = current(&store, &["AT-1", "BO-1"]);
    assert_eq!(
        store.preview_trash_tickets(mixed).unwrap_err().code,
        ErrorCode::InvalidInput
    );
    let conflict = store.preview_trash_tickets(stale).unwrap_err();
    assert_eq!(conflict.code, ErrorCode::RevisionConflict);
    assert_eq!(conflict.details["conflicting_refs"][0], "AT-1");
}

#[test]
fn single_root_trash_is_unchanged() {
    let (_dir, store) = store();
    create(&store, "AT", "Parent", None);
    create(&store, "AT", "Child", Some("AT-1"));
    let revision = store.get_ticket("AT-1").unwrap().ticket.revision;

    let result = store
        .trash_ticket(TrashTicket {
            request_key: None,
            reference: "AT-1".into(),
            expected_revision: revision,
            expected_scope: None,
        })
        .unwrap();

    assert_eq!(result.scope.affected_refs, ["AT-1", "AT-2"]);
    assert_eq!(result.subtree_count, 2);
}
