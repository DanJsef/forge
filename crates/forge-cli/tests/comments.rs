mod support;

use forge_core::ForgeStore;
use serde_json::{Value, json};
use std::{io::Write, path::Path, process::Stdio};
use support::{forge, store_path, store_with_atlas_project, write_legacy_store};
use tempfile::TempDir;

const STORAGE_V7: &str = include_str!("../../forge-core/tests/fixtures/storage-v7.sql");

fn call(data: &Path, args: &[&str], input: Option<Value>) -> Value {
    call_at(data, args, input, "")
}
fn call_at(data: &Path, args: &[&str], input: Option<Value>, timestamp: &str) -> Value {
    let mut child = forge(data)
        .env("FORGE_TEST_NOW", timestamp)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(input) = input {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.to_string().as_bytes())
            .unwrap();
    }
    let output = child.wait_with_output().unwrap();
    serde_json::from_slice(&output.stdout).unwrap()
}
fn setup_project() -> TempDir {
    let data = TempDir::new().unwrap();
    store_with_atlas_project(&data);
    data
}
fn setup_ticket() -> TempDir {
    let data = setup_project();
    let created = call(
        data.path(),
        &[
            "ticket",
            "create",
            "--project",
            "AT",
            "--input",
            "-",
            "--request-key",
            "ticket",
        ],
        Some(json!({"title":"Work", "description":"Definition", "stage":"done"})),
    );
    assert_eq!(created["ok"], true, "{created}");
    data
}
fn add(data: &Path, reference: &str, key: &str, body: &str) -> Value {
    call(
        data,
        &[
            "ticket",
            "comment",
            "add",
            reference,
            "--input",
            "-",
            "--request-key",
            key,
        ],
        Some(json!({"body":body})),
    )
}
fn delete(data: &Path, id: &str, revision: &str, key: &str) -> Value {
    call(
        data,
        &[
            "ticket",
            "comment",
            "delete",
            id,
            "--if-revision",
            revision,
            "--request-key",
            key,
            "--confirm",
        ],
        None,
    )
}
#[test]
fn comments_are_independent_guarded_durable_notes() {
    let data = setup_ticket();
    let before = call(data.path(), &["ticket", "get", "AT-1"], None)["data"].clone();
    let added = add(data.path(), "at-1", "note", "  **Decision**\n\nKeep Markdown source.  ");
    assert_eq!(added["ok"], true, "{added}");
    let comment = &added["data"]["comment"];
    assert_eq!(comment["ticket_ref"], "AT-1");
    assert_eq!(comment["body"], "  **Decision**\n\nKeep Markdown source.  ");
    assert_eq!(comment["edited_at"], Value::Null);
    let id = comment["id"].as_str().unwrap();
    let revision = comment["revision"].as_str().unwrap();
    assert_eq!(call(data.path(), &["ticket", "get", "AT-1"], None)["data"], before);
    let replay = add(data.path(), "AT-1", "note", comment["body"].as_str().unwrap());
    assert_eq!(replay["data"]["comment"], *comment);
    assert_eq!(replay["data"]["replayed"], true);
    assert_eq!(
        add(data.path(), "AT-1", "note", "different")["error"]["code"],
        "request_conflict"
    );
    assert_eq!(
        add(data.path(), "AT-1", "blank", " \n\t")["error"]["code"],
        "invalid_input"
    );
    let edited = call(
        data.path(),
        &[
            "ticket",
            "comment",
            "update",
            id,
            "--input",
            "-",
            "--if-revision",
            revision,
            "--request-key",
            "edit",
        ],
        Some(json!({"body":"Corrected"})),
    );
    assert_eq!(edited["ok"], true, "{edited}");
    assert_eq!(edited["data"]["comment"]["created_at"], comment["created_at"]);
    assert!(edited["data"]["comment"]["edited_at"].is_string());
    assert_eq!(
        delete(data.path(), id, revision, "stale-delete")["error"]["code"],
        "revision_conflict"
    );
    let current_revision = edited["data"]["comment"]["revision"].as_str().unwrap();
    let deleted = delete(data.path(), id, current_revision, "delete");
    assert_eq!(deleted["ok"], true, "{deleted}");
    assert_eq!(
        call(data.path(), &["ticket", "comment", "get", id], None)["error"]["code"],
        "not_found"
    );
    assert_eq!(
        call(data.path(), &["ticket", "comment", "list", "AT-1"], None)["data"]["comments"],
        json!([])
    );
    assert_eq!(call(data.path(), &["ticket", "get", "AT-1"], None)["data"], before);
    assert_eq!(
        add(data.path(), "AT-1", "note", comment["body"].as_str().unwrap())["data"]["comment"],
        *comment,
        "replay returns recorded outcome even after deletion"
    );
}
fn comment_ids(page: &Value) -> impl Iterator<Item = String> + '_ {
    page["data"]["comments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|comment| comment["id"].as_str().unwrap().to_owned())
}

#[test]
#[expect(clippy::too_many_lines)]
fn pages_are_bounded_scoped_and_stable_while_comments_change() {
    let data = setup_ticket();
    call(
        data.path(),
        &[
            "ticket",
            "create",
            "--project",
            "AT",
            "--input",
            "-",
            "--request-key",
            "child",
        ],
        Some(json!({"title":"Child", "parent_ref":"AT-1"})),
    );
    add(data.path(), "AT-2", "child-note", "Child-only note");
    let before = call(data.path(), &["ticket", "get", "AT-1"], None)["data"].clone();
    let mut ids = Vec::new();
    for i in 0..25 {
        let result = add(
            data.path(),
            "AT-1",
            &format!("note-{i}"),
            &format!("search-exclusive-note-{i}"),
        );
        assert_eq!(result["ok"], true);
        ids.push(result["data"]["comment"]["id"].as_str().unwrap().to_owned());
        assert_eq!(call(data.path(), &["ticket", "get", "AT-1"], None)["data"], before);
    }
    let first = call(data.path(), &["ticket", "comment", "list", "AT-1"], None);
    assert_eq!(first["data"]["comments"].as_array().unwrap().len(), 10);
    let mut seen: Vec<String> = comment_ids(&first).collect();
    let cursor = first["data"]["next_cursor"].as_str().unwrap();
    assert_eq!(
        call(
            data.path(),
            &["ticket", "comment", "list", "AT-2", "--cursor", cursor],
            None
        )["error"]["code"],
        "invalid_input"
    );
    assert_eq!(
        call(
            data.path(),
            &["ticket", "comment", "list", "AT-1", "--cursor", "é"],
            None
        )["error"]["code"],
        "invalid_input"
    );
    let oldest = &ids[0];
    let old = call(data.path(), &["ticket", "comment", "get", oldest], None);
    call(
        data.path(),
        &[
            "ticket",
            "comment",
            "update",
            oldest,
            "--input",
            "-",
            "--if-revision",
            old["data"]["revision"].as_str().unwrap(),
            "--request-key",
            "old-edit",
        ],
        Some(json!({"body":"Edited oldest"})),
    );
    add(data.path(), "AT-1", "newer", "New arrival");
    let second = call(
        data.path(),
        &["ticket", "comment", "list", "AT-1", "--cursor", cursor],
        None,
    );
    assert_eq!(second["data"]["comments"].as_array().unwrap().len(), 10);
    seen.extend(comment_ids(&second));
    let third = call(
        data.path(),
        &[
            "ticket",
            "comment",
            "list",
            "AT-1",
            "--cursor",
            second["data"]["next_cursor"].as_str().unwrap(),
        ],
        None,
    );
    assert_eq!(third["data"]["next_cursor"], Value::Null);
    assert_eq!(third["data"]["comments"].as_array().unwrap().len(), 5);
    seen.extend(comment_ids(&third));
    let unique: std::collections::HashSet<_> = seen.iter().collect();
    assert_eq!(unique.len(), 25);
    assert!(ids.iter().all(|id| unique.contains(id)));
    assert_eq!(
        call(
            data.path(),
            &["ticket", "comment", "get", oldest, "--ticket", "AT-2"],
            None
        )["error"]["code"],
        "not_found"
    );
    assert_eq!(
        call(
            data.path(),
            &["ticket", "list", "--project", "AT", "--search", "search-exclusive-note"],
            None
        )["data"]["tickets"],
        json!([])
    );
    assert_eq!(call(data.path(), &["ticket", "get", "AT-1"], None)["data"], before);
}
#[test]
fn tied_creation_timestamps_page_by_stable_id_and_deleted_boundaries_remain_usable() {
    let data = setup_ticket();
    let mut ids = Vec::new();
    for i in 0..23 {
        let key = format!("tie-{i}");
        let result = call_at(
            data.path(),
            &[
                "ticket",
                "comment",
                "add",
                "AT-1",
                "--input",
                "-",
                "--request-key",
                &key,
            ],
            Some(json!({"body":key})),
            "2026-10-01T12:00:00Z",
        );
        ids.push(result["data"]["comment"]["id"].as_str().unwrap().to_owned());
    }
    ids.sort_by(|a, b| b.cmp(a));
    let first = call(data.path(), &["ticket", "comment", "list", "AT-1"], None);
    let first_ids: Vec<_> = comment_ids(&first).collect();
    assert_eq!(first_ids, ids[..10]);
    let boundary = &first["data"]["comments"][9];
    assert_eq!(
        delete(
            data.path(),
            boundary["id"].as_str().unwrap(),
            boundary["revision"].as_str().unwrap(),
            "delete-boundary"
        )["ok"],
        true
    );
    let second = call(
        data.path(),
        &[
            "ticket",
            "comment",
            "list",
            "AT-1",
            "--cursor",
            first["data"]["next_cursor"].as_str().unwrap(),
        ],
        None,
    );
    let second_ids: Vec<_> = comment_ids(&second).collect();
    assert_eq!(second_ids, ids[10..20]);
}
#[test]
#[expect(clippy::too_many_lines)]
fn lifecycle_guards_preserve_readable_comments_and_are_independent() {
    let data = setup_ticket();
    let comment = add(data.path(), "AT-1", "note", "Retained")["data"]["comment"].clone();
    let ticket = call(data.path(), &["ticket", "get", "AT-1"], None);
    let trashed = call(
        data.path(),
        &[
            "ticket",
            "trash",
            "AT-1",
            "--if-revision",
            ticket["data"]["revision"].as_str().unwrap(),
            "--request-key",
            "trash",
        ],
        None,
    );
    assert_eq!(trashed["ok"], true);
    assert_eq!(
        call(data.path(), &["ticket", "comment", "list", "AT-1"], None)["error"]["code"],
        "not_found"
    );
    assert_eq!(
        call(
            data.path(),
            &["ticket", "comment", "list", "AT-1", "--include-trash"],
            None
        )["data"]["comments"][0],
        comment
    );
    assert_eq!(
        call(
            data.path(),
            &[
                "ticket",
                "comment",
                "get",
                comment["id"].as_str().unwrap(),
                "--include-trash"
            ],
            None
        )["data"],
        comment
    );
    assert_eq!(
        add(data.path(), "AT-1", "trashed-note", "No")["error"]["code"],
        "invalid_input"
    );
    let project = call(data.path(), &["project", "get", "AT"], None);
    let archived = call(
        data.path(),
        &[
            "project",
            "archive",
            "AT",
            "--if-revision",
            project["data"]["revision"].as_str().unwrap(),
            "--request-key",
            "archive",
        ],
        None,
    );
    assert_eq!(
        add(data.path(), "AT-1", "archived-and-trashed", "No")["error"]["code"],
        "domain_restriction"
    );
    let restored_project = call(
        data.path(),
        &[
            "project",
            "restore",
            "AT",
            "--if-revision",
            archived["data"]["project"]["revision"].as_str().unwrap(),
            "--request-key",
            "project-restore",
        ],
        None,
    );
    assert_eq!(add(data.path(), "AT-1", "still-trash", "No")["ok"], false);
    call(
        data.path(),
        &["ticket", "restore", "--input", "-", "--request-key", "restore"],
        Some(json!({"tickets":[{"ref":"AT-1", "expected_revision":trashed["data"]["root"]["revision"]}]})),
    );
    let archived = call(
        data.path(),
        &[
            "project",
            "archive",
            "AT",
            "--if-revision",
            restored_project["data"]["project"]["revision"].as_str().unwrap(),
            "--request-key",
            "archive-again",
        ],
        None,
    );
    assert_eq!(
        call(
            data.path(),
            &["ticket", "comment", "get", comment["id"].as_str().unwrap()],
            None
        )["data"],
        comment
    );
    assert_eq!(
        add(data.path(), "AT-1", "archived-note", "No")["error"]["code"],
        "domain_restriction"
    );
    assert_eq!(
        delete(
            data.path(),
            comment["id"].as_str().unwrap(),
            comment["revision"].as_str().unwrap(),
            "archive-delete"
        )["error"]["code"],
        "domain_restriction"
    );
    call(
        data.path(),
        &[
            "project",
            "restore",
            "AT",
            "--if-revision",
            archived["data"]["project"]["revision"].as_str().unwrap(),
            "--request-key",
            "active-again",
        ],
        None,
    );
    assert_eq!(add(data.path(), "AT-1", "restored-note", "Yes")["ok"], true);
    let current = call(data.path(), &["ticket", "get", "AT-1"], None);
    call(
        data.path(),
        &[
            "ticket",
            "update",
            "AT-1",
            "--input",
            "-",
            "--if-revision",
            current["data"]["revision"].as_str().unwrap(),
        ],
        Some(json!({"stage":"canceled"})),
    );
    assert_eq!(add(data.path(), "AT-1", "canceled-note", "Follow-up")["ok"], true);
}
#[test]
fn comment_guards_are_independent_of_ticket_edits_and_other_comments() {
    let data = setup_ticket();
    let a = add(data.path(), "AT-1", "a", "A")["data"]["comment"].clone();
    let b = add(data.path(), "AT-1", "b", "B")["data"]["comment"].clone();
    let before = call(data.path(), &["ticket", "get", "AT-1"], None)["data"].clone();
    let fields = call(
        data.path(),
        &[
            "ticket",
            "update",
            "AT-1",
            "--input",
            "-",
            "--if-revision",
            before["revision"].as_str().unwrap(),
            "--request-key",
            "field-edit",
        ],
        Some(json!({"description":"Changed independently"})),
    );
    assert_eq!(fields["ok"], true);
    let committed = call(data.path(), &["ticket", "get", "AT-1"], None)["data"].clone();
    for (comment, key) in [(&a, "edit-a"), (&b, "edit-b")] {
        let result = call(
            data.path(),
            &[
                "ticket",
                "comment",
                "update",
                comment["id"].as_str().unwrap(),
                "--input",
                "-",
                "--if-revision",
                comment["revision"].as_str().unwrap(),
                "--request-key",
                key,
            ],
            Some(json!({"body":key})),
        );
        assert_eq!(result["ok"], true, "{result}");
        assert_eq!(call(data.path(), &["ticket", "get", "AT-1"], None)["data"], committed);
    }
    let stale = call(
        data.path(),
        &[
            "ticket",
            "comment",
            "update",
            a["id"].as_str().unwrap(),
            "--input",
            "-",
            "--if-revision",
            a["revision"].as_str().unwrap(),
            "--request-key",
            "stale-edit",
        ],
        Some(json!({"body":"Overwrite"})),
    );
    assert_eq!(stale["error"]["code"], "revision_conflict");
    let invalid = call(
        data.path(),
        &[
            "ticket",
            "comment",
            "add",
            "AT-1",
            "--input",
            "-",
            "--request-key",
            "author",
        ],
        Some(json!({"body":"Text", "author":"Account"})),
    );
    assert_eq!(invalid["error"]["code"], "invalid_input");
    assert_eq!(
        add(data.path(), "1", "incomplete", "No")["error"]["code"],
        "invalid_input"
    );
    assert_eq!(add(data.path(), "AT-99", "missing", "No")["error"]["code"], "not_found");
    assert_eq!(
        call(
            data.path(),
            &["ticket", "comment", "list", "AT-1", "--limit", "0"],
            None
        )["error"]["code"],
        "invalid_input"
    );
}
#[test]
fn version_seven_upgrade_preserves_work_references_and_legacy_receipts() {
    let data = TempDir::new().unwrap();
    write_legacy_store(&data, STORAGE_V7);
    let before = call(data.path(), &["task", "get", "AT-1"], None);
    assert_eq!(before["data"]["title"], "Preserved task");
    assert_eq!(before["data"]["revision"], "task-revision");
    assert_eq!(before["data"]["created_at"], "2026-09-20T00:00:00.000Z");
    let replay = call(
        data.path(),
        &[
            "ticket",
            "create",
            "--project",
            "AT",
            "--input",
            "-",
            "--request-key",
            "preserved-ticket",
        ],
        Some(json!({"title":"Preserved task"})),
    );
    assert_eq!(replay["ok"], true, "{replay}");
    assert_eq!(replay["data"]["replayed"], true);
    assert_eq!(replay["data"]["ticket"]["revision"], "task-revision");
    assert_eq!(add(data.path(), "AT-1", "upgrade-note", "New capability")["ok"], true);
    assert_eq!(call(data.path(), &["task", "get", "AT-1"], None), before);
    let next = call(
        data.path(),
        &[
            "ticket",
            "create",
            "--project",
            "AT",
            "--input",
            "-",
            "--request-key",
            "next",
        ],
        Some(json!({"title":"Next"})),
    );
    assert_eq!(next["data"]["ticket"]["ref"], "AT-2");
}
#[test]
fn cli_comment_commits_invalidate_retained_connections_without_ticket_changes() {
    let data = setup_ticket();
    let store = ForgeStore::open(store_path(&data)).unwrap();
    let before = store.get_ticket("AT-1").unwrap();
    let mut monitor = forge_core::DataVersionMonitor::new(store.clone());
    assert_eq!(monitor.poll().unwrap(), forge_core::ChangeState::FreshConnection);
    add(data.path(), "AT-1", "external-note", "External note");
    assert_eq!(monitor.poll().unwrap(), forge_core::ChangeState::Changed);
    assert_eq!(store.get_ticket("AT-1").unwrap(), before);
    assert_eq!(
        store
            .list_comments(forge_core::ListComments {
                ticket_ref: "AT-1".into(),
                include_trash: false,
                cursor: None,
                limit: None
            })
            .unwrap()
            .comments[0]
            .body,
        "External note"
    );
}
#[test]
fn upgraded_legacy_update_list_trash_restore_and_failures_keep_machine_contracts() {
    let data = TempDir::new().unwrap();
    write_legacy_store(&data, STORAGE_V7);
    let updated = call(
        data.path(),
        &[
            "task",
            "update",
            "AT-1",
            "--input",
            "-",
            "--if-revision",
            "task-revision",
            "--request-key",
            "legacy-update",
        ],
        Some(json!({"title":"Legacy update"})),
    );
    assert_eq!(updated["ok"], true);
    assert!(updated["data"].get("task").is_some());
    assert!(updated["data"].get("ticket").is_none());
    assert_eq!(updated["data"]["task"]["direct_subtask_count"], 0);
    let stale = call(
        data.path(),
        &[
            "task",
            "update",
            "AT-1",
            "--input",
            "-",
            "--if-revision",
            "task-revision",
        ],
        Some(json!({"title":"Stale"})),
    );
    assert_eq!(stale["error"]["code"], "revision_conflict");
    assert_eq!(stale["error"]["retryable"], false);
    assert_eq!(stale["error"]["details"]["current"]["direct_subtask_count"], 0);
    let list = call(data.path(), &["task", "list", "--project", "AT", "--limit", "1"], None);
    assert_eq!(list["schema_version"], 1);
    assert_eq!(list["data"]["tasks"][0], updated["data"]["task"]);
    assert!(list["data"].get("tickets").is_none());
    let trash = call(
        data.path(),
        &[
            "task",
            "trash",
            "AT-1",
            "--if-revision",
            updated["data"]["task"]["revision"].as_str().unwrap(),
            "--request-key",
            "legacy-trash",
        ],
        None,
    );
    assert_eq!(trash["ok"], true);
    assert_eq!(trash["data"]["root"]["direct_subtask_count"], 0);
    let hidden = call(data.path(), &["task", "get", "AT-1"], None);
    assert_eq!(hidden["error"]["code"], "task_trashed");
    let trashed = call(data.path(), &["task", "get", "AT-1", "--include-trash"], None);
    let restored = call(
        data.path(),
        &["task", "restore", "--input", "-", "--request-key", "legacy-restore"],
        Some(json!({"tasks":[{"ref":"AT-1", "expected_revision":trashed["data"]["revision"]}]})),
    );
    assert_eq!(restored["ok"], true);
    assert_eq!(restored["data"]["tasks"][0]["ref"], "AT-1");
    assert_eq!(restored["data"]["tasks"][0]["direct_subtask_count"], 0);
    let schema = call(data.path(), &["schema"], None);
    assert_eq!(schema["data"]["commands"]["task.list"]["output"], "TaskPage");
    assert_eq!(schema["data"]["types"]["RestoreTasksInput"]["tasks"], "RestoreTask[]");
    assert_eq!(
        schema["data"]["commands"]["ticket.comment.list"]["output"],
        "CommentPage"
    );
}
#[test]
fn canonical_tickets_and_legacy_tasks_share_work_and_retry_receipts() {
    let data = setup_project();
    let input = json!({"title":"Task is user-authored content"});
    let created = call(
        data.path(),
        &[
            "task",
            "create",
            "--project",
            "AT",
            "--input",
            "-",
            "--request-key",
            "create",
        ],
        Some(input.clone()),
    );
    assert_eq!(created["ok"], true);
    let replay = call(
        data.path(),
        &[
            "ticket",
            "create",
            "--project",
            "AT",
            "--input",
            "-",
            "--request-key",
            "create",
        ],
        Some(input),
    );
    assert_eq!(replay["ok"], true);
    assert_eq!(replay["data"]["replayed"], true);
    assert_eq!(replay["data"]["ticket"]["ref"], created["data"]["task"]["ref"]);
    let ticket = call(data.path(), &["ticket", "get", "AT-1"], None);
    assert_eq!(ticket["data"]["title"], "Task is user-authored content");
    assert_eq!(ticket["data"]["direct_subticket_count"], 0);
    let old = call(data.path(), &["task", "get", "AT-1"], None);
    assert_eq!(old["data"]["direct_subtask_count"], 0);
}
