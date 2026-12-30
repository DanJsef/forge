use super::{CommentInput, CommentMutation, query_comment, resolve_comment};
use crate::mutation::{MutationStart, begin_mutation, commit_mutation, fingerprint, normalize_key, now};
use crate::storage::map_sql_error;
use crate::ticket::{TicketChildAccess, resolve_ticket_child_access};
use crate::ticket::{canonical_optional_ticket_ref, canonical_ticket_ref};
use crate::{CoreError, ErrorCode, ForgeStore, Result};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AddComment {
    pub request_key: String,
    pub ticket_ref: String,
    pub input: CommentInput,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct UpdateComment {
    pub request_key: String,
    pub id: String,
    pub ticket_ref: Option<String>,
    pub expected_revision: String,
    pub input: CommentInput,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct DeleteComment {
    pub request_key: String,
    pub id: String,
    pub ticket_ref: Option<String>,
    pub expected_revision: String,
    pub confirm: bool,
}
fn validate_body(body: &str) -> Result<()> {
    if body.trim().is_empty() {
        return Err(CoreError::invalid("body", "Comment body cannot be blank."));
    }
    Ok(())
}
fn validate_guard(revision: &str) -> Result<()> {
    if revision.trim().is_empty() {
        return Err(CoreError::invalid(
            "expected_revision",
            "An expected comment revision is required.",
        ));
    }
    Ok(())
}
impl ForgeStore {
    pub fn add_comment(&self, mut request: AddComment) -> Result<CommentMutation> {
        request.request_key = normalize_key(request.request_key)?;
        request.ticket_ref = canonical_ticket_ref(&request.ticket_ref)?;
        validate_body(&request.input.body)?;
        let signature = fingerprint(&json!({"operation":"comment.add", "request":request}))?;
        let mut connection = self.open_checked_connection()?;
        let transaction = match begin_mutation::<CommentMutation>(&mut connection, &request.request_key, &signature)? {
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
                entity_plural: "Comments",
            },
        )?;
        let id = Uuid::new_v4().to_string();
        transaction.execute("INSERT INTO comments (id, project_id, ticket_number, body, created_at, edited_at, revision) VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6)", params![id, ticket.project_id, ticket.number, request.input.body, now(), Uuid::new_v4().to_string()]).map_err(map_sql_error)?;
        let result = CommentMutation {
            comment: query_comment(&transaction, &id)?,
            changed: true,
            replayed: false,
        };
        commit_mutation(transaction, &request.request_key, &signature, result)
    }
    pub fn update_comment(&self, mut request: UpdateComment) -> Result<CommentMutation> {
        request.request_key = normalize_key(request.request_key)?;
        request.ticket_ref = canonical_optional_ticket_ref(request.ticket_ref.as_deref())?;
        validate_body(&request.input.body)?;
        validate_guard(&request.expected_revision)?;
        let signature = fingerprint(&json!({"operation":"comment.update", "request":request}))?;
        self.change_comment(
            &request.request_key,
            &request.id,
            request.ticket_ref.as_deref(),
            &request.expected_revision,
            Some(request.input.body),
            signature,
        )
    }
    pub fn delete_comment(&self, mut request: DeleteComment) -> Result<CommentMutation> {
        request.request_key = normalize_key(request.request_key)?;
        request.ticket_ref = canonical_optional_ticket_ref(request.ticket_ref.as_deref())?;
        validate_guard(&request.expected_revision)?;
        if !request.confirm {
            return Err(CoreError::invalid(
                "confirm",
                "Explicit confirmation is required to permanently delete a comment.",
            ));
        }
        self.change_comment(
            &request.request_key,
            &request.id,
            request.ticket_ref.as_deref(),
            &request.expected_revision,
            None,
            fingerprint(&json!({"operation":"comment.delete", "request":request}))?,
        )
    }
    fn change_comment(
        &self,
        key: &str,
        id: &str,
        scope: Option<&str>,
        revision: &str,
        body: Option<String>,
        signature: String,
    ) -> Result<CommentMutation> {
        let mut connection = self.open_checked_connection()?;
        let transaction = match begin_mutation::<CommentMutation>(&mut connection, key, &signature)? {
            MutationStart::Replay(mut result) => {
                result.replayed = true;
                return Ok(result);
            }
            MutationStart::Execute(transaction) => transaction,
        };
        let mut comment = resolve_comment(
            &transaction,
            id,
            scope,
            TicketChildAccess::Write {
                entity_plural: "Comments",
            },
        )?;
        if comment.revision != revision {
            return Err(CoreError::new(
                ErrorCode::RevisionConflict,
                "The comment changed since it was loaded.",
                json!({"expected_revision":revision, "current_revision":comment.revision, "current":comment}),
            ));
        }
        let changed = body.as_ref().is_none_or(|body| *body != comment.body);
        if let Some(body) = body {
            if changed {
                comment.body = body;
                comment.edited_at = Some(now());
                comment.revision = Uuid::new_v4().to_string();
                transaction
                    .execute(
                        "UPDATE comments SET body = ?1, edited_at = ?2, revision = ?3 WHERE id = ?4",
                        params![comment.body, comment.edited_at, comment.revision, id],
                    )
                    .map_err(map_sql_error)?;
            }
        } else {
            transaction
                .execute("DELETE FROM comments WHERE id = ?1", [id])
                .map_err(map_sql_error)?;
        }
        commit_mutation(
            transaction,
            key,
            &signature,
            CommentMutation {
                comment,
                changed,
                replayed: false,
            },
        )
    }
}
