use forge_core::{AddAttachment, CreateProject, CreateTicket, ForgeStore, ListComments, RemoveAttachment};
use rusqlite::Connection;
use std::{
    fs::{self, File},
    path::PathBuf,
    time::{Duration, SystemTime},
};

const STORAGE_V14: &str = include_str!("fixtures/storage-v14.sql");

#[test]
fn version_14_store_upgrades_to_the_current_version_and_preserves_existing_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("forge.sqlite3");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(STORAGE_V14).unwrap();
    drop(db);

    let store = ForgeStore::open(&path).unwrap();

    // Schema version upgraded and attachments table exists.
    let db = Connection::open(&path).unwrap();
    let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0)).unwrap();
    assert_eq!(version, 21);
    let table_count: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM sqlite_schema WHERE type = 'table' AND name = 'attachments'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(table_count, 1);
    let receipt_count: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM receipts WHERE request_key = 'preserved-project'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(receipt_count, 1);
    drop(db);

    // Existing project, ticket, and comment are preserved.
    let project = store.get_project("AT").unwrap();
    assert_eq!(project.name, "Atlas");
    let ticket = store.get_ticket("AT-1").unwrap();
    assert_eq!(ticket.ticket.title, "Preserved ticket");
    assert_eq!(ticket.description.as_deref(), Some("Ticket description"));
    let comments = store
        .list_comments(ListComments {
            ticket_ref: "AT-1".into(),
            include_trash: false,
            cursor: None,
            limit: None,
        })
        .unwrap();
    assert_eq!(comments.comments.len(), 1);
    assert_eq!(comments.comments[0].body, "Preserved comment");

    // Core TicketDetails remains unchanged (no `attachments` field) so briefings are untouched.
    let details_json = serde_json::to_value(&ticket).unwrap();
    assert!(details_json.get("attachments").is_none());
}

#[test]
#[expect(clippy::too_many_lines)]
fn stored_files_use_id_plus_sanitized_extension_never_display_name() {
    let dir = tempfile::tempdir().unwrap();
    let store = ForgeStore::initialize(dir.path().join("forge.sqlite3")).unwrap();
    store
        .create_project(CreateProject {
            request_key: "proj-1".into(),
            prefix: "AT".into(),
            name: "Atlas".into(),
        })
        .unwrap();
    store
        .create_ticket(CreateTicket {
            request_key: "tkt-1".into(),
            project_prefix: "AT".into(),
            title: "Media".into(),
            description: None,
            stage: None,
            parent_ref: None,
            label_ids: None,
        })
        .unwrap();

    let src_dir = tempfile::tempdir().unwrap();

    // SVG with uppercase extension -> `<id>.svg`
    let svg_src = src_dir.path().join("secret-diagram.SVG");
    fs::write(&svg_src, b"<svg xmlns='http://www.w3.org/2000/svg'/>").unwrap();
    let svg = store
        .add_attachment(AddAttachment {
            request_key: "add-svg".into(),
            ticket_ref: "AT-1".into(),
            source_path: svg_src.to_string_lossy().into_owned(),
        })
        .unwrap()
        .attachment;
    let svg_path = PathBuf::from(&svg.stored_path);
    assert_eq!(
        svg_path.file_name().unwrap().to_str().unwrap(),
        format!("{}.svg", svg.id)
    );
    assert!(!svg.stored_path.contains("secret-diagram"));
    assert!(svg_path.exists());

    // Extensionless file -> `<id>`
    let no_ext_src = src_dir.path().join("README");
    fs::write(&no_ext_src, b"hello").unwrap();
    let no_ext = store
        .add_attachment(AddAttachment {
            request_key: "add-no-ext".into(),
            ticket_ref: "AT-1".into(),
            source_path: no_ext_src.to_string_lossy().into_owned(),
        })
        .unwrap()
        .attachment;
    let no_ext_path = PathBuf::from(&no_ext.stored_path);
    assert_eq!(no_ext_path.file_name().unwrap().to_str().unwrap(), no_ext.id);
    assert!(no_ext_path.exists());

    // Invalid (non-alphanumeric or >16 chars) extensions fall back to bare `<id>`
    let bad_ext_src = src_dir.path().join("file.a-b");
    fs::write(&bad_ext_src, b"bad").unwrap();
    let bad_ext = store
        .add_attachment(AddAttachment {
            request_key: "add-bad-ext".into(),
            ticket_ref: "AT-1".into(),
            source_path: bad_ext_src.to_string_lossy().into_owned(),
        })
        .unwrap()
        .attachment;
    assert_eq!(
        PathBuf::from(&bad_ext.stored_path)
            .file_name()
            .unwrap()
            .to_str()
            .unwrap(),
        bad_ext.id
    );

    let long_ext_src = src_dir.path().join("file.abcdefghijklmnopq");
    fs::write(&long_ext_src, b"long").unwrap();
    let long_ext = store
        .add_attachment(AddAttachment {
            request_key: "add-long-ext".into(),
            ticket_ref: "AT-1".into(),
            source_path: long_ext_src.to_string_lossy().into_owned(),
        })
        .unwrap()
        .attachment;
    assert_eq!(
        PathBuf::from(&long_ext.stored_path)
            .file_name()
            .unwrap()
            .to_str()
            .unwrap(),
        long_ext.id
    );

    // Backdate recorded `<id>.svg` > 24h and add a stale `<uuid>.png` orphan > 24h;
    // adding another attachment must preserve `<id>.svg` and delete the stale orphan.
    let stale_time = SystemTime::now() - Duration::from_secs(25 * 60 * 60);
    File::open(&svg_path).unwrap().set_modified(stale_time).unwrap();
    // Only files newer than the database are cleaned up; macOS moves its creation time back too.
    File::open(dir.path().join("forge.sqlite3"))
        .unwrap()
        .set_modified(stale_time - Duration::from_secs(24 * 60 * 60))
        .unwrap();
    let stale_orphan = dir
        .path()
        .join("attachments")
        .join("00000000-0000-0000-0000-000000000099.png");
    fs::write(&stale_orphan, b"orphan").unwrap();
    File::open(&stale_orphan).unwrap().set_modified(stale_time).unwrap();

    let png_src = src_dir.path().join("shot.png");
    fs::write(&png_src, b"\x89PNG").unwrap();
    let png = store
        .add_attachment(AddAttachment {
            request_key: "add-png".into(),
            ticket_ref: "AT-1".into(),
            source_path: png_src.to_string_lossy().into_owned(),
        })
        .unwrap()
        .attachment;
    assert_eq!(
        PathBuf::from(&png.stored_path).file_name().unwrap().to_str().unwrap(),
        format!("{}.png", png.id)
    );
    assert!(svg_path.exists(), "recorded <id>.svg >24h old must be preserved");
    assert!(!stale_orphan.exists(), "unrecorded <uuid>.png >24h old must be deleted");

    // Removal deletes `<id>.svg`.
    store
        .remove_attachment(RemoveAttachment {
            request_key: "rm-svg".into(),
            ticket_ref: "AT-1".into(),
            name: "secret-diagram.SVG".into(),
            confirm: true,
        })
        .unwrap();
    assert!(!svg_path.exists(), "removing attachment must delete <id>.svg");
}
