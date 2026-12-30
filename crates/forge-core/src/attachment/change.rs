use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;
use uuid::Uuid;

use super::{
    Attachment, AttachmentMutation, MAX_ATTACHMENT_BYTES, SELECT, from_row, media_type_for_name, name_key,
    stored_file_name, stored_path_string,
};
use crate::mutation::{MutationStart, begin_mutation, commit_mutation, fingerprint, normalize_key, now, read_receipt};
use crate::storage::{map_sql_error, query_all, set_private_directory, storage_error, sync_directory};
use crate::ticket::canonical_ticket_ref;
use crate::ticket::{TicketChildAccess, resolve_ticket_child_access};
use crate::{CoreError, ErrorCode, ForgeStore, Result};

const COPY_BUFFER_BYTES: usize = 64 * 1024;
const ORPHAN_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AddAttachment {
    pub request_key: String,
    pub ticket_ref: String,
    pub source_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct RemoveAttachment {
    pub request_key: String,
    pub ticket_ref: String,
    pub name: String,
    pub confirm: bool,
}

struct CopiedFile {
    id: String,
    stored_path: PathBuf,
    size_bytes: u64,
}

impl ForgeStore {
    pub fn add_attachment(&self, mut request: AddAttachment) -> Result<AttachmentMutation> {
        request.request_key = normalize_key(request.request_key)?;
        request.ticket_ref = canonical_ticket_ref(&request.ticket_ref)?;
        if request.source_path.trim().is_empty() {
            return Err(CoreError::invalid("source_path", "A source file path is required."));
        }
        let signature = fingerprint(&json!({ "operation": "attachment.add", "request": request }))?;

        // Check for an existing receipt and verify the ticket accepts changes before copying bytes.
        let replay = self.read_snapshot(|db| {
            if let Some(mut result) = read_receipt::<AttachmentMutation>(db, &request.request_key, &signature)? {
                result.replayed = true;
                return Ok(Some(result));
            }
            resolve_ticket_child_access(
                db,
                &request.ticket_ref,
                TicketChildAccess::Write {
                    entity_plural: "Attachments",
                },
            )?;
            Ok(None)
        })?;
        if let Some(result) = replay {
            return Ok(result);
        }

        let source_path = Path::new(&request.source_path);
        let original_name = validate_source_and_name(source_path)?;
        let media_type = media_type_for_name(&original_name).to_owned();
        let attachments_dir = self.attachments_dir()?;
        let copied = copy_source_to_attachments_dir(source_path, &attachments_dir, &original_name)?;

        let record_result = self.record_attachment(
            &request,
            &signature,
            &attachments_dir,
            &copied,
            &original_name,
            &media_type,
        );
        match record_result {
            Ok(RecordOutcome::Committed(mutation)) => {
                self.cleanup_orphaned_files(&attachments_dir);
                Ok(mutation)
            }
            Ok(RecordOutcome::Replayed(mutation)) => {
                remove_stored_file(&copied.stored_path);
                Ok(mutation)
            }
            Err(error) => {
                remove_stored_file(&copied.stored_path);
                Err(error)
            }
        }
    }

    fn record_attachment(
        &self,
        request: &AddAttachment,
        signature: &str,
        attachments_dir: &Path,
        copied: &CopiedFile,
        original_name: &str,
        media_type: &str,
    ) -> Result<RecordOutcome> {
        let mut connection = self.open_checked_connection()?;
        let transaction = match begin_mutation::<AttachmentMutation>(&mut connection, &request.request_key, signature)?
        {
            MutationStart::Replay(mut result) => {
                result.replayed = true;
                return Ok(RecordOutcome::Replayed(result));
            }
            MutationStart::Execute(transaction) => transaction,
        };
        let ticket = resolve_ticket_child_access(
            &transaction,
            &request.ticket_ref,
            TicketChildAccess::Write {
                entity_plural: "Attachments",
            },
        )?;
        let final_name = resolve_unique_name(&transaction, &ticket.project_id, ticket.number, original_name)?;
        let final_key = name_key(&final_name);
        let created_at = now();
        let size_i64 = i64::try_from(copied.size_bytes)
            .map_err(|_| CoreError::invalid("source_path", "Attachments cannot exceed 100 MiB."))?;
        transaction
            .execute(
                "INSERT INTO attachments (id, project_id, ticket_number, name, name_key, original_name, media_type, size_bytes, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    copied.id,
                    ticket.project_id,
                    ticket.number,
                    final_name,
                    final_key,
                    original_name,
                    media_type,
                    size_i64,
                    created_at
                ],
            )
            .map_err(map_sql_error)?;
        let attachment = Attachment {
            id: copied.id.clone(),
            ticket_ref: ticket.reference,
            name: final_name,
            original_name: original_name.to_owned(),
            media_type: media_type.to_owned(),
            size_bytes: copied.size_bytes,
            created_at,
            stored_path: stored_path_string(attachments_dir, &copied.id, original_name),
        };
        let mutation = AttachmentMutation {
            attachment,
            changed: true,
            replayed: false,
        };
        // Before the commit, so a crash in between can only keep a file too long.
        mark_recorded(&copied.stored_path)?;
        let committed = commit_mutation(transaction, &request.request_key, signature, mutation)?;
        Ok(RecordOutcome::Committed(committed))
    }

    pub fn remove_attachment(&self, mut request: RemoveAttachment) -> Result<AttachmentMutation> {
        request.request_key = normalize_key(request.request_key)?;
        request.ticket_ref = canonical_ticket_ref(&request.ticket_ref)?;
        let trimmed_name = request.name.trim();
        if trimmed_name.is_empty() {
            return Err(CoreError::invalid("name", "An attachment name is required."));
        }
        request.name = trimmed_name.to_owned();
        if !request.confirm {
            return Err(CoreError::invalid(
                "confirm",
                "Explicit confirmation is required to permanently remove an attachment.",
            ));
        }
        let signature = fingerprint(&json!({ "operation": "attachment.remove", "request": request }))?;
        let attachments_dir = self.attachments_dir()?;
        let mut connection = self.open_checked_connection()?;
        let transaction = match begin_mutation::<AttachmentMutation>(&mut connection, &request.request_key, &signature)?
        {
            MutationStart::Replay(mut result) => {
                result.replayed = true;
                return Ok(result);
            }
            MutationStart::Execute(transaction) => transaction,
        };
        let ticket = resolve_ticket_child_access(
            &transaction,
            &request.ticket_ref,
            TicketChildAccess::Write {
                entity_plural: "Attachments",
            },
        )?;
        let key = name_key(&request.name);
        let attachment = transaction
            .query_row(
                &format!("{SELECT} WHERE a.project_id = ?1 AND a.ticket_number = ?2 AND a.name_key = ?3"),
                params![ticket.project_id, ticket.number, key],
                |row| from_row(row, &attachments_dir),
            )
            .optional()
            .map_err(map_sql_error)?
            .ok_or_else(|| {
                CoreError::new(
                    ErrorCode::NotFound,
                    "Attachment not found.",
                    json!({ "ticket_ref": ticket.reference, "name": request.name }),
                )
            })?;
        transaction
            .execute("DELETE FROM attachments WHERE id = ?1", [&attachment.id])
            .map_err(map_sql_error)?;
        let stored_path = PathBuf::from(&attachment.stored_path);
        let mutation = AttachmentMutation {
            attachment,
            changed: true,
            replayed: false,
        };
        let committed = commit_mutation(transaction, &request.request_key, &signature, mutation)?;
        remove_stored_file(&stored_path);
        Ok(committed)
    }

    fn cleanup_orphaned_files(&self, attachments_dir: &Path) {
        let Ok(recorded_names): Result<HashSet<String>> = self.read_snapshot(|db| {
            query_all(db, "SELECT id, original_name FROM attachments", [], |row| {
                let id: String = row.get(0)?;
                let original_name: String = row.get(1)?;
                Ok(stored_file_name(&id, &original_name))
            })
        }) else {
            return;
        };
        let Ok(entries) = fs::read_dir(attachments_dir) else {
            return;
        };
        // Older files may belong to a database this one replaced.
        let Ok(database_created) = fs::metadata(&self.path).and_then(|metadata| metadata.created()) else {
            return;
        };
        let now = SystemTime::now();
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(metadata) = fs::symlink_metadata(&path) else {
                continue;
            };
            if !metadata.is_file() {
                continue;
            }
            if entry
                .file_name()
                .to_str()
                .is_some_and(|name| recorded_names.contains(name))
            {
                continue;
            }
            let Ok(modified) = metadata.modified() else {
                continue;
            };
            // A file some database recorded is only missing here because an older copy was put back.
            if modified < database_created || was_recorded(&metadata) {
                continue;
            }
            let Ok(age) = now.duration_since(modified) else {
                continue;
            };
            if age > ORPHAN_MAX_AGE {
                remove_stored_file(&path);
            }
        }
    }
}

enum RecordOutcome {
    Committed(AttachmentMutation),
    Replayed(AttachmentMutation),
}

fn validate_source_and_name(source_path: &Path) -> Result<String> {
    let metadata = fs::metadata(source_path).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            CoreError::new(
                ErrorCode::NotFound,
                "Source file not found.",
                json!({ "path": source_path.to_string_lossy() }),
            )
        } else {
            CoreError::invalid("source_path", format!("Could not read source file: {error}"))
        }
    })?;
    if metadata.is_dir() {
        return Err(CoreError::invalid(
            "source_path",
            "Folders cannot be attached. Zip the folder first and attach the archive.",
        ));
    }
    if !metadata.is_file() {
        return Err(CoreError::invalid("source_path", "Only regular files can be attached."));
    }
    if metadata.len() > MAX_ATTACHMENT_BYTES {
        return Err(CoreError::invalid("source_path", "Attachments cannot exceed 100 MiB."));
    }
    let file_name = source_path
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::trim)
        .filter(|name| !name.is_empty());
    match file_name {
        Some(name) => Ok(name.to_owned()),
        None => {
            let canonical = fs::canonicalize(source_path)
                .map_err(|error| CoreError::invalid("source_path", format!("Could not resolve file name: {error}")))?;
            let name = canonical
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .ok_or_else(|| {
                    CoreError::invalid("source_path", "The source path must have a valid UTF-8 file name.")
                })?;
            Ok(name.to_owned())
        }
    }
}

fn copy_source_to_attachments_dir(
    source_path: &Path,
    attachments_dir: &Path,
    original_name: &str,
) -> Result<CopiedFile> {
    fs::create_dir_all(attachments_dir).map_err(storage_error)?;
    set_private_directory(attachments_dir)?;

    let id = Uuid::new_v4().to_string();
    let temp_path = attachments_dir.join(format!(".tmp-{id}"));
    let stored_path = attachments_dir.join(stored_file_name(&id, original_name));

    let copy_result = (|| -> Result<u64> {
        let mut source = File::open(source_path).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                CoreError::new(
                    ErrorCode::NotFound,
                    "Source file not found.",
                    json!({ "path": source_path.to_string_lossy() }),
                )
            } else {
                CoreError::invalid("source_path", format!("Could not open source file: {error}"))
            }
        })?;
        let mut dest = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
            .map_err(storage_error)?;

        let mut buffer = vec![0u8; COPY_BUFFER_BYTES];
        let mut copied: u64 = 0;
        loop {
            let read = source
                .read(&mut buffer)
                .map_err(|error| CoreError::invalid("source_path", format!("Could not read source file: {error}")))?;
            if read == 0 {
                break;
            }
            copied = copied.saturating_add(read as u64);
            if copied > MAX_ATTACHMENT_BYTES {
                return Err(CoreError::invalid("source_path", "Attachments cannot exceed 100 MiB."));
            }
            dest.write_all(&buffer[..read]).map_err(storage_error)?;
        }
        dest.sync_all().map_err(storage_error)?;
        drop(dest);

        fs::rename(&temp_path, &stored_path).map_err(storage_error)?;
        sync_directory(attachments_dir)?;
        Ok(copied)
    })();

    match copy_result {
        Ok(size_bytes) => Ok(CopiedFile {
            id,
            stored_path,
            size_bytes,
        }),
        Err(error) => {
            remove_stored_file(&temp_path);
            Err(error)
        }
    }
}

fn resolve_unique_name(
    connection: &Connection,
    project_id: &str,
    ticket_number: i64,
    original_name: &str,
) -> Result<String> {
    let existing: HashSet<String> = query_all(
        connection,
        "SELECT name_key FROM attachments WHERE project_id = ?1 AND ticket_number = ?2",
        params![project_id, ticket_number],
        |row| row.get(0),
    )?;
    if !existing.contains(&name_key(original_name)) {
        return Ok(original_name.to_owned());
    }
    let (stem, ext) = split_stem_and_extension(original_name);
    for suffix in 2u64.. {
        let candidate = format!("{stem} ({suffix}){ext}");
        if !existing.contains(&name_key(&candidate)) {
            return Ok(candidate);
        }
    }
    unreachable!("u64 suffix space cannot be exhausted")
}

fn split_stem_and_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 && dot + 1 < name.len() => (&name[..dot], &name[dot..]),
        _ => (name, ""),
    }
}

/// Makes a stored file read-only for its owner, which also tells cleanup that a database recorded it.
fn mark_recorded(path: &Path) -> Result<()> {
    let mut permissions = fs::metadata(path).map_err(storage_error)?.permissions();
    #[cfg(unix)]
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, RECORDED_MODE);
    #[cfg(not(unix))]
    permissions.set_readonly(true);
    fs::set_permissions(path, permissions).map_err(storage_error)?;
    File::open(path).and_then(|file| file.sync_all()).map_err(storage_error)
}

#[cfg(unix)]
const RECORDED_MODE: u32 = 0o400;

#[cfg(unix)]
fn was_recorded(metadata: &fs::Metadata) -> bool {
    std::os::unix::fs::PermissionsExt::mode(&metadata.permissions()) & 0o777 == RECORDED_MODE
}

#[cfg(not(unix))]
fn was_recorded(metadata: &fs::Metadata) -> bool {
    metadata.permissions().readonly()
}

fn remove_stored_file(path: &Path) {
    #[cfg(not(unix))]
    if let Ok(metadata) = fs::metadata(path) {
        let mut permissions = metadata.permissions();
        permissions.set_readonly(false);
        let _ = fs::set_permissions(path, permissions);
    }
    let _ = fs::remove_file(path);
}
