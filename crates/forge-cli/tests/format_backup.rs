//! The copy Forge keeps of its database from just before the latest format change.
mod support;

use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
};
use support::{forge, store_path, store_with_atlas_project, write_legacy_store};

use rusqlite::Connection;
use tempfile::TempDir;

const STORAGE_V6: &str = include_str!("../../forge-core/tests/fixtures/storage-v6.sql");
const BACKUP: &str = "forge.sqlite3.before-format-change";

fn open_with_cli(data: &TempDir) {
    let output = forge(data.path()).args(["project", "list"]).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
}

fn format_version(path: &Path) -> i64 {
    let connection = Connection::open(path).unwrap();
    let check: String = connection
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(check, "ok");
    connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap()
}

fn project_names(path: &Path) -> Vec<String> {
    let connection = Connection::open(path).unwrap();
    let mut statement = connection.prepare("SELECT name FROM projects ORDER BY name").unwrap();
    let names = statement.query_map([], |row| row.get(0)).unwrap();
    names.collect::<Result<_, _>>().unwrap()
}

#[test]
fn a_format_change_leaves_a_complete_old_copy_including_unfolded_changes() {
    let data = TempDir::new().unwrap();
    let path = write_legacy_store(&data, STORAGE_V6);
    let writer = Connection::open(&path).unwrap();
    writer
        .execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;
             INSERT INTO projects VALUES ('recent', 'Recent', 'RE', 'r', '2026-09-20T00:00:00.000Z', '2026-09-20T00:00:00.000Z', 0);",
        )
        .unwrap();
    assert!(fs::metadata(data.path().join("forge.sqlite3-wal")).unwrap().len() > 0);

    open_with_cli(&data);

    let backup = data.path().join(BACKUP);
    assert_eq!(format_version(&path), 21);
    assert_eq!(format_version(&backup), 6);
    assert_eq!(project_names(&backup), ["Atlas", "Recent"]);

    // Restoring as the guide says gives a store Forge opens with everything in it.
    let restored = TempDir::new().unwrap();
    fs::copy(&backup, store_path(&restored)).unwrap();
    open_with_cli(&restored);
    assert_eq!(project_names(&store_path(&restored)), ["Atlas", "Recent"]);
}

#[test]
fn opening_the_current_format_makes_no_copy_and_keeps_an_existing_one() {
    let data = TempDir::new().unwrap();
    drop(store_with_atlas_project(&data));
    let backup = data.path().join(BACKUP);

    open_with_cli(&data);
    assert!(!backup.exists());

    fs::write(&backup, "earlier copy").unwrap();
    open_with_cli(&data);
    assert_eq!(fs::read(&backup).unwrap(), b"earlier copy");
}

#[test]
fn the_next_format_change_replaces_only_the_earlier_copy_and_keeps_it_private() {
    let data = TempDir::new().unwrap();
    write_legacy_store(&data, STORAGE_V6);
    let backup = data.path().join(BACKUP);
    fs::write(&backup, "earlier copy").unwrap();
    // Left by a process killed while copying.
    fs::write(data.path().join(format!("{BACKUP}.partial")), "half a copy").unwrap();
    fs::create_dir(data.path().join("backups")).unwrap();
    fs::write(data.path().join("backups/mine.sqlite3"), "operator's copy").unwrap();
    fs::write(data.path().join("forge.sqlite3.backup"), "operator's other copy").unwrap();

    open_with_cli(&data);

    assert_eq!(format_version(&backup), 6);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&backup).unwrap().permissions().mode() & 0o777, 0o600);
    }
    assert_eq!(
        fs::read(data.path().join("backups/mine.sqlite3")).unwrap(),
        b"operator's copy"
    );
    assert_eq!(
        fs::read(data.path().join("forge.sqlite3.backup")).unwrap(),
        b"operator's other copy"
    );
    let mut names: Vec<_> = fs::read_dir(data.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| !name.ends_with("-wal") && !name.ends_with("-shm"))
        .collect();
    names.sort();
    assert_eq!(names, ["backups", "forge.sqlite3", "forge.sqlite3.backup", BACKUP]);
}

#[cfg(unix)]
#[test]
fn a_copy_that_runs_out_of_space_leaves_the_format_and_the_earlier_copy_alone() {
    let data = TempDir::new().unwrap();
    let path = write_legacy_store(&data, STORAGE_V6);
    let original = fs::read(&path).unwrap();
    let backup = data.path().join(BACKUP);
    fs::write(&backup, "earlier copy").unwrap();

    // A file size limit makes writing the copy fail part-way, as a full disk does.
    let output = Command::new("sh")
        .args(["-c", "trap '' XFSZ; ulimit -f 16; exec \"$0\" project list"])
        .arg(env!("CARGO_BIN_EXE_forge"))
        .env("FORGE_ENV", "test")
        .env("FORGE_DATA_DIR", data.path())
        .output()
        .unwrap();

    assert!(!output.status.success());
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["error"]["code"], "storage");
    let message = response["error"]["message"].as_str().unwrap();
    let cause = response["error"]["details"]["cause"].as_str().unwrap();
    assert!(message.contains("could not back up its data"), "{message}");
    assert!(!cause.is_empty() && message.ends_with(cause), "{message}");
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read(&backup).unwrap(), b"earlier copy");
    assert!(!data.path().join(format!("{BACKUP}.partial")).exists());

    open_with_cli(&data);
    assert_eq!(format_version(&backup), 6);
}

#[test]
fn processes_opening_an_old_database_together_leave_one_copy_from_before_the_change() {
    let data = TempDir::new().unwrap();
    let path = write_legacy_store(&data, STORAGE_V6);
    let openers: Vec<_> = (0..4)
        .map(|_| {
            forge(data.path())
                .args(["project", "list"])
                .stdout(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    for opener in openers {
        let output = opener.wait_with_output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
    }

    let backup = data.path().join(BACKUP);
    assert_eq!(format_version(&path), 21);
    assert_eq!(format_version(&backup), 6);
    assert_eq!(project_names(&backup), ["Atlas"]);
    assert!(!data.path().join(format!("{BACKUP}.partial")).exists());
}
