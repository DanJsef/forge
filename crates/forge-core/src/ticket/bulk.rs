use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;

use rusqlite::Connection;

use super::details::{query_ticket, require_project_and_ticket};
use super::{Stage, TicketListItem, normalize_ticket_reference, revise_ticket};
use crate::label::{normalize_label_ids, validate_label_ids};
use crate::mutation::{MutationStart, begin_mutation, commit_mutation, fingerprint, normalize_key, now};
use crate::project::{Project, ProjectPrefix, reject_archived_project};
use crate::storage::map_sql_error;
use crate::{CoreError, ErrorCode, ForgeStore, Result};

pub const BULK_CHANGE_LIMIT: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct BulkChangeTicket {
    #[serde(rename = "ref")]
    #[ts(rename = "ref")]
    pub reference: String,
    pub expected_revision: String,
}

/// Exactly one change per bulk change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum BulkChange {
    SetStage { stage: Stage },
    AddLabel { label_id: String },
    RemoveLabel { label_id: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct BulkChangeTickets {
    pub request_key: String,
    pub tickets: Vec<BulkChangeTicket>,
    pub change: BulkChange,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BulkChangeResult {
    pub tickets: Vec<TicketListItem>,
    pub changed_refs: Vec<String>,
    pub replayed: bool,
}

impl ForgeStore {
    pub fn bulk_change_tickets(&self, request: BulkChangeTickets) -> Result<BulkChangeResult> {
        let normalized = NormalizedBulkChange::from_request(request)?;
        let fingerprint = fingerprint(&normalized)?;
        let mut connection = self.open_checked_connection()?;
        let transaction =
            match begin_mutation::<BulkChangeResult>(&mut connection, &normalized.request_key, &fingerprint)? {
                MutationStart::Replay(mut result) => {
                    result.replayed = true;
                    return Ok(result);
                }
                MutationStart::Execute(transaction) => transaction,
            };

        let (project, current) = load_bulk_tickets(&transaction, &normalized.tickets)?;

        if let BulkChange::AddLabel { label_id } | BulkChange::RemoveLabel { label_id } = &normalized.change {
            validate_label_ids(&transaction, &project, std::slice::from_ref(label_id))?;
        }
        let timestamp = now();
        let mut changed_refs = Vec::new();
        for (request, ticket) in normalized.tickets.iter().zip(&current) {
            if !apply_change(&transaction, &project.id, request.number, ticket, &normalized.change)? {
                continue;
            }
            revise_ticket(&transaction, &project.id, request.number, &timestamp)?;
            changed_refs.push(request.reference.clone());
        }

        let mut tickets = Vec::with_capacity(normalized.tickets.len());
        for request in &normalized.tickets {
            let ticket = query_ticket(&transaction, &project, request.number)?
                .ok_or_else(|| CoreError::storage_incompatible("A selected ticket disappeared."))?;
            tickets.push(ticket.ticket);
        }
        let result = BulkChangeResult {
            tickets,
            changed_refs,
            replayed: false,
        };
        commit_mutation(transaction, &normalized.request_key, &fingerprint, result)
    }
}

/// Loads the selection, rejecting it whole unless every ticket is active, in one unarchived project,
/// and at its expected revision.
pub(super) fn load_bulk_tickets(
    connection: &Connection,
    tickets: &[NormalizedBulkTicket],
) -> Result<(Project, Vec<TicketListItem>)> {
    let mut project = None;
    let mut current = Vec::with_capacity(tickets.len());
    let mut conflicts = Vec::new();
    for request in tickets {
        let (ticket_project, details) = require_project_and_ticket(connection, &request.prefix, request.number)?;
        reject_archived_project(&ticket_project)?;
        if details.ticket.trashed_at.is_some() {
            return Err(CoreError::new(
                ErrorCode::TicketTrashed,
                format!("{} is in the Trash and cannot be changed.", request.reference),
                json!({ "ref": request.reference }),
            ));
        }
        if details.ticket.revision != request.expected_revision {
            conflicts.push(request.reference.clone());
        }
        current.push(details.ticket);
        project.get_or_insert(ticket_project);
    }
    let project = project.ok_or_else(|| CoreError::invalid("tickets", "Select at least one ticket."))?;
    if !conflicts.is_empty() {
        return Err(CoreError::new(
            ErrorCode::RevisionConflict,
            "Some selected tickets changed since they were loaded.",
            json!({ "conflicting_refs": conflicts }),
        ));
    }
    Ok((project, current))
}

/// Applies the change to one ticket; returns false when the ticket already matches.
fn apply_change(
    connection: &Connection,
    project_id: &str,
    number: i64,
    ticket: &TicketListItem,
    change: &BulkChange,
) -> Result<bool> {
    let sql = match change {
        BulkChange::SetStage { stage } if ticket.stage != *stage => {
            "UPDATE tasks SET stage = ?3 WHERE project_id = ?1 AND number = ?2"
        }
        BulkChange::AddLabel { label_id } if !ticket.labels.iter().any(|label| &label.id == label_id) => {
            "INSERT INTO task_labels (project_id, task_number, label_id) VALUES (?1, ?2, ?3)"
        }
        BulkChange::RemoveLabel { label_id } if ticket.labels.iter().any(|label| &label.id == label_id) => {
            "DELETE FROM task_labels WHERE project_id = ?1 AND task_number = ?2 AND label_id = ?3"
        }
        _ => return Ok(false),
    };
    let value = match change {
        BulkChange::SetStage { stage } => stage.as_str().to_owned(),
        BulkChange::AddLabel { label_id } | BulkChange::RemoveLabel { label_id } => label_id.clone(),
    };
    connection
        .prepare_cached(sql)
        .map_err(map_sql_error)?
        .execute(params![project_id, number, value])
        .map_err(map_sql_error)?;
    Ok(true)
}

#[derive(Serialize)]
struct NormalizedBulkChange {
    request_key: String,
    operation: &'static str,
    tickets: Vec<NormalizedBulkTicket>,
    change: BulkChange,
}

#[derive(Serialize)]
pub(super) struct NormalizedBulkTicket {
    pub(super) reference: String,
    pub(super) prefix: ProjectPrefix,
    pub(super) number: i64,
    pub(super) expected_revision: String,
}

impl NormalizedBulkChange {
    fn from_request(request: BulkChangeTickets) -> Result<Self> {
        let tickets = normalize_bulk_tickets(request.tickets)?;
        Ok(Self {
            request_key: normalize_key(request.request_key)?,
            operation: "ticket.bulk-change",
            tickets,
            change: match request.change {
                BulkChange::AddLabel { label_id } => BulkChange::AddLabel {
                    label_id: normalize_label_ids(vec![label_id])?.remove(0),
                },
                BulkChange::RemoveLabel { label_id } => BulkChange::RemoveLabel {
                    label_id: normalize_label_ids(vec![label_id])?.remove(0),
                },
                change => change,
            },
        })
    }
}

pub(super) fn normalize_bulk_tickets(tickets: Vec<BulkChangeTicket>) -> Result<Vec<NormalizedBulkTicket>> {
    if tickets.is_empty() {
        return Err(CoreError::invalid("tickets", "Select at least one ticket."));
    }
    if tickets.len() > BULK_CHANGE_LIMIT {
        return Err(CoreError::invalid(
            "tickets",
            format!("A bulk change can include at most {BULK_CHANGE_LIMIT} tickets."),
        ));
    }
    let mut tickets = tickets
        .into_iter()
        .map(|ticket| {
            if ticket.expected_revision.trim().is_empty() {
                return Err(CoreError::invalid(
                    "expected_revision",
                    "Every selected ticket requires an expected revision.",
                ));
            }
            let (prefix, number) = normalize_ticket_reference(&ticket.reference)?;
            Ok(NormalizedBulkTicket {
                reference: format!("{}-{number}", prefix.as_str()),
                prefix,
                number,
                expected_revision: ticket.expected_revision,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    if tickets
        .windows(2)
        .any(|pair| pair[0].prefix.as_str() != pair[1].prefix.as_str())
    {
        return Err(CoreError::invalid(
            "tickets",
            "Every selected ticket must belong to one project.",
        ));
    }
    tickets.sort_unstable_by_key(|ticket| ticket.number);
    if tickets.windows(2).any(|pair| pair[0].number == pair[1].number) {
        return Err(CoreError::invalid("tickets", "A ticket may only be selected once."));
    }
    Ok(tickets)
}
