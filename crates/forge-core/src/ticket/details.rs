use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;

use super::blocking::{UNMET_BLOCKER_PREDICATE, query_dependency_refs};
use super::hierarchy::query_ancestor_refs;
use super::{Stage, TicketDetails, TicketListItem, normalize_ticket_reference, ticket_number};
use crate::label::query_ticket_labels;
use crate::project::{Project, ProjectPrefix, normalize_prefix, query_project, require_project};
use crate::storage::map_sql_error;
use crate::{CoreError, ErrorCode, ForgeStore, Result};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TicketSummary {
    pub ticket_count: u32,
    pub ready_count: u32,
}

pub(super) fn ticket_select(include_description: bool) -> String {
    let description = if include_description { ", t.description" } else { "" };
    format!(
        "SELECT t.number, t.title, t.stage, t.revision, t.created_at, t.updated_at, t.trashed_at, p.prefix, p.archived,
         t.parent_number, parent.title,
         (SELECT COUNT(*) FROM tasks child WHERE child.project_id = t.project_id AND child.parent_number = t.number AND child.trashed_at IS NULL),
         EXISTS(SELECT 1 FROM dependencies d JOIN tasks blocker ON blocker.project_id = d.project_id AND blocker.number = d.blocker_number WHERE d.project_id = t.project_id AND d.dependent_number = t.number AND {UNMET_BLOCKER_PREDICATE})
         {description}
         FROM tasks t JOIN projects p ON p.id = t.project_id
         LEFT JOIN tasks parent ON parent.project_id = t.project_id AND parent.number = t.parent_number"
    )
}

impl ForgeStore {
    pub fn get_ticket(&self, reference: &str) -> Result<TicketDetails> {
        self.get_ticket_checked(reference, false)
    }

    pub fn get_ticket_including_trash(&self, reference: &str) -> Result<TicketDetails> {
        self.get_ticket_checked(reference, true)
    }

    fn get_ticket_checked(&self, reference: &str, include_trash: bool) -> Result<TicketDetails> {
        let (prefix, number) = normalize_ticket_reference(reference)?;
        self.read_snapshot(|db| {
            let (project, mut ticket) = require_project_and_ticket(db, &prefix, number)?;
            if ticket.ticket.trashed_at.is_some() && !include_trash {
                return Err(CoreError::new(
                    ErrorCode::TicketTrashed,
                    "Ticket is in trash. Use include-trash to inspect it.",
                    json!({ "ref": ticket.ticket.reference }),
                ));
            }
            populate_ticket_details(db, &project, &mut ticket)?;
            Ok(ticket)
        })
    }

    /// Unfiltered committed counts for the desktop header; independent of list pagination.
    pub fn ticket_summary(&self, project_prefix: &str) -> Result<TicketSummary> {
        let prefix = normalize_prefix(project_prefix)?;
        self.read_snapshot(|db| {
            let project = require_project(db, &prefix)?;
            let mut statement = db
                .prepare(&format!(
                    "{} WHERE t.project_id = ?1 AND t.trashed_at IS NULL",
                    ticket_select(false)
                ))
                .map_err(map_sql_error)?;
            let mut summary = TicketSummary {
                ticket_count: 0,
                ready_count: 0,
            };
            for row in statement
                .query_map(params![project.id], ticket_from_row)
                .map_err(map_sql_error)?
            {
                let ticket = row.map_err(map_sql_error)?;
                summary.ticket_count += 1;
                if ticket.ready {
                    summary.ready_count += 1;
                }
            }
            Ok(summary)
        })
    }
}

pub(super) fn require_project_and_ticket(
    connection: &Connection,
    prefix: &ProjectPrefix,
    number: i64,
) -> Result<(Project, TicketDetails)> {
    let prefix = prefix.as_str();
    let not_found = || CoreError::ticket_not_found(prefix, number);
    let project = query_project(connection, prefix)?.ok_or_else(not_found)?;
    let ticket = query_ticket(connection, &project, number)?.ok_or_else(not_found)?;
    Ok((project, ticket))
}

pub(super) fn query_ticket(connection: &Connection, project: &Project, number: i64) -> Result<Option<TicketDetails>> {
    let mut ticket = connection
        .query_row(
            &format!("{} WHERE t.project_id = ?1 AND t.number = ?2", ticket_select(true)),
            params![project.id, number],
            ticket_details_from_row,
        )
        .optional()
        .map_err(map_sql_error)?;
    if let Some(ticket) = ticket.as_mut() {
        ticket.ticket.labels = query_ticket_labels(connection, &project.id, number)?;
    }
    Ok(ticket)
}

pub(super) fn ticket_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TicketListItem> {
    let number: i64 = row.get(0)?;
    let stage: String = row.get(2)?;
    let stage = Stage::parse(&stage)
        .map_err(|error| rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(error)))?;
    let mut prefix: String = row.get(7)?;
    prefix.make_ascii_uppercase();
    let archived: bool = row.get(8)?;
    let trashed_at: Option<String> = row.get(6)?;
    let parent_number: Option<i64> = row.get(9)?;
    let blocked: bool = row.get(12)?;
    Ok(TicketListItem {
        reference: format!("{prefix}-{number}"),
        title: row.get(1)?,
        stage,
        parent_ref: parent_number.map(|number| format!("{prefix}-{number}")),
        project_prefix: prefix,
        parent_title: row.get(10)?,
        direct_subticket_count: row.get(11)?,
        labels: vec![],
        ready: ticket_is_ready(stage, archived, trashed_at.is_some(), blocked),
        blocked,
        revision: row.get(3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
        trashed_at,
    })
}

pub(super) fn ticket_details_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TicketDetails> {
    Ok(TicketDetails {
        ticket: ticket_from_row(row)?,
        description: row.get(13)?,
        blocker_refs: vec![],
        dependent_refs: vec![],
        unmet_blocker_refs: vec![],
        ancestor_refs: vec![],
    })
}

pub(super) fn populate_ticket_details(
    connection: &Connection,
    project: &Project,
    ticket: &mut TicketDetails,
) -> Result<()> {
    ticket.ancestor_refs = query_ancestor_refs(connection, project, ticket.ticket.parent_ref.as_deref())?;
    let (blocker_refs, dependent_refs, unmet_blocker_refs) =
        query_dependency_refs(connection, project, ticket_number(&ticket.ticket.reference))?;
    ticket.blocker_refs = blocker_refs;
    ticket.dependent_refs = dependent_refs;
    ticket.unmet_blocker_refs = unmet_blocker_refs;
    Ok(())
}

pub(super) fn ticket_is_ready(stage: Stage, project_archived: bool, trashed: bool, blocked: bool) -> bool {
    stage == Stage::Todo && !project_archived && !trashed && !blocked
}
