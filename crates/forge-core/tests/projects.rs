use std::{
    fs,
    sync::{Arc, Barrier},
    thread,
    time::{Duration, Instant},
};

use forge_core::{
    ArchiveProject, ChangeDependency, CreateLabel, CreateProject, CreateTicket, DeleteLabel, ErrorCode, ForgeStore,
    LabelInput, RenameLabel, RenameProject, RestoreProject, RestoreTicket, RestoreTickets, Stage, TrashTicket,
    UpdateTicket, UpdateTicketInput,
};
use rusqlite::Connection;
use tempfile::TempDir;

fn store() -> (TempDir, ForgeStore) {
    let dir = TempDir::new().unwrap();
    let store = ForgeStore::initialize(dir.path().join("forge.sqlite3")).unwrap();
    (dir, store)
}

fn create_recognized_fixture(path: &std::path::Path, version: i64) {
    let sql = match version {
        4 => include_str!("fixtures/storage-v4.sql"),
        5 => include_str!("fixtures/storage-v5.sql"),
        6 => include_str!("fixtures/storage-v6.sql"),
        _ => panic!("unsupported fixture version"),
    };
    let connection = Connection::open(path).unwrap();
    connection.execute_batch(sql).unwrap();
    connection.close().unwrap();
}

#[test]
fn creates_lists_and_finds_projects_with_domain_rules() {
    let (_dir, store) = store();
    let second = store
        .create_project(CreateProject {
            request_key: "create-other".into(),
            name: "Atlas".into(),
            prefix: "ZZ".into(),
        })
        .unwrap();
    let atlas = store
        .create_project(CreateProject {
            request_key: "create-atlas".into(),
            name: "Atlas".into(),
            prefix: "at".into(),
        })
        .unwrap();

    assert_eq!(atlas.project.prefix, "AT");
    assert_eq!(store.get_project("at").unwrap(), atlas.project);
    assert_eq!(
        store.list_projects(false).unwrap(),
        vec![atlas.project.clone(), second.project.clone()]
    );
    assert_ne!(atlas.project.id, second.project.id);

    let duplicate = store
        .create_project(CreateProject {
            request_key: "create-duplicate".into(),
            name: "Different".into(),
            prefix: "AT".into(),
        })
        .unwrap_err();
    assert_eq!(duplicate.code(), ErrorCode::PrefixTaken);
}

#[test]
fn missing_project_error_identifies_the_normalized_prefix() {
    let (_dir, store) = store();
    let error = store.get_project("at").unwrap_err();
    assert_eq!(error.code(), ErrorCode::NotFound);
    assert_eq!(error.message, "Project not found.");
    assert_eq!(error.details, serde_json::json!({ "prefix": "AT" }));
}

#[test]
fn rejects_blank_names_and_malformed_prefixes() {
    let (_dir, store) = store();
    for (name, prefix) in [("  ", "OK"), ("Name", ""), ("Name", "TOO-LONG-PREFIX"), ("Name", "A1")] {
        let error = store
            .create_project(CreateProject {
                request_key: format!("{name}-{prefix}"),
                name: name.into(),
                prefix: prefix.into(),
            })
            .unwrap_err();
        assert_eq!(error.code(), ErrorCode::InvalidInput);
    }
    assert!(store.list_projects(false).unwrap().is_empty());
}

#[test]
fn receipt_replay_survives_restart_and_changed_content_conflicts() {
    let (dir, store) = store();
    let request = CreateProject {
        request_key: "stable-key".into(),
        name: "Atlas".into(),
        prefix: "AT".into(),
    };
    let first = store.create_project(request.clone()).unwrap();
    drop(store);

    let reopened = ForgeStore::open(dir.path().join("forge.sqlite3")).unwrap();
    let replay = reopened
        .create_project(CreateProject {
            prefix: "at".into(),
            name: " Atlas ".into(),
            ..request
        })
        .unwrap();
    assert_eq!(first, replay);

    let error = reopened
        .create_project(CreateProject {
            request_key: "stable-key".into(),
            name: "Changed".into(),
            prefix: "AT".into(),
        })
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::RequestConflict);
}

#[test]
fn rename_is_guarded_and_no_op_does_not_bump_revision() {
    let (_dir, store) = store();
    let created = store
        .create_project(CreateProject {
            request_key: "create".into(),
            name: "Atlas".into(),
            prefix: "AT".into(),
        })
        .unwrap();
    let no_op = store
        .rename_project(RenameProject {
            request_key: "same-name".into(),
            prefix: "at".into(),
            name: " Atlas ".into(),
            expected_revision: created.project.revision.clone(),
        })
        .unwrap();
    assert!(!no_op.changed);
    assert_eq!(no_op.project.revision, created.project.revision);
    assert_eq!(no_op.project.updated_at, created.project.updated_at);

    let renamed = store
        .rename_project(RenameProject {
            request_key: "rename".into(),
            prefix: "AT".into(),
            name: "Atlas Next".into(),
            expected_revision: created.project.revision.clone(),
        })
        .unwrap();
    assert!(renamed.changed);
    assert_eq!(renamed.project.prefix, "AT");
    assert_ne!(renamed.project.revision, created.project.revision);

    let stale = store
        .rename_project(RenameProject {
            request_key: "stale".into(),
            prefix: "AT".into(),
            name: "Wrong".into(),
            expected_revision: created.project.revision,
        })
        .unwrap_err();
    assert_eq!(stale.code(), ErrorCode::RevisionConflict);
}

#[test]
#[expect(clippy::too_many_lines)]
fn archive_freezes_representative_mutations_without_changing_retained_records() {
    let (_dir, store) = store();
    let project = store
        .create_project(CreateProject {
            request_key: "project".into(),
            name: "Atlas".into(),
            prefix: "AT".into(),
        })
        .unwrap()
        .project;
    let label = store
        .create_label(CreateLabel {
            request_key: "label".into(),
            project_prefix: "AT".into(),
            input: LabelInput { name: "Backend".into() },
        })
        .unwrap()
        .label;
    let blocker = store
        .create_ticket(CreateTicket {
            request_key: "blocker".into(),
            project_prefix: "AT".into(),
            title: "Blocker".into(),
            stage: Some(Stage::InProgress),
            description: Some("retained".into()),
            parent_ref: None,
            label_ids: Some(vec![label.id.clone()]),
        })
        .unwrap()
        .ticket;
    let dependent = store
        .create_ticket(CreateTicket {
            request_key: "dependent".into(),
            project_prefix: "AT".into(),
            title: "Dependent".into(),
            stage: Some(Stage::Todo),
            description: None,
            parent_ref: Some(blocker.reference.clone()),
            label_ids: None,
        })
        .unwrap()
        .ticket;
    let linked = store
        .add_dependency(ChangeDependency {
            request_key: Some("link".into()),
            blocker_ref: blocker.reference.clone(),
            dependent_ref: dependent.reference.clone(),
            expected_blocker_revision: blocker.revision,
            expected_dependent_revision: dependent.revision,
        })
        .unwrap();
    store
        .trash_ticket(TrashTicket {
            request_key: Some("trash".into()),
            reference: dependent.reference.clone(),
            expected_revision: linked.dependent.revision,
            expected_scope: None,
        })
        .unwrap();
    let before_blocker = store.get_ticket(&blocker.reference).unwrap();
    let before_trashed = store.get_ticket_including_trash(&dependent.reference).unwrap();

    let archived = store
        .archive_project(ArchiveProject {
            request_key: "archive".into(),
            prefix: project.prefix.clone(),
            expected_revision: project.revision.clone(),
        })
        .unwrap();

    assert!(archived.changed);
    assert!(archived.project.archived);
    assert!(store.list_projects(false).unwrap().is_empty());
    assert_eq!(store.list_projects(true).unwrap(), vec![archived.project.clone()]);
    let archived_blocker = store.get_ticket(&blocker.reference).unwrap();
    let archived_trashed = store.get_ticket_including_trash(&dependent.reference).unwrap();
    assert!(!archived_blocker.ticket.ready);
    assert_eq!(archived_blocker.ticket.revision, before_blocker.ticket.revision);
    assert_eq!(archived_blocker.ticket.updated_at, before_blocker.ticket.updated_at);
    assert_eq!(archived_trashed, before_trashed);
    assert_eq!(store.list_labels("AT").unwrap(), vec![label.clone()]);

    let update = store
        .update_ticket(UpdateTicket {
            request_key: Some("frozen-update".into()),
            reference: blocker.reference.clone(),
            expected_revision: archived_blocker.ticket.revision.clone(),
            input: UpdateTicketInput {
                title: Some("Blocked edit".into()),
                stage: None,
                description: None,
                parent_ref: None,
                label_ids: None,
            },
        })
        .unwrap_err();
    assert_eq!(update.code(), ErrorCode::DomainRestriction);
    let label_no_op = store
        .rename_label(RenameLabel {
            request_key: Some("frozen-label".into()),
            project_prefix: "AT".into(),
            id: label.id.clone(),
            expected_revision: label.revision.clone(),
            input: LabelInput {
                name: label.name.clone(),
            },
        })
        .unwrap_err();
    assert_eq!(label_no_op.code(), ErrorCode::DomainRestriction);
    let relationship_no_op = store
        .remove_dependency(ChangeDependency {
            request_key: Some("frozen-unlink".into()),
            blocker_ref: blocker.reference.clone(),
            dependent_ref: dependent.reference.clone(),
            expected_blocker_revision: archived_blocker.ticket.revision,
            expected_dependent_revision: archived_trashed.ticket.revision.clone(),
        })
        .unwrap_err();
    assert_eq!(relationship_no_op.code(), ErrorCode::DomainRestriction);
    let restore_ticket = store
        .restore_tickets(RestoreTickets {
            request_key: Some("frozen-restore-ticket".into()),
            tickets: vec![RestoreTicket {
                reference: dependent.reference.clone(),
                expected_revision: archived_trashed.ticket.revision,
            }],
        })
        .unwrap_err();
    assert_eq!(restore_ticket.code(), ErrorCode::DomainRestriction);
    let delete_label = store
        .delete_label(DeleteLabel {
            request_key: Some("frozen-delete-label".into()),
            project_prefix: "AT".into(),
            id: label.id,
            expected_revision: label.revision,
            expected_scope: None,
        })
        .unwrap_err();
    assert_eq!(delete_label.code(), ErrorCode::DomainRestriction);

    let restored = store
        .restore_project(RestoreProject {
            request_key: "restore-project".into(),
            prefix: "AT".into(),
            expected_revision: archived.project.revision.clone(),
        })
        .unwrap();
    assert!(!restored.project.archived);
    assert_eq!(
        store.get_ticket(&blocker.reference).unwrap().ticket,
        before_blocker.ticket
    );
    assert_eq!(
        store.get_ticket_including_trash(&dependent.reference).unwrap(),
        before_trashed
    );
}

#[test]
fn archive_and_restore_are_guarded_no_ops_and_replay_before_current_state() {
    let (_dir, store) = store();
    let project = store
        .create_project(CreateProject {
            request_key: "project".into(),
            name: "Atlas".into(),
            prefix: "AT".into(),
        })
        .unwrap()
        .project;
    let request = ArchiveProject {
        request_key: "archive".into(),
        prefix: "AT".into(),
        expected_revision: project.revision,
    };
    let first = store.archive_project(request.clone()).unwrap();
    let replay = store.archive_project(request).unwrap();
    assert_eq!(replay, first);

    let stale = store
        .archive_project(ArchiveProject {
            request_key: "stale-archive-no-op".into(),
            prefix: "AT".into(),
            expected_revision: "stale".into(),
        })
        .unwrap_err();
    assert_eq!(stale.code(), ErrorCode::RevisionConflict);
    assert_eq!(
        stale.details,
        serde_json::json!({ "expected_revision": "stale", "current_revision": first.project.revision })
    );

    let no_op = store
        .archive_project(ArchiveProject {
            request_key: "archive-no-op".into(),
            prefix: "AT".into(),
            expected_revision: first.project.revision.clone(),
        })
        .unwrap();
    assert!(!no_op.changed);
    assert_eq!(no_op.project.revision, first.project.revision);
    assert_eq!(no_op.project.updated_at, first.project.updated_at);

    let restored = store
        .restore_project(RestoreProject {
            request_key: "restore".into(),
            prefix: "AT".into(),
            expected_revision: first.project.revision.clone(),
        })
        .unwrap();
    assert!(!restored.project.archived);
    assert_eq!(
        store
            .archive_project(ArchiveProject {
                request_key: "archive".into(),
                prefix: "AT".into(),
                expected_revision: "ignored-on-replay".into(),
            })
            .unwrap_err()
            .code(),
        ErrorCode::RequestConflict
    );
    assert_eq!(
        store
            .restore_project(RestoreProject {
                request_key: "restore".into(),
                prefix: "AT".into(),
                expected_revision: first.project.revision,
            })
            .unwrap(),
        restored
    );
}

#[test]
fn archive_and_restore_preserve_blocking_relationships_and_recompute_readiness() {
    let (_dir, store) = store();
    let project = store
        .create_project(CreateProject {
            request_key: "project".into(),
            name: "Atlas".into(),
            prefix: "AT".into(),
        })
        .unwrap()
        .project;
    let blocker = store
        .create_ticket(CreateTicket {
            request_key: "blocker".into(),
            project_prefix: "AT".into(),
            title: "Blocker".into(),
            stage: Some(Stage::InProgress),
            description: None,
            parent_ref: None,
            label_ids: None,
        })
        .unwrap()
        .ticket;
    let dependent = store
        .create_ticket(CreateTicket {
            request_key: "dependent".into(),
            project_prefix: "AT".into(),
            title: "Dependent".into(),
            stage: Some(Stage::Todo),
            description: None,
            parent_ref: None,
            label_ids: None,
        })
        .unwrap()
        .ticket;
    let linked = store
        .add_dependency(ChangeDependency {
            request_key: Some("link".into()),
            blocker_ref: blocker.reference.clone(),
            dependent_ref: dependent.reference.clone(),
            expected_blocker_revision: blocker.revision,
            expected_dependent_revision: dependent.revision,
        })
        .unwrap();
    let before = store.get_ticket(&dependent.reference).unwrap();
    assert!(before.ticket.blocked);

    let archived = store
        .archive_project(ArchiveProject {
            request_key: "archive".into(),
            prefix: "AT".into(),
            expected_revision: project.revision,
        })
        .unwrap();
    let during = store.get_ticket(&dependent.reference).unwrap();
    assert_eq!(during.blocker_refs, vec![blocker.reference.clone()]);
    assert!(!during.ticket.ready);
    assert_eq!(during.ticket.revision, linked.dependent.revision);

    store
        .restore_project(RestoreProject {
            request_key: "restore".into(),
            prefix: "AT".into(),
            expected_revision: archived.project.revision,
        })
        .unwrap();
    let after = store.get_ticket(&dependent.reference).unwrap();
    assert_eq!(after.blocker_refs, before.blocker_refs);
    assert_eq!(after.dependent_refs, before.dependent_refs);
    assert_eq!(after.unmet_blocker_refs, before.unmet_blocker_refs);
    assert_eq!(after.ticket, before.ticket);
}

#[test]
fn successful_ticket_receipts_replay_after_the_project_is_archived() {
    let (_dir, store) = store();
    let project = store
        .create_project(CreateProject {
            request_key: "project".into(),
            name: "Atlas".into(),
            prefix: "AT".into(),
        })
        .unwrap()
        .project;
    let request = CreateTicket {
        request_key: "create-ticket".into(),
        project_prefix: "AT".into(),
        title: "Original snapshot".into(),
        stage: Some(Stage::Todo),
        description: None,
        parent_ref: None,
        label_ids: None,
    };
    let created = store.create_ticket(request.clone()).unwrap();
    store
        .archive_project(ArchiveProject {
            request_key: "archive".into(),
            prefix: "AT".into(),
            expected_revision: project.revision,
        })
        .unwrap();

    let replay = store.create_ticket(request).unwrap();

    assert_eq!(replay.ticket, created.ticket);
    assert!(replay.replayed);
    assert!(replay.ticket.ready);
    assert!(!store.get_ticket("AT-1").unwrap().ticket.ready);
}

#[test]
fn concurrent_duplicate_prefix_creates_exactly_one_project() {
    let (dir, _) = store();
    let path = dir.path().join("forge.sqlite3");
    let barrier = Arc::new(Barrier::new(3));
    let mut handles = vec![];
    for key in ["one", "two"] {
        let path = path.clone();
        let barrier = barrier.clone();
        handles.push(thread::spawn(move || {
            let store = ForgeStore::open(path).unwrap();
            barrier.wait();
            store.create_project(CreateProject {
                request_key: key.into(),
                name: key.into(),
                prefix: "ONE".into(),
            })
        }));
    }
    barrier.wait();
    let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert_eq!(
        results
            .iter()
            .filter(|r| r.as_ref().is_err_and(|e| e.code() == ErrorCode::PrefixTaken))
            .count(),
        1
    );
}

#[test]
fn opening_a_current_store_for_reads_does_not_wait_for_a_writer() {
    let (dir, store) = store();
    let path = dir.path().join("forge.sqlite3");
    drop(store);
    let lock = Connection::open(&path).unwrap();
    lock.execute_batch("PRAGMA journal_mode = WAL; BEGIN IMMEDIATE;")
        .unwrap();

    let started = Instant::now();
    let opened = ForgeStore::open(&path);
    let elapsed = started.elapsed();

    lock.execute_batch("ROLLBACK").unwrap();
    assert!(opened.is_ok());
    assert!(elapsed < Duration::from_secs(1), "open took {elapsed:?}");
}

#[test]
fn lock_contention_is_bounded_and_retryable() {
    let (dir, store) = store();
    let lock = Connection::open(dir.path().join("forge.sqlite3")).unwrap();
    lock.execute_batch("PRAGMA journal_mode = WAL; BEGIN IMMEDIATE;")
        .unwrap();
    let other = store.clone();
    let started = Instant::now();
    let handle = thread::spawn(move || {
        other.create_project(CreateProject {
            request_key: "blocked".into(),
            name: "Blocked".into(),
            prefix: "BLK".into(),
        })
    });
    let error = handle.join().unwrap().unwrap_err();
    let elapsed = started.elapsed();
    lock.execute_batch("ROLLBACK").unwrap();
    drop(lock);
    assert_eq!(error.code(), ErrorCode::Contention);
    assert!(elapsed <= Duration::from_secs(5), "contention took {elapsed:?}");
    assert!(error.retryable());
}

#[test]
fn recognized_store_upgrade_preserves_domain_state_and_receipts() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("forge.sqlite3");
    create_recognized_fixture(&path, 6);

    let upgraded = ForgeStore::open(&path).unwrap();
    let project = upgraded.get_project("AT").unwrap();
    assert_eq!(project.name, "Atlas");
    assert_eq!(upgraded.get_ticket("AT-1").unwrap().ticket.title, "Preserved task");
    assert_eq!(
        upgraded
            .create_project(CreateProject {
                request_key: "preserved-project".into(),
                name: "Atlas".into(),
                prefix: "AT".into(),
            })
            .unwrap()
            .project,
        project
    );
    let connection = Connection::open(&path).unwrap();
    assert_eq!(
        connection
            .query_row(
                "SELECT compatibility_version FROM storage_metadata WHERE id = 1",
                [],
                |row| row.get::<_, i64>(0),
            )
            .unwrap(),
        2
    );
}

#[test]
fn recognized_v4_and_v5_stores_upgrade_from_their_exact_table_sets() {
    for version in [4, 5] {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("forge.sqlite3");
        create_recognized_fixture(&path, version);

        let upgraded = ForgeStore::open(&path).unwrap();
        assert_eq!(upgraded.get_ticket("AT-1").unwrap().ticket.title, "Preserved task");
    }
}

#[test]
fn concurrent_connections_observe_one_complete_upgrade() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("forge.sqlite3");
    create_recognized_fixture(&path, 6);

    let barrier = Arc::new(Barrier::new(5));
    let handles = (0..4)
        .map(|_| {
            let path = path.clone();
            let barrier = barrier.clone();
            thread::spawn(move || {
                barrier.wait();
                ForgeStore::open(path)?.get_project("AT")
            })
        })
        .collect::<Vec<_>>();
    barrier.wait();

    for handle in handles {
        assert_eq!(handle.join().unwrap().unwrap().prefix, "AT");
    }
    let connection = Connection::open(path).unwrap();
    assert_eq!(
        connection
            .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        21
    );
    assert_eq!(
        connection
            .query_row("SELECT COUNT(*) FROM storage_metadata", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn compatibility_is_checked_before_reads_writes_and_receipt_replay() {
    let (dir, store) = store();
    let request = CreateProject {
        request_key: "existing-receipt".into(),
        name: "Atlas".into(),
        prefix: "AT".into(),
    };
    store.create_project(request.clone()).unwrap();
    let connection = Connection::open(dir.path().join("forge.sqlite3")).unwrap();
    connection
        .execute("UPDATE storage_metadata SET compatibility_version = 3", [])
        .unwrap();
    connection.close().unwrap();

    for error in [
        store.list_projects(false).unwrap_err(),
        store.create_project(request).unwrap_err(),
    ] {
        assert_eq!(error.code(), ErrorCode::StorageIncompatible);
        assert!(error.message.contains("Update or restart"));
    }
}

#[test]
fn incompatible_and_corrupt_files_are_distinguished_preserved_and_refused() {
    for (bytes, expected) in [
        (b"not sqlite".as_slice(), ErrorCode::StorageCorrupt),
        (b"".as_slice(), ErrorCode::StorageIncompatible),
    ] {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("forge.sqlite3");
        fs::write(&path, bytes).unwrap();
        let before = fs::read(&path).unwrap();
        let error = ForgeStore::open(&path).unwrap_err();
        assert_eq!(error.code(), expected);
        assert_eq!(fs::read(&path).unwrap(), before);
    }
}

#[test]
fn forged_format_marker_without_required_schema_is_preserved_and_refused() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("forge.sqlite3");
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch("PRAGMA application_id = 1179603527; PRAGMA user_version = 1;")
        .unwrap();
    connection.close().unwrap();
    let before = fs::read(&path).unwrap();

    let error = ForgeStore::open(&path).unwrap_err();

    assert_eq!(error.code(), ErrorCode::StorageIncompatible);
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(!path.with_extension("sqlite3-wal").exists());
}

#[test]
fn near_match_schema_is_preserved_and_refused_before_wal() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("forge.sqlite3");
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch(
            "PRAGMA application_id = 1179603527;
             PRAGMA user_version = 1;
             CREATE TABLE projects (
                id TEXT PRIMARY KEY NOT NULL,
                name TEXT NOT NULL,
                prefix TEXT NOT NULL,
                revision TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                archived INTEGER NOT NULL DEFAULT 0,
                UNIQUE(prefix, id)
             );
             CREATE TABLE receipts (
                request_key TEXT PRIMARY KEY NOT NULL,
                fingerprint TEXT NOT NULL,
                result_json TEXT NOT NULL,
                committed_at TEXT NOT NULL
             );",
        )
        .unwrap();
    connection.close().unwrap();
    let before = fs::read(&path).unwrap();

    let error = ForgeStore::open(&path).unwrap_err();

    assert_eq!(error.code(), ErrorCode::StorageIncompatible);
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(!path.with_extension("sqlite3-wal").exists());
}

#[cfg(unix)]
#[test]
fn opening_an_existing_store_tightens_directory_and_file_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let (dir, store) = store();
    let path = dir.path().join("forge.sqlite3");
    drop(store);
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();

    ForgeStore::open(&path).unwrap();

    assert_eq!(fs::metadata(dir.path()).unwrap().permissions().mode() & 0o777, 0o700);
    assert_eq!(fs::metadata(path).unwrap().permissions().mode() & 0o777, 0o600);
}

#[test]
fn opening_waits_for_journal_transition_blocked_by_an_existing_writer() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("forge.sqlite3");
    ForgeStore::initialize(&path).unwrap();
    let blocker = Connection::open(&path).unwrap();
    blocker
        .execute_batch("PRAGMA journal_mode = DELETE; BEGIN IMMEDIATE;")
        .unwrap();
    let opening_path = path.clone();
    let opener = thread::spawn(move || ForgeStore::open(opening_path));
    thread::sleep(std::time::Duration::from_millis(100));
    blocker.execute_batch("COMMIT").unwrap();
    opener.join().unwrap().unwrap().list_projects(false).unwrap();
    assert_eq!(
        Connection::open(&path)
            .unwrap()
            .query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "wal"
    );
}

#[test]
fn journal_transition_contention_remains_bounded() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("forge.sqlite3");
    ForgeStore::initialize(&path).unwrap();
    let blocker = Connection::open(&path).unwrap();
    blocker
        .execute_batch("PRAGMA journal_mode = DELETE; BEGIN IMMEDIATE;")
        .unwrap();
    let started = std::time::Instant::now();
    let error = ForgeStore::open(&path).unwrap_err();
    assert_eq!(error.code(), ErrorCode::Contention);
    assert!(started.elapsed() < std::time::Duration::from_millis(forge_core::CONTENTION_BUDGET_MS));
    blocker.execute_batch("ROLLBACK").unwrap();
}

#[test]
fn project_repository_requires_a_root_and_survives_reopen_without_affecting_other_projects() {
    let (dir, store) = store();
    let create = |prefix: &str| {
        store
            .create_project(CreateProject {
                request_key: prefix.into(),
                name: prefix.into(),
                prefix: prefix.into(),
            })
            .unwrap()
            .project
    };
    let project = create("ONE");
    create("TWO");
    assert_eq!(project.repository, None);
    let repo = dir.path().join("repo");
    assert!(
        std::process::Command::new("git")
            .args(["init", "-q"])
            .arg(&repo)
            .status()
            .unwrap()
            .success()
    );
    let child = repo.join("child");
    fs::create_dir(&child).unwrap();
    let mut request = forge_core::SetProjectRepository {
        request_key: "save-root".into(),
        prefix: project.prefix,
        expected_revision: project.revision,
        repository: Some(child.display().to_string()),
    };
    assert!(store.set_project_repository(request.clone()).is_err());
    request.repository = Some(repo.display().to_string());
    let saved = store.set_project_repository(request.clone()).unwrap();
    drop(store);
    let store = ForgeStore::open(dir.path().join("forge.sqlite3")).unwrap();
    assert_eq!(
        store.get_project("ONE").unwrap().repository.as_deref(),
        repo.canonicalize().unwrap().to_str()
    );
    assert_eq!(store.get_project("TWO").unwrap().repository, None);
    request.repository = None;
    request.request_key = "clear-root".into();
    assert_eq!(
        store.set_project_repository(request.clone()).unwrap_err().code(),
        ErrorCode::RevisionConflict
    );
    request.expected_revision = saved.project.revision;
    assert_eq!(store.set_project_repository(request).unwrap().project.repository, None);
}

#[test]
fn upgrading_a_v11_project_preserves_selections_and_rejects_repository_changes_after_archive() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("forge.sqlite3");
    Connection::open(&path)
        .unwrap()
        .execute_batch(include_str!("fixtures/storage-v11.sql"))
        .unwrap();
    let store = ForgeStore::open(&path).unwrap();
    let project = store.get_project("AT").unwrap();
    assert!(project.repository.is_none());
    assert_eq!(
        store
            .project_execution_settings("AT")
            .unwrap()
            .workflow
            .merger
            .model
            .as_deref(),
        Some("fixture/retained-model")
    );
    let archived = store
        .archive_project(ArchiveProject {
            request_key: "archive".into(),
            prefix: project.prefix,
            expected_revision: project.revision,
        })
        .unwrap()
        .project;
    let clear = forge_core::SetProjectRepository {
        request_key: "clear".into(),
        prefix: archived.prefix,
        expected_revision: archived.revision,
        repository: None,
    };
    assert_eq!(
        store.set_project_repository(clear).unwrap_err().code(),
        ErrorCode::DomainRestriction
    );
}

/// Every table and index by name, ignoring layout and the quotes a rename adds.
fn store_shape(path: &std::path::Path) -> Vec<(String, String)> {
    let connection = Connection::open(path).unwrap();
    let mut statement = connection
        .prepare("SELECT name, sql FROM sqlite_schema WHERE sql IS NOT NULL ORDER BY name")
        .unwrap();
    let rows = statement
        .query_map([], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))
        .unwrap();
    rows.map(|row| {
        let (name, sql) = row.unwrap();
        (
            name,
            sql.replace('"', "").split_whitespace().collect::<Vec<_>>().join(" "),
        )
    })
    .collect()
}

#[test]
fn stores_of_older_versions_upgrade_to_the_shape_of_a_new_store() {
    let (directory, _store) = store();
    let new_shape = store_shape(&directory.path().join("forge.sqlite3"));
    // Version 1 held only these two tables.
    let oldest = "PRAGMA application_id = 1179603527; PRAGMA user_version = 1;
         CREATE TABLE projects (
            id TEXT PRIMARY KEY NOT NULL, name TEXT NOT NULL, prefix TEXT NOT NULL COLLATE NOCASE UNIQUE,
            revision TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
            archived INTEGER NOT NULL DEFAULT 0 CHECK (archived IN (0, 1))
         );
         CREATE TABLE receipts (
            request_key TEXT PRIMARY KEY NOT NULL, fingerprint TEXT NOT NULL, result_json TEXT NOT NULL,
            committed_at TEXT NOT NULL
         );";
    for (version, sql) in [
        (1, oldest),
        (4, include_str!("fixtures/storage-v4.sql")),
        (18, include_str!("fixtures/storage-v18.sql")),
        (19, include_str!("fixtures/storage-v19.sql")),
        (20, include_str!("fixtures/storage-v20.sql")),
    ] {
        let directory = TempDir::new().unwrap();
        let path = directory.path().join("forge.sqlite3");
        Connection::open(&path).unwrap().execute_batch(sql).unwrap();
        ForgeStore::open(&path).unwrap();
        assert_eq!(store_shape(&path), new_shape, "version {version}");
    }
}
