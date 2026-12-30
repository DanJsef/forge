//! Which label a ticket must have before Forge allows an action on it.
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;

use super::{Label, TicketLabel, normalize_label_id, normalize_prefix, require_label, require_project};
use crate::project::{Project, require_unarchived_project};
use crate::storage::{begin_write, commit, map_sql_error, validate_operation_compatibility};
use crate::{CoreError, ErrorCode, ForgeStore, Result};

/// The actions a project can require a label for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum TicketAction {
    QueueWorkGroup,
}

impl TicketAction {
    pub(super) const ALL: [Self; 1] = [Self::QueueWorkGroup];

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::QueueWorkGroup => "queue_work_group",
        }
    }

    /// Completes "is required to".
    fn phrase(self) -> &'static str {
        match self {
            Self::QueueWorkGroup => "queue work groups",
        }
    }
}

/// The label an action requires, or none when any ticket will do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LabelRequirement {
    pub action: TicketAction,
    pub label_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SetLabelRequirement {
    pub project_prefix: String,
    pub action: TicketAction,
    /// None means no label is needed.
    pub label_id: Option<String>,
}

impl ForgeStore {
    /// Saves which label the project requires for the action. The last change wins.
    pub fn set_label_requirement(&self, request: SetLabelRequirement) -> Result<()> {
        let prefix = normalize_prefix(&request.project_prefix)?;
        let label_id = request.label_id.as_deref().map(normalize_label_id).transpose()?;
        let mut connection = self.open_checked_connection()?;
        let transaction = begin_write(&mut connection)?;
        validate_operation_compatibility(&transaction)?;
        let project = require_unarchived_project(&transaction, &prefix)?;
        if let Some(label_id) = label_id {
            require_label(&transaction, &project, &label_id)?;
            transaction.execute(
                "INSERT INTO label_requirements (project_id, action, label_id) VALUES (?1, ?2, ?3)
                 ON CONFLICT (project_id, action) DO UPDATE SET label_id = excluded.label_id",
                params![project.id, request.action.key(), label_id],
            )
        } else {
            transaction.execute(
                "DELETE FROM label_requirements WHERE project_id = ?1 AND action = ?2",
                params![project.id, request.action.key()],
            )
        }
        .map_err(map_sql_error)?;
        commit(transaction)
    }

    /// The label the project requires for the action, or none when any ticket will do.
    pub fn required_label(&self, project_prefix: &str, action: TicketAction) -> Result<Option<TicketLabel>> {
        let prefix = normalize_prefix(project_prefix)?;
        self.read_snapshot(|db| {
            let project = require_project(db, &prefix)?;
            query_required_label(db, &project, action)
        })
    }
}

/// Every action with its required label.
pub(super) fn query_requirements(connection: &Connection, project: &Project) -> Result<Vec<LabelRequirement>> {
    let requirement = |action| {
        Ok(LabelRequirement {
            action,
            label_id: query_required_label(connection, project, action)?.map(|label| label.id),
        })
    };
    TicketAction::ALL.into_iter().map(requirement).collect()
}

/// Refuses a label that an action requires.
pub(super) fn reject_required_label(connection: &Connection, project: &Project, label: &Label) -> Result<()> {
    let requirements = query_requirements(connection, project)?;
    let Some(requirement) = requirements
        .iter()
        .find(|requirement| requirement.label_id.as_ref() == Some(&label.id))
    else {
        return Ok(());
    };
    Err(CoreError::new(
        ErrorCode::DomainRestriction,
        format!(
            "The label \"{}\" is required to {}. Require another label or none first.",
            label.name,
            requirement.action.phrase()
        ),
        json!({ "label_id": label.id, "required_by": requirement.action }),
    ))
}

fn query_required_label(
    connection: &Connection,
    project: &Project,
    action: TicketAction,
) -> Result<Option<TicketLabel>> {
    connection
        .query_row(
            "SELECT l.id, l.name FROM label_requirements r
             JOIN labels l ON l.project_id = r.project_id AND l.id = r.label_id
             WHERE r.project_id = ?1 AND r.action = ?2",
            [project.id.as_str(), action.key()],
            |row| {
                Ok(TicketLabel {
                    id: row.get(0)?,
                    name: row.get(1)?,
                })
            },
        )
        .optional()
        .map_err(map_sql_error)
}
