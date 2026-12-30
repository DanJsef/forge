use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use unicode_casefold::UnicodeCaseFold;
use uuid::Uuid;

use crate::mutation::{MutationStart, begin_mutation, commit_mutation, fingerprint, normalize_key};
use crate::storage::{is_unique_constraint, map_sql_error, query_all};
use crate::{CoreError, ErrorCode, ForgeStore, Result, Workflow};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ProjectExecutionSettings {
    pub revision: String,
    pub workflow: Workflow,
}

/// One of a project's named workflows (ADR 0021).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ProjectWorkflow {
    pub id: String,
    pub name: String,
    /// Whether the project's new work groups run it.
    pub is_default: bool,
    /// Changes with the steps only, not with the name or which workflow is the default.
    pub revision: String,
    pub workflow: Workflow,
}

/// A project's workflows by name, for choosing what a new workflow starts from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct WorkflowStartingPoints {
    pub project_prefix: String,
    pub project_name: String,
    pub workflows: Vec<WorkflowName>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct WorkflowName {
    pub id: String,
    pub name: String,
}

impl From<ProjectWorkflow> for ProjectExecutionSettings {
    fn from(workflow: ProjectWorkflow) -> Self {
        Self {
            revision: workflow.revision,
            workflow: workflow.workflow,
        }
    }
}

const PROJECT_WORKFLOW_SELECT: &str =
    "SELECT id, name, is_default, revision, workflow_json FROM workflows WHERE project_id=?1";

type StoredWorkflow = (String, String, bool, String, String);

fn stored_workflow(row: &Row<'_>) -> rusqlite::Result<StoredWorkflow> {
    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))
}

fn project_workflow((id, name, is_default, revision, json): StoredWorkflow) -> Result<ProjectWorkflow> {
    Ok(ProjectWorkflow {
        id,
        name,
        is_default,
        revision,
        workflow: parse_workflow(&json)?,
    })
}

fn read_default_workflow(db: &Connection, project_id: &str) -> Result<ProjectWorkflow> {
    db.query_row(
        &format!("{PROJECT_WORKFLOW_SELECT} AND is_default=1"),
        [project_id],
        stored_workflow,
    )
    .map_err(map_sql_error)
    .and_then(project_workflow)
}

pub(crate) fn require_workflow(db: &Connection, project_id: &str, id: &str) -> Result<ProjectWorkflow> {
    db.query_row(
        &format!("{PROJECT_WORKFLOW_SELECT} AND id=?2"),
        [project_id, id],
        stored_workflow,
    )
    .optional()
    .map_err(map_sql_error)?
    .ok_or_else(|| {
        CoreError::new(
            ErrorCode::NotFound,
            "That workflow does not exist in this project. Choose another workflow.",
            serde_json::json!({ "workflow_id": id }),
        )
    })
    .and_then(project_workflow)
}

fn parse_workflow(json: &str) -> Result<Workflow> {
    serde_json::from_str(json)
        .map_err(|_| CoreError::storage_incompatible("The stored project workflow cannot be read."))
}

/// The saved steps of any unarchived project's workflow, for a copy.
fn read_source_steps(db: &Connection, id: &str) -> Result<Workflow> {
    let (project, archived, json): (String, bool, String) = db
        .query_row(
            "SELECT p.name, p.archived, w.workflow_json FROM workflows w JOIN projects p ON p.id = w.project_id
             WHERE w.id = ?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(map_sql_error)?
        .ok_or_else(|| {
            CoreError::new(
                ErrorCode::NotFound,
                "The workflow to start from no longer exists.",
                serde_json::json!({ "workflow_id": id }),
            )
        })?;
    if archived {
        return Err(CoreError::new(
            ErrorCode::DomainRestriction,
            format!("{project} was archived. Choose another workflow to start from."),
            serde_json::json!({ "workflow_id": id, "archived": true }),
        ));
    }
    parse_workflow(&json)
}

/// Stores `workflow` as the steps of the workflow `id` under a new revision, which it returns.
fn write_workflow(db: &Connection, id: &str, workflow: &Workflow) -> Result<String> {
    let revision = new_revision();
    db.execute(
        "UPDATE workflows SET revision=?, workflow_json=? WHERE id=?",
        params![
            revision,
            serde_json::to_string(workflow).map_err(CoreError::serialization)?,
            id
        ],
    )
    .map_err(map_sql_error)?;
    Ok(revision)
}

pub(crate) fn new_revision() -> String {
    Uuid::new_v4().to_string()
}

/// Gives a project without workflows its default one, named Standard.
pub(crate) fn insert_standard_workflow(
    db: &Connection,
    project_id: &str,
    revision: &str,
    workflow_json: &str,
) -> Result<()> {
    db.execute(
        "INSERT INTO workflows (id, project_id, name, name_key, is_default, revision, workflow_json)
         VALUES (?, ?, 'Standard', 'standard', 1, ?, ?)",
        params![Uuid::new_v4().to_string(), project_id, revision, workflow_json],
    )
    .map_err(map_sql_error)?;
    Ok(())
}

/// Upgrades every stored workflow still on the combined routing from before Repair; leaves the rest as stored.
pub(crate) fn add_repair_to_stored_workflows(db: &Connection) -> Result<()> {
    let rows: Vec<(String, String)> = query_all(db, "SELECT id, workflow_json FROM workflows", [], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })?;
    for (id, json) in rows {
        let mut workflow = parse_workflow(&json)?;
        if workflow.add_repair_to_pre_repair_routing() {
            write_workflow(db, &id, &workflow)?;
        }
    }
    Ok(())
}

impl ForgeStore {
    /// The workflow the project's new work groups run.
    pub fn default_workflow(&self, prefix: &str) -> Result<ProjectWorkflow> {
        let prefix = crate::project::normalize_prefix(prefix)?;
        self.read_snapshot(|db| read_default_workflow(db, &crate::project::require_project(db, &prefix)?.id))
    }

    /// One of the project's workflows; refused when it is gone or another project's.
    pub fn workflow(&self, prefix: &str, id: &str) -> Result<ProjectWorkflow> {
        let prefix = crate::project::normalize_prefix(prefix)?;
        self.read_snapshot(|db| require_workflow(db, &crate::project::require_project(db, &prefix)?.id, id))
    }

    /// The project's workflows, its default first and the others by name.
    pub fn workflows(&self, prefix: &str) -> Result<Vec<ProjectWorkflow>> {
        let prefix = crate::project::normalize_prefix(prefix)?;
        self.read_snapshot(|db| {
            let project = crate::project::require_project(db, &prefix)?;
            let stored: Vec<StoredWorkflow> = query_all(
                db,
                &format!("{PROJECT_WORKFLOW_SELECT} ORDER BY is_default DESC, name_key"),
                [&project.id],
                stored_workflow,
            )?;
            stored.into_iter().map(project_workflow).collect()
        })
    }

    /// Every unarchived project's workflows, each project's default first and the others by name.
    pub fn workflow_starting_points(&self) -> Result<Vec<WorkflowStartingPoints>> {
        let rows: Vec<(String, String, WorkflowName)> = self.read_snapshot(|db| {
            query_all(
                db,
                "SELECT p.prefix, p.name, w.id, w.name FROM projects p JOIN workflows w ON w.project_id = p.id
                 WHERE p.archived = 0
                 ORDER BY p.name COLLATE NOCASE, p.prefix, w.is_default DESC, w.name_key",
                [],
                |row| {
                    let workflow = WorkflowName {
                        id: row.get(2)?,
                        name: row.get(3)?,
                    };
                    Ok((row.get(0)?, row.get(1)?, workflow))
                },
            )
        })?;
        let mut projects: Vec<WorkflowStartingPoints> = Vec::new();
        for (project_prefix, project_name, workflow) in rows {
            match projects.last_mut() {
                Some(project) if project.project_prefix == project_prefix => project.workflows.push(workflow),
                _ => projects.push(WorkflowStartingPoints {
                    project_prefix,
                    project_name,
                    workflows: vec![workflow],
                }),
            }
        }
        Ok(projects)
    }

    /// The default workflow's steps.
    pub fn project_execution_settings(&self, prefix: &str) -> Result<ProjectExecutionSettings> {
        Ok(self.default_workflow(prefix)?.into())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct UpdateProjectExecutionSettings {
    pub project_prefix: String,
    pub workflow_id: String,
    pub request_key: String,
    pub expected_revision: String,
    pub workflow: Workflow,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ProjectExecutionMutation {
    pub settings: ProjectExecutionSettings,
    pub changed: bool,
    pub replayed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct CreateWorkflow {
    pub project_prefix: String,
    pub request_key: String,
    pub name: String,
    /// The workflow whose saved steps are copied, from any unarchived project; none copies the built-in workflow.
    pub source_workflow_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct RenameWorkflow {
    pub project_prefix: String,
    pub workflow_id: String,
    pub request_key: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct MakeDefaultWorkflow {
    pub project_prefix: String,
    pub workflow_id: String,
    pub request_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct DeleteWorkflow {
    pub project_prefix: String,
    pub workflow_id: String,
    pub request_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct WorkflowMutation {
    pub workflow: ProjectWorkflow,
    pub replayed: bool,
}

fn workflow_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(CoreError::invalid("name", "Workflow name cannot be blank."));
    }
    Ok(name.to_owned())
}

fn workflow_name_key(name: &str) -> String {
    name.case_fold().collect()
}

fn map_workflow_name_error(error: rusqlite::Error) -> CoreError {
    if is_unique_constraint(&error) {
        CoreError::invalid("name", "A workflow with that name already exists in this project.")
    } else {
        map_sql_error(error)
    }
}

impl ForgeStore {
    pub fn create_workflow(&self, mut request: CreateWorkflow) -> Result<WorkflowMutation> {
        request.request_key = normalize_key(request.request_key)?;
        request.name = workflow_name(&request.name)?;
        let fingerprint = fingerprint(&("create_workflow", &request))?;
        let mut connection = self.open_checked_connection()?;
        let transaction = match begin_mutation::<WorkflowMutation>(&mut connection, &request.request_key, &fingerprint)?
        {
            MutationStart::Replay(mut result) => {
                result.replayed = true;
                return Ok(result);
            }
            MutationStart::Execute(transaction) => transaction,
        };
        let project = crate::project::require_unarchived_project(
            &transaction,
            &crate::project::normalize_prefix(&request.project_prefix)?,
        )?;
        let workflow = ProjectWorkflow {
            id: Uuid::new_v4().to_string(),
            name: request.name,
            is_default: false,
            revision: new_revision(),
            workflow: match &request.source_workflow_id {
                Some(source) => read_source_steps(&transaction, source)?,
                None => Workflow::default(),
            },
        };
        transaction
            .execute(
                "INSERT INTO workflows (id, project_id, name, name_key, is_default, revision, workflow_json)
                 VALUES (?, ?, ?, ?, 0, ?, ?)",
                params![
                    workflow.id,
                    project.id,
                    workflow.name,
                    workflow_name_key(&workflow.name),
                    workflow.revision,
                    serde_json::to_string(&workflow.workflow).map_err(CoreError::serialization)?
                ],
            )
            .map_err(map_workflow_name_error)?;
        commit_mutation(
            transaction,
            &request.request_key,
            &fingerprint,
            WorkflowMutation {
                workflow,
                replayed: false,
            },
        )
    }

    /// Applies at once and keeps the revision, so it conflicts with neither unsaved step edits nor a start.
    pub fn rename_workflow(&self, mut request: RenameWorkflow) -> Result<WorkflowMutation> {
        request.request_key = normalize_key(request.request_key)?;
        request.name = workflow_name(&request.name)?;
        let fingerprint = fingerprint(&("rename_workflow", &request))?;
        let mut connection = self.open_checked_connection()?;
        let transaction = match begin_mutation::<WorkflowMutation>(&mut connection, &request.request_key, &fingerprint)?
        {
            MutationStart::Replay(mut result) => {
                result.replayed = true;
                return Ok(result);
            }
            MutationStart::Execute(transaction) => transaction,
        };
        let project = crate::project::require_unarchived_project(
            &transaction,
            &crate::project::normalize_prefix(&request.project_prefix)?,
        )?;
        let mut workflow = require_workflow(&transaction, &project.id, &request.workflow_id)?;
        workflow.name = request.name;
        transaction
            .execute(
                "UPDATE workflows SET name=?, name_key=? WHERE id=?",
                params![workflow.name, workflow_name_key(&workflow.name), workflow.id],
            )
            .map_err(map_workflow_name_error)?;
        commit_mutation(
            transaction,
            &request.request_key,
            &fingerprint,
            WorkflowMutation {
                workflow,
                replayed: false,
            },
        )
    }

    /// Decides what later groups are offered; entries already queued keep the workflow they name. Keeps every revision.
    pub fn make_default_workflow(&self, mut request: MakeDefaultWorkflow) -> Result<WorkflowMutation> {
        request.request_key = normalize_key(request.request_key)?;
        let fingerprint = fingerprint(&("make_default_workflow", &request))?;
        let mut connection = self.open_checked_connection()?;
        let transaction = match begin_mutation::<WorkflowMutation>(&mut connection, &request.request_key, &fingerprint)?
        {
            MutationStart::Replay(mut result) => {
                result.replayed = true;
                return Ok(result);
            }
            MutationStart::Execute(transaction) => transaction,
        };
        let project = crate::project::require_unarchived_project(
            &transaction,
            &crate::project::normalize_prefix(&request.project_prefix)?,
        )?;
        let mut workflow = require_workflow(&transaction, &project.id, &request.workflow_id)?;
        // Two statements: the index that allows one default per project is checked row by row.
        transaction
            .execute(
                "UPDATE workflows SET is_default=0 WHERE project_id=? AND is_default=1",
                [&project.id],
            )
            .and_then(|_| transaction.execute("UPDATE workflows SET is_default=1 WHERE id=?", [&workflow.id]))
            .map_err(map_sql_error)?;
        workflow.is_default = true;
        commit_mutation(
            transaction,
            &request.request_key,
            &fingerprint,
            WorkflowMutation {
                workflow,
                replayed: false,
            },
        )
    }

    /// Refuses the default workflow and one that queued groups use, so every project keeps a default and every entry
    /// its workflow. `starting` are the tickets whose groups left the queue on it but may still return.
    /// The result holds the workflow as it was.
    pub fn delete_workflow(&self, mut request: DeleteWorkflow, starting: &[String]) -> Result<WorkflowMutation> {
        request.request_key = normalize_key(request.request_key)?;
        let fingerprint = fingerprint(&("delete_workflow", &request))?;
        let mut connection = self.open_checked_connection()?;
        let transaction = match begin_mutation::<WorkflowMutation>(&mut connection, &request.request_key, &fingerprint)?
        {
            MutationStart::Replay(mut result) => {
                result.replayed = true;
                return Ok(result);
            }
            MutationStart::Execute(transaction) => transaction,
        };
        let project = crate::project::require_unarchived_project(
            &transaction,
            &crate::project::normalize_prefix(&request.project_prefix)?,
        )?;
        let workflow = require_workflow(&transaction, &project.id, &request.workflow_id)?;
        if workflow.is_default {
            return Err(CoreError::new(
                ErrorCode::DomainRestriction,
                format!(
                    "{} is the default workflow. Choose another default first.",
                    workflow.name
                ),
                serde_json::json!({ "workflow_id": workflow.id }),
            ));
        }
        let queued: Vec<String> = query_all(
            &transaction,
            "SELECT ticket_number FROM queued_work_groups WHERE project_id=? AND workflow_id=? ORDER BY position",
            [&project.id, &workflow.id],
            |row| Ok(format!("{}-{}", project.prefix, row.get::<_, i64>(0)?)),
        )?;
        let tickets = [starting, &queued].concat();
        if !tickets.is_empty() {
            return Err(CoreError::new(
                ErrorCode::DomainRestriction,
                format!(
                    "Queued work groups use {}: {}. Give them another workflow or remove them from the queue first.",
                    workflow.name,
                    tickets.join(", ")
                ),
                serde_json::json!({ "workflow_id": workflow.id, "ticket_refs": tickets }),
            ));
        }
        transaction
            .execute("DELETE FROM workflows WHERE id=?", [&workflow.id])
            .map_err(map_sql_error)?;
        commit_mutation(
            transaction,
            &request.request_key,
            &fingerprint,
            WorkflowMutation {
                workflow,
                replayed: false,
            },
        )
    }

    pub fn update_project_execution_settings(
        &self,
        mut request: UpdateProjectExecutionSettings,
    ) -> Result<ProjectExecutionMutation> {
        request.request_key = normalize_key(request.request_key)?;
        if request.expected_revision.trim().is_empty() {
            return Err(CoreError::invalid(
                "expected_revision",
                "A settings revision is required.",
            ));
        }
        request.workflow.validate()?;
        let fingerprint = fingerprint(&("update_project_execution_settings", &request))?;
        let mut connection = self.open_checked_connection()?;
        let transaction =
            match begin_mutation::<ProjectExecutionMutation>(&mut connection, &request.request_key, &fingerprint)? {
                MutationStart::Replay(mut result) => {
                    result.replayed = true;
                    return Ok(result);
                }
                MutationStart::Execute(transaction) => transaction,
            };
        let project = crate::project::require_unarchived_project(
            &transaction,
            &crate::project::normalize_prefix(&request.project_prefix)?,
        )?;
        let current = require_workflow(&transaction, &project.id, &request.workflow_id)?;
        if current.revision != request.expected_revision {
            return Err(CoreError::new(
                ErrorCode::RevisionConflict,
                "Execution settings changed since they were loaded. Review the current settings before saving your draft.",
                serde_json::json!({"expected_revision": request.expected_revision, "current_revision": current.revision}),
            ));
        }
        let changed = current.workflow != request.workflow;
        let settings = if changed {
            ProjectExecutionSettings {
                revision: write_workflow(&transaction, &current.id, &request.workflow)?,
                workflow: request.workflow,
            }
        } else {
            current.into()
        };
        commit_mutation(
            transaction,
            &request.request_key,
            &fingerprint,
            ProjectExecutionMutation {
                settings,
                changed,
                replayed: false,
            },
        )
    }
}
