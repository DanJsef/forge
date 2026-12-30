use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;

use crate::error::ErrorCode;
use crate::label::TicketLabel;
use crate::project::{ProjectPrefix, normalize_prefix, query_project, reject_archived_project};
use crate::storage::map_sql_error;
use crate::{CoreError, Result};

mod ancestors;
mod blocking;
mod bulk;
mod change;
mod details;
mod discovery;
mod hierarchy;
mod restore;
mod trash;

pub use ancestors::TicketAncestors;
pub use blocking::{ChangeDependency, DependencyMutation};
pub use bulk::{BULK_CHANGE_LIMIT, BulkChange, BulkChangeResult, BulkChangeTicket, BulkChangeTickets};
pub(crate) use change::revise_ticket;
pub use change::{
    CreateTicket, CreateTicketInput, TicketCreateResult, TicketMutation, UpdateTicket, UpdateTicketInput,
};
pub use details::TicketSummary;
pub use discovery::{
    CountTicketsByStage, FindTickets, ListTickets, SortDirection, StageTotals, TicketPage, TicketSort,
    WorkGroupDiscoveryTicket,
};
pub use restore::{RestoreResult, RestoreTicket, RestoreTickets, RestoreTicketsInput};
pub use trash::{
    BulkTrashPreview, BulkTrashResult, DependencyLink, TrashPreview, TrashResult, TrashScope, TrashTicket, TrashTickets,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum Stage {
    Backlog,
    #[serde(rename = "to-do")]
    #[ts(rename = "to-do")]
    Todo,
    InProgress,
    Done,
    Canceled,
}

impl Stage {
    fn as_str(self) -> &'static str {
        match self {
            Self::Backlog => "backlog",
            Self::Todo => "to-do",
            Self::InProgress => "in-progress",
            Self::Done => "done",
            Self::Canceled => "canceled",
        }
    }

    fn satisfies_dependencies(self) -> bool {
        matches!(self, Self::Done | Self::Canceled)
    }

    fn parse(value: &str) -> Result<Self> {
        let name = serde::de::value::StrDeserializer::<serde::de::value::Error>::new(value);
        Self::deserialize(name)
            .map_err(|_| CoreError::storage_incompatible("A stored ticket has an unsupported stage."))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TicketListItem {
    #[serde(rename = "ref")]
    #[ts(rename = "ref")]
    pub reference: String,
    pub project_prefix: String,
    pub title: String,
    pub stage: Stage,
    pub parent_ref: Option<String>,
    #[serde(default)]
    pub parent_title: Option<String>,
    #[serde(default)]
    #[serde(alias = "direct_subtask_count")]
    pub direct_subticket_count: u32,
    pub labels: Vec<TicketLabel>,
    pub ready: bool,
    pub blocked: bool,
    pub revision: String,
    pub created_at: String,
    pub updated_at: String,
    pub trashed_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TicketDetails {
    #[serde(flatten)]
    #[ts(flatten)]
    #[serde(alias = "task")]
    pub ticket: TicketListItem,
    pub description: Option<String>,
    pub blocker_refs: Vec<String>,
    pub dependent_refs: Vec<String>,
    pub unmet_blocker_refs: Vec<String>,
    #[serde(default)]
    pub ancestor_refs: Vec<String>,
}

pub(crate) fn normalize_affected_refs(references: &mut Vec<String>) -> Result<()> {
    for reference in references.iter_mut() {
        *reference = canonical_ticket_ref(reference)?;
    }
    references.sort_by_cached_key(|reference| ticket_number(reference));
    references.dedup();
    Ok(())
}

pub(crate) fn canonical_optional_ticket_ref(reference: Option<&str>) -> Result<Option<String>> {
    reference.map(canonical_ticket_ref).transpose()
}

pub(crate) fn canonical_ticket_ref(reference: &str) -> Result<String> {
    let (prefix, number) = normalize_ticket_reference(reference)?;
    Ok(format!("{}-{number}", prefix.as_str()))
}

pub(crate) fn normalize_ticket_reference(reference: &str) -> Result<(ProjectPrefix, i64)> {
    let invalid_reference = || CoreError::invalid("ref", "A complete ticket reference such as AT-1 is required.");
    let (prefix, number) = reference.trim().split_once('-').ok_or_else(invalid_reference)?;
    if number.starts_with('0') || !number.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(invalid_reference());
    }
    let number = number.parse::<i64>().map_err(|_| invalid_reference())?;
    Ok((normalize_prefix(prefix)?, number))
}

pub(crate) fn ticket_number(reference: &str) -> i64 {
    reference
        .rsplit_once('-')
        .and_then(|(_, number)| number.parse().ok())
        .expect("stored ticket refs are canonical")
}

pub(crate) struct TicketContext {
    pub(crate) project_id: String,
    pub(crate) number: i64,
    pub(crate) reference: String,
}

pub(crate) enum TicketChildAccess {
    Read { include_trash: bool },
    Write { entity_plural: &'static str },
}

pub(crate) fn entity_not_found(entity: &str, id: &str) -> CoreError {
    CoreError::new(ErrorCode::NotFound, format!("{entity} not found."), json!({ "id": id }))
}

pub(crate) fn resolve_ticket_child_access(
    connection: &Connection,
    reference: &str,
    access: TicketChildAccess,
) -> Result<TicketContext> {
    let (prefix, number) = normalize_ticket_reference(reference)?;
    let reference = format!("{}-{number}", prefix.as_str());
    let project = query_project(connection, prefix.as_str())?.ok_or_else(|| entity_not_found("Ticket", &reference))?;
    let trashed: bool = connection
        .query_row(
            "SELECT trashed_at IS NOT NULL FROM tasks WHERE project_id = ?1 AND number = ?2",
            params![project.id, number],
            |row| row.get(0),
        )
        .optional()
        .map_err(map_sql_error)?
        .ok_or_else(|| entity_not_found("Ticket", &reference))?;
    match access {
        TicketChildAccess::Read { include_trash } => {
            if trashed && !include_trash {
                return Err(entity_not_found("Ticket", &reference));
            }
        }
        TicketChildAccess::Write { entity_plural } => {
            reject_archived_project(&project)?;
            if trashed {
                return Err(CoreError::invalid(
                    "ticket_ref",
                    format!("{entity_plural} on a ticket in Trash are read-only."),
                ));
            }
        }
    }
    Ok(TicketContext {
        project_id: project.id,
        number,
        reference,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_affected_refs_orders_canonical_refs_by_number() {
        let mut refs = [" at-10 ", "AT-2", "AT-10", "AT-1"].map(String::from).to_vec();
        normalize_affected_refs(&mut refs).unwrap();
        assert_eq!(refs, ["AT-1", "AT-2", "AT-10"]);
    }

    #[test]
    fn stored_stage_round_trips_and_rejects_unknown_names() {
        for stage in [
            Stage::Backlog,
            Stage::Todo,
            Stage::InProgress,
            Stage::Done,
            Stage::Canceled,
        ] {
            assert_eq!(Stage::parse(stage.as_str()).unwrap(), stage);
        }
        for invalid in ["todo", "Done", " done", ""] {
            let error = Stage::parse(invalid).unwrap_err();
            assert_eq!(error.code(), crate::ErrorCode::StorageIncompatible);
            assert_eq!(error.message, "A stored ticket has an unsupported stage.");
        }
    }

    #[test]
    fn normalize_ticket_reference_requires_a_canonical_positive_number() {
        for reference in [
            "AT",
            "AT-",
            "AT-0",
            "AT-01",
            "AT-+1",
            "AT--1",
            "AT-9223372036854775808",
            "!-0",
        ] {
            let error = normalize_ticket_reference(reference).err().unwrap();
            assert_eq!(error.details["field"], "ref", "{reference}");
        }
        let (prefix, number) = normalize_ticket_reference(" at-9223372036854775807 ").unwrap();
        assert_eq!((prefix.as_str(), number), ("AT", i64::MAX));
        assert_eq!(
            normalize_ticket_reference("!-1").err().unwrap().details["field"],
            "prefix"
        );
    }
}
