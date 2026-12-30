use std::collections::{BTreeMap, HashSet, btree_map::Entry};

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;

use super::details::{ticket_from_row, ticket_select};
use super::{TicketListItem, normalize_ticket_reference, ticket_number};
use crate::label::query_ticket_labels;
use crate::project::{normalize_prefix, require_project};
use crate::storage::map_sql_error;
use crate::{CoreError, ErrorCode, ForgeStore, Result};

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct TicketAncestors {
    pub project_prefix: String,
    pub ticket_refs: Vec<String>,
}

impl ForgeStore {
    /// Complete strict ancestors, deduplicated and ordered by ticket number, from one committed read.
    /// Requested tickets appear only if ancestors of another request. Any missing/trashed path fails.
    pub fn ticket_ancestors(&self, request: TicketAncestors) -> Result<Vec<TicketListItem>> {
        let prefix = normalize_prefix(&request.project_prefix)?;
        let numbers = request
            .ticket_refs
            .iter()
            .map(|reference| {
                let (ticket_prefix, number) = normalize_ticket_reference(reference)?;
                if ticket_prefix.as_str() != prefix.as_str() {
                    return Err(CoreError::new(
                        ErrorCode::InvalidInput,
                        "Context tickets must belong to the requested project.",
                        json!({ "field": "ticket_refs", "ref": reference, "project_prefix": prefix.as_str() }),
                    ));
                }
                Ok(number)
            })
            .collect::<Result<Vec<_>>>()?;
        let (tickets, ancestors) = self.read_snapshot(|db| {
            let project = require_project(db, &prefix)?;
            let mut tickets = BTreeMap::new();
            let mut ancestors = HashSet::new();
            let sql = format!("{} WHERE t.project_id = ?1 AND t.number = ?2", ticket_select(false));
            let mut statement = db.prepare(&sql).map_err(map_sql_error)?;
            for requested in numbers {
                let mut current = Some(requested);
                let mut path = HashSet::new();
                while let Some(number) = current {
                    if !path.insert(number) {
                        return Err(CoreError::storage_incompatible(
                            "A stored ticket hierarchy contains a cycle.",
                        ));
                    }
                    if number != requested {
                        ancestors.insert(number);
                    }
                    if let Entry::Vacant(entry) = tickets.entry(number) {
                        let mut ticket = statement
                            .query_row(params![project.id, number], ticket_from_row)
                            .optional()
                            .map_err(map_sql_error)?
                            .ok_or_else(|| {
                                CoreError::new(
                                    ErrorCode::NotFound,
                                    "A ticket required for ancestor context was not found.",
                                    json!({ "ref": format!("{}-{number}", prefix.as_str()) }),
                                )
                            })?;
                        if ticket.trashed_at.is_some() {
                            return Err(CoreError::new(
                                ErrorCode::TicketTrashed,
                                "A ticket required for ancestor context is in Trash.",
                                json!({ "ref": ticket.reference }),
                            ));
                        }
                        ticket.labels = query_ticket_labels(db, &project.id, number)?;
                        current = ticket.parent_ref.as_deref().map(ticket_number);
                        entry.insert(ticket);
                    } else {
                        // After the cycle check, a cached ticket belongs to a completed path.
                        break;
                    }
                }
            }
            Ok((tickets, ancestors))
        })?;
        Ok(tickets
            .into_iter()
            .filter_map(|(number, ticket)| ancestors.contains(&number).then_some(ticket))
            .collect())
    }
}
