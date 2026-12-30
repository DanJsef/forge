use std::collections::{HashMap, VecDeque, hash_map::Entry};

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;

use super::details::query_ticket;
use super::{Stage, TicketListItem, normalize_ticket_reference, revise_ticket};
use crate::mutation::{
    MutationStart, begin_optional_mutation, commit_optional_mutation, fingerprint, normalize_key, now,
};
use crate::project::{
    Project, ProjectPrefix, normalize_prefix, query_project, reject_archived_project, require_project,
};
use crate::storage::{map_sql_error, query_all};
use crate::{CoreError, ErrorCode, ForgeStore, Result};

pub(super) const UNMET_BLOCKER_PREDICATE: &str = "blocker.stage NOT IN ('done', 'canceled')";

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ChangeDependency {
    pub request_key: Option<String>,
    pub blocker_ref: String,
    pub dependent_ref: String,
    pub expected_blocker_revision: String,
    pub expected_dependent_revision: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DependencyMutation {
    pub blocker: TicketListItem,
    pub dependent: TicketListItem,
    pub changed: bool,
    pub replayed: bool,
}

impl ForgeStore {
    pub fn add_dependency(&self, request: ChangeDependency) -> Result<DependencyMutation> {
        self.change_dependency(request, DependencyOperation::Add)
    }

    pub fn remove_dependency(&self, request: ChangeDependency) -> Result<DependencyMutation> {
        self.change_dependency(request, DependencyOperation::Remove)
    }

    fn change_dependency(
        &self,
        request: ChangeDependency,
        operation: DependencyOperation,
    ) -> Result<DependencyMutation> {
        let normalized = NormalizedDependencyChange::from_request(request, operation)?;
        let fingerprint = fingerprint(&normalized)?;
        let mut connection = self.open_checked_connection()?;
        let transaction = match begin_optional_mutation::<DependencyMutation>(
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

        let (project, blocker, dependent) = validate_dependency_endpoints(&transaction, &normalized)?;
        let changed = mutate_dependency_edge(&transaction, &project, &normalized)?;
        let (blocker, dependent) = if changed {
            revise_dependency_endpoints(&transaction, &project, &normalized)?
        } else {
            (blocker, dependent)
        };
        let result = DependencyMutation {
            blocker,
            dependent,
            changed,
            replayed: false,
        };
        commit_optional_mutation(transaction, normalized.request_key.as_deref(), &fingerprint, result)
    }

    /// Desktop read projection; the CLI ticket-list shape remains unchanged.
    pub fn ticket_blocker_counts(&self, project_prefix: &str) -> Result<HashMap<String, u32>> {
        let prefix = normalize_prefix(project_prefix)?;
        self.read_snapshot(|db| {
            let project = require_project(db, &prefix)?;
            let sql = format!(
                "SELECT d.dependent_number, COUNT(*) FROM dependencies d
                 JOIN tasks blocker ON blocker.project_id = d.project_id AND blocker.number = d.blocker_number
                 WHERE d.project_id = ?1 AND {UNMET_BLOCKER_PREDICATE}
                 GROUP BY d.dependent_number"
            );
            query_all(db, &sql, params![project.id], |row| {
                let number: u32 = row.get(0)?;
                Ok((format!("{}-{number}", prefix.as_str()), row.get(1)?))
            })
        })
    }
}

#[derive(Clone, Copy, Serialize)]
enum DependencyOperation {
    #[serde(rename = "dependency.add")]
    Add,
    #[serde(rename = "dependency.remove")]
    Remove,
}

#[derive(Serialize)]
struct NormalizedDependencyChange {
    request_key: Option<String>,
    operation: DependencyOperation,
    blocker_ref: String,
    blocker_prefix: ProjectPrefix,
    blocker_number: i64,
    dependent_ref: String,
    dependent_prefix: ProjectPrefix,
    dependent_number: i64,
    expected_blocker_revision: String,
    expected_dependent_revision: String,
}

impl NormalizedDependencyChange {
    fn from_request(request: ChangeDependency, operation: DependencyOperation) -> Result<Self> {
        if request.expected_blocker_revision.trim().is_empty() || request.expected_dependent_revision.trim().is_empty()
        {
            return Err(CoreError::invalid(
                "expected_revisions",
                "Expected revisions are required for both dependency endpoints.",
            ));
        }
        let (blocker_prefix, blocker_number) = normalize_ticket_reference(&request.blocker_ref)?;
        let (dependent_prefix, dependent_number) = normalize_ticket_reference(&request.dependent_ref)?;
        let blocker_ref = format!("{}-{blocker_number}", blocker_prefix.as_str());
        let dependent_ref = format!("{}-{dependent_number}", dependent_prefix.as_str());
        if blocker_ref == dependent_ref {
            return Err(CoreError::new(
                ErrorCode::InvalidInput,
                "A ticket cannot block itself.",
                json!({ "cycle_path": [&blocker_ref, &dependent_ref] }),
            ));
        }
        Ok(Self {
            request_key: request.request_key.map(normalize_key).transpose()?,
            operation,
            blocker_ref,
            blocker_prefix,
            blocker_number,
            dependent_ref,
            dependent_prefix,
            dependent_number,
            expected_blocker_revision: request.expected_blocker_revision,
            expected_dependent_revision: request.expected_dependent_revision,
        })
    }
}

fn validate_dependency_endpoints(
    connection: &Connection,
    change: &NormalizedDependencyChange,
) -> Result<(Project, TicketListItem, TicketListItem)> {
    let blocker_project = query_project(connection, change.blocker_prefix.as_str())?
        .ok_or_else(|| dependency_ticket_not_found(&change.blocker_ref))?;
    let dependent_project = query_project(connection, change.dependent_prefix.as_str())?
        .ok_or_else(|| dependency_ticket_not_found(&change.dependent_ref))?;
    let blocker = query_ticket(connection, &blocker_project, change.blocker_number)?
        .ok_or_else(|| dependency_ticket_not_found(&change.blocker_ref))?;
    let dependent = query_ticket(connection, &dependent_project, change.dependent_number)?
        .ok_or_else(|| dependency_ticket_not_found(&change.dependent_ref))?;
    if blocker_project.id != dependent_project.id {
        return Err(CoreError::new(
            ErrorCode::InvalidInput,
            "Dependencies must belong to the same project.",
            json!({ "blocker_ref": change.blocker_ref, "dependent_ref": change.dependent_ref }),
        ));
    }
    reject_archived_project(&blocker_project)?;
    if blocker.ticket.trashed_at.is_some() || dependent.ticket.trashed_at.is_some() {
        return Err(CoreError::new(
            ErrorCode::InvalidInput,
            "Dependencies cannot involve trashed tickets.",
            json!({ "blocker_ref": change.blocker_ref, "dependent_ref": change.dependent_ref }),
        ));
    }
    validate_dependency_revision(&change.expected_blocker_revision, &blocker.ticket)?;
    validate_dependency_revision(&change.expected_dependent_revision, &dependent.ticket)?;
    Ok((blocker_project, blocker.ticket, dependent.ticket))
}

pub(super) const DELETE_DEPENDENCY_EDGE: &str =
    "DELETE FROM dependencies WHERE project_id = ?1 AND blocker_number = ?2 AND dependent_number = ?3";

fn mutate_dependency_edge(
    connection: &Connection,
    project: &Project,
    change: &NormalizedDependencyChange,
) -> Result<bool> {
    let edge = params![project.id, change.blocker_number, change.dependent_number];
    let sql = match change.operation {
        DependencyOperation::Add => {
            let exists: bool = connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM dependencies WHERE project_id = ?1 AND blocker_number = ?2 AND dependent_number = ?3)",
                edge,
                |row| row.get(0),
            ).map_err(map_sql_error)?;
            if exists {
                return Ok(false);
            }
            reject_dependency_cycle(connection, project, change)?;
            "INSERT INTO dependencies (project_id, blocker_number, dependent_number) VALUES (?1, ?2, ?3)"
        }
        DependencyOperation::Remove => DELETE_DEPENDENCY_EDGE,
    };
    let changed = connection.execute(sql, edge).map_err(map_sql_error)?;
    Ok(changed != 0)
}

fn reject_dependency_cycle(
    connection: &Connection,
    project: &Project,
    change: &NormalizedDependencyChange,
) -> Result<()> {
    let Some(mut cycle_path) = dependency_path(connection, project, change.dependent_number, change.blocker_number)?
    else {
        return Ok(());
    };
    cycle_path.insert(0, change.blocker_ref.clone());
    Err(CoreError::new(
        ErrorCode::InvalidInput,
        "That dependency would create a directed cycle.",
        json!({ "cycle_path": cycle_path }),
    ))
}

fn revise_dependency_endpoints(
    connection: &Connection,
    project: &Project,
    change: &NormalizedDependencyChange,
) -> Result<(TicketListItem, TicketListItem)> {
    let timestamp = now();
    for number in [change.blocker_number, change.dependent_number] {
        revise_ticket(connection, &project.id, number, &timestamp)?;
    }
    let endpoint = |number| {
        query_ticket(connection, project, number)?
            .map(|details| details.ticket)
            .ok_or_else(|| CoreError::storage_incompatible("A dependency endpoint disappeared."))
    };
    Ok((endpoint(change.blocker_number)?, endpoint(change.dependent_number)?))
}

pub(super) fn query_dependency_refs(
    connection: &Connection,
    project: &Project,
    number: i64,
) -> Result<(Vec<String>, Vec<String>, Vec<String>)> {
    let blocker_rows: Vec<(i64, String)> = query_all(
        connection,
        "SELECT d.blocker_number, blocker.stage FROM dependencies d
         JOIN tasks blocker ON blocker.project_id = d.project_id AND blocker.number = d.blocker_number
         WHERE d.project_id = ?1 AND d.dependent_number = ?2 ORDER BY d.blocker_number",
        params![project.id, number],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let mut blocker_refs = Vec::with_capacity(blocker_rows.len());
    let mut unmet_blocker_refs = Vec::new();
    for (number, stored_stage) in blocker_rows {
        let reference = format!("{}-{number}", project.prefix);
        if !Stage::parse(&stored_stage)?.satisfies_dependencies() {
            unmet_blocker_refs.push(reference.clone());
        }
        blocker_refs.push(reference);
    }
    let dependent_refs = query_all(connection, DEPENDENT_NUMBERS, params![project.id, number], |row| {
        Ok(format!("{}-{}", project.prefix, row.get::<_, i64>(0)?))
    })?;
    Ok((blocker_refs, dependent_refs, unmet_blocker_refs))
}

const DEPENDENT_NUMBERS: &str = "SELECT dependent_number FROM dependencies
    WHERE project_id = ?1 AND blocker_number = ?2 ORDER BY dependent_number";

fn dependency_ticket_not_found(reference: &str) -> CoreError {
    CoreError::new(
        ErrorCode::NotFound,
        "Dependency endpoint ticket not found.",
        json!({ "ref": reference }),
    )
}

fn validate_dependency_revision(expected_revision: &str, ticket: &TicketListItem) -> Result<()> {
    if ticket.revision == expected_revision {
        Ok(())
    } else {
        Err(CoreError::new(
            ErrorCode::RevisionConflict,
            "A dependency endpoint changed since it was loaded.",
            json!({
                "ref": ticket.reference,
                "expected_revision": expected_revision,
                "current_revision": ticket.revision,
                "current": ticket,
            }),
        ))
    }
}

fn dependency_path(connection: &Connection, project: &Project, start: i64, target: i64) -> Result<Option<Vec<String>>> {
    let mut queue = VecDeque::from([start]);
    let mut previous = HashMap::from([(start, start)]);
    let mut statement = connection.prepare(DEPENDENT_NUMBERS).map_err(map_sql_error)?;
    while let Some(current) = queue.pop_front() {
        if current == target {
            let mut path = Vec::new();
            let mut cursor = target;
            loop {
                path.push(format!("{}-{cursor}", project.prefix));
                if cursor == start {
                    break;
                }
                cursor = previous[&cursor];
            }
            path.reverse();
            return Ok(Some(path));
        }
        let next = statement
            .query_map(params![project.id, current], |row| row.get::<_, i64>(0))
            .map_err(map_sql_error)?;
        for number in next {
            let number = number.map_err(map_sql_error)?;
            if let Entry::Vacant(entry) = previous.entry(number) {
                entry.insert(current);
                queue.push_back(number);
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dependency_fingerprint_retains_operation_names() {
        let request = ChangeDependency {
            request_key: None,
            blocker_ref: "FG-1".into(),
            dependent_ref: "FG-2".into(),
            expected_blocker_revision: "a".into(),
            expected_dependent_revision: "b".into(),
        };
        for (operation, expected) in [
            (DependencyOperation::Add, "dependency.add"),
            (DependencyOperation::Remove, "dependency.remove"),
        ] {
            let change = NormalizedDependencyChange::from_request(request.clone(), operation).unwrap();
            assert_eq!(serde_json::to_value(change).unwrap()["operation"], expected);
        }
    }
}
