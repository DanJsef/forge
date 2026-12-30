use std::path::Path;

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;
use unicode_casefold::UnicodeCaseFold;

use crate::storage::{map_sql_error, query_all};
use crate::ticket::{TicketChildAccess, resolve_ticket_child_access};
use crate::{CoreError, ErrorCode, ForgeStore, Result};

mod change;
pub use change::{AddAttachment, RemoveAttachment};

pub const MAX_ATTACHMENT_BYTES: u64 = 100 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Attachment {
    pub id: String,
    pub ticket_ref: String,
    pub name: String,
    pub original_name: String,
    pub media_type: String,
    #[ts(type = "number")]
    pub size_bytes: u64,
    pub created_at: String,
    pub stored_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ListAttachments {
    pub ticket_ref: String,
    #[serde(default)]
    pub include_trash: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct GetAttachment {
    pub ticket_ref: String,
    pub name: String,
    #[serde(default)]
    pub include_trash: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AttachmentMutation {
    pub attachment: Attachment,
    pub changed: bool,
    pub replayed: bool,
}

pub(super) fn name_key(name: &str) -> String {
    name.case_fold().collect()
}

pub(super) fn sanitized_extension(original_name: &str) -> Option<String> {
    let ext = Path::new(original_name)
        .extension()
        .and_then(|ext| ext.to_str())?
        .to_ascii_lowercase();
    if !ext.is_empty() && ext.len() <= 16 && ext.bytes().all(|b| b.is_ascii_alphanumeric()) {
        Some(ext)
    } else {
        None
    }
}

pub(super) fn stored_file_name(id: &str, original_name: &str) -> String {
    match sanitized_extension(original_name) {
        Some(ext) => format!("{id}.{ext}"),
        None => id.to_owned(),
    }
}

pub(super) fn stored_path_string(attachments_dir: &Path, id: &str, original_name: &str) -> String {
    attachments_dir
        .join(stored_file_name(id, original_name))
        .to_string_lossy()
        .into_owned()
}

pub(super) const SELECT: &str = "SELECT a.id, p.prefix || '-' || a.ticket_number, a.name, a.original_name, a.media_type, a.size_bytes, a.created_at FROM attachments a JOIN projects p ON p.id = a.project_id";

pub(super) fn from_row(row: &rusqlite::Row<'_>, attachments_dir: &Path) -> rusqlite::Result<Attachment> {
    let id: String = row.get(0)?;
    let original_name: String = row.get(3)?;
    let stored_path = stored_path_string(attachments_dir, &id, &original_name);
    let size_bytes: i64 = row.get(5)?;
    Ok(Attachment {
        id,
        ticket_ref: row.get(1)?,
        name: row.get(2)?,
        original_name,
        media_type: row.get(4)?,
        size_bytes: size_bytes.max(0) as u64,
        created_at: row.get(6)?,
        stored_path,
    })
}

pub(super) fn media_type_for_name(name: &str) -> &'static str {
    let extension = Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase());
    match extension.as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        Some("bmp") => "image/bmp",
        Some("ico") => "image/x-icon",
        Some("avif") => "image/avif",
        Some("mp4" | "m4v") => "video/mp4",
        Some("mov") => "video/quicktime",
        Some("webm") => "video/webm",
        Some("ogv") => "video/ogg",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("m4a") => "audio/mp4",
        Some("ogg" | "oga") => "audio/ogg",
        Some("flac") => "audio/flac",
        Some("aac") => "audio/aac",
        Some("pdf") => "application/pdf",
        Some("md" | "markdown") => "text/markdown",
        Some("txt" | "log" | "text") => "text/plain",
        Some("csv") => "text/csv",
        Some("tsv") => "text/tab-separated-values",
        Some("html" | "htm") => "text/html",
        Some("css") => "text/css",
        Some("json") => "application/json",
        Some("xml") => "application/xml",
        Some("yaml" | "yml") => "text/yaml",
        Some("toml") => "application/toml",
        Some("js" | "mjs" | "cjs") => "text/javascript",
        Some("ts" | "mts" | "cts") => "text/typescript",
        Some("jsx" | "tsx") => "text/plain",
        Some(
            "rs" | "py" | "rb" | "go" | "java" | "c" | "h" | "cpp" | "hpp" | "sh" | "zsh" | "bash" | "sql" | "diff"
            | "patch" | "ini" | "cfg" | "conf" | "env",
        ) => "text/plain",
        Some("zip") => "application/zip",
        Some("gz" | "gzip") => "application/gzip",
        Some("tar") => "application/x-tar",
        _ => "application/octet-stream",
    }
}

impl ForgeStore {
    pub fn list_attachments(&self, request: ListAttachments) -> Result<Vec<Attachment>> {
        let attachments_dir = self.attachments_dir()?;
        self.read_snapshot(|db| {
            let ticket = resolve_ticket_child_access(
                db,
                &request.ticket_ref,
                TicketChildAccess::Read {
                    include_trash: request.include_trash,
                },
            )?;
            query_all(
                db,
                &format!(
                    "{SELECT} WHERE a.project_id = ?1 AND a.ticket_number = ?2 ORDER BY a.created_at DESC, a.id DESC"
                ),
                params![ticket.project_id, ticket.number],
                |row| from_row(row, &attachments_dir),
            )
        })
    }

    pub fn get_attachment(&self, request: GetAttachment) -> Result<Attachment> {
        let trimmed = request.name.trim();
        if trimmed.is_empty() {
            return Err(CoreError::invalid("name", "An attachment name is required."));
        }
        let key = name_key(trimmed);
        let attachments_dir = self.attachments_dir()?;
        self.read_snapshot(|db| {
            let ticket = resolve_ticket_child_access(
                db,
                &request.ticket_ref,
                TicketChildAccess::Read {
                    include_trash: request.include_trash,
                },
            )?;
            db.query_row(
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
            })
        })
    }
}
