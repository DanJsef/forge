mod support;

use std::{
    fs,
    path::Path,
    process::{Child, Output, Stdio},
    thread,
    time::{Duration, Instant},
};
use support::{atlas_project, forge, store_path, store_with_atlas_project, write_legacy_store};

use forge_core::{ChangeDependency, CreateLabel, CreateTicket, ForgeStore, LabelInput, Stage, TrashTicket};
use rusqlite::Connection;
use serde_json::Value;
use tempfile::TempDir;

const STORAGE_V6: &str = include_str!("../../forge-core/tests/fixtures/storage-v6.sql");
const STORAGE_V7: &str = include_str!("../../forge-core/tests/fixtures/storage-v7.sql");

fn json_stdout(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).expect("command should print one JSON response")
}

fn run_aborting_at(data: &Path, point: &str, arguments: &[&str]) -> Output {
    forge(data)
        .env("FORGE_TEST_FAULT_POINT", point)
        .env("FORGE_TEST_FAULT_ACTION", "abort")
        .args(arguments)
        .output()
        .unwrap()
}

fn spawn_pausing_at(data: &Path, point: &str, marker: &Path, arguments: &[&str]) -> Child {
    forge(data)
        .env("FORGE_TEST_FAULT_POINT", point)
        .env("FORGE_TEST_FAULT_ACTION", "pause")
        .env("FORGE_TEST_FAULT_MARKER", marker)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .args(arguments)
        .spawn()
        .unwrap()
}

fn wait_for_marker_and_kill(child: &mut Child, marker: &Path) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !marker.exists() {
        assert!(Instant::now() < deadline, "fault marker was not reached");
        assert!(
            child.try_wait().unwrap().is_none(),
            "process exited before fault marker"
        );
        thread::sleep(Duration::from_millis(10));
    }
    child.kill().unwrap();
    let status = child.wait().unwrap();
    assert!(!status.success());
}

fn ticket_input(data: &TempDir, title: &str) -> std::path::PathBuf {
    let input = data.path().join("ticket.json");
    fs::write(&input, format!(r#"{{"title":"{title}","stage":"to-do"}}"#)).unwrap();
    input
}

fn ticket_create_args<'a>(input: &'a Path, request_key: &'a str) -> [&'a str; 8] {
    [
        "ticket",
        "create",
        "--project",
        "AT",
        "--input",
        input.to_str().unwrap(),
        "--request-key",
        request_key,
    ]
}

fn create_ticket(store: &ForgeStore, key: &str, title: &str, parent_ref: Option<String>) -> forge_core::TicketListItem {
    store
        .create_ticket(CreateTicket {
            request_key: key.into(),
            project_prefix: "AT".into(),
            title: title.into(),
            stage: Some(Stage::Todo),
            description: None,
            parent_ref,
            label_ids: None,
        })
        .unwrap()
        .ticket
}

fn kill_mutation_before_receipt(data: &TempDir, marker_name: &str, arguments: &[&str]) {
    let marker = data.path().join(marker_name);
    let mut child = spawn_pausing_at(data.path(), "mutation-before-receipt", &marker, arguments);
    wait_for_marker_and_kill(&mut child, &marker);
}

#[test]
fn comment_writes_use_transactional_receipts_for_rollback_and_lost_response_recovery() {
    for (point, committed) in [
        ("mutation-before-effects", false),
        ("mutation-before-receipt", false),
        ("mutation-after-receipt", false),
        ("mutation-after-commit", true),
    ] {
        let data = TempDir::new().unwrap();
        let store = store_with_atlas_project(&data);
        create_ticket(&store, "ticket", "Work", None);
        let before = store.get_ticket("AT-1").unwrap();
        let input = data.path().join("comment.json");
        fs::write(&input, r#"{"body":"Durable decision"}"#).unwrap();
        let args = [
            "ticket",
            "comment",
            "add",
            "AT-1",
            "--input",
            input.to_str().unwrap(),
            "--request-key",
            "interrupted-note",
        ];
        let output = run_aborting_at(data.path(), point, &args);
        assert!(!output.status.success());

        let comment_count = || {
            store
                .list_comments(forge_core::ListComments {
                    ticket_ref: "AT-1".into(),
                    include_trash: false,
                    cursor: None,
                    limit: None,
                })
                .unwrap()
                .comments
                .len()
        };
        assert_eq!(comment_count(), usize::from(committed));
        assert_eq!(store.get_ticket("AT-1").unwrap(), before);
        let retry = forge(data.path()).args(args).output().unwrap();
        assert!(retry.status.success());
        let result = json_stdout(&retry);
        assert_eq!(result["data"]["replayed"], committed);
        let again = forge(data.path()).args(args).output().unwrap();
        assert_eq!(json_stdout(&again)["data"]["comment"], result["data"]["comment"]);
        assert_eq!(comment_count(), 1);
        assert_eq!(store.get_ticket("AT-1").unwrap(), before);
    }
}

#[test]
fn interrupted_comment_upgrade_keeps_old_work_and_receipts_available() {
    let data = TempDir::new().unwrap();
    write_legacy_store(&data, STORAGE_V7);
    let failed = run_aborting_at(data.path(), "migration-before-commit", &["ticket", "get", "AT-1"]);
    assert!(!failed.status.success());
    let read = json_stdout(&forge(data.path()).args(["task", "get", "AT-1"]).output().unwrap());
    assert_eq!(read["data"]["title"], "Preserved task");
    assert_eq!(read["data"]["revision"], "task-revision");
    let input = data.path().join("replay.json");
    fs::write(&input, r#"{"title":"Preserved task"}"#).unwrap();
    let replay = json_stdout(
        &forge(data.path())
            .args(ticket_create_args(&input, "preserved-ticket"))
            .output()
            .unwrap(),
    );
    assert_eq!(replay["data"]["replayed"], true);
    assert_eq!(replay["data"]["ticket"]["ref"], "AT-1");
}

#[test]
fn committed_request_with_lost_output_replays_the_identical_result_after_restart() {
    let data = TempDir::new().unwrap();
    store_with_atlas_project(&data);
    let input = ticket_input(&data, "Durable ticket");
    let arguments = ticket_create_args(&input, "lost-ticket-response");

    let lost = run_aborting_at(data.path(), "mutation-after-commit", &arguments);
    assert!(!lost.status.success());
    assert!(lost.stdout.is_empty());

    let reopened = ForgeStore::open(store_path(&data)).unwrap();
    let committed = reopened.get_ticket("AT-1").unwrap();
    assert_eq!(committed.ticket.title, "Durable ticket");
    drop(reopened);

    let first_retry = forge(data.path()).args(arguments).output().unwrap();
    assert!(first_retry.status.success());
    let first_retry_json = json_stdout(&first_retry);
    assert_eq!(first_retry_json["data"]["replayed"], true);

    let second_retry = forge(data.path()).args(arguments).output().unwrap();
    assert!(second_retry.status.success());
    assert_eq!(second_retry.stdout, first_retry.stdout);

    let reopened = ForgeStore::open(store_path(&data)).unwrap();
    assert_eq!(
        reopened
            .list_tickets(forge_core::ListTickets {
                project_prefix: "AT".into(),
                cursor: None,
                limit: Some(100),
            })
            .unwrap()
            .tickets
            .len(),
        1
    );
}

#[test]
fn killed_process_before_or_after_receipt_exposes_no_partial_work_and_does_not_consume_the_key() {
    for point in [
        "mutation-before-effects",
        "mutation-before-receipt",
        "mutation-after-receipt",
    ] {
        let data = TempDir::new().unwrap();
        store_with_atlas_project(&data);
        let input = ticket_input(&data, "Uncommitted ticket");
        let marker = data.path().join("fault-reached");
        let arguments = ticket_create_args(&input, "interrupted-ticket");
        let mut child = spawn_pausing_at(data.path(), point, &marker, &arguments);
        wait_for_marker_and_kill(&mut child, &marker);

        let reopened = ForgeStore::open(store_path(&data)).unwrap();
        assert!(reopened.get_ticket("AT-1").is_err(), "{point} exposed partial work");
        drop(reopened);

        let retry = forge(data.path()).args(arguments).output().unwrap();
        assert!(
            retry.status.success(),
            "{point}: {}",
            String::from_utf8_lossy(&retry.stdout)
        );
        assert_eq!(json_stdout(&retry)["data"]["replayed"], false);
        let reopened = ForgeStore::open(store_path(&data)).unwrap();
        assert_eq!(reopened.get_ticket("AT-1").unwrap().ticket.title, "Uncommitted ticket");
    }
}

#[test]
fn interrupted_multi_object_mutations_preserve_every_public_effect_and_timestamp() {
    let data = TempDir::new().unwrap();
    let store = store_with_atlas_project(&data);
    let path = store_path(&data);
    let root = create_ticket(&store, "root", "Root", None);
    let child = create_ticket(&store, "child", "Child", Some(root.reference.clone()));
    let external = create_ticket(&store, "external", "External", None);
    let linked = store
        .add_dependency(ChangeDependency {
            request_key: Some("link".into()),
            blocker_ref: child.reference.clone(),
            dependent_ref: external.reference.clone(),
            expected_blocker_revision: child.revision.clone(),
            expected_dependent_revision: external.revision.clone(),
        })
        .unwrap();
    let root = store.get_ticket("AT-1").unwrap().ticket;
    drop(store);

    let update_input = data.path().join("update.json");
    fs::write(
        &update_input,
        r#"{"title":"Changed","stage":"done","description":"changed","parent_ref":null}"#,
    )
    .unwrap();
    let update_args = [
        "ticket",
        "update",
        "AT-1",
        "--input",
        update_input.to_str().unwrap(),
        "--if-revision",
        root.revision.as_str(),
        "--request-key",
        "interrupted-update",
    ];
    kill_mutation_before_receipt(&data, "update-marker", &update_args);
    let reopened = ForgeStore::open(&path).unwrap();
    let unchanged_root = reopened.get_ticket("AT-1").unwrap();
    assert_eq!(unchanged_root.ticket, root);
    assert_eq!(unchanged_root.description, None);
    drop(reopened);

    let blocker = linked.blocker;
    let dependent = linked.dependent;
    let blocker_guard = format!("AT-2={}", blocker.revision);
    let dependent_guard = format!("AT-3={}", dependent.revision);
    let remove_args = [
        "dependency",
        "remove",
        "AT-2",
        "AT-3",
        "--expect",
        blocker_guard.as_str(),
        "--expect",
        dependent_guard.as_str(),
        "--request-key",
        "interrupted-dependency",
    ];
    kill_mutation_before_receipt(&data, "dependency-marker", &remove_args);
    let reopened = ForgeStore::open(&path).unwrap();
    let unchanged_blocker = reopened.get_ticket("AT-2").unwrap();
    let unchanged_dependent = reopened.get_ticket("AT-3").unwrap();
    assert_eq!(unchanged_blocker.ticket, blocker);
    assert_eq!(unchanged_dependent.ticket, dependent);
    assert_eq!(unchanged_blocker.dependent_refs, vec!["AT-3"]);
    assert_eq!(unchanged_dependent.blocker_refs, vec!["AT-2"]);
    drop(reopened);

    let trash_args = [
        "ticket",
        "trash",
        "AT-1",
        "--if-revision",
        root.revision.as_str(),
        "--request-key",
        "interrupted-trash",
    ];
    kill_mutation_before_receipt(&data, "trash-marker", &trash_args);
    let reopened = ForgeStore::open(&path).unwrap();
    assert_eq!(reopened.get_ticket("AT-1").unwrap().ticket, root);
    assert_eq!(reopened.get_ticket("AT-2").unwrap().ticket, blocker);
    assert_eq!(reopened.get_ticket("AT-2").unwrap().dependent_refs, vec!["AT-3"]);
    assert_eq!(reopened.get_ticket("AT-3").unwrap().ticket, dependent);
}

#[test]
fn interrupted_label_deletion_and_explicit_restore_preserve_active_and_trashed_records() {
    let data = TempDir::new().unwrap();
    let store = store_with_atlas_project(&data);
    let path = store_path(&data);
    let label = store
        .create_label(CreateLabel {
            request_key: "label".into(),
            project_prefix: "AT".into(),
            input: LabelInput { name: "Safety".into() },
        })
        .unwrap()
        .label;
    let create_labeled = |key: &str, title: &str, parent_ref: Option<String>| {
        store
            .create_ticket(CreateTicket {
                request_key: key.into(),
                project_prefix: "AT".into(),
                title: title.into(),
                stage: Some(Stage::Todo),
                description: None,
                parent_ref,
                label_ids: Some(vec![label.id.clone()]),
            })
            .unwrap()
            .ticket
    };
    let active = create_labeled("active", "Active", None);
    let root = create_labeled("trashed-root", "Trashed root", None);
    let child = create_labeled("trashed-child", "Trashed child", Some(root.reference.clone()));
    store
        .trash_ticket(TrashTicket {
            request_key: Some("trash-subtree".into()),
            reference: root.reference,
            expected_revision: root.revision,
            expected_scope: None,
        })
        .unwrap();
    let active = store.get_ticket(&active.reference).unwrap();
    let root = store.get_ticket_including_trash("AT-2").unwrap();
    let child = store.get_ticket_including_trash(&child.reference).unwrap();
    drop(store);

    let delete_args = [
        "label",
        "delete",
        label.id.as_str(),
        "--project",
        "AT",
        "--if-revision",
        label.revision.as_str(),
        "--request-key",
        "interrupted-label-delete",
    ];
    kill_mutation_before_receipt(&data, "label-delete-marker", &delete_args);
    let reopened = ForgeStore::open(&path).unwrap();
    assert_eq!(reopened.get_label("AT", &label.id).unwrap(), label);
    assert_eq!(reopened.get_ticket("AT-1").unwrap(), active);
    assert_eq!(reopened.get_ticket_including_trash("AT-2").unwrap(), root);
    assert_eq!(reopened.get_ticket_including_trash("AT-3").unwrap(), child);
    drop(reopened);

    let restore_input = data.path().join("restore.json");
    fs::write(
        &restore_input,
        serde_json::json!({ "tickets": [
            { "ref": "AT-2", "expected_revision": root.ticket.revision },
            { "ref": "AT-3", "expected_revision": child.ticket.revision },
        ]})
        .to_string(),
    )
    .unwrap();
    let restore_args = [
        "ticket",
        "restore",
        "--input",
        restore_input.to_str().unwrap(),
        "--request-key",
        "interrupted-restore",
    ];
    kill_mutation_before_receipt(&data, "restore-marker", &restore_args);
    let reopened = ForgeStore::open(&path).unwrap();
    assert_eq!(reopened.get_ticket_including_trash("AT-2").unwrap(), root);
    assert_eq!(reopened.get_ticket_including_trash("AT-3").unwrap(), child);
}

#[test]
fn acknowledged_success_survives_restart_and_dry_run_does_not_consume_its_key() {
    let data = TempDir::new().unwrap();
    store_with_atlas_project(&data);
    let input = ticket_input(&data, "Durable ticket");
    let create = forge(data.path())
        .args(ticket_create_args(&input, "ticket"))
        .output()
        .unwrap();
    assert!(create.status.success());
    let created = json_stdout(&create);
    let revision = created["data"]["ticket"]["revision"].as_str().unwrap();

    let trash_args = [
        "ticket",
        "trash",
        "AT-1",
        "--if-revision",
        revision,
        "--request-key",
        "trash",
    ];
    let preview = forge(data.path()).args(trash_args).arg("--dry-run").output().unwrap();
    assert!(preview.status.success());
    let trash = forge(data.path()).args(trash_args).output().unwrap();
    assert!(trash.status.success(), "{}", String::from_utf8_lossy(&trash.stdout));
    assert_eq!(json_stdout(&trash)["data"]["replayed"], false);

    let reopened = ForgeStore::open(store_path(&data)).unwrap();
    assert_eq!(
        reopened.get_ticket_including_trash("AT-1").unwrap().ticket.title,
        "Durable ticket"
    );
    assert!(
        reopened
            .get_ticket_including_trash("AT-1")
            .unwrap()
            .ticket
            .trashed_at
            .is_some()
    );
}

#[test]
fn interrupted_upgrade_recovers_to_pre_upgrade_then_concurrent_processes_finish_once() {
    let interrupted_data = TempDir::new().unwrap();
    let interrupted_path = write_legacy_store(&interrupted_data, STORAGE_V6);
    let interrupted_marker = interrupted_data.path().join("migration-reached");
    let mut interrupted = spawn_pausing_at(
        interrupted_data.path(),
        "migration-before-commit",
        &interrupted_marker,
        &["project", "list"],
    );
    wait_for_marker_and_kill(&mut interrupted, &interrupted_marker);

    let before = Connection::open(&interrupted_path).unwrap();
    assert_eq!(
        before
            .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        6
    );
    assert_eq!(
        before
            .query_row(
                "SELECT COUNT(*) FROM sqlite_schema WHERE name = 'storage_metadata'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    before.close().unwrap();

    let data = TempDir::new().unwrap();
    let path = write_legacy_store(&data, STORAGE_V6);
    let marker = data.path().join("migration-writer-reached");
    let mut first = spawn_pausing_at(data.path(), "migration-before-commit", &marker, &["project", "list"]);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !marker.exists() {
        assert!(Instant::now() < deadline, "migration writer did not reach its marker");
        thread::sleep(Duration::from_millis(10));
    }
    let contender_marker = data.path().join("migration-contender-reached-lock");
    let mut contender = forge(data.path())
        .env("FORGE_TEST_FAULT_POINT", "migration-before-lock")
        .env("FORGE_TEST_FAULT_ACTION", "mark")
        .env("FORGE_TEST_FAULT_MARKER", &contender_marker)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .args(["project", "list"])
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !contender_marker.exists() {
        assert!(
            Instant::now() < deadline,
            "migration contender did not attempt the write lock"
        );
        assert!(contender.try_wait().unwrap().is_none());
        thread::sleep(Duration::from_millis(10));
    }
    thread::sleep(Duration::from_millis(100));
    assert!(
        contender.try_wait().unwrap().is_none(),
        "contender did not block behind the migration writer"
    );
    wait_for_marker_and_kill(&mut first, &marker);
    let contender = contender.wait_with_output().unwrap();
    assert!(
        contender.status.success(),
        "{}",
        String::from_utf8_lossy(&contender.stdout)
    );

    let upgraded = Connection::open(&path).unwrap();
    assert_eq!(
        upgraded
            .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        21
    );
    assert_eq!(
        upgraded
            .query_row(
                "SELECT compatibility_version FROM storage_metadata WHERE id = 1",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        2
    );
    upgraded.close().unwrap();

    let store = ForgeStore::open(&path).unwrap();
    let replay = store.create_project(atlas_project("preserved-project")).unwrap();
    assert_eq!(replay.project.id, "project-id");
    assert_eq!(store.get_ticket("AT-1").unwrap().ticket.title, "Preserved task");
}

#[test]
fn real_sqlite_full_failure_rolls_back_work_and_receipt() {
    let data = TempDir::new().unwrap();
    store_with_atlas_project(&data);
    let path = store_path(&data);
    let connection = Connection::open(&path).unwrap();
    let pages = connection
        .query_row("PRAGMA page_count", [], |row| row.get::<_, i64>(0))
        .unwrap();
    connection.close().unwrap();
    let input = data.path().join("large-ticket.json");
    fs::write(
        &input,
        serde_json::json!({
            "title": "Must not partially commit",
            "description": "x".repeat(1024 * 1024),
        })
        .to_string(),
    )
    .unwrap();
    let arguments = ticket_create_args(&input, "full-disk-ticket");

    let failed = forge(data.path())
        .env("FORGE_TEST_SQLITE_MAX_PAGE_COUNT", pages.to_string())
        .args(arguments)
        .output()
        .unwrap();
    assert!(!failed.status.success());
    assert_eq!(json_stdout(&failed)["error"]["code"], "storage");
    let store = ForgeStore::open(&path).unwrap();
    assert!(store.get_ticket("AT-1").is_err());
    drop(store);

    let retry = forge(data.path()).args(arguments).output().unwrap();
    assert!(retry.status.success(), "{}", String::from_utf8_lossy(&retry.stdout));
    assert_eq!(json_stdout(&retry)["data"]["replayed"], false);
}

#[test]
fn corrupt_and_unknown_files_are_refused_without_replacement() {
    for (name, contents, expected_code) in [
        ("corrupt", b"not a sqlite database".as_slice(), "storage_corrupt"),
        ("unknown", b"".as_slice(), "storage_incompatible"),
    ] {
        let data = TempDir::new().unwrap();
        let path = store_path(&data);
        if name == "unknown" {
            Connection::open(&path).unwrap().close().unwrap();
        } else {
            fs::write(&path, contents).unwrap();
        }
        let before = fs::read(&path).unwrap();
        let output = forge(data.path()).args(["project", "list"]).output().unwrap();
        assert!(!output.status.success());
        assert_eq!(json_stdout(&output)["error"]["code"], expected_code);
        assert_eq!(fs::read(&path).unwrap(), before);
    }
}
