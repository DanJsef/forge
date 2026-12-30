//! The one copy of the database kept from just before its latest format change.

use std::{
    ffi::OsString,
    fs::{self, OpenOptions},
    io::{Error, ErrorKind},
    path::{Path, PathBuf},
};

use serde_json::json;

use super::{data_parent, set_private_file, sync_directory};
use crate::{CoreError, ErrorCode, ForgeStore, Result};

/// A complete copy that has not replaced the earlier one yet. Dropping it unkept removes it.
pub(super) struct PendingBackup {
    pending: PathBuf,
    kept: PathBuf,
}

impl ForgeStore {
    /// Copies the last committed state. The caller holds the write lock, so that state is
    /// final and no other process is writing the pending copy.
    pub(super) fn copy_before_format_change(&self) -> Result<PendingBackup> {
        let backup = PendingBackup {
            pending: beside(&self.path, ".before-format-change.partial"),
            kept: beside(&self.path, ".before-format-change"),
        };
        // A process killed while copying leaves its partial file behind.
        match fs::remove_file(&backup.pending) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(backup_error(&error)),
            _ => {}
        }
        // SQLite fills an existing empty file, so the copy is private before it holds any data.
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&backup.pending)
            .map_err(|error| backup_error(&error))?;
        set_private_file(&backup.pending)?;
        let target = backup
            .pending
            .to_str()
            .ok_or_else(|| backup_error(&Error::other("the data path is not valid UTF-8")))?;
        // VACUUM cannot run inside the upgrade's transaction; a second connection still reads
        // the state before it, including changes that are only in the write-ahead log.
        self.open_existing_connection()?
            .execute("VACUUM INTO ?1", [target])
            .map_err(|error| backup_error(&error))?;
        fs::File::open(&backup.pending)
            .and_then(|file| file.sync_all())
            .map_err(|error| backup_error(&error))?;
        Ok(backup)
    }
}

impl PendingBackup {
    /// Replaces the earlier copy. Call it just before committing the format change.
    pub(super) fn keep(self) -> Result<()> {
        fs::rename(&self.pending, &self.kept).map_err(|error| backup_error(&error))?;
        sync_directory(data_parent(&self.kept)?)
    }
}

impl Drop for PendingBackup {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.pending);
    }
}

fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(suffix);
    name.into()
}

fn backup_error(cause: &dyn std::error::Error) -> CoreError {
    CoreError::new(
        ErrorCode::Storage,
        format!("Forge could not back up its data, so it did not change the data format: {cause}"),
        json!({ "cause": cause.to_string() }),
    )
}
