use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;

use crate::storage::{begin_read, map_sql_error, query_all};
use crate::ticket::{TicketChildAccess, canonical_ticket_ref, entity_not_found, resolve_ticket_child_access};
use crate::{CoreError, ForgeStore, Result};

mod change;
pub use change::{AddComment, DeleteComment, UpdateComment};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Comment {
    pub id: String,
    pub ticket_ref: String,
    pub body: String,
    pub created_at: String,
    pub edited_at: Option<String>,
    pub revision: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct CommentInput {
    pub body: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ListComments {
    pub ticket_ref: String,
    #[serde(default)]
    pub include_trash: bool,
    pub cursor: Option<String>,
    pub limit: Option<u16>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct CommentPage {
    pub comments: Vec<Comment>,
    pub next_cursor: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct CommentMutation {
    pub comment: Comment,
    pub changed: bool,
    pub replayed: bool,
}

fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Comment> {
    Ok(Comment {
        id: row.get(0)?,
        ticket_ref: row.get(1)?,
        body: row.get(2)?,
        created_at: row.get(3)?,
        edited_at: row.get(4)?,
        revision: row.get(5)?,
    })
}
const SELECT: &str = "SELECT c.id, p.prefix || '-' || c.ticket_number, c.body, c.created_at, c.edited_at, c.revision FROM comments c JOIN projects p ON p.id = c.project_id";
fn query_comment(connection: &Connection, id: &str) -> Result<Comment> {
    connection
        .query_row(&format!("{SELECT} WHERE c.id = ?1"), [id], from_row)
        .optional()
        .map_err(map_sql_error)?
        .ok_or_else(|| entity_not_found("Comment", id))
}
fn resolve_comment(
    connection: &Connection,
    id: &str,
    scope: Option<&str>,
    access: TicketChildAccess,
) -> Result<Comment> {
    let comment = query_comment(connection, id)?;
    if let Some(scope) = scope
        && comment.ticket_ref != canonical_ticket_ref(scope)?
    {
        return Err(entity_not_found("Comment", &comment.id));
    }
    resolve_ticket_child_access(connection, &comment.ticket_ref, access)?;
    Ok(comment)
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    query: String,
    created_at: String,
    id: String,
}
fn decode_cursor(value: &str, signature: &str) -> Result<Cursor> {
    let invalid = || {
        CoreError::invalid(
            "cursor",
            "The comment-list cursor is invalid or does not match this query.",
        )
    };
    if value.len() > 4096 {
        return Err(invalid());
    }
    let cursor: Cursor = crate::cursor::decode(value).ok_or_else(invalid)?;
    if cursor.query != signature || cursor.created_at.is_empty() || cursor.id.is_empty() {
        return Err(invalid());
    }
    Ok(cursor)
}
impl ForgeStore {
    pub fn get_comment(&self, id: &str, ticket_ref: Option<&str>, include_trash: bool) -> Result<Comment> {
        let mut connection = self.open_checked_connection()?;
        let transaction = begin_read(&mut connection)?;
        resolve_comment(&transaction, id, ticket_ref, TicketChildAccess::Read { include_trash })
    }
    pub fn list_comments(&self, request: ListComments) -> Result<CommentPage> {
        let limit = crate::cursor::validate_page_limit(request.limit.unwrap_or(10))?;
        let mut connection = self.open_checked_connection()?;
        let transaction = begin_read(&mut connection)?;
        let ticket = resolve_ticket_child_access(
            &transaction,
            &request.ticket_ref,
            TicketChildAccess::Read {
                include_trash: request.include_trash,
            },
        )?;
        let signature = crate::mutation::fingerprint(
            &json!({"comments":1, "ticket_ref":ticket.reference, "include_trash":request.include_trash}),
        )?;
        let cursor = request
            .cursor
            .as_deref()
            .map(|value| decode_cursor(value, &signature))
            .transpose()?;
        let mut comments = query_all(
            &transaction,
            &format!(
                "{SELECT} WHERE c.project_id = ?1 AND c.ticket_number = ?2 AND (?3 IS NULL OR c.created_at < ?3 OR (c.created_at = ?3 AND c.id < ?4)) ORDER BY c.created_at DESC, c.id DESC LIMIT ?5"
            ),
            params![
                ticket.project_id,
                ticket.number,
                cursor.as_ref().map(|c| &c.created_at),
                cursor.as_ref().map(|c| &c.id),
                i64::from(limit) + 1
            ],
            from_row,
        )?;
        let next_cursor = crate::cursor::truncate_page(&mut comments, limit).map(|last| {
            crate::cursor::encode(&Cursor {
                query: signature,
                created_at: last.created_at.clone(),
                id: last.id.clone(),
            })
        });
        Ok(CommentPage { comments, next_cursor })
    }
}
