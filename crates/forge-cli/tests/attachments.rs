mod support;

use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, SystemTime},
};
use support::{forge, store_with_atlas_project, write_legacy_store};
use tempfile::TempDir;

const STORAGE_V14: &str = include_str!("../../forge-core/tests/fixtures/storage-v14.sql");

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

fn setup_ticket() -> TempDir {
    let data = TempDir::new().unwrap();
    create_store_with_ticket(&data);
    data
}

fn create_store_with_ticket(data: &TempDir) {
    store_with_atlas_project(data);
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
        Some(json!({"title": "Work", "description": "Details"})),
    );
    assert_eq!(created["ok"], true, "{created}");
}

#[test]
fn add_list_get_and_ticket_get_store_readonly_copy_by_id() {
    let data = setup_ticket();
    let src_dir = TempDir::new().unwrap();
    let first_src = src_dir.path().join("report.png");
    let first_bytes = b"\x89PNG\r\n\x1a\nfake-png-content";
    fs::write(&first_src, first_bytes).unwrap();

    let added1 = call_at(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "at-1",
            first_src.to_str().unwrap(),
            "--request-key",
            "add-1",
        ],
        None,
        "2026-10-01T10:00:00Z",
    );
    assert_eq!(added1["ok"], true, "{added1}");
    assert_eq!(added1["data"]["changed"], true);
    assert_eq!(added1["data"]["replayed"], false);

    let att1 = &added1["data"]["attachment"];
    let id1 = att1["id"].as_str().unwrap();
    assert_eq!(att1["ticket_ref"], "AT-1");
    assert_eq!(att1["name"], "report.png");
    assert_eq!(att1["original_name"], "report.png");
    assert_eq!(att1["media_type"], "image/png");
    assert_eq!(att1["size_bytes"], first_bytes.len() as u64);
    assert_eq!(att1["created_at"], "2026-10-01T10:00:00.000Z");

    let stored_path = PathBuf::from(att1["stored_path"].as_str().unwrap());
    assert!(
        stored_path.is_absolute(),
        "stored_path must be absolute: {stored_path:?}"
    );
    assert_eq!(stored_path.parent().unwrap(), data.path().join("attachments"));
    assert_eq!(stored_path.file_name().unwrap().to_str().unwrap(), format!("{id1}.png"));
    assert!(!stored_path.file_name().unwrap().to_str().unwrap().contains("report"));
    assert!(
        fs::metadata(&stored_path).unwrap().permissions().readonly(),
        "stored copy must be read-only"
    );

    // Modifying or deleting the source file does not affect Forge's stored copy.
    fs::remove_file(&first_src).unwrap();
    assert_eq!(fs::read(&stored_path).unwrap(), first_bytes);

    // Add a second newer attachment to check newest-first ordering.
    let second_src = src_dir.path().join("notes.md");
    fs::write(&second_src, b"# Findings\n").unwrap();
    let added2 = call_at(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "AT-1",
            second_src.to_str().unwrap(),
            "--request-key",
            "add-2",
        ],
        None,
        "2026-10-01T11:00:00Z",
    );
    assert_eq!(added2["ok"], true, "{added2}");
    let att2 = &added2["data"]["attachment"];
    assert_eq!(att2["media_type"], "text/markdown");

    let listed = call(data.path(), &["ticket", "attachment", "list", "AT-1"], None);
    assert_eq!(listed["ok"], true, "{listed}");
    let items = listed["data"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0], *att2);
    assert_eq!(items[1], *att1);

    let got = call(
        data.path(),
        &["ticket", "attachment", "get", "AT-1", "report.png"],
        None,
    );
    assert_eq!(got["ok"], true, "{got}");
    assert_eq!(got["data"], *att1);

    let missing = call(
        data.path(),
        &["ticket", "attachment", "get", "AT-1", "missing.png"],
        None,
    );
    assert_eq!(missing["ok"], false);
    assert_eq!(missing["error"]["code"], "not_found");

    // `forge ticket get` includes `attachments` matching newest-first order.
    let ticket = call(data.path(), &["ticket", "get", "AT-1"], None);
    assert_eq!(ticket["ok"], true, "{ticket}");
    assert_eq!(ticket["data"]["attachments"], json!([att2, att1]));
}

#[test]
#[expect(clippy::too_many_lines)]
fn name_collisions_ignore_case_and_suffix_before_extension() {
    let data = setup_ticket();
    // Create a second ticket AT-2 to verify uniqueness is scoped per ticket.
    let ticket2 = call(
        data.path(),
        &[
            "ticket",
            "create",
            "--project",
            "AT",
            "--input",
            "-",
            "--request-key",
            "ticket-2",
        ],
        Some(json!({"title": "Second"})),
    );
    assert_eq!(ticket2["ok"], true, "{ticket2}");

    let src_dir = TempDir::new().unwrap();
    let lower = src_dir.path().join("crash.png");
    let upper = src_dir.path().join("CRASH.PNG");
    let no_ext = src_dir.path().join("README");
    fs::write(&lower, b"first").unwrap();
    fs::write(&no_ext, b"doc").unwrap();

    let first = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "AT-1",
            lower.to_str().unwrap(),
            "--request-key",
            "c1",
        ],
        None,
    );
    assert_eq!(first["data"]["attachment"]["name"], "crash.png");
    assert_eq!(first["data"]["attachment"]["original_name"], "crash.png");

    // Second add with different case on a case-sensitive or case-insensitive FS:
    // put CRASH.PNG in a separate subdir so macOS case-insensitive FS keeps its exact spelling.
    let sub_dir = TempDir::new().unwrap();
    let upper_separate = sub_dir.path().join("CRASH.PNG");
    fs::write(&upper_separate, b"second").unwrap();
    let _ = upper;

    let second = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "AT-1",
            upper_separate.to_str().unwrap(),
            "--request-key",
            "c2",
        ],
        None,
    );
    assert_eq!(second["ok"], true, "{second}");
    assert_eq!(second["data"]["attachment"]["name"], "CRASH (2).PNG");
    assert_eq!(second["data"]["attachment"]["original_name"], "CRASH.PNG");

    let third = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "AT-1",
            lower.to_str().unwrap(),
            "--request-key",
            "c3",
        ],
        None,
    );
    assert_eq!(third["ok"], true, "{third}");
    assert_eq!(third["data"]["attachment"]["name"], "crash (3).png");
    assert_eq!(third["data"]["attachment"]["original_name"], "crash.png");

    // Extensionless file gets suffix at the end.
    let doc1 = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "AT-1",
            no_ext.to_str().unwrap(),
            "--request-key",
            "d1",
        ],
        None,
    );
    let doc2 = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "AT-1",
            no_ext.to_str().unwrap(),
            "--request-key",
            "d2",
        ],
        None,
    );
    assert_eq!(doc1["data"]["attachment"]["name"], "README");
    assert_eq!(doc2["data"]["attachment"]["name"], "README (2)");

    // Another ticket can still use `crash.png` without suffix.
    let other_ticket = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "AT-2",
            lower.to_str().unwrap(),
            "--request-key",
            "other-ticket",
        ],
        None,
    );
    assert_eq!(other_ticket["data"]["attachment"]["name"], "crash.png");

    // `get` resolves case-insensitively.
    let fetched = call(data.path(), &["ticket", "attachment", "get", "AT-1", "CRASH.PNG"], None);
    assert_eq!(fetched["ok"], true, "{fetched}");
    assert_eq!(fetched["data"]["id"], first["data"]["attachment"]["id"]);
}

#[test]
fn request_key_replay_does_not_copy_again_and_db_failure_cleans_up_copy() {
    let data = setup_ticket();
    let src_dir = TempDir::new().unwrap();
    let shot = src_dir.path().join("shot.png");
    fs::write(&shot, b"pixels").unwrap();

    let added = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "AT-1",
            shot.to_str().unwrap(),
            "--request-key",
            "replay-key",
        ],
        None,
    );
    assert_eq!(added["ok"], true, "{added}");

    // Remove the source file so any re-copy attempt would fail.
    fs::remove_file(&shot).unwrap();

    let replayed = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "AT-1",
            shot.to_str().unwrap(),
            "--request-key",
            "replay-key",
        ],
        None,
    );
    assert_eq!(replayed["ok"], true, "{replayed}");
    assert_eq!(replayed["data"]["replayed"], true);
    assert_eq!(replayed["data"]["attachment"], added["data"]["attachment"]);

    // Only one file exists in attachments/.
    let files: Vec<_> = fs::read_dir(data.path().join("attachments"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(files.len(), 1);

    // Reusing the same request key with a different path conflicts.
    let other = src_dir.path().join("other.png");
    fs::write(&other, b"other").unwrap();
    let conflict = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "AT-1",
            other.to_str().unwrap(),
            "--request-key",
            "replay-key",
        ],
        None,
    );
    assert_eq!(conflict["ok"], false);
    assert_eq!(conflict["error"]["code"], "request_conflict");

    // Force DB recording failure after copy via FORGE_TEST_SQLITE_MAX_PAGE_COUNT=1
    // with a large request key so SQLite must allocate a new page and fails.
    let huge_key = format!("fail-db-{}", "x".repeat(16 * 1024));
    let output = forge(data.path())
        .env("FORGE_TEST_SQLITE_MAX_PAGE_COUNT", "1")
        .args([
            "ticket",
            "attachment",
            "add",
            "AT-1",
            other.to_str().unwrap(),
            "--request-key",
            &huge_key,
        ])
        .output()
        .unwrap();
    let failed: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(failed["ok"], false, "{failed}");
    assert_eq!(failed["error"]["code"], "storage");

    // No orphan copy was left behind in attachments/.
    let files_after: Vec<_> = fs::read_dir(data.path().join("attachments"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(files_after.len(), 1);
}

#[test]
#[expect(clippy::too_many_lines)]
fn size_limit_folder_refusal_and_symlinks_are_enforced() {
    let data = setup_ticket();
    let src_dir = TempDir::new().unwrap();

    // Folders are refused with a message saying to zip them.
    let folder = src_dir.path().join("logs-folder");
    fs::create_dir(&folder).unwrap();
    let folder_res = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "AT-1",
            folder.to_str().unwrap(),
            "--request-key",
            "folder",
        ],
        None,
    );
    assert_eq!(folder_res["ok"], false, "{folder_res}");
    assert_eq!(folder_res["error"]["code"], "invalid_input");
    assert!(
        folder_res["error"]["message"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("zip"),
        "folder refusal should tell operator to zip it: {folder_res}"
    );

    // Symlink to a regular file attaches the file it points to.
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let target = src_dir.path().join("real.txt");
        fs::write(&target, b"linked payload").unwrap();
        let link = src_dir.path().join("alias.txt");
        symlink(&target, &link).unwrap();

        let linked = call(
            data.path(),
            &[
                "ticket",
                "attachment",
                "add",
                "AT-1",
                link.to_str().unwrap(),
                "--request-key",
                "symlink-file",
            ],
            None,
        );
        assert_eq!(linked["ok"], true, "{linked}");
        assert_eq!(linked["data"]["attachment"]["name"], "alias.txt");
        assert_eq!(linked["data"]["attachment"]["media_type"], "text/plain");
        let stored = PathBuf::from(linked["data"]["attachment"]["stored_path"].as_str().unwrap());
        assert!(!fs::symlink_metadata(&stored).unwrap().file_type().is_symlink());
        fs::remove_file(&target).unwrap();
        assert_eq!(fs::read(&stored).unwrap(), b"linked payload");

        // Symlink to a folder is also refused with the zip message.
        let dir_link = src_dir.path().join("dir-link");
        symlink(&folder, &dir_link).unwrap();
        let dir_link_res = call(
            data.path(),
            &[
                "ticket",
                "attachment",
                "add",
                "AT-1",
                dir_link.to_str().unwrap(),
                "--request-key",
                "symlink-dir",
            ],
            None,
        );
        assert_eq!(dir_link_res["ok"], false);
        assert_eq!(dir_link_res["error"]["code"], "invalid_input");
        assert!(
            dir_link_res["error"]["message"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("zip")
        );
    }

    // File over 100 MiB is refused.
    let limit = forge_core::MAX_ATTACHMENT_BYTES;
    let over = src_dir.path().join("too-big.bin");
    fs::File::create(&over).unwrap().set_len(limit + 1).unwrap();
    let over_res = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "AT-1",
            over.to_str().unwrap(),
            "--request-key",
            "over-limit",
        ],
        None,
    );
    assert_eq!(over_res["ok"], false, "{over_res}");
    assert_eq!(over_res["error"]["code"], "invalid_input");
    assert!(
        over_res["error"]["message"].as_str().unwrap().contains("100 MiB"),
        "size limit error should state limit: {over_res}"
    );

    // File exactly at 100 MiB is accepted.
    let exact = src_dir.path().join("exact.bin");
    fs::File::create(&exact).unwrap().set_len(limit).unwrap();
    let exact_res = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "AT-1",
            exact.to_str().unwrap(),
            "--request-key",
            "exact-limit",
        ],
        None,
    );
    assert_eq!(exact_res["ok"], true, "{exact_res}");
    assert_eq!(exact_res["data"]["attachment"]["size_bytes"], limit);
    assert_eq!(
        exact_res["data"]["attachment"]["media_type"],
        "application/octet-stream"
    );
    let stored_exact = PathBuf::from(exact_res["data"]["attachment"]["stored_path"].as_str().unwrap());
    assert_eq!(fs::metadata(&stored_exact).unwrap().len(), limit);
}

#[test]
#[expect(clippy::too_many_lines)]
fn archived_project_and_trash_restrict_writes_while_preserving_reads() {
    let data = setup_ticket();
    let src_dir = TempDir::new().unwrap();
    let file = src_dir.path().join("evidence.log");
    fs::write(&file, b"stack trace").unwrap();

    let added = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "AT-1",
            file.to_str().unwrap(),
            "--request-key",
            "ev-1",
        ],
        None,
    );
    assert_eq!(added["ok"], true, "{added}");
    let attachment = added["data"]["attachment"].clone();

    // Trash AT-1.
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
            "trash-1",
        ],
        None,
    );
    assert_eq!(trashed["ok"], true, "{trashed}");

    // Without --include-trash, list and get fail with not_found.
    assert_eq!(
        call(data.path(), &["ticket", "attachment", "list", "AT-1"], None)["error"]["code"],
        "not_found"
    );
    assert_eq!(
        call(
            data.path(),
            &["ticket", "attachment", "get", "AT-1", "evidence.log"],
            None
        )["error"]["code"],
        "not_found"
    );

    // With --include-trash, list, get, and ticket get return the attachment.
    let trashed_list = call(
        data.path(),
        &["ticket", "attachment", "list", "AT-1", "--include-trash"],
        None,
    );
    assert_eq!(trashed_list["ok"], true, "{trashed_list}");
    assert_eq!(trashed_list["data"], json!([attachment]));

    let trashed_get = call(
        data.path(),
        &["ticket", "attachment", "get", "AT-1", "evidence.log", "--include-trash"],
        None,
    );
    assert_eq!(trashed_get["ok"], true, "{trashed_get}");
    assert_eq!(trashed_get["data"], attachment);

    let trashed_ticket = call(data.path(), &["ticket", "get", "AT-1", "--include-trash"], None);
    assert_eq!(trashed_ticket["ok"], true, "{trashed_ticket}");
    assert_eq!(trashed_ticket["data"]["attachments"], json!([attachment]));

    // Adding to a trashed ticket is refused with the exact message.
    let trashed_add = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "AT-1",
            file.to_str().unwrap(),
            "--request-key",
            "trashed-add",
        ],
        None,
    );
    assert_eq!(trashed_add["ok"], false, "{trashed_add}");
    assert_eq!(trashed_add["error"]["code"], "invalid_input");
    assert_eq!(
        trashed_add["error"]["message"],
        "Attachments on a ticket in Trash are read-only."
    );

    // Restore AT-1; attachments remain intact.
    let restored_ticket = call(
        data.path(),
        &["ticket", "restore", "--input", "-", "--request-key", "restore-1"],
        Some(json!({
            "tickets": [{
                "ref": "AT-1",
                "expected_revision": trashed["data"]["root"]["revision"]
            }]
        })),
    );
    assert_eq!(restored_ticket["ok"], true, "{restored_ticket}");

    // Archive project AT.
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
            "archive-1",
        ],
        None,
    );
    assert_eq!(archived["ok"], true, "{archived}");

    // Reads still succeed on archived projects.
    assert_eq!(
        call(data.path(), &["ticket", "attachment", "list", "AT-1"], None)["data"],
        json!([attachment])
    );
    assert_eq!(
        call(
            data.path(),
            &["ticket", "attachment", "get", "AT-1", "evidence.log"],
            None
        )["data"],
        attachment
    );

    // Adding to an archived project is refused via domain_restriction.
    let archived_add = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "AT-1",
            file.to_str().unwrap(),
            "--request-key",
            "archived-add",
        ],
        None,
    );
    assert_eq!(archived_add["ok"], false, "{archived_add}");
    assert_eq!(archived_add["error"]["code"], "domain_restriction");

    // Restore project -> add succeeds again.
    let restored_project = call(
        data.path(),
        &[
            "project",
            "restore",
            "AT",
            "--if-revision",
            archived["data"]["project"]["revision"].as_str().unwrap(),
            "--request-key",
            "restore-project",
        ],
        None,
    );
    assert_eq!(restored_project["ok"], true, "{restored_project}");

    let after_restore = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "AT-1",
            file.to_str().unwrap(),
            "--request-key",
            "after-restore",
        ],
        None,
    );
    assert_eq!(after_restore["ok"], true, "{after_restore}");
    assert_eq!(after_restore["data"]["attachment"]["name"], "evidence (2).log");
}

#[test]
fn schema_task_alias_and_v14_cli_upgrade_work() {
    let data = TempDir::new().unwrap();
    write_legacy_store(&data, STORAGE_V14);

    // Schema lists attachment commands and types under both ticket and task aliases.
    let schema = call(data.path(), &["schema"], None);
    assert_eq!(schema["ok"], true, "{schema}");
    assert_eq!(
        schema["data"]["commands"]["ticket.attachment.add"]["output"],
        "AttachmentMutation"
    );
    assert_eq!(
        schema["data"]["commands"]["ticket.attachment.list"]["output"],
        "Attachment[]"
    );
    assert_eq!(
        schema["data"]["commands"]["ticket.attachment.get"]["output"],
        "Attachment"
    );
    assert_eq!(
        schema["data"]["commands"]["ticket.attachment.remove"]["output"],
        "AttachmentMutation"
    );
    assert_eq!(
        schema["data"]["commands"]["task.attachment.add"]["output"],
        "AttachmentMutation"
    );
    assert_eq!(
        schema["data"]["commands"]["task.attachment.list"]["output"],
        "Attachment[]"
    );
    assert_eq!(
        schema["data"]["commands"]["task.attachment.get"]["output"],
        "Attachment"
    );
    assert_eq!(
        schema["data"]["commands"]["task.attachment.remove"]["output"],
        "AttachmentMutation"
    );
    assert_eq!(schema["data"]["types"]["TicketDetails"]["attachments"], "Attachment[]");
    assert_eq!(schema["data"]["types"]["Attachment"]["stored_path"], "string");

    // `forge task attachment` alias works on the upgraded v14 store.
    let src_dir = TempDir::new().unwrap();
    let file = src_dir.path().join("alias.json");
    fs::write(&file, b"{\"ok\":true}").unwrap();

    let added = call(
        data.path(),
        &[
            "task",
            "attachment",
            "add",
            "AT-1",
            file.to_str().unwrap(),
            "--request-key",
            "alias-add",
        ],
        None,
    );
    assert_eq!(added["ok"], true, "{added}");
    assert_eq!(added["data"]["attachment"]["ticket_ref"], "AT-1");
    assert_eq!(added["data"]["attachment"]["media_type"], "application/json");

    let listed = call(data.path(), &["task", "attachment", "list", "AT-1"], None);
    assert_eq!(listed["ok"], true, "{listed}");
    assert_eq!(listed["data"][0], added["data"]["attachment"]);

    let got = call(data.path(), &["task", "attachment", "get", "AT-1", "alias.json"], None);
    assert_eq!(got["ok"], true, "{got}");
    assert_eq!(got["data"], added["data"]["attachment"]);

    let task = call(data.path(), &["task", "get", "AT-1"], None);
    assert_eq!(task["ok"], true, "{task}");
    assert_eq!(task["data"]["attachments"][0], added["data"]["attachment"]);

    let removed = call(
        data.path(),
        &[
            "task",
            "attachment",
            "remove",
            "AT-1",
            "alias.json",
            "--confirm",
            "--request-key",
            "alias-remove",
        ],
        None,
    );
    assert_eq!(removed["ok"], true, "{removed}");
    assert_eq!(removed["data"]["attachment"]["id"], added["data"]["attachment"]["id"]);
    assert!(!PathBuf::from(added["data"]["attachment"]["stored_path"].as_str().unwrap()).exists());
}

#[test]
fn remove_requires_confirm_deletes_record_and_file_and_supports_replay_and_name_reuse() {
    let data = setup_ticket();
    let src_dir = TempDir::new().unwrap();
    let file = src_dir.path().join("Crash.png");
    fs::write(&file, b"first-copy").unwrap();

    let added = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "AT-1",
            file.to_str().unwrap(),
            "--request-key",
            "add-crash",
        ],
        None,
    );
    assert_eq!(added["ok"], true, "{added}");
    let stored_path = PathBuf::from(added["data"]["attachment"]["stored_path"].as_str().unwrap());
    assert!(stored_path.exists());

    // Without --confirm, removal is refused and both record and file remain.
    let without_confirm = forge(data.path())
        .args([
            "ticket",
            "attachment",
            "remove",
            "AT-1",
            "Crash.png",
            "--request-key",
            "rm-no-confirm",
        ])
        .output()
        .unwrap();
    assert_eq!(without_confirm.status.code(), Some(2));
    let refused: Value = serde_json::from_slice(&without_confirm.stdout).unwrap();
    assert_eq!(refused["ok"], false);
    assert_eq!(refused["error"]["code"], "invalid_input");
    assert!(stored_path.exists());

    // With --confirm (and case-insensitive name match), record and file are deleted.
    let removed = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "remove",
            "AT-1",
            "crash.png",
            "--confirm",
            "--request-key",
            "rm-crash",
        ],
        None,
    );
    assert_eq!(removed["ok"], true, "{removed}");
    assert_eq!(removed["data"]["changed"], true);
    assert_eq!(removed["data"]["replayed"], false);
    assert_eq!(removed["data"]["attachment"]["name"], "Crash.png");
    assert_eq!(removed["data"]["attachment"]["id"], added["data"]["attachment"]["id"]);
    assert!(!stored_path.exists(), "stored file should be deleted immediately");

    // Listing and getting no longer return the removed attachment.
    let listed = call(data.path(), &["ticket", "attachment", "list", "AT-1"], None);
    assert_eq!(listed["ok"], true, "{listed}");
    assert_eq!(listed["data"].as_array().unwrap().len(), 0);

    let got = call(data.path(), &["ticket", "attachment", "get", "AT-1", "Crash.png"], None);
    assert_eq!(got["ok"], false);
    assert_eq!(got["error"]["code"], "not_found");

    // Repeated request key replays the original outcome cleanly.
    let replayed = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "remove",
            "AT-1",
            "crash.png",
            "--confirm",
            "--request-key",
            "rm-crash",
        ],
        None,
    );
    assert_eq!(replayed["ok"], true, "{replayed}");
    assert_eq!(replayed["data"]["changed"], true);
    assert_eq!(replayed["data"]["replayed"], true);
    assert_eq!(replayed["data"]["attachment"], removed["data"]["attachment"]);

    // After removal, adding a new file with the same name uses that exact name with no suffix.
    fs::write(&file, b"second-copy").unwrap();
    let readded = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "AT-1",
            file.to_str().unwrap(),
            "--request-key",
            "readd-crash",
        ],
        None,
    );
    assert_eq!(readded["ok"], true, "{readded}");
    assert_eq!(readded["data"]["attachment"]["name"], "Crash.png");
    assert_ne!(readded["data"]["attachment"]["id"], added["data"]["attachment"]["id"]);
    let new_stored = PathBuf::from(readded["data"]["attachment"]["stored_path"].as_str().unwrap());
    assert_eq!(fs::read(&new_stored).unwrap(), b"second-copy");
}

#[test]
fn remove_succeeds_when_stored_file_is_already_missing() {
    let data = setup_ticket();
    let src_dir = TempDir::new().unwrap();
    let file = src_dir.path().join("damaged.log");
    fs::write(&file, b"will disappear").unwrap();

    let added = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "AT-1",
            file.to_str().unwrap(),
            "--request-key",
            "add-damaged",
        ],
        None,
    );
    assert_eq!(added["ok"], true, "{added}");
    let stored_path = PathBuf::from(added["data"]["attachment"]["stored_path"].as_str().unwrap());
    assert!(stored_path.exists());

    // Simulate a missing stored file on disk before removing the attachment.
    fs::remove_file(&stored_path).unwrap();
    assert!(!stored_path.exists());

    let removed = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "remove",
            "AT-1",
            "damaged.log",
            "--confirm",
            "--request-key",
            "rm-damaged",
        ],
        None,
    );
    assert_eq!(removed["ok"], true, "{removed}");
    assert_eq!(removed["data"]["changed"], true);
    assert_eq!(removed["data"]["attachment"]["name"], "damaged.log");

    let listed = call(data.path(), &["ticket", "attachment", "list", "AT-1"], None);
    assert_eq!(listed["ok"], true, "{listed}");
    assert_eq!(listed["data"].as_array().unwrap().len(), 0);
}

#[test]
fn remove_is_refused_for_trashed_tickets_and_archived_projects() {
    let data = setup_ticket();
    let src_dir = TempDir::new().unwrap();
    let file = src_dir.path().join("evidence.txt");
    fs::write(&file, b"kept").unwrap();

    let added = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "AT-1",
            file.to_str().unwrap(),
            "--request-key",
            "add-ev",
        ],
        None,
    );
    assert_eq!(added["ok"], true, "{added}");
    let stored_path = PathBuf::from(added["data"]["attachment"]["stored_path"].as_str().unwrap());

    // Trash AT-1.
    let ticket = call(data.path(), &["ticket", "get", "AT-1"], None);
    let ticket_rev = ticket["data"]["revision"].as_str().unwrap().to_owned();
    let trashed = call(
        data.path(),
        &[
            "ticket",
            "trash",
            "AT-1",
            "--if-revision",
            &ticket_rev,
            "--request-key",
            "trash-at-1",
        ],
        None,
    );
    assert_eq!(trashed["ok"], true, "{trashed}");

    let rm_trashed = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "remove",
            "AT-1",
            "evidence.txt",
            "--confirm",
            "--request-key",
            "rm-trashed",
        ],
        None,
    );
    assert_eq!(rm_trashed["ok"], false);
    assert_eq!(rm_trashed["error"]["code"], "invalid_input");
    assert!(
        rm_trashed["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Attachments on a ticket in Trash are read-only."),
        "{rm_trashed}"
    );
    assert!(stored_path.exists());

    // Restore AT-1, then archive project AT.
    let trashed_ticket = call(data.path(), &["ticket", "get", "AT-1", "--include-trash"], None);
    let trashed_rev = trashed_ticket["data"]["revision"].as_str().unwrap().to_owned();
    let restored = call(
        data.path(),
        &["ticket", "restore", "--input", "-", "--request-key", "restore-at-1"],
        Some(json!({ "tickets": [{ "ref": "AT-1", "expected_revision": trashed_rev }] })),
    );
    assert_eq!(restored["ok"], true, "{restored}");

    let project = call(data.path(), &["project", "get", "AT"], None);
    let project_rev = project["data"]["revision"].as_str().unwrap().to_owned();
    let archived = call(
        data.path(),
        &[
            "project",
            "archive",
            "AT",
            "--if-revision",
            &project_rev,
            "--request-key",
            "archive-at",
        ],
        None,
    );
    assert_eq!(archived["ok"], true, "{archived}");

    let rm_archived = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "remove",
            "AT-1",
            "evidence.txt",
            "--confirm",
            "--request-key",
            "rm-archived",
        ],
        None,
    );
    assert_eq!(rm_archived["ok"], false);
    assert_eq!(rm_archived["error"]["code"], "domain_restriction");
    assert!(stored_path.exists());
}

fn backdate(path: &Path, age: Duration) {
    let target = SystemTime::now() - age;
    // macOS moves the creation time back along with an earlier modification time.
    File::open(path).unwrap().set_modified(target).unwrap();
}

#[test]
fn add_cleans_up_unrecorded_files_older_than_24_hours_while_keeping_younger_and_recorded() {
    let data = setup_ticket();
    let src_dir = TempDir::new().unwrap();
    let recorded_src = src_dir.path().join("recorded.txt");
    fs::write(&recorded_src, b"keep me").unwrap();

    // First add creates the attachments directory and a recorded attachment.
    let first = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "AT-1",
            recorded_src.to_str().unwrap(),
            "--request-key",
            "add-recorded",
        ],
        None,
    );
    assert_eq!(first["ok"], true, "{first}");
    let recorded_stored = PathBuf::from(first["data"]["attachment"]["stored_path"].as_str().unwrap());
    let attachments_dir = data.path().join("attachments");

    // Only files newer than the database are cleaned up.
    backdate(&data.path().join("forge.sqlite3"), Duration::from_secs(48 * 60 * 60));

    // Backdate the recorded attachment to 25 hours ago: it must NEVER be deleted.
    backdate(&recorded_stored, Duration::from_secs(25 * 60 * 60));

    // An add that stopped before recording its file, 25 hours ago, and an old temp file.
    let interrupted = forge(data.path())
        .env("FORGE_TEST_FAULT_POINT", "mutation-before-effects")
        .env("FORGE_TEST_FAULT_ACTION", "abort")
        .args(["ticket", "attachment", "add", "AT-1"])
        .arg(&recorded_src)
        .args(["--request-key", "add-interrupted"])
        .output()
        .unwrap();
    assert!(!interrupted.status.success());
    let old_orphan = fs::read_dir(&attachments_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| *path != recorded_stored)
        .expect("the interrupted add left its file");
    backdate(&old_orphan, Duration::from_secs(25 * 60 * 60));

    let old_temp = attachments_dir.join(".tmp-00000000-0000-0000-0000-000000000002");
    fs::write(&old_temp, b"stale temp").unwrap();
    backdate(&old_temp, Duration::from_secs(25 * 60 * 60));

    // Create younger unrecorded files (23 hours old and 1 hour old): both must be kept.
    let young_orphan = attachments_dir.join("00000000-0000-0000-0000-000000000003");
    fs::write(&young_orphan, b"recent orphan").unwrap();
    backdate(&young_orphan, Duration::from_secs(23 * 60 * 60));

    let young_temp = attachments_dir.join(".tmp-00000000-0000-0000-0000-000000000004");
    fs::write(&young_temp, b"in-flight temp").unwrap();
    backdate(&young_temp, Duration::from_secs(60 * 60));

    // Also place an unexpected subdirectory inside attachments/ to verify cleanup never fails the add.
    let unexpected_dir = attachments_dir.join("unexpected-subdir");
    fs::create_dir(&unexpected_dir).unwrap();

    // Perform another successful add to trigger best-effort cleanup.
    let trigger_src = src_dir.path().join("trigger.txt");
    fs::write(&trigger_src, b"new attachment").unwrap();
    let second = call(
        data.path(),
        &[
            "ticket",
            "attachment",
            "add",
            "AT-1",
            trigger_src.to_str().unwrap(),
            "--request-key",
            "add-trigger",
        ],
        None,
    );
    assert_eq!(second["ok"], true, "{second}");
    let trigger_stored = PathBuf::from(second["data"]["attachment"]["stored_path"].as_str().unwrap());

    assert!(!old_orphan.exists(), "unrecorded file > 24h old should be removed");
    assert!(!old_temp.exists(), "leftover temp file > 24h old should be removed");
    assert!(young_orphan.exists(), "unrecorded file <= 24h old must be kept");
    assert!(young_temp.exists(), "temp file <= 24h old must be kept");
    assert!(recorded_stored.exists(), "recorded attachment > 24h old must be kept");
    assert!(trigger_stored.exists(), "newly added attachment must exist");
    assert!(
        unexpected_dir.exists(),
        "non-file entries should be ignored without failing add"
    );
}

fn add_file(data: &Path, source: &Path, key: &str) -> PathBuf {
    let added = call(
        data,
        &[
            "ticket",
            "attachment",
            "add",
            "AT-1",
            source.to_str().unwrap(),
            "--request-key",
            key,
        ],
        None,
    );
    assert_eq!(added["ok"], true, "{added}");
    PathBuf::from(added["data"]["attachment"]["stored_path"].as_str().unwrap())
}

#[test]
fn replacing_the_database_keeps_older_stored_files_until_the_original_returns() {
    let data = setup_ticket();
    let database = data.path().join("forge.sqlite3");
    let set_aside = data.path().join("set-aside.sqlite3");
    let older_copy = fs::read(&database).unwrap();
    let source = data.path().join("report.txt");
    fs::write(&source, b"report").unwrap();
    let stored = add_file(data.path(), &source, "add-original");
    backdate(&stored, Duration::from_secs(25 * 60 * 60));

    // A new database that Forge creates.
    fs::rename(&database, &set_aside).unwrap();
    create_store_with_ticket(&data);
    add_file(data.path(), &source, "add-to-new");
    assert!(stored.exists(), "a new database must not delete older stored files");

    // An older copy of the original, from before the attachment was added.
    fs::remove_file(&database).unwrap();
    fs::write(&database, older_copy).unwrap();
    add_file(data.path(), &source, "add-to-older-copy");
    assert!(stored.exists(), "an older database must not delete older stored files");

    fs::remove_file(&database).unwrap();
    fs::rename(&set_aside, &database).unwrap();
    let restored = call(
        data.path(),
        &["ticket", "attachment", "get", "AT-1", "report.txt"],
        None,
    );
    assert_eq!(restored["ok"], true, "{restored}");
    let restored_path = restored["data"]["stored_path"].as_str().unwrap();
    assert_eq!(fs::read(restored_path).unwrap(), b"report");
}

#[test]
fn an_older_copy_of_the_database_put_back_in_any_way_keeps_stored_files_added_since() {
    let put_back: [(&str, &[&str]); 4] = [
        ("moved into place", &["mv", "-f"]),
        ("copied over the existing file", &["cp"]),
        ("copied keeping its times", &["cp", "-p"]),
        ("cloned as Finder does", &["cp", "-c", "-p"]),
    ];
    for (way, command) in put_back {
        if command.contains(&"-c") && !cfg!(target_os = "macos") {
            continue;
        }
        let data = setup_ticket();
        let database = data.path().join("forge.sqlite3");
        let older_copy = data.path().join("older-copy.sqlite3");
        fs::copy(&database, &older_copy).unwrap();
        let source = data.path().join("report.txt");
        fs::write(&source, b"report").unwrap();
        let stored = add_file(data.path(), &source, "add-original");
        for (path, hours) in [(&database, 48), (&older_copy, 48), (&stored, 25)] {
            backdate(path, Duration::from_secs(hours * 60 * 60));
        }

        if command.contains(&"-p") {
            fs::remove_file(&database).unwrap();
        }
        let status = std::process::Command::new(command[0])
            .args(&command[1..])
            .args([&older_copy, &database])
            .status()
            .unwrap();
        assert!(status.success(), "{way}");
        // Every later add cleans up again.
        add_file(data.path(), &source, "add-after");
        add_file(data.path(), &source, "add-later");
        assert!(stored.exists(), "an older copy {way} cost a stored file");
    }
}
