use forge_core::{ChangeState, CreateProject, DataVersionMonitor, ErrorCode, ForgeStore};
use rusqlite::Connection;
use tempfile::TempDir;

fn store() -> (TempDir, ForgeStore) {
    let dir = TempDir::new().unwrap();
    let store = ForgeStore::initialize(dir.path().join("forge.sqlite3")).unwrap();
    (dir, store)
}

fn create_project(store: &ForgeStore, key: &str, prefix: &str) {
    store
        .create_project(CreateProject {
            request_key: key.into(),
            name: prefix.into(),
            prefix: prefix.into(),
        })
        .unwrap();
}

#[test]
fn retained_data_version_connection_invalidates_only_after_an_external_commit() {
    let (_dir, store) = store();
    let mut monitor = DataVersionMonitor::new(store.clone());

    assert_eq!(monitor.poll().unwrap(), ChangeState::FreshConnection);
    assert_eq!(monitor.poll().unwrap(), ChangeState::Unchanged);

    create_project(&store, "external", "EXT");

    assert_eq!(monitor.poll().unwrap(), ChangeState::Changed);
    assert_eq!(monitor.poll().unwrap(), ChangeState::Unchanged);
}

#[test]
fn retained_monitor_refuses_an_incompatible_external_upgrade() {
    let (dir, store) = store();
    let mut monitor = DataVersionMonitor::new(store);
    assert_eq!(monitor.poll().unwrap(), ChangeState::FreshConnection);

    let connection = Connection::open(dir.path().join("forge.sqlite3")).unwrap();
    connection
        .execute("UPDATE storage_metadata SET compatibility_version = 3", [])
        .unwrap();

    let error = monitor.poll().unwrap_err();
    assert_eq!(error.code(), ErrorCode::StorageIncompatible);

    connection
        .execute(
            "UPDATE storage_metadata SET compatibility_version = ?1",
            [forge_core::storage_compatibility_version()],
        )
        .unwrap();
    assert_eq!(monitor.poll().unwrap(), ChangeState::FreshConnection);
    assert_eq!(monitor.poll().unwrap(), ChangeState::Unchanged);
}

#[test]
fn a_replaced_connection_takes_a_fresh_baseline_instead_of_comparing_versions() {
    let (_dir, store) = store();
    let mut monitor = DataVersionMonitor::new(store.clone());
    assert_eq!(monitor.poll().unwrap(), ChangeState::FreshConnection);

    create_project(&store, "external", "EXT");
    monitor.reconnect();

    assert_eq!(monitor.poll().unwrap(), ChangeState::FreshConnection);
    assert_eq!(monitor.poll().unwrap(), ChangeState::Unchanged);
}
