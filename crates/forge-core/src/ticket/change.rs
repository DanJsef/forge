use rusqlite::{Connection, params};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::json;
use ts_rs::TS;
use uuid::Uuid;

use super::details::{populate_ticket_details, require_project_and_ticket, ticket_is_ready};
use super::hierarchy::validate_parent;
use super::{Stage, TicketListItem, canonical_optional_ticket_ref, normalize_ticket_reference};
use crate::label::{normalize_label_ids, replace_ticket_labels, validate_label_ids};
use crate::mutation::{
    MutationStart, begin_mutation, begin_optional_mutation, commit_mutation, commit_optional_mutation, fingerprint,
    normalize_key, now, validate_expected_revision,
};
use crate::project::{ProjectPrefix, normalize_prefix, reject_archived_project, require_unarchived_project};
use crate::storage::map_sql_error;
use crate::{CoreError, ErrorCode, ForgeStore, Result};

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename(deserialize = "Input"))]
pub struct CreateTicketInput {
    pub title: String,
    pub stage: Option<Stage>,
    #[ts(optional)]
    pub description: Option<String>,
    #[ts(optional)]
    pub parent_ref: Option<String>,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    pub label_ids: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct CreateTicket {
    pub request_key: String,
    pub project_prefix: String,
    pub title: String,
    pub stage: Option<Stage>,
    #[ts(optional)]
    pub description: Option<String>,
    #[ts(optional)]
    pub parent_ref: Option<String>,
    #[ts(optional)]
    pub label_ids: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TicketCreateResult {
    #[serde(alias = "task")]
    pub ticket: TicketListItem,
    pub replayed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename(deserialize = "Input"))]
pub struct UpdateTicketInput {
    pub title: Option<String>,
    pub stage: Option<Stage>,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional, type = "string | null")]
    pub description: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional, type = "string | null")]
    pub parent_ref: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    pub label_ids: Option<Vec<String>>,
}

// Missing fields default to None; a present field follows T's null semantics.
fn deserialize_present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct UpdateTicket {
    pub request_key: Option<String>,
    pub reference: String,
    pub expected_revision: String,
    pub input: UpdateTicketInput,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TicketMutation {
    #[serde(alias = "task")]
    pub ticket: TicketListItem,
    #[serde(default)]
    pub description: Option<String>,
    pub changed: bool,
    pub replayed: bool,
}

impl ForgeStore {
    pub fn create_ticket(&self, request: CreateTicket) -> Result<TicketCreateResult> {
        let normalized = NormalizedTicketCreate::from_request(request)?;
        let fingerprint = fingerprint(&normalized)?;
        let mut connection = self.open_checked_connection()?;
        let transaction =
            match begin_mutation::<TicketCreateResult>(&mut connection, &normalized.request_key, &fingerprint)? {
                MutationStart::Replay(mut result) => {
                    result.replayed = true;
                    return Ok(result);
                }
                MutationStart::Execute(transaction) => transaction,
            };

        let project = require_unarchived_project(&transaction, &normalized.project_prefix)?;
        let labels = validate_label_ids(&transaction, &project, &normalized.label_ids)?;
        let (parent_number, parent_title) =
            validate_parent(&transaction, &project, normalized.parent_ref.as_deref(), None)?.unzip();
        let number: i64 = transaction
            .query_row(
                "INSERT INTO task_sequences (project_id, next_number) VALUES (?1, 2)
                 ON CONFLICT(project_id) DO UPDATE SET next_number = next_number + 1
                 RETURNING next_number - 1",
                [&project.id],
                |row| row.get(0),
            )
            .map_err(map_sql_error)?;
        let timestamp = now();
        let revision = Uuid::new_v4().to_string();
        transaction.execute(
            "INSERT INTO tasks (project_id, number, title, description, stage, revision, created_at, updated_at, trashed_at, parent_number)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, NULL, ?9)",
            params![project.id, number, normalized.title, normalized.description, normalized.stage.as_str(), revision, timestamp, timestamp, parent_number],
        ).map_err(map_sql_error)?;
        replace_ticket_labels(&transaction, &project.id, number, &normalized.label_ids)?;
        let item = TicketListItem {
            reference: format!("{}-{number}", project.prefix),
            project_prefix: project.prefix,
            title: normalized.title,
            stage: normalized.stage,
            parent_ref: normalized.parent_ref,
            parent_title,
            direct_subticket_count: 0,
            labels,
            ready: ticket_is_ready(normalized.stage, project.archived, false, false),
            blocked: false,
            revision,
            created_at: timestamp.clone(),
            updated_at: timestamp,
            trashed_at: None,
        };
        let result = TicketCreateResult {
            ticket: item,
            replayed: false,
        };
        commit_mutation(transaction, &normalized.request_key, &fingerprint, result)
    }

    pub fn update_ticket(&self, request: UpdateTicket) -> Result<TicketMutation> {
        let normalized = NormalizedTicketUpdate::from_request(request)?;
        let fingerprint = fingerprint(&normalized)?;
        let mut connection = self.open_checked_connection()?;
        let transaction = match begin_optional_mutation::<TicketMutation>(
            &mut connection,
            normalized.request_key.as_deref(),
            &fingerprint,
        )? {
            MutationStart::Replay(mut result) => {
                result.replayed = true;
                return Ok(result);
            }
            MutationStart::Execute(transaction) => transaction,
        };

        let (project, mut current) = require_project_and_ticket(&transaction, &normalized.prefix, normalized.number)?;
        populate_ticket_details(&transaction, &project, &mut current)?;
        reject_archived_project(&project)?;
        if current.ticket.trashed_at.is_some() {
            return Err(CoreError::invalid("ref", "This ticket cannot be edited."));
        }
        if current.ticket.revision != normalized.expected_revision {
            return Err(CoreError::new(
                ErrorCode::RevisionConflict,
                "The ticket changed since it was loaded.",
                json!({
                    "expected_revision": normalized.expected_revision,
                    "current_revision": current.ticket.revision,
                    "current": current,
                }),
            ));
        }

        let stage = normalized.stage.unwrap_or(current.ticket.stage);
        let labels = normalized
            .label_ids
            .as_deref()
            .map(|ids| validate_label_ids(&transaction, &project, ids))
            .transpose()?;
        let (parent_number, parent_title) = match &normalized.parent_ref {
            Some(parent_ref) => {
                validate_parent(&transaction, &project, parent_ref.as_deref(), Some(normalized.number))?.unzip()
            }
            None => (
                current.ticket.parent_ref.as_deref().map(super::ticket_number),
                current.ticket.parent_title.clone(),
            ),
        };
        let changed = normalized
            .title
            .as_ref()
            .is_some_and(|title| title != &current.ticket.title)
            || stage != current.ticket.stage
            || normalized
                .description
                .as_ref()
                .is_some_and(|description| description != &current.description)
            || normalized
                .parent_ref
                .as_ref()
                .is_some_and(|parent_ref| parent_ref != &current.ticket.parent_ref)
            || labels.as_ref().is_some_and(|labels| labels != &current.ticket.labels);
        let description = normalized.description.unwrap_or(current.description);
        let ticket = if changed {
            let title = normalized.title.unwrap_or(current.ticket.title);
            let revision = Uuid::new_v4().to_string();
            let updated_at = now();
            transaction.execute(
                "UPDATE tasks SET title = ?1, description = ?2, stage = ?3, revision = ?4, updated_at = ?5, parent_number = ?6 WHERE project_id = ?7 AND number = ?8",
                params![title, description, stage.as_str(), revision, updated_at, parent_number, project.id, normalized.number],
            ).map_err(map_sql_error)?;
            if let Some(ids) = normalized.label_ids.as_deref() {
                replace_ticket_labels(&transaction, &project.id, normalized.number, ids)?;
            }
            TicketListItem {
                title,
                stage,
                parent_ref: normalized.parent_ref.unwrap_or(current.ticket.parent_ref),
                parent_title,
                labels: labels.unwrap_or(current.ticket.labels),
                revision,
                updated_at,
                ready: ticket_is_ready(stage, project.archived, false, current.ticket.blocked),
                ..current.ticket
            }
        } else {
            current.ticket
        };
        let result = TicketMutation {
            description,
            ticket,
            changed,
            replayed: false,
        };
        commit_optional_mutation(transaction, normalized.request_key.as_deref(), &fingerprint, result)
    }
}

pub(crate) fn revise_ticket(connection: &Connection, project_id: &str, number: i64, timestamp: &str) -> Result<()> {
    connection
        .prepare_cached("UPDATE tasks SET revision = ?1, updated_at = ?2 WHERE project_id = ?3 AND number = ?4")
        .map_err(map_sql_error)?
        .execute(params![Uuid::new_v4().to_string(), timestamp, project_id, number])
        .map_err(map_sql_error)?;
    Ok(())
}

#[derive(Serialize)]
struct NormalizedTicketCreate {
    request_key: String,
    operation: &'static str,
    project_prefix: ProjectPrefix,
    title: String,
    stage: Stage,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent_ref: Option<String>,
    label_ids: Vec<String>,
}

impl NormalizedTicketCreate {
    fn from_request(request: CreateTicket) -> Result<Self> {
        Ok(Self {
            request_key: normalize_key(request.request_key)?,
            operation: "task.create",
            project_prefix: normalize_prefix(&request.project_prefix)?,
            title: normalize_title(request.title)?,
            stage: request.stage.unwrap_or(Stage::Backlog),
            description: request.description,
            parent_ref: canonical_optional_ticket_ref(request.parent_ref.as_deref())?,
            label_ids: normalize_label_ids(request.label_ids.unwrap_or_default())?,
        })
    }
}

#[derive(Serialize)]
struct NormalizedTicketUpdate {
    request_key: Option<String>,
    operation: &'static str,
    reference: String,
    prefix: ProjectPrefix,
    number: i64,
    expected_revision: String,
    title: Option<String>,
    stage: Option<Stage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent_ref: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    label_ids: Option<Vec<String>>,
}

impl NormalizedTicketUpdate {
    fn from_request(request: UpdateTicket) -> Result<Self> {
        validate_expected_revision(&request.expected_revision)?;
        if request.input.title.is_none()
            && request.input.stage.is_none()
            && request.input.description.is_none()
            && request.input.parent_ref.is_none()
            && request.input.label_ids.is_none()
        {
            return Err(CoreError::invalid(
                "input",
                "Supply at least one ticket field to update.",
            ));
        }
        let (prefix, number) = normalize_ticket_reference(&request.reference)?;
        let reference = format!("{}-{number}", prefix.as_str());
        Ok(Self {
            request_key: request.request_key.map(normalize_key).transpose()?,
            operation: "task.update",
            reference,
            prefix,
            number,
            expected_revision: request.expected_revision,
            title: request.input.title.map(normalize_title).transpose()?,
            stage: request.input.stage,
            description: request.input.description,
            parent_ref: request
                .input
                .parent_ref
                .map(|value| canonical_optional_ticket_ref(value.as_deref()))
                .transpose()?,
            label_ids: request.input.label_ids.map(normalize_label_ids).transpose()?,
        })
    }
}

fn normalize_title(title: String) -> Result<String> {
    let title = title.trim().to_owned();
    if title.is_empty() {
        return Err(CoreError::invalid("title", "Ticket title cannot be blank."));
    }
    if title.contains(['\n', '\r']) {
        return Err(CoreError::invalid("title", "Ticket title must be a single line."));
    }
    Ok(title)
}
