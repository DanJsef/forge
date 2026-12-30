use forge_core::{
    BulkChange, BulkChangeTicket, BulkChangeTickets, CreateLabel, CreateProject, CreateTicket, ErrorCode, ForgeStore,
    LabelInput, Stage, TicketListItem, TrashTicket,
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

fn create(store: &ForgeStore, prefix: &str, title: &str, stage: Stage, parent_ref: Option<&str>) -> TicketListItem {
    store
        .create_ticket(CreateTicket {
            request_key: format!("{prefix}-{title}"),
            project_prefix: prefix.into(),
            title: title.into(),
            stage: Some(stage),
            description: None,
            parent_ref: parent_ref.map(str::to_owned),
            label_ids: None,
        })
        .unwrap()
        .ticket
}

fn selection(tickets: &[&TicketListItem]) -> Vec<BulkChangeTicket> {
    tickets
        .iter()
        .map(|ticket| BulkChangeTicket {
            reference: ticket.reference.clone(),
            expected_revision: ticket.revision.clone(),
        })
        .collect()
}

fn move_to(key: &str, tickets: Vec<BulkChangeTicket>, stage: Stage) -> BulkChangeTickets {
    BulkChangeTickets {
        request_key: key.into(),
        tickets,
        change: BulkChange::SetStage { stage },
    }
}

#[test]
fn moves_every_selected_ticket_skips_no_ops_and_leaves_subtickets() {
    let (_dir, store) = store();
    let parent = create(&store, "AT", "Parent", Stage::Backlog, None);
    let child = create(&store, "AT", "Child", Stage::Backlog, Some("AT-1"));
    let done = create(&store, "AT", "Already", Stage::Done, None);

    let result = store
        .bulk_change_tickets(move_to("move", selection(&[&done, &parent]), Stage::Done))
        .unwrap();

    assert!(!result.replayed);
    assert_eq!(result.changed_refs, ["AT-1"]);
    assert_eq!(result.tickets.len(), 2);
    assert!(result.tickets.iter().all(|ticket| ticket.stage == Stage::Done));
    assert_ne!(store.get_ticket("AT-1").unwrap().ticket.revision, parent.revision);
    assert_eq!(store.get_ticket("AT-3").unwrap().ticket.revision, done.revision);
    let untouched = store.get_ticket("AT-2").unwrap().ticket;
    assert_eq!((untouched.stage, untouched.revision), (Stage::Backlog, child.revision));
}

#[test]
fn any_revision_conflict_rejects_the_whole_change_and_names_the_conflicts() {
    let (_dir, store) = store();
    let first = create(&store, "AT", "First", Stage::Backlog, None);
    let mut second = create(&store, "AT", "Second", Stage::Backlog, None);
    second.revision = "stale".into();

    let error = store
        .bulk_change_tickets(move_to("conflict", selection(&[&first, &second]), Stage::Todo))
        .unwrap_err();

    assert_eq!(error.code(), ErrorCode::RevisionConflict);
    assert_eq!(error.details["conflicting_refs"], serde_json::json!(["AT-2"]));
    let unchanged = store.get_ticket("AT-1").unwrap().ticket;
    assert_eq!((unchanged.stage, unchanged.revision), (Stage::Backlog, first.revision));
}

#[test]
fn replays_the_same_request_and_rejects_a_reused_key_with_another_payload() {
    let (_dir, store) = store();
    let ticket = create(&store, "AT", "First", Stage::Backlog, None);
    let first = store
        .bulk_change_tickets(move_to("key", selection(&[&ticket]), Stage::Todo))
        .unwrap();
    let replay = store
        .bulk_change_tickets(move_to("key", selection(&[&ticket]), Stage::Todo))
        .unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.tickets, first.tickets);

    let error = store
        .bulk_change_tickets(move_to("key", selection(&[&ticket]), Stage::Done))
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::RequestConflict);
}

#[test]
fn rejects_invalid_selections_before_writing() {
    let (_dir, store) = store();
    let first = create(&store, "AT", "First", Stage::Backlog, None);
    let trashed = create(&store, "AT", "Trashed", Stage::Backlog, None);
    let other = create(&store, "BO", "Other", Stage::Backlog, None);
    store
        .trash_ticket(TrashTicket {
            request_key: Some("trash".into()),
            reference: "AT-2".into(),
            expected_revision: trashed.revision.clone(),
            expected_scope: None,
        })
        .unwrap();
    let trashed = store.get_ticket_including_trash("AT-2").unwrap().ticket;
    let unknown = BulkChangeTicket {
        reference: "AT-99".into(),
        expected_revision: "r".into(),
    };
    let too_many = (1..=501)
        .map(|number| BulkChangeTicket {
            reference: format!("AT-{number}"),
            expected_revision: "r".into(),
        })
        .collect();

    let cases = [
        (Vec::new(), ErrorCode::InvalidInput),
        (too_many, ErrorCode::InvalidInput),
        (selection(&[&first, &first]), ErrorCode::InvalidInput),
        (selection(&[&first, &other]), ErrorCode::InvalidInput),
        (selection(&[&first, &trashed]), ErrorCode::TicketTrashed),
        ([selection(&[&first]), vec![unknown]].concat(), ErrorCode::NotFound),
    ];
    for (index, (tickets, code)) in cases.into_iter().enumerate() {
        let error = store
            .bulk_change_tickets(move_to(&format!("bad-{index}"), tickets, Stage::Done))
            .unwrap_err();
        assert_eq!(error.code(), code, "case {index}");
    }
    assert_eq!(store.get_ticket("AT-1").unwrap().ticket.revision, first.revision);
}

#[test]
fn rejects_an_archived_project() {
    let (dir, store) = store();
    let ticket = create(&store, "AT", "First", Stage::Backlog, None);
    rusqlite::Connection::open(dir.path().join("forge.sqlite3"))
        .unwrap()
        .execute("UPDATE projects SET archived = 1 WHERE prefix = 'AT'", [])
        .unwrap();

    let error = store
        .bulk_change_tickets(move_to("archived", selection(&[&ticket]), Stage::Done))
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::DomainRestriction);
}

fn label(store: &ForgeStore, prefix: &str, name: &str) -> String {
    store
        .create_label(CreateLabel {
            request_key: format!("label-{prefix}-{name}"),
            project_prefix: prefix.into(),
            input: LabelInput { name: name.into() },
        })
        .unwrap()
        .label
        .id
}

fn label_change(key: &str, tickets: Vec<BulkChangeTicket>, change: BulkChange) -> BulkChangeTickets {
    BulkChangeTickets {
        request_key: key.into(),
        tickets,
        change,
    }
}

fn has_label(store: &ForgeStore, reference: &str, id: &str) -> bool {
    store
        .get_ticket(reference)
        .unwrap()
        .ticket
        .labels
        .iter()
        .any(|label| label.id == id)
}

#[test]
fn adds_and_removes_a_label_skipping_tickets_already_in_that_state() {
    let (_dir, store) = store();
    let urgent = label(&store, "AT", "urgent");
    let first = create(&store, "AT", "First", Stage::Backlog, None);
    let second = create(&store, "AT", "Second", Stage::Backlog, None);
    let added = store
        .bulk_change_tickets(label_change(
            "add-one",
            selection(&[&first]),
            BulkChange::AddLabel {
                label_id: urgent.clone(),
            },
        ))
        .unwrap();
    let first = &added.tickets[0];

    let added = store
        .bulk_change_tickets(label_change(
            "add",
            selection(&[first, &second]),
            BulkChange::AddLabel {
                label_id: urgent.clone(),
            },
        ))
        .unwrap();
    assert_eq!(added.changed_refs, ["AT-2"]);
    assert_eq!(added.tickets[0].revision, first.revision);
    assert!(has_label(&store, "AT-1", &urgent) && has_label(&store, "AT-2", &urgent));
    let replay = store
        .bulk_change_tickets(label_change(
            "add",
            selection(&[first, &second]),
            BulkChange::AddLabel {
                label_id: urgent.clone(),
            },
        ))
        .unwrap();
    assert!(replay.replayed);

    let third = create(&store, "AT", "Third", Stage::Backlog, None);
    let removed = store
        .bulk_change_tickets(label_change(
            "remove",
            selection(&[&added.tickets[0], &added.tickets[1], &third]),
            BulkChange::RemoveLabel {
                label_id: urgent.clone(),
            },
        ))
        .unwrap();
    assert_eq!(removed.changed_refs, ["AT-1", "AT-2"]);
    assert_eq!(store.get_ticket("AT-3").unwrap().ticket.revision, third.revision);
    assert!(!has_label(&store, "AT-1", &urgent) && !has_label(&store, "AT-2", &urgent));
}

#[test]
fn label_changes_reject_foreign_labels_and_conflicts_before_writing() {
    let (_dir, store) = store();
    let foreign = label(&store, "BO", "foreign");
    let urgent = label(&store, "AT", "urgent");
    let first = create(&store, "AT", "First", Stage::Backlog, None);
    let mut second = create(&store, "AT", "Second", Stage::Backlog, None);

    let error = store
        .bulk_change_tickets(label_change(
            "foreign",
            selection(&[&first]),
            BulkChange::AddLabel { label_id: foreign },
        ))
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::InvalidInput);

    second.revision = "stale".into();
    let error = store
        .bulk_change_tickets(label_change(
            "conflict",
            selection(&[&first, &second]),
            BulkChange::AddLabel {
                label_id: urgent.clone(),
            },
        ))
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::RevisionConflict);
    assert_eq!(error.details["conflicting_refs"], serde_json::json!(["AT-2"]));
    assert!(!has_label(&store, "AT-1", &urgent));
    assert_eq!(store.get_ticket("AT-1").unwrap().ticket.revision, first.revision);
}
