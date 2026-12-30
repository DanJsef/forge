//! A project's saved queue of work groups (ADR 0018), through the store's public operations.
use forge_core::{
    ArchiveProject, CreateProject, CreateTicket, ErrorCode, ForgeStore, QueueHolder, QueueWorkGroup, QueuedWorkGroup,
    RestoreProject,
};

fn store() -> (tempfile::TempDir, ForgeStore) {
    let directory = tempfile::tempdir().unwrap();
    let store = ForgeStore::initialize(directory.path().join("forge.sqlite3")).unwrap();
    project(&store, "AT");
    (directory, store)
}

fn project(store: &ForgeStore, prefix: &str) {
    store
        .create_project(CreateProject {
            request_key: prefix.into(),
            name: prefix.into(),
            prefix: prefix.into(),
        })
        .unwrap();
}

fn ticket(store: &ForgeStore, prefix: &str, title: &str) -> String {
    store
        .create_ticket(CreateTicket {
            request_key: format!("{prefix}-{title}"),
            project_prefix: prefix.into(),
            title: title.into(),
            stage: None,
            description: None,
            parent_ref: None,
            label_ids: None,
        })
        .unwrap()
        .ticket
        .reference
}

fn entry(store: &ForgeStore, ticket_ref: &str, branch: &str) -> QueueWorkGroup {
    let (prefix, _) = ticket_ref.rsplit_once('-').unwrap();
    QueueWorkGroup {
        ticket_ref: ticket_ref.into(),
        starting_ref: "main".into(),
        feature_branch: branch.into(),
        workflow_id: store.default_workflow(prefix).unwrap().id,
    }
}

fn queued(store: &ForgeStore, prefix: &str) -> Vec<String> {
    let queue = store.work_group_queue(prefix).unwrap();
    queue.entries.into_iter().map(|e| e.ticket_ref).collect()
}

#[test]
fn a_new_project_has_an_empty_unheld_queue_with_limit_one_and_a_five_minute_answer_window() {
    let (_directory, store) = store();
    let queue = store.work_group_queue("AT").unwrap();
    assert_eq!((queue.limit, queue.answer_window_minutes), (1, 5));
    assert_eq!(queue.held_by, None);
    assert!(queue.entries.is_empty());
}

#[test]
fn entries_keep_their_order_and_survive_reopening_while_projects_stay_apart() {
    let (directory, store) = store();
    project(&store, "BC");
    let refs: Vec<_> = ["One", "Two", "Three"].map(|t| ticket(&store, "AT", t)).into();
    let other = ticket(&store, "BC", "Other");
    for reference in [&refs[2], &refs[0], &refs[1]] {
        store
            .queue_work_group(entry(&store, reference, &format!("feature/{reference}")))
            .unwrap();
    }
    // Another project may use the same branch name: it has its own repository.
    store.queue_work_group(entry(&store, &other, "feature/AT-1")).unwrap();

    let reopened = ForgeStore::open(directory.path().join("forge.sqlite3")).unwrap();
    assert_eq!(queued(&reopened, "AT"), ["AT-3", "AT-1", "AT-2"]);
    assert_eq!(queued(&reopened, "BC"), ["BC-1"]);
    assert_eq!(
        reopened.work_group_queue("AT").unwrap().entries[0],
        QueuedWorkGroup {
            ticket_ref: "AT-3".into(),
            title: "Three".into(),
            starting_ref: "main".into(),
            feature_branch: "feature/AT-3".into(),
            workflow_id: store.default_workflow("AT").unwrap().id,
        }
    );

    // A removed entry leaves the rest in order, and a later one still goes to the end.
    reopened.remove_queued_work_group("AT-3").unwrap();
    assert_eq!(queued(&reopened, "AT"), ["AT-1", "AT-2"]);
    reopened.remove_queued_work_group("AT-3").unwrap();
    reopened
        .queue_work_group(entry(&reopened, "AT-3", "feature/again"))
        .unwrap();
    assert_eq!(queued(&reopened, "AT"), ["AT-1", "AT-2", "AT-3"]);
}

#[test]
fn a_ticket_and_a_branch_name_are_each_queued_once_per_project() {
    let (_directory, store) = store();
    ticket(&store, "AT", "One");
    ticket(&store, "AT", "Two");
    store.queue_work_group(entry(&store, "AT-1", "feature/one")).unwrap();

    let again = store
        .queue_work_group(entry(&store, "AT-1", "feature/other"))
        .unwrap_err();
    assert_eq!(again.code(), ErrorCode::InvalidInput);
    assert_eq!(again.message, "AT-1 is already queued.");
    // The desktop's file system ignores case, so these name one branch.
    let branch = store
        .queue_work_group(entry(&store, "AT-2", "Feature/One"))
        .unwrap_err();
    assert_eq!(branch.code(), ErrorCode::InvalidInput);
    assert_eq!(
        branch.message,
        "AT-1 is queued with the branch feature/one. Choose another feature branch name."
    );
    let missing = store
        .queue_work_group(entry(&store, "AT-9", "feature/nine"))
        .unwrap_err();
    assert_eq!(missing.code(), ErrorCode::NotFound);
    assert_eq!(queued(&store, "AT"), ["AT-1"]);
}

#[test]
fn a_move_names_the_entry_it_goes_before_or_the_end() {
    let (directory, store) = store();
    for title in ["One", "Two", "Three", "Four"] {
        let reference = ticket(&store, "AT", title);
        store.queue_work_group(entry(&store, &reference, title)).unwrap();
    }
    for (moved, before, order) in [
        ("AT-4", Some("AT-1"), ["AT-4", "AT-1", "AT-2", "AT-3"]),
        ("AT-4", Some("AT-3"), ["AT-1", "AT-2", "AT-4", "AT-3"]),
        ("AT-1", None, ["AT-2", "AT-4", "AT-3", "AT-1"]),
        ("AT-4", Some("AT-4"), ["AT-2", "AT-4", "AT-3", "AT-1"]),
    ] {
        store.move_queued_work_group(moved, before).unwrap();
        assert_eq!(queued(&store, "AT"), order, "{moved} before {before:?}");
    }
    let reopened = ForgeStore::open(directory.path().join("forge.sqlite3")).unwrap();
    assert_eq!(queued(&reopened, "AT"), ["AT-2", "AT-4", "AT-3", "AT-1"]);

    // One that has started since the operator looked, as the moved entry or as the one it goes before.
    reopened.remove_queued_work_group("AT-2").unwrap();
    let gone = reopened.move_queued_work_group("AT-2", None).unwrap_err();
    assert_eq!(gone.message, "AT-2 is no longer queued.");
    let target = reopened.move_queued_work_group("AT-1", Some("AT-2")).unwrap_err();
    assert_eq!(target.message, "AT-2 is no longer queued, so AT-1 was not moved.");
    assert!(reopened.move_queued_work_group("AT-1", Some("BC-3")).is_err());
    assert_eq!(queued(&reopened, "AT"), ["AT-4", "AT-3", "AT-1"]);
}

#[test]
fn an_edit_changes_the_starting_ref_and_branch_and_keeps_the_place() {
    let (_directory, store) = store();
    for title in ["One", "Two"] {
        let reference = ticket(&store, "AT", title);
        store.queue_work_group(entry(&store, &reference, title)).unwrap();
    }
    let edit = |ticket_ref: &str, branch: &str| {
        store.edit_queued_work_group(QueueWorkGroup {
            starting_ref: "develop".into(),
            ..entry(&store, ticket_ref, branch)
        })
    };
    edit("AT-1", "feature/new").unwrap();
    // Its own branch name is not taken by itself.
    edit("AT-1", "Feature/New").unwrap();
    let first = store.work_group_queue("AT").unwrap().entries.remove(0);
    assert_eq!(
        (&*first.ticket_ref, &*first.starting_ref, &*first.feature_branch),
        ("AT-1", "develop", "Feature/New")
    );
    assert_eq!(
        edit("AT-1", "two").unwrap_err().message,
        "AT-2 is queued with the branch Two. Choose another feature branch name."
    );
    assert_eq!(edit("AT-1", " ").unwrap_err().code(), ErrorCode::InvalidInput);
    store.remove_queued_work_group("AT-1").unwrap();
    assert_eq!(
        edit("AT-1", "feature/new").unwrap_err().message,
        "AT-1 is no longer queued."
    );
}

#[test]
fn an_archived_projects_queue_refuses_changes_and_keeps_its_entries() {
    let (_directory, store) = store();
    ticket(&store, "AT", "One");
    ticket(&store, "AT", "Two");
    store.queue_work_group(entry(&store, "AT-1", "feature/one")).unwrap();
    store
        .archive_project(ArchiveProject {
            request_key: "archive".into(),
            prefix: "AT".into(),
            expected_revision: store.get_project("AT").unwrap().revision,
        })
        .unwrap();
    let added = store
        .queue_work_group(entry(&store, "AT-2", "feature/two"))
        .unwrap_err();
    assert_eq!(added.code(), ErrorCode::DomainRestriction);
    let removed = store.remove_queued_work_group("AT-1").unwrap_err();
    assert_eq!(removed.code(), ErrorCode::DomainRestriction);
    let moved = store.move_queued_work_group("AT-1", None).unwrap_err();
    assert_eq!(moved.code(), ErrorCode::DomainRestriction);
    let edited = store
        .edit_queued_work_group(entry(&store, "AT-1", "feature/new"))
        .unwrap_err();
    assert_eq!(edited.code(), ErrorCode::DomainRestriction);
    assert_eq!(queued(&store, "AT"), ["AT-1"]);
}

#[test]
fn the_limit_is_saved_per_project_is_at_least_one_and_is_fixed_while_archived() {
    let (directory, store) = store();
    project(&store, "BC");
    store.set_work_group_limit("AT", 3).unwrap();
    let refused = store.set_work_group_limit("AT", 0).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::InvalidInput);

    let reopened = ForgeStore::open(directory.path().join("forge.sqlite3")).unwrap();
    assert_eq!(reopened.work_group_queue("AT").unwrap().limit, 3);
    assert_eq!(reopened.work_group_queue("BC").unwrap().limit, 1);
    reopened
        .archive_project(ArchiveProject {
            request_key: "archive".into(),
            prefix: "AT".into(),
            expected_revision: reopened.get_project("AT").unwrap().revision,
        })
        .unwrap();
    let archived = reopened.set_work_group_limit("AT", 1).unwrap_err();
    assert_eq!(archived.code(), ErrorCode::DomainRestriction);
    assert_eq!(reopened.work_group_queue("AT").unwrap().limit, 3);
}

fn held_by(store: &ForgeStore, prefix: &str) -> Option<QueueHolder> {
    store.work_group_queue(prefix).unwrap().held_by
}

fn archive(store: &ForgeStore, prefix: &str) {
    store
        .archive_project(ArchiveProject {
            request_key: format!("archive {prefix}"),
            prefix: prefix.into(),
            expected_revision: store.get_project(prefix).unwrap().revision,
        })
        .unwrap();
}

#[test]
fn a_hold_is_saved_per_project_until_resumed_and_leaves_the_queue_editable() {
    let (directory, store) = store();
    project(&store, "BC");
    ticket(&store, "AT", "One");
    store.set_work_group_queue_held("AT", true).unwrap();

    let reopened = ForgeStore::open(directory.path().join("forge.sqlite3")).unwrap();
    assert_eq!(held_by(&reopened, "AT"), Some(QueueHolder::Operator));
    assert_eq!(held_by(&reopened, "BC"), None);
    reopened
        .queue_work_group(entry(&reopened, "AT-1", "feature/one"))
        .unwrap();
    reopened.set_work_group_limit("AT", 2).unwrap();
    assert_eq!(queued(&reopened, "AT"), ["AT-1"]);

    reopened.set_work_group_queue_held("AT", false).unwrap();
    assert_eq!(held_by(&reopened, "AT"), None);
}

#[test]
fn opening_forge_holds_only_queues_with_entries_and_keeps_the_operators_hold() {
    let (directory, store) = store();
    for prefix in ["BC", "CD", "DE"] {
        project(&store, prefix);
    }
    for prefix in ["AT", "BC"] {
        ticket(&store, prefix, "One");
        store
            .queue_work_group(entry(&store, &format!("{prefix}-1"), "feature/one"))
            .unwrap();
    }
    store.set_work_group_queue_held("BC", true).unwrap();
    store.set_work_group_queue_held("CD", true).unwrap();

    store.hold_queues_on_opening().unwrap();
    let reopened = ForgeStore::open(directory.path().join("forge.sqlite3")).unwrap();
    assert_eq!(held_by(&reopened, "AT"), Some(QueueHolder::Forge));
    assert_eq!(held_by(&reopened, "BC"), Some(QueueHolder::Operator));
    assert_eq!(held_by(&reopened, "CD"), Some(QueueHolder::Operator));
    assert_eq!(held_by(&reopened, "DE"), None);

    // Forge's own hold does not outlast the entries it was for.
    reopened.remove_queued_work_group("AT-1").unwrap();
    reopened.hold_queues_on_opening().unwrap();
    assert_eq!(held_by(&reopened, "AT"), None);
}

#[test]
fn archiving_holds_a_queue_with_entries_and_restoring_leaves_it_held() {
    let (_directory, store) = store();
    project(&store, "BC");
    ticket(&store, "AT", "One");
    store.queue_work_group(entry(&store, "AT-1", "feature/one")).unwrap();
    archive(&store, "AT");
    archive(&store, "BC");
    assert_eq!(held_by(&store, "AT"), Some(QueueHolder::Operator));
    assert_eq!(held_by(&store, "BC"), None);
    let resumed = store.set_work_group_queue_held("AT", false).unwrap_err();
    assert_eq!(resumed.code(), ErrorCode::DomainRestriction);

    store
        .restore_project(RestoreProject {
            request_key: "restore".into(),
            prefix: "AT".into(),
            expected_revision: store.get_project("AT").unwrap().revision,
        })
        .unwrap();
    assert_eq!(held_by(&store, "AT"), Some(QueueHolder::Operator));
    assert_eq!(queued(&store, "AT"), ["AT-1"]);
}

#[test]
fn the_answer_window_is_saved_per_project_may_be_zero_and_is_fixed_while_archived() {
    let (directory, store) = store();
    project(&store, "BC");
    store.set_answer_window("AT", 12).unwrap();

    let reopened = ForgeStore::open(directory.path().join("forge.sqlite3")).unwrap();
    let queue = reopened.work_group_queue("AT").unwrap();
    assert_eq!((queue.limit, queue.answer_window_minutes), (1, 12));
    assert_eq!(reopened.work_group_queue("BC").unwrap().answer_window_minutes, 5);
    reopened.set_answer_window("AT", 0).unwrap();
    reopened
        .archive_project(ArchiveProject {
            request_key: "archive".into(),
            prefix: "AT".into(),
            expected_revision: reopened.get_project("AT").unwrap().revision,
        })
        .unwrap();
    let archived = reopened.set_answer_window("AT", 5).unwrap_err();
    assert_eq!(archived.code(), ErrorCode::DomainRestriction);
    assert_eq!(reopened.work_group_queue("AT").unwrap().answer_window_minutes, 0);
}

#[test]
fn a_store_from_before_the_queue_upgrades_to_the_queue_defaults() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("forge.sqlite3");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(include_str!("fixtures/storage-v18.sql")).unwrap();
    db.execute_batch("DROP TABLE queued_work_groups; DROP TABLE project_queues; PRAGMA user_version = 17;")
        .unwrap();
    drop(db);

    let upgraded = ForgeStore::open(&path).unwrap();
    let queue = upgraded.work_group_queue("AT").unwrap();
    assert_eq!((queue.limit, queue.answer_window_minutes), (1, 5));
    assert_eq!(queue.held_by, None);
    assert!(queue.entries.is_empty());
    let workflow = upgraded.default_workflow("AT").unwrap();
    assert_eq!(workflow.revision, "dd510489-3deb-4d9e-9430-4ab41e37ebaa");
    upgraded
        .queue_work_group(entry(&upgraded, "AT-1", "feature/one"))
        .unwrap();
    assert_eq!(queued(&upgraded, "AT"), ["AT-1"]);
}

#[test]
fn an_entry_keeps_its_workflow_when_returned_and_refuses_one_of_another_project() {
    let (_directory, store) = store();
    project(&store, "BC");
    let one = ticket(&store, "AT", "One");
    let own = entry(&store, &one, "one");
    let refused = [store.default_workflow("BC").unwrap().id, "gone".into()].map(|workflow_id| QueueWorkGroup {
        workflow_id,
        ..own.clone()
    });
    let assert_refused = |refusal: forge_core::Result<()>| {
        let refusal = refusal.unwrap_err();
        assert_eq!(refusal.code(), ErrorCode::NotFound);
        assert_eq!(
            refusal.message,
            "That workflow does not exist in this project. Choose another workflow."
        );
    };
    for entry in &refused {
        assert_refused(store.queue_work_group(entry.clone()));
    }
    assert!(queued(&store, "AT").is_empty());

    store.queue_work_group(own.clone()).unwrap();
    for entry in refused {
        assert_refused(store.edit_queued_work_group(entry));
    }
    store.remove_queued_work_group(&one).unwrap();
    store.return_queued_work_group(own.clone(), &[]).unwrap();
    let returned = store.work_group_queue("AT").unwrap().entries.remove(0);
    assert_eq!(returned.workflow_id, own.workflow_id);
}

#[test]
fn a_returned_entry_takes_its_former_place_even_after_the_queue_changed() {
    let (_directory, store) = store();
    let refs = ["One", "Two", "Three", "Four"].map(|title| ticket(&store, "AT", title));
    let [one, two, three, four] = &refs;
    for (ticket, branch) in [(one, "one"), (two, "two"), (three, "three")] {
        store.queue_work_group(entry(&store, ticket, branch)).unwrap();
    }
    store.remove_queued_work_group(two).unwrap();
    store
        .return_queued_work_group(entry(&store, two, "two"), std::slice::from_ref(one))
        .unwrap();
    assert_eq!(queued(&store, "AT"), refs[..3]);

    // The entry after it left and a new one was added: it still goes before everything that was behind it.
    store.remove_queued_work_group(two).unwrap();
    store.remove_queued_work_group(three).unwrap();
    store.queue_work_group(entry(&store, four, "four")).unwrap();
    let taken = store.return_queued_work_group(entry(&store, two, "FOUR"), std::slice::from_ref(one));
    assert!(taken.unwrap_err().message.contains("is queued with the branch"));
    store
        .return_queued_work_group(entry(&store, two, "two"), std::slice::from_ref(one))
        .unwrap();
    assert_eq!(queued(&store, "AT"), [one.clone(), two.clone(), four.clone()]);
}

#[test]
fn an_entry_returned_to_a_project_archived_meanwhile_is_kept_and_held() {
    let (_directory, store) = store();
    let one = ticket(&store, "AT", "One");
    archive(&store, "AT");
    assert_eq!(held_by(&store, "AT"), None);
    store.return_queued_work_group(entry(&store, &one, "one"), &[]).unwrap();
    assert_eq!(queued(&store, "AT"), [one]);
    assert_eq!(held_by(&store, "AT"), Some(QueueHolder::Operator));
}
