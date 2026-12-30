use std::collections::HashSet;

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;
use uuid::Uuid;

use super::blocking::DELETE_DEPENDENCY_EDGE;
use super::bulk::{load_bulk_tickets, normalize_bulk_tickets};
use super::details::{query_ticket, require_project_and_ticket};
use super::{BulkChangeTicket, TicketListItem, normalize_ticket_reference};
use super::{canonical_ticket_ref, normalize_affected_refs, revise_ticket, ticket_number};
use crate::mutation::{
    MutationStart, begin_mutation, begin_optional_mutation, commit_mutation, commit_optional_mutation, fingerprint,
    normalize_key, now, validate_expected_revision,
};
use crate::project::{Project, ProjectPrefix, reject_archived_project};
use crate::storage::{map_sql_error, query_all};
use crate::{CoreError, ErrorCode, ForgeStore, Result};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DependencyLink {
    pub blocker_ref: String,
    pub dependent_ref: String,
}

impl DependencyLink {
    fn endpoint_numbers(&self) -> [i64; 2] {
        [ticket_number(&self.blocker_ref), ticket_number(&self.dependent_ref)]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TrashScope {
    pub affected_refs: Vec<String>,
    pub removed_links: Vec<DependencyLink>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TrashPreview {
    pub root: TicketListItem,
    pub scope: TrashScope,
    pub subtree_count: u32,
    pub removed_link_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct TrashTicket {
    pub request_key: Option<String>,
    pub reference: String,
    pub expected_revision: String,
    pub expected_scope: Option<TrashScope>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TrashResult {
    pub root: TicketListItem,
    pub scope: TrashScope,
    pub subtree_count: u32,
    pub removed_link_count: u32,
    pub changed: bool,
    pub replayed: bool,
}

impl ForgeStore {
    pub fn preview_trash_ticket(&self, reference: &str, expected_revision: &str) -> Result<TrashPreview> {
        self.preview_trash_ticket_with_request_key(reference, expected_revision, None)
    }

    pub fn preview_trash_ticket_with_request_key(
        &self,
        reference: &str,
        expected_revision: &str,
        request_key: Option<String>,
    ) -> Result<TrashPreview> {
        let normalized = NormalizedTrashTicket::from_request(TrashTicket {
            request_key,
            reference: reference.to_owned(),
            expected_revision: expected_revision.to_owned(),
            expected_scope: None,
        })?;
        self.read_snapshot(|db| load_trash_preview(db, &normalized).map(|(_, preview)| preview))
    }

    pub fn trash_ticket(&self, request: TrashTicket) -> Result<TrashResult> {
        let normalized = NormalizedTrashTicket::from_request(request)?;
        let fingerprint = fingerprint(&normalized)?;
        let mut connection = self.open_checked_connection()?;
        let transaction = match begin_optional_mutation::<TrashResult>(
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

        let (project, preview) = load_trash_preview(&transaction, &normalized)?;
        let scope = preview.scope;
        if let Some(expected_scope) = normalized.expected_scope.as_ref()
            && expected_scope != &scope
        {
            return Err(CoreError::new(
                ErrorCode::RevisionConflict,
                "The trash scope changed since it was previewed.",
                json!({ "expected_scope": expected_scope, "current_scope": scope }),
            ));
        }

        let changed = !scope.affected_refs.is_empty();
        let root = if changed {
            apply_trash_scope(&transaction, &project, &scope)?;
            query_ticket(&transaction, &project, normalized.number)?
                .ok_or_else(|| CoreError::storage_incompatible("A trashed ticket disappeared."))?
                .ticket
        } else {
            preview.root
        };
        let result = TrashResult {
            subtree_count: preview.subtree_count,
            removed_link_count: preview.removed_link_count,
            root,
            scope,
            changed,
            replayed: false,
        };
        commit_optional_mutation(transaction, normalized.request_key.as_deref(), &fingerprint, result)
    }
}

/// Trash several roots and their subtickets as one change.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct TrashTickets {
    pub request_key: String,
    pub tickets: Vec<BulkChangeTicket>,
    pub expected_scope: TrashScope,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BulkTrashPreview {
    pub scope: TrashScope,
    pub selected_count: u32,
    pub subticket_count: u32,
    pub removed_link_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BulkTrashResult {
    pub scope: TrashScope,
    pub selected_count: u32,
    pub subticket_count: u32,
    pub removed_link_count: u32,
    pub replayed: bool,
}

impl ForgeStore {
    pub fn preview_trash_tickets(&self, tickets: Vec<BulkChangeTicket>) -> Result<BulkTrashPreview> {
        let tickets = normalize_bulk_tickets(tickets)?;
        self.read_snapshot(|db| load_bulk_trash_preview(db, &tickets).map(|(_, preview)| preview))
    }

    pub fn trash_tickets(&self, request: TrashTickets) -> Result<BulkTrashResult> {
        let normalized = NormalizedTrashTickets {
            request_key: normalize_key(request.request_key)?,
            operation: "ticket.bulk-trash",
            tickets: normalize_bulk_tickets(request.tickets)?,
            expected_scope: normalize_trash_scope(request.expected_scope)?,
        };
        let fingerprint = fingerprint(&normalized)?;
        let mut connection = self.open_checked_connection()?;
        let transaction =
            match begin_mutation::<BulkTrashResult>(&mut connection, &normalized.request_key, &fingerprint)? {
                MutationStart::Replay(mut result) => {
                    result.replayed = true;
                    return Ok(result);
                }
                MutationStart::Execute(transaction) => transaction,
            };
        let (project, preview) = load_bulk_trash_preview(&transaction, &normalized.tickets)?;
        if preview.scope != normalized.expected_scope {
            return Err(CoreError::new(
                ErrorCode::RevisionConflict,
                "The trash scope changed since it was previewed.",
                json!({ "expected_scope": normalized.expected_scope, "current_scope": preview.scope, "current": preview }),
            ));
        }
        apply_trash_scope(&transaction, &project, &preview.scope)?;
        let result = BulkTrashResult {
            scope: preview.scope,
            selected_count: preview.selected_count,
            subticket_count: preview.subticket_count,
            removed_link_count: preview.removed_link_count,
            replayed: false,
        };
        commit_mutation(transaction, &normalized.request_key, &fingerprint, result)
    }
}

#[derive(Serialize)]
struct NormalizedTrashTickets {
    request_key: String,
    operation: &'static str,
    tickets: Vec<super::bulk::NormalizedBulkTicket>,
    expected_scope: TrashScope,
}

fn load_bulk_trash_preview(
    connection: &Connection,
    tickets: &[super::bulk::NormalizedBulkTicket],
) -> Result<(Project, BulkTrashPreview)> {
    let (project, _) = load_bulk_tickets(connection, tickets)?;
    let roots = tickets.iter().map(|ticket| ticket.number).collect::<Vec<_>>();
    let scope = current_trash_scope(connection, &project, &roots)?;
    let preview = BulkTrashPreview {
        selected_count: roots.len() as u32,
        subticket_count: (scope.affected_refs.len() - roots.len()) as u32,
        removed_link_count: scope.removed_links.len() as u32,
        scope,
    };
    Ok((project, preview))
}

#[derive(Serialize)]
struct NormalizedTrashTicket {
    request_key: Option<String>,
    operation: &'static str,
    reference: String,
    prefix: ProjectPrefix,
    number: i64,
    expected_revision: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    expected_scope: Option<TrashScope>,
}

impl NormalizedTrashTicket {
    fn from_request(request: TrashTicket) -> Result<Self> {
        validate_expected_revision(&request.expected_revision)?;
        let (prefix, number) = normalize_ticket_reference(&request.reference)?;
        let reference = format!("{}-{number}", prefix.as_str());
        let expected_scope = request.expected_scope.map(normalize_trash_scope).transpose()?;
        Ok(Self {
            request_key: request.request_key.map(normalize_key).transpose()?,
            operation: "task.trash",
            reference,
            prefix,
            number,
            expected_revision: request.expected_revision,
            expected_scope,
        })
    }
}

fn normalize_trash_scope(mut scope: TrashScope) -> Result<TrashScope> {
    normalize_affected_refs(&mut scope.affected_refs)?;
    for link in &mut scope.removed_links {
        link.blocker_ref = canonical_ticket_ref(&link.blocker_ref)?;
        link.dependent_ref = canonical_ticket_ref(&link.dependent_ref)?;
    }
    scope.removed_links.sort_by_cached_key(DependencyLink::endpoint_numbers);
    scope.removed_links.dedup();
    Ok(scope)
}

fn load_trash_preview(connection: &Connection, request: &NormalizedTrashTicket) -> Result<(Project, TrashPreview)> {
    let (project, root) = require_project_and_ticket(connection, &request.prefix, request.number)?;
    reject_archived_project(&project)?;
    if root.ticket.revision != request.expected_revision {
        return Err(CoreError::new(
            ErrorCode::RevisionConflict,
            "The ticket changed since it was loaded.",
            json!({
                "ref": request.reference,
                "expected_revision": request.expected_revision,
                "current_revision": root.ticket.revision,
                "current": root,
            }),
        ));
    }
    let roots: &[i64] = if root.ticket.trashed_at.is_some() {
        &[]
    } else {
        &[request.number]
    };
    let scope = current_trash_scope(connection, &project, roots)?;
    let preview = TrashPreview {
        subtree_count: scope.affected_refs.len() as u32,
        removed_link_count: scope.removed_links.len() as u32,
        root: root.ticket,
        scope,
    };
    Ok((project, preview))
}

fn current_trash_scope(connection: &Connection, project: &Project, root_numbers: &[i64]) -> Result<TrashScope> {
    if root_numbers.is_empty() {
        return Ok(TrashScope {
            affected_refs: vec![],
            removed_links: vec![],
        });
    }
    let roots = std::iter::repeat_n("?", root_numbers.len())
        .collect::<Vec<_>>()
        .join(",");
    // UNION, not UNION ALL: a selected root inside another root's subtree is listed once.
    // CROSS JOIN makes SQLite look up each parent's children by index; otherwise it may scan the project per parent.
    let sql = format!(
        "WITH RECURSIVE subtree(number) AS (
                SELECT number FROM tasks WHERE project_id = ?1 AND number IN ({roots}) AND trashed_at IS NULL
                UNION
                SELECT child.number FROM subtree parent CROSS JOIN tasks child
                WHERE child.project_id = ?1 AND child.parent_number = parent.number AND child.trashed_at IS NULL
             ) SELECT number FROM subtree ORDER BY number"
    );
    let values = std::iter::once(&project.id as &dyn rusqlite::ToSql)
        .chain(root_numbers.iter().map(|n| n as &dyn rusqlite::ToSql));
    let numbers: Vec<i64> = query_all(connection, &sql, rusqlite::params_from_iter(values), |row| row.get(0))?;
    let affected_refs = numbers
        .iter()
        .map(|number| format!("{}-{number}", project.prefix))
        .collect::<Vec<_>>();
    if numbers.is_empty() {
        return Ok(TrashScope {
            affected_refs,
            removed_links: vec![],
        });
    }
    let placeholders = std::iter::repeat_n("?", numbers.len()).collect::<Vec<_>>().join(",");
    let sql = format!(
        "SELECT blocker_number, dependent_number FROM dependencies
         WHERE project_id = ? AND (blocker_number IN ({placeholders}) OR dependent_number IN ({placeholders}))
         ORDER BY blocker_number, dependent_number"
    );
    let numbers = numbers.iter().map(|n| n as &dyn rusqlite::ToSql);
    let values = std::iter::once(&project.id as &dyn rusqlite::ToSql)
        .chain(numbers.clone())
        .chain(numbers);
    let removed_links = query_all(connection, &sql, rusqlite::params_from_iter(values), |row| {
        Ok(DependencyLink {
            blocker_ref: format!("{}-{}", project.prefix, row.get::<_, i64>(0)?),
            dependent_ref: format!("{}-{}", project.prefix, row.get::<_, i64>(1)?),
        })
    })?;
    Ok(TrashScope {
        affected_refs,
        removed_links,
    })
}

fn apply_trash_scope(connection: &Connection, project: &Project, scope: &TrashScope) -> Result<()> {
    let affected = scope
        .affected_refs
        .iter()
        .map(|reference| ticket_number(reference))
        .collect::<HashSet<_>>();
    let surviving_endpoints = scope
        .removed_links
        .iter()
        .flat_map(DependencyLink::endpoint_numbers)
        .filter(|number| !affected.contains(number))
        .collect::<HashSet<_>>();
    let timestamp = now();
    let mut trash_ticket = connection
        .prepare(
            "UPDATE tasks SET trashed_at = ?1, revision = ?2, updated_at = ?1 WHERE project_id = ?3 AND number = ?4 AND trashed_at IS NULL",
        )
        .map_err(map_sql_error)?;
    for number in &affected {
        trash_ticket
            .execute(params![timestamp, Uuid::new_v4().to_string(), project.id, number])
            .map_err(map_sql_error)?;
    }
    for number in surviving_endpoints {
        revise_ticket(connection, &project.id, number, &timestamp)?;
    }
    if scope.removed_links.is_empty() {
        return Ok(());
    }
    let mut delete_edge = connection.prepare(DELETE_DEPENDENCY_EDGE).map_err(map_sql_error)?;
    for [blocker, dependent] in scope.removed_links.iter().map(DependencyLink::endpoint_numbers) {
        delete_edge
            .execute(params![project.id, blocker, dependent])
            .map_err(map_sql_error)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_trash_scope_orders_links_by_numeric_endpoints_and_deduplicates() {
        let link = |blocker: &str, dependent: &str| DependencyLink {
            blocker_ref: blocker.into(),
            dependent_ref: dependent.into(),
        };
        let scope = normalize_trash_scope(TrashScope {
            affected_refs: vec![],
            removed_links: vec![
                link("AT-10", "AT-1"),
                link("at-2", "AT-11"),
                link("AT-2", "AT-3"),
                link("AT-2", "AT-11"),
            ],
        })
        .unwrap();
        assert_eq!(
            scope.removed_links,
            [link("AT-2", "AT-3"), link("AT-2", "AT-11"), link("AT-10", "AT-1")]
        );
    }
}
