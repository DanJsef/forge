//! Each project's saved queue of work groups (ADR 0018). Live groups stay in the desktop's memory (ADR 0005).
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::project::{normalize_prefix, require_project, require_unarchived_project};
use crate::project_execution::require_workflow;
use crate::storage::{begin_write, commit, map_sql_error, query_all, validate_operation_compatibility};
use crate::ticket::normalize_ticket_reference;
use crate::{CoreError, ForgeStore, Project, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkGroupQueue {
    /// How many of the project's work groups may be working before the queue stops starting more.
    pub limit: u32,
    pub answer_window_minutes: u32,
    pub held_by: Option<QueueHolder>,
    /// In the order they start.
    pub entries: Vec<QueuedWorkGroup>,
}

/// Who told the queue not to start anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum QueueHolder {
    /// By holding the queue or archiving its project.
    Operator,
    /// On opening, so that opening Forge never starts agents.
    Forge,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct QueuedWorkGroup {
    pub ticket_ref: String,
    /// The ticket's title as it is now, not as it was when queued.
    pub title: String,
    pub starting_ref: String,
    pub feature_branch: String,
    /// The project's workflow it runs, with the steps saved when it starts.
    pub workflow_id: String,
}

#[derive(Debug, Clone)]
pub struct QueueWorkGroup {
    pub ticket_ref: String,
    pub starting_ref: String,
    pub feature_branch: String,
    pub workflow_id: String,
}

pub(crate) fn insert_project_queue(db: &Connection, project_id: &str) -> Result<()> {
    db.execute("INSERT INTO project_queues (project_id) VALUES (?)", [project_id])
        .map_err(map_sql_error)?;
    Ok(())
}

fn require_ref_and_branch(request: &QueueWorkGroup) -> Result<()> {
    for (field, value) in [
        ("starting_ref", &request.starting_ref),
        ("feature_branch", &request.feature_branch),
    ] {
        if value.trim().is_empty() {
            return Err(CoreError::invalid(
                field,
                "A queued work group needs a starting ref and a branch.",
            ));
        }
    }
    Ok(())
}

/// The project's queued ticket numbers, in the order they start.
fn queued_numbers(db: &Connection, project_id: &str) -> Result<Vec<i64>> {
    query_all(
        db,
        "SELECT ticket_number FROM queued_work_groups WHERE project_id = ? ORDER BY position",
        [project_id],
        |row| row.get(0),
    )
}

fn save_order(db: &Connection, project_id: &str, order: Vec<i64>) -> Result<()> {
    for (position, queued) in (1_i64..).zip(order) {
        db.execute(
            "UPDATE queued_work_groups SET position = ? WHERE project_id = ? AND ticket_number = ?",
            params![position, project_id, queued],
        )
        .map_err(map_sql_error)?;
    }
    Ok(())
}

/// Adds the ticket's entry to the end of the queue.
fn insert_entry(db: &Connection, project_id: &str, number: i64, request: &QueueWorkGroup) -> Result<()> {
    require_workflow(db, project_id, &request.workflow_id)?;
    db.execute(
        "INSERT INTO queued_work_groups (project_id, ticket_number, position, starting_ref, feature_branch, workflow_id)
         SELECT ?1, ?2, COALESCE(MAX(position), 0) + 1, ?3, ?4, ?5 FROM queued_work_groups WHERE project_id = ?1",
        params![
            project_id,
            number,
            request.starting_ref,
            request.feature_branch,
            request.workflow_id
        ],
    )
    .map_err(map_sql_error)?;
    Ok(())
}

/// Refuses a branch name another ticket's queued work group already has.
fn require_free_branch(db: &Connection, project: &Project, number: i64, branch: &str) -> Result<()> {
    let taken: Option<(i64, String)> = db
        .query_row(
            "SELECT ticket_number, feature_branch FROM queued_work_groups
             WHERE project_id = ? AND ticket_number != ? AND feature_branch = ?",
            params![project.id, number, branch],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(map_sql_error)?;
    match taken {
        Some((queued, branch)) => Err(CoreError::invalid(
            "feature_branch",
            format!(
                "{}-{queued} is queued with the branch {branch}. Choose another feature branch name.",
                project.prefix
            ),
        )),
        None => Ok(()),
    }
}

fn not_queued(project: &Project, number: i64) -> CoreError {
    CoreError::invalid(
        "ticket_ref",
        format!("{}-{number} is no longer queued.", project.prefix),
    )
}

/// Part of archiving a project: a queue with entries stays held once the project is restored.
pub(crate) fn hold_archived_queue(db: &Connection, project_id: &str) -> Result<()> {
    db.execute(
        "UPDATE project_queues SET held_by = 'operator' WHERE project_id = ?1 AND held_by IS NULL
         AND EXISTS (SELECT 1 FROM queued_work_groups WHERE project_id = ?1)",
        [project_id],
    )
    .map_err(map_sql_error)?;
    Ok(())
}

impl ForgeStore {
    pub fn work_group_queue(&self, prefix: &str) -> Result<WorkGroupQueue> {
        let prefix = normalize_prefix(prefix)?;
        self.read_snapshot(|db| {
            let project = require_project(db, &prefix)?;
            let (limit, answer_window_minutes, held_by) = db
                .query_row(
                    "SELECT work_group_limit, answer_window_minutes, held_by FROM project_queues WHERE project_id = ?",
                    [&project.id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, Option<String>>(2)?)),
                )
                .map_err(map_sql_error)?;
            let entries = query_all(
                db,
                "SELECT q.ticket_number, t.title, q.starting_ref, q.feature_branch, q.workflow_id
                 FROM queued_work_groups q
                 JOIN tasks t ON t.project_id = q.project_id AND t.number = q.ticket_number
                 WHERE q.project_id = ? ORDER BY q.position",
                [&project.id],
                |row| {
                    Ok(QueuedWorkGroup {
                        ticket_ref: format!("{}-{}", project.prefix, row.get::<_, i64>(0)?),
                        title: row.get(1)?,
                        starting_ref: row.get(2)?,
                        feature_branch: row.get(3)?,
                        workflow_id: row.get(4)?,
                    })
                },
            )?;
            Ok(WorkGroupQueue {
                limit,
                answer_window_minutes,
                held_by: held_by.map(|holder| match holder.as_str() {
                    "forge" => QueueHolder::Forge,
                    _ => QueueHolder::Operator,
                }),
                entries,
            })
        })
    }

    /// Sets how many of the project's work groups may be working before its queue stops starting more.
    pub fn set_work_group_limit(&self, prefix: &str, limit: u32) -> Result<()> {
        if limit == 0 {
            return Err(CoreError::invalid("limit", "The work group limit is at least 1."));
        }
        self.save_queue_setting(
            prefix,
            "UPDATE project_queues SET work_group_limit = ? WHERE project_id = ?",
            limit,
        )
    }

    /// Sets how many minutes an idle work group still counts towards the project's limit; 0 means not at all.
    pub fn set_answer_window(&self, prefix: &str, minutes: u32) -> Result<()> {
        self.save_queue_setting(
            prefix,
            "UPDATE project_queues SET answer_window_minutes = ? WHERE project_id = ?",
            minutes,
        )
    }

    fn save_queue_setting(&self, prefix: &str, update: &str, value: u32) -> Result<()> {
        let prefix = normalize_prefix(prefix)?;
        let mut connection = self.open_checked_connection()?;
        let transaction = begin_write(&mut connection)?;
        validate_operation_compatibility(&transaction)?;
        let project = require_unarchived_project(&transaction, &prefix)?;
        transaction
            .execute(update, params![value, project.id])
            .map_err(map_sql_error)?;
        commit(transaction)
    }

    /// Holds the project's queue for the operator, or resumes it whoever held it.
    pub fn set_work_group_queue_held(&self, prefix: &str, held: bool) -> Result<()> {
        let prefix = normalize_prefix(prefix)?;
        let mut connection = self.open_checked_connection()?;
        let transaction = begin_write(&mut connection)?;
        validate_operation_compatibility(&transaction)?;
        let project = require_unarchived_project(&transaction, &prefix)?;
        transaction
            .execute(
                "UPDATE project_queues SET held_by = ? WHERE project_id = ?",
                params![held.then_some("operator"), project.id],
            )
            .map_err(map_sql_error)?;
        commit(transaction)
    }

    /// Holds every queue with entries, for the desktop to call before anything can start.
    /// The operator's own hold stays theirs; Forge's hold on a queue that has since emptied ends.
    pub fn hold_queues_on_opening(&self) -> Result<()> {
        let mut connection = self.open_checked_connection()?;
        let transaction = begin_write(&mut connection)?;
        validate_operation_compatibility(&transaction)?;
        transaction
            .execute(
                "UPDATE project_queues SET held_by = CASE WHEN EXISTS
                     (SELECT 1 FROM queued_work_groups q WHERE q.project_id = project_queues.project_id)
                 THEN 'forge' END
                 WHERE held_by IS NOT 'operator'",
                [],
            )
            .map_err(map_sql_error)?;
        commit(transaction)
    }

    /// Adds the ticket's work group to the end of its project's queue.
    pub fn queue_work_group(&self, request: QueueWorkGroup) -> Result<()> {
        require_ref_and_branch(&request)?;
        let (prefix, number) = normalize_ticket_reference(&request.ticket_ref)?;
        let mut connection = self.open_checked_connection()?;
        let transaction = begin_write(&mut connection)?;
        validate_operation_compatibility(&transaction)?;
        let project = require_unarchived_project(&transaction, &prefix)?;
        let exists: bool = transaction
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM tasks WHERE project_id = ? AND number = ?)",
                params![project.id, number],
                |row| row.get(0),
            )
            .map_err(map_sql_error)?;
        if !exists {
            return Err(CoreError::ticket_not_found(&project.prefix, number));
        }
        if queued_numbers(&transaction, &project.id)?.contains(&number) {
            return Err(CoreError::invalid(
                "ticket_ref",
                format!("{}-{number} is already queued.", project.prefix),
            ));
        }
        require_free_branch(&transaction, &project, number, &request.feature_branch)?;
        insert_entry(&transaction, &project.id, number, &request)?;
        commit(transaction)
    }

    /// Puts back the entry of a group whose start was rejected, before the first entry that was not `ahead` of it.
    /// A project archived meanwhile keeps the entry too, with its queue held as archiving would have.
    pub fn return_queued_work_group(&self, entry: QueueWorkGroup, ahead: &[String]) -> Result<()> {
        let (prefix, number) = normalize_ticket_reference(&entry.ticket_ref)?;
        let mut connection = self.open_checked_connection()?;
        let transaction = begin_write(&mut connection)?;
        validate_operation_compatibility(&transaction)?;
        let project = require_project(&transaction, &prefix)?;
        require_free_branch(&transaction, &project, number, &entry.feature_branch)?;
        let mut order = queued_numbers(&transaction, &project.id)?;
        let place = order
            .iter()
            .position(|queued| !ahead.contains(&format!("{}-{queued}", project.prefix)))
            .unwrap_or(order.len());
        insert_entry(&transaction, &project.id, number, &entry)?;
        order.insert(place, number);
        save_order(&transaction, &project.id, order)?;
        if project.archived {
            hold_archived_queue(&transaction, &project.id)?;
        }
        commit(transaction)
    }

    /// Changes a queued work group's starting ref, branch and workflow; it keeps its place.
    pub fn edit_queued_work_group(&self, request: QueueWorkGroup) -> Result<()> {
        require_ref_and_branch(&request)?;
        let (prefix, number) = normalize_ticket_reference(&request.ticket_ref)?;
        let mut connection = self.open_checked_connection()?;
        let transaction = begin_write(&mut connection)?;
        validate_operation_compatibility(&transaction)?;
        let project = require_unarchived_project(&transaction, &prefix)?;
        require_free_branch(&transaction, &project, number, &request.feature_branch)?;
        require_workflow(&transaction, &project.id, &request.workflow_id)?;
        let edited = transaction
            .execute(
                "UPDATE queued_work_groups SET starting_ref = ?, feature_branch = ?, workflow_id = ?
                 WHERE project_id = ? AND ticket_number = ?",
                params![
                    request.starting_ref,
                    request.feature_branch,
                    request.workflow_id,
                    project.id,
                    number
                ],
            )
            .map_err(map_sql_error)?;
        if edited == 0 {
            return Err(not_queued(&project, number));
        }
        commit(transaction)
    }

    /// Moves a queued work group before another of its project's, or to the end without one.
    pub fn move_queued_work_group(&self, ticket_ref: &str, before: Option<&str>) -> Result<()> {
        let (prefix, number) = normalize_ticket_reference(ticket_ref)?;
        let before = before.map(normalize_ticket_reference).transpose()?;
        let mut connection = self.open_checked_connection()?;
        let transaction = begin_write(&mut connection)?;
        validate_operation_compatibility(&transaction)?;
        let project = require_unarchived_project(&transaction, &prefix)?;
        let mut order = queued_numbers(&transaction, &project.id)?;
        let from = order
            .iter()
            .position(|queued| *queued == number)
            .ok_or_else(|| not_queued(&project, number))?;
        let to = match before {
            None => order.len(),
            Some((other, target)) => order
                .iter()
                .position(|queued| other.as_str() == project.prefix && *queued == target)
                .ok_or_else(|| {
                    CoreError::invalid(
                        "before",
                        format!(
                            "{}-{target} is no longer queued, so {}-{number} was not moved.",
                            other.as_str(),
                            project.prefix
                        ),
                    )
                })?,
        };
        order.remove(from);
        order.insert(if from < to { to - 1 } else { to }, number);
        save_order(&transaction, &project.id, order)?;
        commit(transaction)
    }

    /// Takes the ticket's work group out of its project's queue, if it is there.
    pub fn remove_queued_work_group(&self, ticket_ref: &str) -> Result<()> {
        let (prefix, number) = normalize_ticket_reference(ticket_ref)?;
        let mut connection = self.open_checked_connection()?;
        let transaction = begin_write(&mut connection)?;
        validate_operation_compatibility(&transaction)?;
        let project = require_unarchived_project(&transaction, &prefix)?;
        transaction
            .execute(
                "DELETE FROM queued_work_groups WHERE project_id = ? AND ticket_number = ?",
                params![project.id, number],
            )
            .map_err(map_sql_error)?;
        commit(transaction)
    }
}
