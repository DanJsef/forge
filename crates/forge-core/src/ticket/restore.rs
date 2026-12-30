use std::collections::{BTreeMap, HashSet};

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;
use uuid::Uuid;

use super::details::{query_ticket, require_project_and_ticket};
use super::{TicketListItem, normalize_ticket_reference};
use crate::mutation::{
    MutationStart, begin_optional_mutation, commit_optional_mutation, fingerprint, normalize_key, now,
};
use crate::project::{Project, ProjectPrefix, reject_archived_project};
use crate::storage::map_sql_error;
use crate::{CoreError, ErrorCode, ForgeStore, Result};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct RestoreTicket {
    #[serde(rename = "ref")]
    #[ts(rename = "ref")]
    pub reference: String,
    pub expected_revision: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct RestoreTicketsInput {
    #[serde(alias = "tasks")]
    pub tickets: Vec<RestoreTicket>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct RestoreTickets {
    pub request_key: Option<String>,
    #[serde(alias = "tasks")]
    pub tickets: Vec<RestoreTicket>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RestoreResult {
    #[serde(alias = "tasks")]
    pub tickets: Vec<TicketListItem>,
    pub selected_refs: Vec<String>,
    pub affected_refs: Vec<String>,
    pub changed: bool,
    pub replayed: bool,
}

impl ForgeStore {
    pub fn restore_tickets(&self, request: RestoreTickets) -> Result<RestoreResult> {
        let normalized = NormalizedRestore::from_request(request)?;
        let fingerprint = fingerprint(&normalized)?;
        let mut connection = self.open_checked_connection()?;
        let transaction = match begin_optional_mutation::<RestoreResult>(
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

        let selected = validate_selection(&transaction, &normalized.tickets)?;
        validate_ancestry(&transaction, &selected)?;

        let timestamp = now();
        let mut affected_refs = Vec::new();
        for selection in &selected {
            if !selection.trashed {
                continue;
            }
            transaction
                .prepare_cached(
                    "UPDATE tasks SET trashed_at = NULL, revision = ?1, updated_at = ?2
                     WHERE project_id = ?3 AND number = ?4 AND trashed_at IS NOT NULL",
                )
                .map_err(map_sql_error)?
                .execute(params![
                    Uuid::new_v4().to_string(),
                    timestamp,
                    selection.project.id,
                    selection.number
                ])
                .map_err(map_sql_error)?;
            affected_refs.push(selection.reference.clone());
        }

        let mut tickets = Vec::with_capacity(selected.len());
        for selected_ticket in &selected {
            let ticket = query_ticket(&transaction, &selected_ticket.project, selected_ticket.number)?
                .ok_or_else(|| CoreError::storage_incompatible("A selected ticket disappeared."))?;
            tickets.push(ticket.ticket);
        }
        let result = RestoreResult {
            selected_refs: normalized.tickets.into_iter().map(|ticket| ticket.reference).collect(),
            changed: !affected_refs.is_empty(),
            affected_refs,
            tickets,
            replayed: false,
        };
        commit_optional_mutation(transaction, normalized.request_key.as_deref(), &fingerprint, result)
    }
}

#[derive(Serialize)]
struct NormalizedRestore {
    request_key: Option<String>,
    operation: &'static str,
    // Preserve historical request fingerprints across the terminology rename.
    #[serde(rename = "tasks")]
    tickets: Vec<NormalizedRestoreTicket>,
}

#[derive(Serialize)]
struct NormalizedRestoreTicket {
    reference: String,
    prefix: ProjectPrefix,
    number: i64,
    expected_revision: String,
}

impl NormalizedRestore {
    fn from_request(request: RestoreTickets) -> Result<Self> {
        if request.tickets.is_empty() {
            return Err(CoreError::invalid("tickets", "Select at least one ticket to restore."));
        }
        let mut tickets = request
            .tickets
            .into_iter()
            .map(|ticket| {
                if ticket.expected_revision.trim().is_empty() {
                    return Err(CoreError::invalid(
                        "expected_revision",
                        "Every selected ticket requires an expected revision.",
                    ));
                }
                let (prefix, number) = normalize_ticket_reference(&ticket.reference)?;
                Ok(NormalizedRestoreTicket {
                    reference: format!("{}-{number}", prefix.as_str()),
                    prefix,
                    number,
                    expected_revision: ticket.expected_revision,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        tickets.sort_unstable_by(|left, right| {
            left.prefix
                .as_str()
                .cmp(right.prefix.as_str())
                .then_with(|| left.number.cmp(&right.number))
        });
        if tickets.windows(2).any(|pair| pair[0].reference == pair[1].reference) {
            return Err(CoreError::invalid("tickets", "A ticket may only be selected once."));
        }
        Ok(Self {
            request_key: request.request_key.map(normalize_key).transpose()?,
            operation: "task.restore",
            tickets,
        })
    }
}

struct SelectedTicket {
    project: Project,
    number: i64,
    reference: String,
    parent_ref: Option<String>,
    trashed: bool,
}

fn validate_selection(connection: &Connection, requests: &[NormalizedRestoreTicket]) -> Result<Vec<SelectedTicket>> {
    let mut selected = Vec::with_capacity(requests.len());
    for request in requests {
        let (project, details) = require_project_and_ticket(connection, &request.prefix, request.number)?;
        reject_archived_project(&project)?;
        if details.ticket.revision != request.expected_revision {
            return Err(CoreError::new(
                ErrorCode::RevisionConflict,
                "A selected ticket changed since it was loaded.",
                json!({
                    "ref": request.reference,
                    "expected_revision": request.expected_revision,
                    "current_revision": details.ticket.revision,
                    "current": details,
                }),
            ));
        }
        selected.push(SelectedTicket {
            project,
            number: request.number,
            reference: details.ticket.reference,
            parent_ref: details.ticket.parent_ref,
            trashed: details.ticket.trashed_at.is_some(),
        });
    }
    Ok(selected)
}

fn validate_ancestry(connection: &Connection, selected: &[SelectedTicket]) -> Result<()> {
    let mut subtickets = selected
        .iter()
        .filter(|selection| selection.parent_ref.is_some())
        .peekable();
    if subtickets.peek().is_none() {
        return Ok(());
    }
    let selected_refs = selected
        .iter()
        .map(|selection| selection.reference.as_str())
        .collect::<HashSet<_>>();
    let mut missing = BTreeMap::new();

    for selection in subtickets {
        let mut parent_ref = selection.parent_ref.clone();
        let mut path = vec![selection.reference.clone()];
        while let Some(reference) = parent_ref {
            if let Some(position) = path.iter().position(|visited| visited == &reference) {
                path.push(reference);
                return Err(CoreError::new(
                    ErrorCode::DomainRestriction,
                    "The selected ticket hierarchy contains a cycle.",
                    json!({ "cycle_path": &path[position..] }),
                ));
            }
            let (_, number) = normalize_ticket_reference(&reference)?;
            let parent = query_ticket(connection, &selection.project, number)?
                .ok_or_else(|| CoreError::storage_incompatible("A selected ticket has a missing stored ancestor."))?;
            if parent.ticket.trashed_at.is_some() && !selected_refs.contains(reference.as_str()) {
                missing.insert(reference.clone(), parent.ticket.title);
            }
            path.push(reference);
            parent_ref = parent.ticket.parent_ref;
        }
    }

    if missing.is_empty() {
        return Ok(());
    }
    Err(CoreError::new(
        ErrorCode::DomainRestriction,
        "Restore the missing ancestors in the same selection.",
        json!({
            "field": "tickets",
            "missing_ancestors": missing.into_iter().map(|(reference, title)| json!({ "ref": reference, "title": title })).collect::<Vec<_>>()
        }),
    ))
}
