use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;
use unicode_casefold::UnicodeCaseFold;
use uuid::Uuid;

use crate::mutation::{
    MutationStart, begin_mutation, begin_optional_mutation, commit_mutation, commit_optional_mutation, fingerprint,
    normalize_key, now, validate_expected_revision,
};
use crate::project::{Project, ProjectPrefix, normalize_prefix, require_project, require_unarchived_project};
use crate::storage::{is_unique_constraint, map_sql_error, query_all};
use crate::{CoreError, ErrorCode, ForgeStore, Result};

mod delete;
mod requirement;

pub use delete::{DeleteLabel, LabelDeletionPreview, LabelDeletionResult, LabelDeletionScope};
pub use requirement::{LabelRequirement, SetLabelRequirement, TicketAction};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Label {
    pub id: String,
    pub project_prefix: String,
    pub name: String,
    pub revision: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct LabelInput {
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct CreateLabel {
    pub request_key: String,
    pub project_prefix: String,
    pub input: LabelInput,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct RenameLabel {
    pub request_key: Option<String>,
    pub project_prefix: String,
    pub id: String,
    pub expected_revision: String,
    pub input: LabelInput,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LabelMutation {
    pub label: Label,
    pub changed: bool,
    pub replayed: bool,
}

/// A label with the number of tickets using it, tickets in Trash included.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LabelUsage {
    pub label: Label,
    pub ticket_count: u32,
}

/// What Project settings shows about a project's labels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LabelSettings {
    pub labels: Vec<LabelUsage>,
    /// Every action Forge defines.
    pub requirements: Vec<LabelRequirement>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TicketLabel {
    pub id: String,
    pub name: String,
}

impl ForgeStore {
    pub fn list_labels(&self, project_prefix: &str) -> Result<Vec<Label>> {
        let prefix = normalize_prefix(project_prefix)?;
        self.read_snapshot(|db| {
            let project = require_project(db, &prefix)?;
            query_labels(db, &project)
        })
    }

    pub fn label_settings(&self, project_prefix: &str) -> Result<LabelSettings> {
        let prefix = normalize_prefix(project_prefix)?;
        self.read_snapshot(|db| {
            let project = require_project(db, &prefix)?;
            let mut counts: HashMap<String, u32> = query_all(
                db,
                "SELECT label_id, COUNT(*) FROM task_labels WHERE project_id = ?1 GROUP BY label_id",
                [&project.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            let labels = query_labels(db, &project)?
                .into_iter()
                .map(|label| LabelUsage {
                    ticket_count: counts.remove(&label.id).unwrap_or(0),
                    label,
                })
                .collect();
            Ok(LabelSettings {
                labels,
                requirements: requirement::query_requirements(db, &project)?,
            })
        })
    }

    pub fn get_label(&self, project_prefix: &str, id: &str) -> Result<Label> {
        let prefix = normalize_prefix(project_prefix)?;
        let id = normalize_label_id(id)?;
        self.read_snapshot(|db| {
            let project = require_project(db, &prefix)?;
            require_label(db, &project, &id)
        })
    }

    pub fn create_label(&self, request: CreateLabel) -> Result<LabelMutation> {
        let normalized = NormalizedLabelCreate::from_request(request)?;
        let fingerprint = fingerprint(&normalized)?;
        let mut connection = self.open_checked_connection()?;
        let transaction = match begin_mutation::<LabelMutation>(&mut connection, &normalized.request_key, &fingerprint)?
        {
            MutationStart::Replay(mut result) => {
                result.replayed = true;
                return Ok(result);
            }
            MutationStart::Execute(transaction) => transaction,
        };
        let project = require_unarchived_project(&transaction, &normalized.project_prefix)?;
        let timestamp = now();
        let label = Label {
            id: Uuid::new_v4().to_string(),
            project_prefix: project.prefix,
            name: normalized.name,
            revision: Uuid::new_v4().to_string(),
            created_at: timestamp.clone(),
            updated_at: timestamp,
        };
        transaction.execute(
            "INSERT INTO labels (id, project_id, name, name_key, revision, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![label.id, project.id, label.name, label_name_key(&label.name), label.revision, label.created_at, label.updated_at],
        ).map_err(|error| map_label_write_error(error, &label.name))?;
        commit_mutation(
            transaction,
            &normalized.request_key,
            &fingerprint,
            LabelMutation {
                label,
                changed: true,
                replayed: false,
            },
        )
    }

    pub fn rename_label(&self, request: RenameLabel) -> Result<LabelMutation> {
        let normalized = NormalizedLabelRename::from_request(request)?;
        let fingerprint = fingerprint(&normalized)?;
        let mut connection = self.open_checked_connection()?;
        let transaction = match begin_optional_mutation::<LabelMutation>(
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
        let project = require_unarchived_project(&transaction, &normalized.project_prefix)?;
        let current = require_label_revision(&transaction, &project, &normalized.id, &normalized.expected_revision)?;
        let result = if current.name == normalized.name {
            LabelMutation {
                label: current,
                changed: false,
                replayed: false,
            }
        } else {
            let label = Label {
                name: normalized.name,
                revision: Uuid::new_v4().to_string(),
                updated_at: now(),
                ..current
            };
            transaction.execute(
                "UPDATE labels SET name = ?1, name_key = ?2, revision = ?3, updated_at = ?4 WHERE id = ?5 AND project_id = ?6",
                params![label.name, label_name_key(&label.name), label.revision, label.updated_at, label.id, project.id],
            ).map_err(|error| map_label_write_error(error, &label.name))?;
            LabelMutation {
                label,
                changed: true,
                replayed: false,
            }
        };
        commit_optional_mutation(transaction, normalized.request_key.as_deref(), &fingerprint, result)
    }
}

#[derive(Serialize)]
struct NormalizedLabelCreate {
    request_key: String,
    operation: &'static str,
    project_prefix: ProjectPrefix,
    name: String,
}

impl NormalizedLabelCreate {
    fn from_request(request: CreateLabel) -> Result<Self> {
        Ok(Self {
            request_key: normalize_key(request.request_key)?,
            operation: "label.create",
            project_prefix: normalize_prefix(&request.project_prefix)?,
            name: normalize_label_name(request.input.name)?,
        })
    }
}

#[derive(Serialize)]
struct NormalizedLabelRename {
    request_key: Option<String>,
    operation: &'static str,
    project_prefix: ProjectPrefix,
    id: String,
    name: String,
    expected_revision: String,
}

impl NormalizedLabelRename {
    fn from_request(request: RenameLabel) -> Result<Self> {
        validate_expected_revision(&request.expected_revision)?;
        Ok(Self {
            request_key: request.request_key.map(normalize_key).transpose()?,
            operation: "label.update",
            project_prefix: normalize_prefix(&request.project_prefix)?,
            id: normalize_label_id(&request.id)?,
            name: normalize_label_name(request.input.name)?,
            expected_revision: request.expected_revision,
        })
    }
}

fn normalize_label_name(name: String) -> Result<String> {
    let name = name.trim().to_owned();
    if name.is_empty() {
        return Err(CoreError::invalid("name", "Label name cannot be blank."));
    }
    Ok(name)
}

fn map_label_write_error(error: rusqlite::Error, name: &str) -> CoreError {
    if is_unique_constraint(&error) {
        CoreError::new(
            ErrorCode::InvalidInput,
            "A label with that name already exists in this project.",
            json!({ "field": "name", "name": name }),
        )
    } else {
        map_sql_error(error)
    }
}

fn label_name_key(name: &str) -> String {
    name.case_fold().collect()
}

fn normalize_label_id(id: &str) -> Result<String> {
    let id = id.trim();
    if id.is_empty() {
        return Err(CoreError::invalid("id", "A label ID is required."));
    }
    Ok(id.to_owned())
}

pub(crate) fn normalize_label_ids(ids: Vec<String>) -> Result<Vec<String>> {
    let mut ids = ids
        .into_iter()
        .map(|id| normalize_label_id(&id))
        .collect::<Result<Vec<_>>>()?;
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

const PROJECT_LABEL_SELECT: &str =
    "SELECT id, name, revision, created_at, updated_at FROM labels WHERE project_id = ?1";

fn label_from_row(row: &rusqlite::Row<'_>, project_prefix: &str) -> rusqlite::Result<Label> {
    Ok(Label {
        id: row.get(0)?,
        project_prefix: project_prefix.to_owned(),
        name: row.get(1)?,
        revision: row.get(2)?,
        created_at: row.get(3)?,
        updated_at: row.get(4)?,
    })
}

fn query_labels(connection: &Connection, project: &Project) -> Result<Vec<Label>> {
    query_all(
        connection,
        &format!("{PROJECT_LABEL_SELECT} ORDER BY name COLLATE NOCASE, id"),
        [&project.id],
        |row| label_from_row(row, &project.prefix),
    )
}

fn query_label(connection: &Connection, project: &Project, id: &str) -> Result<Option<Label>> {
    connection
        .query_row(
            &format!("{PROJECT_LABEL_SELECT} AND id = ?2"),
            params![project.id, id],
            |row| label_from_row(row, &project.prefix),
        )
        .optional()
        .map_err(map_sql_error)
}

fn require_label_revision(
    connection: &Connection,
    project: &Project,
    id: &str,
    expected_revision: &str,
) -> Result<Label> {
    let label = require_label(connection, project, id)?;
    if label.revision != expected_revision {
        return Err(CoreError::new(
            ErrorCode::RevisionConflict,
            "The label changed since it was loaded.",
            json!({
                "expected_revision": expected_revision,
                "current_revision": label.revision,
                "current": label,
            }),
        ));
    }
    Ok(label)
}

fn require_label(connection: &Connection, project: &Project, id: &str) -> Result<Label> {
    query_label(connection, project, id)?.ok_or_else(|| {
        CoreError::new(
            ErrorCode::NotFound,
            "Label not found in this project.",
            json!({ "project_prefix": project.prefix, "id": id }),
        )
    })
}

const TICKET_LABEL_SELECT: &str = "SELECT tl.task_number, l.id, l.name FROM task_labels tl
    JOIN labels l ON l.id = tl.label_id AND l.project_id = tl.project_id
    WHERE tl.project_id = ?1";
const TICKET_LABEL_ORDER: &str = "l.name COLLATE NOCASE, l.id";

fn ticket_label_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TicketLabel> {
    Ok(TicketLabel {
        id: row.get(1)?,
        name: row.get(2)?,
    })
}

pub(crate) fn query_project_ticket_labels(
    connection: &Connection,
    project_id: &str,
) -> Result<HashMap<i64, Vec<TicketLabel>>> {
    let mut statement = connection
        .prepare(&format!(
            "{TICKET_LABEL_SELECT} ORDER BY tl.task_number, {TICKET_LABEL_ORDER}"
        ))
        .map_err(map_sql_error)?;
    let rows = statement
        .query_map(params![project_id], |row| {
            Ok((row.get::<_, i64>(0)?, ticket_label_from_row(row)?))
        })
        .map_err(map_sql_error)?;
    let mut labels = HashMap::<i64, Vec<TicketLabel>>::new();
    for row in rows {
        let (number, label) = row.map_err(map_sql_error)?;
        labels.entry(number).or_default().push(label);
    }
    Ok(labels)
}

pub(crate) fn query_ticket_labels(
    connection: &Connection,
    project_id: &str,
    ticket_number: i64,
) -> Result<Vec<TicketLabel>> {
    query_all(
        connection,
        &format!("{TICKET_LABEL_SELECT} AND tl.task_number = ?2 ORDER BY {TICKET_LABEL_ORDER}"),
        params![project_id, ticket_number],
        ticket_label_from_row,
    )
}

pub(crate) fn validate_label_ids(
    connection: &Connection,
    project: &Project,
    ids: &[String],
) -> Result<Vec<TicketLabel>> {
    let mut labels = Vec::with_capacity(ids.len());
    let mut missing = Vec::new();
    for id in ids {
        match query_label(connection, project, id)? {
            Some(label) => labels.push(TicketLabel {
                id: label.id,
                name: label.name,
            }),
            None => missing.push(id),
        }
    }
    if !missing.is_empty() {
        return Err(CoreError::new(
            ErrorCode::InvalidInput,
            "One or more selected labels do not exist in this project. Refresh labels and choose again.",
            json!({ "field": "label_ids", "project_prefix": project.prefix, "missing_label_ids": missing }),
        ));
    }
    labels.sort_unstable_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.id.cmp(&right.id))
    });
    Ok(labels)
}

pub(crate) fn replace_ticket_labels(
    connection: &Connection,
    project_id: &str,
    ticket_number: i64,
    ids: &[String],
) -> Result<()> {
    connection
        .execute(
            "DELETE FROM task_labels WHERE project_id = ?1 AND task_number = ?2",
            params![project_id, ticket_number],
        )
        .map_err(map_sql_error)?;
    if ids.is_empty() {
        return Ok(());
    }
    let mut insert = connection
        .prepare("INSERT INTO task_labels (project_id, task_number, label_id) VALUES (?1, ?2, ?3)")
        .map_err(map_sql_error)?;
    for id in ids {
        insert
            .execute(params![project_id, ticket_number, id])
            .map_err(map_sql_error)?;
    }
    Ok(())
}
