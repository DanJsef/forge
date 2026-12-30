use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;
use unicode_casefold::UnicodeCaseFold;

use super::details::{ticket_details_from_row, ticket_from_row, ticket_select};
use super::{Stage, TicketListItem, normalize_ticket_reference, ticket_number};
use crate::label::query_project_ticket_labels;
use crate::mutation::fingerprint;
use crate::project::{Project, normalize_prefix, require_project};
use crate::storage::{begin_read, commit, map_sql_error, query_all};
use crate::{CoreError, ErrorCode, ForgeStore, Result};

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ListTickets {
    pub project_prefix: String,
    pub cursor: Option<String>,
    pub limit: Option<u16>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum TicketSort {
    #[default]
    CreatedAt,
    UpdatedAt,
    Title,
    Stage,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum SortDirection {
    Asc,
    #[default]
    Desc,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct FindTickets {
    pub project_prefix: String,
    #[serde(default)]
    #[ts(optional)]
    pub search: Option<String>,
    #[serde(default)]
    pub stages: Vec<Stage>,
    #[serde(default)]
    pub label_ids: Vec<String>,
    #[serde(default)]
    #[ts(optional)]
    pub parent_ref: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub descendants_of: Option<String>,
    #[serde(default)]
    pub roots: bool,
    #[serde(default)]
    #[ts(optional)]
    pub ready: Option<bool>,
    #[serde(default)]
    #[ts(optional)]
    pub blocked: Option<bool>,
    #[serde(default)]
    pub trash: bool,
    #[serde(default)]
    pub sort: TicketSort,
    #[serde(default)]
    pub direction: SortDirection,
    #[serde(default)]
    #[ts(optional)]
    pub cursor: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub limit: Option<u16>,
    #[serde(default)]
    pub search_references: bool,
}

impl FindTickets {
    pub fn for_project(project_prefix: impl Into<String>) -> Self {
        Self {
            project_prefix: project_prefix.into(),
            search: None,
            stages: vec![],
            label_ids: vec![],
            parent_ref: None,
            descendants_of: None,
            roots: false,
            ready: None,
            blocked: None,
            trash: false,
            sort: TicketSort::default(),
            direction: SortDirection::default(),
            cursor: None,
            limit: None,
            search_references: false,
        }
    }

    fn baseline(request: ListTickets, trash: bool) -> Self {
        Self {
            cursor: request.cursor,
            limit: request.limit,
            trash,
            ..Self::for_project(request.project_prefix)
        }
    }
}

/// The ticket query's filters, without cursor, limit or sort.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct CountTicketsByStage {
    pub project_prefix: String,
    #[serde(default)]
    #[ts(optional)]
    pub search: Option<String>,
    #[serde(default)]
    pub stages: Vec<Stage>,
    #[serde(default)]
    pub label_ids: Vec<String>,
    #[serde(default)]
    #[ts(optional)]
    pub parent_ref: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub descendants_of: Option<String>,
    #[serde(default)]
    pub roots: bool,
    #[serde(default)]
    #[ts(optional)]
    pub ready: Option<bool>,
    #[serde(default)]
    #[ts(optional)]
    pub blocked: Option<bool>,
    #[serde(default)]
    pub trash: bool,
    #[serde(default)]
    pub search_references: bool,
}

impl CountTicketsByStage {
    pub fn for_project(project_prefix: impl Into<String>) -> Self {
        serde_json::from_value(json!({ "project_prefix": project_prefix.into() })).expect("minimal stage-totals query")
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct StageTotals {
    pub backlog: u32,
    #[serde(rename = "to-do")]
    #[ts(rename = "to-do")]
    pub todo: u32,
    #[serde(rename = "in-progress")]
    #[ts(rename = "in-progress")]
    pub in_progress: u32,
    pub done: u32,
    pub canceled: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TicketPage {
    #[serde(alias = "tasks")]
    pub tickets: Vec<TicketListItem>,
    pub next_cursor: Option<String>,
}

pub struct WorkGroupDiscoveryTicket {
    pub ticket: TicketListItem,
    pub blocker_refs: Vec<String>,
}

impl ForgeStore {
    /// One read transaction keeps ticket stages, labels and blocker membership consistent for the picker.
    pub fn work_group_discovery_tickets(&self, prefix: &str) -> Result<Vec<WorkGroupDiscoveryTicket>> {
        let prefix = normalize_prefix(prefix)?;
        self.read_snapshot(|db| {
            let project = require_project(db, &prefix)?;
            if project.archived {
                return Ok(vec![]);
            }
            let selection = format!(
                "{} WHERE t.project_id = ?1 AND t.trashed_at IS NULL ORDER BY t.created_at, t.number",
                ticket_select(false)
            );
            let tickets: Vec<_> = query_all(db, &selection, [&project.id], ticket_from_row)?;
            let mut labels = query_project_ticket_labels(db, &project.id)?;
            let edges: Vec<_> = query_all(
                db,
                "SELECT dependent_number, blocker_number FROM dependencies WHERE project_id=?1",
                [&project.id],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
            )?;
            let mut blockers = HashMap::<_, Vec<_>>::new();
            for (dependent, blocker) in edges {
                blockers
                    .entry(dependent)
                    .or_default()
                    .push(format!("{}-{blocker}", project.prefix));
            }
            Ok(tickets
                .into_iter()
                .map(|mut ticket| {
                    let number = ticket_number(&ticket.reference);
                    ticket.labels = labels.remove(&number).unwrap_or_default();
                    WorkGroupDiscoveryTicket {
                        ticket,
                        blocker_refs: blockers.remove(&number).unwrap_or_default(),
                    }
                })
                .collect())
        })
    }

    pub fn list_tickets(&self, request: ListTickets) -> Result<TicketPage> {
        self.find_tickets(FindTickets::baseline(request, false))
    }

    pub fn list_trashed_tickets(&self, project_prefix: &str) -> Result<TicketPage> {
        self.list_trashed_tickets_page(ListTickets {
            project_prefix: project_prefix.to_owned(),
            cursor: None,
            limit: Some(crate::cursor::MAX_PAGE_LIMIT),
        })
    }

    pub fn list_trashed_tickets_page(&self, request: ListTickets) -> Result<TicketPage> {
        self.find_tickets(FindTickets::baseline(request, true))
    }

    pub fn count_tickets_by_stage(&self, request: CountTicketsByStage) -> Result<StageTotals> {
        let mut query = FindTickets {
            search: request.search,
            stages: request.stages,
            label_ids: request.label_ids,
            parent_ref: request.parent_ref,
            descendants_of: request.descendants_of,
            roots: request.roots,
            ready: request.ready,
            blocked: request.blocked,
            trash: request.trash,
            search_references: request.search_references,
            ..FindTickets::for_project(request.project_prefix)
        };
        normalize_query(&mut query)?;
        let mut totals = StageTotals::default();
        for ticket in self.matching_tickets(&query)? {
            *match ticket.stage {
                Stage::Backlog => &mut totals.backlog,
                Stage::Todo => &mut totals.todo,
                Stage::InProgress => &mut totals.in_progress,
                Stage::Done => &mut totals.done,
                Stage::Canceled => &mut totals.canceled,
            } += 1;
        }
        Ok(totals)
    }

    pub fn find_tickets(&self, mut request: FindTickets) -> Result<TicketPage> {
        normalize_query(&mut request)?;
        let limit = crate::cursor::validate_page_limit(request.limit.unwrap_or(50))?;
        let signature = ticket_query_signature(&request)?;
        let cursor = request
            .cursor
            .as_deref()
            .map(|cursor| decode_query_cursor(cursor, &signature, request.sort))
            .transpose()?;
        let compare_positions = |left: &TicketPosition, right: &TicketPosition| match request.direction {
            SortDirection::Asc => left.cmp(right),
            SortDirection::Desc => right.cmp(left),
        };
        let mut positioned = self
            .matching_tickets(&request)?
            .into_iter()
            .map(|ticket| (ticket_position(&ticket, request.sort), ticket))
            .filter(|(position, _)| {
                cursor
                    .as_ref()
                    .is_none_or(|cursor| compare_positions(position, cursor).is_gt())
            })
            .collect::<Vec<_>>();
        positioned.sort_unstable_by(|(left, _), (right, _)| compare_positions(left, right));
        let next_cursor =
            crate::cursor::truncate_page(&mut positioned, limit).map(|(last, _)| encode_query_cursor(&signature, last));
        let tickets = positioned.into_iter().map(|(_, ticket)| ticket).collect();
        Ok(TicketPage { tickets, next_cursor })
    }

    /// Every ticket matching a normalized query's filters, unsorted.
    fn matching_tickets(&self, request: &FindTickets) -> Result<Vec<TicketListItem>> {
        let prefix = normalize_prefix(&request.project_prefix)?;
        let mut connection = self.open_checked_connection()?;
        let transaction = begin_read(&mut connection)?;
        let project = require_project(&transaction, &prefix)?;
        let parent_number = validate_list_target(&transaction, &project, request.parent_ref.as_deref(), "parent_ref")?;
        let descendant_number = validate_list_target(
            &transaction,
            &project,
            request.descendants_of.as_deref(),
            "descendants_of",
        )?;
        let mut candidates: Vec<_> = query_all(
            &transaction,
            &format!(
                "{} WHERE t.project_id = ?1 AND (t.trashed_at IS NOT NULL) = ?2",
                ticket_select(true)
            ),
            params![project.id, request.trash],
            ticket_details_from_row,
        )?;
        let mut labels_by_ticket = query_project_ticket_labels(&transaction, &project.id)?;
        for ticket in &mut candidates {
            let number = ticket_number(&ticket.ticket.reference);
            ticket.ticket.labels = labels_by_ticket.remove(&number).unwrap_or_default();
        }
        let parent_by_number = if descendant_number.is_some() {
            query_ticket_parents(&transaction, &project.id)?
        } else {
            HashMap::new()
        };
        commit(transaction)?;
        let search = request.search.as_deref();
        let required_labels = request.label_ids.iter().collect::<HashSet<_>>();
        Ok(candidates
            .into_iter()
            .filter(|details| {
                let ticket = &details.ticket;
                let matches_search = search.is_none_or(|needle| {
                    casefold(&ticket.title).contains(needle)
                        || details
                            .description
                            .as_deref()
                            .is_some_and(|description| casefold(description).contains(needle))
                        || (request.search_references && casefold(&ticket.reference).contains(needle))
                });
                matches_search
                    && (request.stages.is_empty() || request.stages.contains(&ticket.stage))
                    && has_required_labels(ticket, &required_labels)
                    && parent_number
                        .is_none_or(|parent| ticket.parent_ref.as_deref().map(ticket_number) == Some(parent))
                    && descendant_number.is_none_or(|ancestor| {
                        is_descendant(ticket_number(&ticket.reference), ancestor, &parent_by_number)
                    })
                    && (!request.roots || ticket.parent_ref.is_none())
                    && request.ready.is_none_or(|ready| ticket.ready == ready)
                    && request.blocked.is_none_or(|blocked| ticket.blocked == blocked)
            })
            .map(|details| details.ticket)
            .collect())
    }
}

/// Validates and canonicalizes the filters shared by the ticket query and its stage totals.
fn normalize_query(request: &mut FindTickets) -> Result<()> {
    let prefix = normalize_prefix(&request.project_prefix)?;
    request.project_prefix = prefix.as_str().to_owned();
    let hierarchy_filters = usize::from(request.parent_ref.is_some())
        + usize::from(request.descendants_of.is_some())
        + usize::from(request.roots);
    if hierarchy_filters > 1 {
        return Err(CoreError::invalid(
            "hierarchy",
            "Use only one of parent_ref, descendants_of, or roots.",
        ));
    }
    request.parent_ref = request
        .parent_ref
        .as_deref()
        .map(|reference| normalize_filter_ref(reference, prefix.as_str(), "parent_ref"))
        .transpose()?;
    request.descendants_of = request
        .descendants_of
        .as_deref()
        .map(|reference| normalize_filter_ref(reference, prefix.as_str(), "descendants_of"))
        .transpose()?;
    request.search = request.search.as_deref().map(casefold);
    request.stages.sort_unstable_by_key(|stage| stage_rank(*stage));
    request.stages.dedup();
    request.label_ids.sort_unstable();
    request.label_ids.dedup();
    Ok(())
}

fn has_required_labels(ticket: &TicketListItem, required: &HashSet<&String>) -> bool {
    // Each label is assigned at most once per ticket (task_labels primary key).
    required.is_empty()
        || ticket
            .labels
            .iter()
            .filter(|label| required.contains(&label.id))
            .count()
            == required.len()
}

fn stage_rank(stage: Stage) -> u8 {
    match stage {
        Stage::Backlog => 0,
        Stage::Todo => 1,
        Stage::InProgress => 2,
        Stage::Done => 3,
        Stage::Canceled => 4,
    }
}

fn casefold(value: &str) -> String {
    value.case_fold().collect()
}

fn normalize_filter_ref(reference: &str, project_prefix: &str, field: &str) -> Result<String> {
    let (prefix, number) = normalize_ticket_reference(reference)?;
    if prefix.as_str() != project_prefix {
        return Err(CoreError::new(
            ErrorCode::InvalidInput,
            "The hierarchy filter must belong to the listed project.",
            json!({ "field": field, "ref": reference, "project_prefix": project_prefix }),
        ));
    }
    Ok(format!("{project_prefix}-{number}"))
}

fn validate_list_target(
    connection: &Connection,
    project: &Project,
    reference: Option<&str>,
    field: &str,
) -> Result<Option<i64>> {
    let Some(reference) = reference else {
        return Ok(None);
    };
    let (_, number) = normalize_ticket_reference(reference)?;
    let exists: bool = connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks WHERE project_id = ?1 AND number = ?2)",
            params![project.id, number],
            |row| row.get(0),
        )
        .map_err(map_sql_error)?;
    if !exists {
        return Err(CoreError::new(
            ErrorCode::NotFound,
            "Hierarchy filter ticket not found.",
            json!({ "field": field, "ref": reference }),
        ));
    }
    Ok(Some(number))
}

fn query_ticket_parents(connection: &Connection, project_id: &str) -> Result<HashMap<i64, i64>> {
    query_all(
        connection,
        "SELECT number, parent_number FROM tasks WHERE project_id = ?1 AND parent_number IS NOT NULL",
        [project_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
}

fn is_descendant(number: i64, ancestor: i64, parents: &HashMap<i64, i64>) -> bool {
    let mut current = number;
    while let Some(&parent) = parents.get(&current) {
        if parent == ancestor {
            return true;
        }
        current = parent;
    }
    false
}

fn ticket_query_signature(request: &FindTickets) -> Result<String> {
    fingerprint(&json!({
        "project_prefix": request.project_prefix,
        "search": request.search,
        "stages": request.stages,
        "label_ids": request.label_ids,
        "parent_ref": request.parent_ref,
        "descendants_of": request.descendants_of,
        "roots": request.roots,
        "ready": request.ready,
        "blocked": request.blocked,
        "trash": request.trash,
        "sort": request.sort,
        "direction": request.direction,
        "search_references": request.search_references,
    }))
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct TicketPosition {
    key: String,
    number: i64,
}

fn ticket_position(ticket: &TicketListItem, sort: TicketSort) -> TicketPosition {
    let key = match sort {
        TicketSort::CreatedAt => ticket.created_at.clone(),
        TicketSort::UpdatedAt => ticket.updated_at.clone(),
        TicketSort::Title => casefold(&ticket.title),
        TicketSort::Stage => stage_rank(ticket.stage).to_string(),
    };
    TicketPosition {
        key,
        number: ticket_number(&ticket.reference),
    }
}

fn encode_query_cursor(signature: &str, position: &TicketPosition) -> String {
    crate::cursor::encode(&json!({
        "query": signature,
        "key": position.key,
        "number": position.number,
    }))
}

fn decode_query_cursor(cursor: &str, signature: &str, sort: TicketSort) -> Result<TicketPosition> {
    let invalid = || CoreError::invalid("cursor", "The ticket-list cursor is invalid.");
    let value: serde_json::Value = crate::cursor::decode(cursor).ok_or_else(invalid)?;
    if value.get("query").and_then(|value| value.as_str()) != Some(signature) {
        return Err(CoreError::new(
            ErrorCode::InvalidInput,
            "The ticket-list cursor does not match this query.",
            json!({ "field": "cursor", "reason": "query_mismatch" }),
        ));
    }
    let key = value
        .get("key")
        .and_then(|value| value.as_str())
        .filter(|key| !key.is_empty() || sort == TicketSort::Title)
        .ok_or_else(invalid)?
        .to_owned();
    if sort == TicketSort::Stage && !matches!(key.as_str(), "0" | "1" | "2" | "3" | "4") {
        return Err(invalid());
    }
    let number = value
        .get("number")
        .and_then(|value| value.as_i64())
        .filter(|number| *number > 0)
        .ok_or_else(invalid)?;
    Ok(TicketPosition { key, number })
}
