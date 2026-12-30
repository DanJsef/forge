use forge_core::{
    ArchiveProject, CreateProject, CreateTicket, ForgeStore, RestoreTicket, RestoreTickets, Stage, TrashTicket,
    UpdateTicket,
};
use tempfile::TempDir;

#[test]
#[expect(clippy::too_many_lines)]
fn project_counts_include_unfinished_subtickets_once_and_empty_projects() {
    let dir = TempDir::new().unwrap();
    let store = ForgeStore::initialize(dir.path().join("forge.sqlite3")).unwrap();
    for prefix in ["AT", "EMPTY"] {
        store
            .create_project(CreateProject {
                request_key: prefix.into(),
                name: prefix.into(),
                prefix: prefix.into(),
            })
            .unwrap();
    }
    for (index, stage) in [
        Stage::Done,
        Stage::Backlog,
        Stage::Todo,
        Stage::InProgress,
        Stage::Canceled,
    ]
    .into_iter()
    .enumerate()
    {
        store
            .create_ticket(CreateTicket {
                request_key: format!("ticket-{index}"),
                project_prefix: "AT".into(),
                title: format!("Ticket {index}"),
                stage: Some(stage),
                description: None,
                parent_ref: (index > 0).then(|| "AT-1".into()),
                label_ids: None,
            })
            .unwrap();
    }
    let counts = store.project_ticket_counts().unwrap();
    assert_eq!(counts.len(), 2);
    assert_eq!(
        counts
            .iter()
            .find(|count| count.project_prefix == "AT")
            .unwrap()
            .unfinished_count,
        3
    );
    assert_eq!(
        counts
            .iter()
            .find(|count| count.project_prefix == "EMPTY")
            .unwrap()
            .unfinished_count,
        0
    );

    // Another store handle stands in for external CLI commits. No list filter or
    // pagination state is an input to the aggregate boundary.
    let external = ForgeStore::open(dir.path().join("forge.sqlite3")).unwrap();
    let count = || {
        store
            .project_ticket_counts()
            .unwrap()
            .into_iter()
            .find(|count| count.project_prefix == "AT")
            .unwrap()
            .unfinished_count
    };
    for (stage, expected) in [("done", 2), ("backlog", 3)] {
        let current = external.get_ticket("AT-2").unwrap();
        external
            .update_ticket(UpdateTicket {
                request_key: Some(format!("stage-{stage}")),
                reference: "AT-2".into(),
                expected_revision: current.ticket.revision,
                input: serde_json::from_value(serde_json::json!({"stage": stage})).unwrap(),
            })
            .unwrap();
        assert_eq!(count(), expected);
    }
    let current = external.get_ticket("AT-2").unwrap();
    let trashed = external
        .trash_ticket(TrashTicket {
            request_key: Some("trash".into()),
            reference: "AT-2".into(),
            expected_revision: current.ticket.revision,
            expected_scope: None,
        })
        .unwrap();
    assert_eq!(count(), 2);
    external
        .restore_tickets(RestoreTickets {
            request_key: Some("restore".into()),
            tickets: vec![RestoreTicket {
                reference: "AT-2".into(),
                expected_revision: trashed.root.revision,
            }],
        })
        .unwrap();
    assert_eq!(count(), 3);
    let project = external.get_project("AT").unwrap();
    external
        .archive_project(ArchiveProject {
            request_key: "archive".into(),
            prefix: "AT".into(),
            expected_revision: project.revision,
        })
        .unwrap();
    assert_eq!(count(), 3, "archived projects retain their actual unfinished counts");
}
