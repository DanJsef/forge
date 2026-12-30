//! A project's label requirements, through the store's public operations.
use forge_core::{
    CreateLabel, CreateProject, DeleteLabel, ErrorCode, ForgeStore, Label, LabelInput, LabelMutation, LabelRequirement,
    RenameLabel, SetLabelRequirement, TicketAction,
};
use std::path::{Path, PathBuf};

const V19: &str = include_str!("fixtures/storage-v19.sql");
const V20: &str = include_str!("fixtures/storage-v20.sql");

fn fixture(sql: &str) -> (tempfile::TempDir, PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("forge.sqlite3");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(sql).unwrap();
    (directory, path)
}

fn required(store: &ForgeStore, prefix: &str) -> Option<String> {
    let label = store.required_label(prefix, TicketAction::QueueWorkGroup).unwrap();
    label.map(|label| label.name)
}

fn create_label(store: &ForgeStore, prefix: &str, name: &str) -> LabelMutation {
    store
        .create_label(CreateLabel {
            request_key: format!("{prefix}-{name}"),
            project_prefix: prefix.into(),
            input: LabelInput { name: name.into() },
        })
        .unwrap()
}

#[test]
fn upgrading_requires_ready_for_agent_whatever_its_capitals_and_nothing_where_it_is_missing() {
    let (_directory, path) = fixture(V19);
    let store = ForgeStore::open(&path).unwrap();
    assert_eq!(required(&store, "AT").as_deref(), Some("Ready-For-Agent"));
    assert!(store.get_project("BC").unwrap().archived);
    assert_eq!(required(&store, "BC").as_deref(), Some("ready-for-agent"));
    assert_eq!(required(&store, "CD"), None);

    // The rest of a version 19 store stays as it was.
    let workflow = store.default_workflow("AT").unwrap();
    assert_eq!(workflow.id, "22ddf684-3f6e-495d-bb7f-480620960a01");
    assert_eq!(workflow.workflow.ticket[0].targets[0].target, "Custom implement");
    let queue = store.work_group_queue("AT").unwrap();
    let entries: Vec<_> = queue
        .entries
        .iter()
        .map(|e| (&*e.ticket_ref, &*e.workflow_id))
        .collect();
    assert_eq!(entries, [("AT-3", &*workflow.id), ("AT-1", &*workflow.id)]);
}

#[test]
fn upgrading_a_store_with_requirements_keeps_every_choice_and_ticket() {
    let (_directory, path) = fixture(V20);
    let contents = |path: &Path| {
        let db = rusqlite::Connection::open(path).unwrap();
        [
            "tasks",
            "comments",
            "labels",
            "task_labels",
            "dependencies",
            "label_requirements",
        ]
        .map(|table| {
            let mut statement = db.prepare(&format!("SELECT * FROM {table}")).unwrap();
            let columns = statement.column_count();
            let rows = statement
                .query_map([], |row| {
                    (0..columns)
                        .map(|i| row.get(i))
                        .collect::<Result<Vec<rusqlite::types::Value>, _>>()
                })
                .unwrap();
            rows.map(Result::unwrap).collect::<Vec<_>>()
        })
    };
    let before = contents(&path);
    let store = ForgeStore::open(&path).unwrap();
    assert_eq!(required(&store, "AT").as_deref(), Some("urgent"));
    assert_eq!(
        required(&store, "BC"),
        None,
        "it has ready-for-agent but requires nothing"
    );
    assert_eq!(required(&store, "CD"), None);
    assert_eq!(contents(&path), before);
}

#[test]
fn every_older_store_upgrades_to_the_same_requirements() {
    let label =
        "INSERT INTO labels SELECT 'agent', id, 'Ready-for-Agent', 'ready-for-agent', 'r', created_at, created_at
                 FROM projects WHERE prefix = 'AT';";
    for (version, sql, labels) in [
        (4, include_str!("fixtures/storage-v4.sql"), ""),
        (5, include_str!("fixtures/storage-v5.sql"), ""),
        (6, include_str!("fixtures/storage-v6.sql"), label),
        (7, include_str!("fixtures/storage-v7.sql"), label),
        (9, include_str!("fixtures/storage-v9.sql"), label),
        (11, include_str!("fixtures/storage-v11.sql"), label),
        (14, include_str!("fixtures/storage-v14.sql"), label),
        (18, include_str!("fixtures/storage-v18.sql"), label),
        (19, V19, ""),
        (20, V20, ""),
    ] {
        let (_directory, path) = fixture(&format!("{sql}\n{labels}"));
        let store = ForgeStore::open(&path).unwrap();
        let expected = version >= 6;
        assert_eq!(required(&store, "AT").is_some(), expected, "version {version}");
        create_label(&store, "AT", "other");
        store
            .create_project(CreateProject {
                request_key: "new project".into(),
                name: "New".into(),
                prefix: "NEW".into(),
            })
            .unwrap();
        create_label(&store, "NEW", "foreign");
        drop(store);
        assert_store_enforces_one_own_label(&path);
    }
}

#[test]
fn a_new_project_has_no_labels_and_no_requirement() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("forge.sqlite3");
    let store = ForgeStore::initialize(&path).unwrap();
    for prefix in ["AT", "NEW"] {
        store
            .create_project(CreateProject {
                request_key: prefix.into(),
                name: prefix.into(),
                prefix: prefix.into(),
            })
            .unwrap();
        assert!(store.list_labels(prefix).unwrap().is_empty());
        assert_eq!(required(&store, prefix), None);
    }
    create_label(&store, "AT", "ready-for-agent");
    create_label(&store, "AT", "other");
    create_label(&store, "NEW", "foreign");
    assert_eq!(required(&store, "AT"), None, "a label's name decides nothing");
    assert_store_enforces_one_own_label(&path);
}

/// Goes to the database, the last guard behind the public operations.
fn assert_store_enforces_one_own_label(path: &Path) {
    let db = rusqlite::Connection::open(path).unwrap();
    db.execute_batch("PRAGMA foreign_keys = ON; DELETE FROM label_requirements;")
        .unwrap();
    let require = |label: &str| {
        db.execute(
            "INSERT INTO label_requirements (project_id, action, label_id)
             SELECT p.id, 'queue_work_group', l.id FROM projects p, labels l WHERE p.prefix = 'AT' AND l.name = ?1",
            [label],
        )
    };
    assert!(require("foreign").is_err(), "another project's label");
    assert_eq!(require("other").unwrap(), 1);
    assert!(require("other").is_err(), "a second requirement for the action");
}

#[test]
fn a_required_label_can_be_renamed_but_not_deleted() {
    let (_directory, path) = fixture(V19);
    let store = ForgeStore::open(&path).unwrap();
    let id = store
        .required_label("AT", TicketAction::QueueWorkGroup)
        .unwrap()
        .unwrap()
        .id;
    let renamed = store
        .rename_label(RenameLabel {
            request_key: None,
            project_prefix: "AT".into(),
            id: id.clone(),
            expected_revision: store.get_label("AT", &id).unwrap().revision,
            input: LabelInput {
                name: "Prepared".into(),
            },
        })
        .unwrap()
        .label;
    assert_eq!(required(&store, "AT").as_deref(), Some("Prepared"));

    let ticket = store.get_ticket("AT-1").unwrap().ticket;
    store
        .update_ticket(forge_core::UpdateTicket {
            request_key: None,
            reference: "AT-1".into(),
            expected_revision: ticket.revision,
            input: forge_core::UpdateTicketInput {
                label_ids: Some(vec![id.clone()]),
                title: None,
                description: None,
                parent_ref: None,
                stage: None,
            },
        })
        .unwrap();
    let before = store.get_ticket("AT-1").unwrap();
    for refusal in [
        store
            .preview_delete_label("AT", &id, &renamed.revision)
            .map(drop)
            .unwrap_err(),
        delete(&store, &renamed).unwrap_err(),
    ] {
        assert_eq!(refusal.code(), ErrorCode::DomainRestriction);
        assert_eq!(
            refusal.message,
            "The label \"Prepared\" is required to queue work groups. Require another label or none first."
        );
    }
    assert_eq!(store.get_label("AT", &id).unwrap(), renamed);
    assert_eq!(store.get_ticket("AT-1").unwrap(), before);
    assert_eq!(required(&store, "AT").as_deref(), Some("Prepared"));
}

fn delete(store: &ForgeStore, label: &Label) -> forge_core::Result<()> {
    store
        .delete_label(DeleteLabel {
            request_key: Some(format!("delete {}", label.id)),
            project_prefix: label.project_prefix.clone(),
            id: label.id.clone(),
            expected_revision: label.revision.clone(),
            expected_scope: None,
        })
        .map(drop)
}

#[test]
fn a_label_can_be_deleted_once_another_label_or_none_is_required() {
    let (_directory, path) = fixture(V19);
    let store = ForgeStore::open(&path).unwrap();
    let [first, second] = ["First", "Second"].map(|name| create_label(&store, "CD", name).label);
    require(&store, "CD", Some(&first.id)).unwrap();
    assert!(delete(&store, &first).is_err());
    require(&store, "CD", Some(&second.id)).unwrap();
    store.preview_delete_label("CD", &first.id, &first.revision).unwrap();
    delete(&store, &first).unwrap();
    assert_eq!(required(&store, "CD").as_deref(), Some("Second"));

    assert!(delete(&store, &second).is_err());
    require(&store, "CD", None).unwrap();
    delete(&store, &second).unwrap();
    assert_eq!(
        store.get_label("CD", &second.id).unwrap_err().code(),
        ErrorCode::NotFound
    );
}

#[test]
fn requiring_and_deleting_a_label_at_the_same_moment_lets_only_one_through() {
    let (_directory, path) = fixture(V19);
    let store = ForgeStore::open(&path).unwrap();
    for round in 0..10 {
        let label = create_label(&store, "CD", &format!("Label {round}")).label;
        let start = std::sync::Barrier::new(2);
        let (deleted, set) = std::thread::scope(|scope| {
            let deleting = scope.spawn(|| {
                start.wait();
                delete(&store, &label)
            });
            start.wait();
            let set = require(&store, "CD", Some(&label.id));
            (deleting.join().unwrap(), set)
        });
        assert_ne!(deleted.is_ok(), set.is_ok());
        assert_eq!(required(&store, "CD"), set.is_ok().then_some(label.name));
        if let Err(error) = deleted {
            assert_eq!(error.code(), ErrorCode::DomainRestriction);
        }
        require(&store, "CD", None).unwrap();
    }
}

fn require(store: &ForgeStore, prefix: &str, label_id: Option<&str>) -> forge_core::Result<()> {
    store.set_label_requirement(SetLabelRequirement {
        project_prefix: prefix.into(),
        action: TicketAction::QueueWorkGroup,
        label_id: label_id.map(Into::into),
    })
}

#[test]
fn a_requirement_is_set_replaced_and_cleared_and_shown_with_the_projects_labels() {
    let (_directory, path) = fixture(V19);
    let store = ForgeStore::open(&path).unwrap();
    let shown = || store.label_settings("CD").unwrap().requirements;
    let requirement = |label_id: Option<&str>| {
        [LabelRequirement {
            action: TicketAction::QueueWorkGroup,
            label_id: label_id.map(Into::into),
        }]
    };
    let [first, second] = ["First", "Second"].map(|name| create_label(&store, "CD", name).label.id);
    assert_eq!(shown(), requirement(None));
    for label in [Some(&*first), Some(&*second), Some(&*second), None, None] {
        require(&store, "CD", label).unwrap();
        assert_eq!(shown(), requirement(label));
    }
    assert_eq!(required(&store, "AT").as_deref(), Some("Ready-For-Agent"));
}

#[test]
fn a_requirement_is_refused_for_another_projects_label_and_for_an_archived_project() {
    let (_directory, path) = fixture(V19);
    let store = ForgeStore::open(&path).unwrap();
    let foreign = create_label(&store, "CD", "foreign").label.id;
    for label in [&*foreign, "missing"] {
        assert_eq!(
            require(&store, "AT", Some(label)).unwrap_err().code(),
            ErrorCode::NotFound
        );
    }
    assert_eq!(required(&store, "AT").as_deref(), Some("Ready-For-Agent"));

    let archived = store.label_settings("BC").unwrap();
    let own = archived.requirements[0].label_id.clone();
    assert!(own.is_some());
    for label in [None, own.as_deref()] {
        assert_eq!(
            require(&store, "BC", label).unwrap_err().code(),
            ErrorCode::DomainRestriction
        );
    }
    assert_eq!(store.label_settings("BC").unwrap(), archived);
}
