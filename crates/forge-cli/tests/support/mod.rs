use forge_core::{CreateProject, ForgeStore};
use std::{path::Path, process::Command};

pub fn forge(data_dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_forge"));
    command.env("FORGE_ENV", "test").env("FORGE_DATA_DIR", data_dir);
    command
}

pub fn atlas_project(request_key: &str) -> CreateProject {
    CreateProject {
        request_key: request_key.into(),
        name: "Atlas".into(),
        prefix: "AT".into(),
    }
}

pub fn store_path(data: &tempfile::TempDir) -> std::path::PathBuf {
    data.path().join("forge.sqlite3")
}

pub fn store_with_atlas_project(data: &tempfile::TempDir) -> ForgeStore {
    let store = ForgeStore::initialize(store_path(data)).unwrap();
    store.create_project(atlas_project("project")).unwrap();
    store
}

pub fn write_legacy_store(data: &tempfile::TempDir, fixture: &str) -> std::path::PathBuf {
    let path = store_path(data);
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection.execute_batch(fixture).unwrap();
    connection.close().unwrap();
    path
}
