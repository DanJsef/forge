//! File lifecycle, checked connections, and low-level SQLite transactions.
//! Schema recognition and atomic historical upgrades live in the sibling modules.

mod backup;
mod migrations;
mod schema;

use std::{
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
    time::Duration,
};

use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};
use serde_json::json;
use uuid::Uuid;

use crate::{CoreError, ErrorCode, ForgeStore, Result};
use schema::{
    APPLICATION_ID, ATTACHMENTS_INDEX, ATTACHMENTS_SCHEMA, COMMENTS_INDEX, COMMENTS_SCHEMA, DEPENDENCIES_SCHEMA,
    LABEL_REQUIREMENTS_SCHEMA, LABELS_SCHEMA, PROJECT_QUEUES_SCHEMA, PROJECT_REPOSITORIES_SCHEMA, PROJECTS_SCHEMA,
    QUEUED_WORK_GROUPS_SCHEMA, RECEIPTS_SCHEMA, SCHEMA_VERSION, STORAGE_COMPATIBILITY_VERSION, STORAGE_METADATA_SCHEMA,
    TICKET_INDEXES, TICKET_LABELS_SCHEMA, TICKET_SEQUENCES_SCHEMA, TICKETS_SCHEMA, WORKFLOWS_DEFAULT_INDEX,
    WORKFLOWS_SCHEMA, validate_compatibility,
};

pub(crate) use schema::validate_operation_compatibility;

pub const CONTENTION_BUDGET_MS: u64 = 5_000;
const SQLITE_BUSY_TIMEOUT: Duration = Duration::from_millis(CONTENTION_BUDGET_MS - 500);

impl ForgeStore {
    pub fn initialize(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        let parent = data_parent(&path)?;
        fs::create_dir_all(parent).map_err(storage_error)?;
        set_private_directory(parent)?;
        if path.exists() {
            return Self::open(path);
        }

        let temp_path = parent.join(format!(".forge-initialize-{}.sqlite3", Uuid::new_v4()));
        let initialize_result = (|| -> Result<()> {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp_path)
                .map_err(storage_error)?;
            set_private_file(&temp_path)?;
            let connection = Connection::open_with_flags(
                &temp_path,
                OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )
            .map_err(map_sql_error)?;
            connection
                .execute_batch(&format!(
                    "PRAGMA application_id = {APPLICATION_ID};
                     PRAGMA user_version = {SCHEMA_VERSION};
                     PRAGMA foreign_keys = ON;
                     {STORAGE_METADATA_SCHEMA};
                     INSERT INTO storage_metadata (id, compatibility_version) VALUES (1, {STORAGE_COMPATIBILITY_VERSION});
                     {PROJECTS_SCHEMA};
                     {RECEIPTS_SCHEMA};
                     {TICKET_SEQUENCES_SCHEMA};
                     {TICKETS_SCHEMA};
                     {DEPENDENCIES_SCHEMA};
                     {LABELS_SCHEMA};
                     {TICKET_LABELS_SCHEMA};
                     {COMMENTS_SCHEMA}; {COMMENTS_INDEX}; {ATTACHMENTS_SCHEMA}; {ATTACHMENTS_INDEX}; {PROJECT_REPOSITORIES_SCHEMA}; {WORKFLOWS_SCHEMA}; {WORKFLOWS_DEFAULT_INDEX}; {PROJECT_QUEUES_SCHEMA}; {QUEUED_WORK_GROUPS_SCHEMA}; {LABEL_REQUIREMENTS_SCHEMA}; {TICKET_INDEXES};"
                ))
                .map_err(map_sql_error)?;
            connection.close().map_err(|(_, error)| map_sql_error(error))?;
            OpenOptions::new()
                .read(true)
                .open(&temp_path)
                .and_then(|file| file.sync_all())
                .map_err(storage_error)?;
            fs::hard_link(&temp_path, &path).map_err(storage_error)?;
            set_private_file(&path)?;
            sync_directory(parent)?;
            Ok(())
        })();
        let _ = fs::remove_file(&temp_path);

        match initialize_result {
            Ok(()) => Self::open(path),
            Err(error) if path.exists() => Self::open(path).or(Err(error)),
            Err(error) => Err(error),
        }
    }

    pub fn open(path: impl Into<PathBuf>) -> Result<Self> {
        let store = Self { path: path.into() };
        set_private_directory(data_parent(&store.path)?)?;
        if !store.path.is_file() {
            return Err(CoreError::storage_incompatible(
                "The Forge data file does not exist or is not a regular file.",
            ));
        }
        store.migrate_if_needed()?;
        let connection = store.open_checked_connection()?;
        drop(connection);
        Ok(store)
    }

    pub(crate) fn attachments_dir(&self) -> Result<PathBuf> {
        let parent = data_parent(&self.path)?;
        let dir = parent.join("attachments");
        if dir.is_absolute() {
            Ok(dir)
        } else {
            Ok(std::env::current_dir().map_err(storage_error)?.join(dir))
        }
    }

    pub(crate) fn read_snapshot<T>(&self, read: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let mut connection = self.open_checked_connection()?;
        let transaction = begin_read(&mut connection)?;
        let result = read(&transaction)?;
        commit(transaction)?;
        Ok(result)
    }

    fn open_existing_connection(&self) -> Result<Connection> {
        let connection = Connection::open_with_flags(
            &self.path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|_| CoreError::storage_open("The Forge data file could not be opened."))?;
        connection.busy_timeout(SQLITE_BUSY_TIMEOUT).map_err(map_sql_error)?;
        Ok(connection)
    }

    pub(crate) fn open_checked_connection(&self) -> Result<Connection> {
        let connection = self.open_existing_connection()?;
        validate_compatibility(&connection)?;
        connection
            .execute_batch("PRAGMA foreign_keys = ON; PRAGMA synchronous = FULL;")
            .map_err(map_sql_error)?;
        enable_wal(&connection)?;
        configure_test_storage_limit(&connection)?;
        set_private_file(&self.path)?;
        operation_after_open_interleaving_point();
        Ok(connection)
    }
}

#[cfg(test)]
static OPERATION_AFTER_OPEN_BARRIER: std::sync::Mutex<Option<std::sync::Arc<std::sync::Barrier>>> =
    std::sync::Mutex::new(None);

fn operation_after_open_interleaving_point() {
    #[cfg(test)]
    if let Some(barrier) = OPERATION_AFTER_OPEN_BARRIER.lock().unwrap().take() {
        barrier.wait();
        barrier.wait();
    }
}

fn enable_wal(connection: &Connection) -> Result<()> {
    let started = std::time::Instant::now();
    loop {
        let result = connection.execute_batch("PRAGMA journal_mode = WAL;");
        match result {
            Ok(()) => break,
            // SQLite skips its busy handler for this shared-to-exclusive lock upgrade.
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == rusqlite::ErrorCode::DatabaseBusy && started.elapsed() < SQLITE_BUSY_TIMEOUT =>
            {
                std::thread::sleep(
                    Duration::from_millis(10).min(SQLITE_BUSY_TIMEOUT.saturating_sub(started.elapsed())),
                );
                connection
                    .busy_timeout(SQLITE_BUSY_TIMEOUT.saturating_sub(started.elapsed()))
                    .map_err(map_sql_error)?;
            }
            Err(error) => return Err(map_sql_error(error)),
        }
    }
    connection.busy_timeout(SQLITE_BUSY_TIMEOUT).map_err(map_sql_error)
}

fn configure_test_storage_limit(connection: &Connection) -> Result<()> {
    #[cfg(debug_assertions)]
    if std::env::var("FORGE_ENV").as_deref() == Ok("test")
        && let Ok(limit) = std::env::var("FORGE_TEST_SQLITE_MAX_PAGE_COUNT")
    {
        let pages = limit.parse::<i64>().map_err(|_| {
            CoreError::invalid(
                "FORGE_TEST_SQLITE_MAX_PAGE_COUNT",
                "The test storage page limit must be an integer.",
            )
        })?;
        connection
            .pragma_update(None, "max_page_count", pages)
            .map_err(map_sql_error)?;
    }
    Ok(())
}

pub(crate) fn begin_read(connection: &mut Connection) -> Result<Transaction<'_>> {
    let transaction = connection.transaction().map_err(map_sql_error)?;
    validate_operation_compatibility(&transaction)?;
    Ok(transaction)
}

pub(super) fn begin_write(connection: &mut Connection) -> Result<Transaction<'_>> {
    connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(map_sql_error)
}

pub(crate) fn query_all<T, C: FromIterator<T>>(
    connection: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
    from_row: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<C> {
    connection
        .prepare(sql)
        .and_then(|mut statement| statement.query_map(params, from_row)?.collect())
        .map_err(map_sql_error)
}

pub(crate) fn commit(transaction: Transaction<'_>) -> Result<()> {
    transaction.commit().map_err(map_sql_error)
}

pub(super) fn is_unique_constraint(error: &rusqlite::Error) -> bool {
    matches!(error, rusqlite::Error::SqliteFailure(inner, _) if inner.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE)
}

fn is_contention_error(error: &rusqlite::Error) -> bool {
    matches!(error, rusqlite::Error::SqliteFailure(inner, _) if matches!(inner.code, rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked))
}

fn map_compatibility_error(error: rusqlite::Error, incompatible_message: &str) -> CoreError {
    if is_corruption_error(&error) {
        CoreError::storage_corrupt(incompatible_message)
    } else {
        map_sql_error(error)
    }
}

fn is_corruption_error(error: &rusqlite::Error) -> bool {
    matches!(error, rusqlite::Error::SqliteFailure(inner, _) if matches!(inner.code, rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase))
}

fn is_open_error(error: &rusqlite::Error) -> bool {
    matches!(error, rusqlite::Error::SqliteFailure(inner, _) if inner.code == rusqlite::ErrorCode::CannotOpen)
}

pub(crate) fn map_sql_error(error: rusqlite::Error) -> CoreError {
    if is_contention_error(&error) {
        CoreError::new(
            ErrorCode::Contention,
            "Forge is busy. Retry the same request.",
            json!({ "retry_after_ms": 250 }),
        )
    } else if is_corruption_error(&error) {
        CoreError::storage_corrupt("The Forge data file appears corrupt and was preserved.")
    } else if is_open_error(&error) {
        CoreError::storage_open("The Forge data file could not be opened.")
    } else {
        CoreError::new(
            ErrorCode::Storage,
            "The Forge data operation failed.",
            json!({ "cause": error.to_string() }),
        )
    }
}

pub(crate) fn storage_error(error: std::io::Error) -> CoreError {
    CoreError::new(
        ErrorCode::Storage,
        "The Forge data file could not be prepared.",
        json!({ "cause": error.to_string() }),
    )
}

fn data_parent(path: &Path) -> Result<&Path> {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| CoreError::storage_incompatible("The data path has no parent directory."))
}

#[cfg(unix)]
pub(crate) fn sync_directory(path: &Path) -> Result<()> {
    fs::File::open(path)
        .and_then(|directory| directory.sync_all())
        .map_err(storage_error)
}
#[cfg(not(unix))]
pub(crate) fn sync_directory(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(unix)]
fn set_private_file(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(storage_error)
}
#[cfg(not(unix))]
fn set_private_file(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(unix)]
pub(crate) fn set_private_directory(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(storage_error)
}
#[cfg(not(unix))]
pub(crate) fn set_private_directory(_path: &Path) -> Result<()> {
    Ok(())
}

pub fn linked_sqlite_version() -> &'static str {
    rusqlite::version()
}

pub fn storage_compatibility_version() -> u32 {
    STORAGE_COMPATIBILITY_VERSION as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collecting_rows_preserves_duplicates_and_never_returns_a_partial_result() {
        let db = Connection::open_in_memory().unwrap();
        let numbers = |sql| query_all::<i64, Vec<_>>(&db, sql, [], |row| row.get(0));
        assert_eq!(numbers("VALUES (2), (1), (2)").unwrap(), [2, 1, 2]);
        assert_eq!(
            numbers("VALUES (1), ('invalid')").unwrap_err().code(),
            ErrorCode::Storage
        );
    }
}
