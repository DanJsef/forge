use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;

use super::requirement::reject_required_label;
use super::{Label, normalize_label_id, require_label_revision};
use crate::mutation::{
    MutationStart, begin_optional_mutation, commit_optional_mutation, fingerprint, normalize_key, now,
    validate_expected_revision,
};
use crate::project::{Project, ProjectPrefix, normalize_prefix, require_unarchived_project};
use crate::storage::{map_sql_error, query_all};
use crate::ticket::{normalize_affected_refs, normalize_ticket_reference, revise_ticket};
use crate::{CoreError, ErrorCode, ForgeStore, Result};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LabelDeletionScope {
    pub affected_refs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LabelDeletionPreview {
    pub label: Label,
    pub scope: LabelDeletionScope,
    pub affected_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct DeleteLabel {
    pub request_key: Option<String>,
    pub project_prefix: String,
    pub id: String,
    pub expected_revision: String,
    pub expected_scope: Option<LabelDeletionScope>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LabelDeletionResult {
    pub label: Label,
    pub scope: LabelDeletionScope,
    pub affected_count: u32,
    pub changed: bool,
    pub replayed: bool,
}

impl ForgeStore {
    pub fn preview_delete_label(
        &self,
        project_prefix: &str,
        id: &str,
        expected_revision: &str,
    ) -> Result<LabelDeletionPreview> {
        self.preview_delete_label_with_request_key(project_prefix, id, expected_revision, None)
    }

    pub fn preview_delete_label_with_request_key(
        &self,
        project_prefix: &str,
        id: &str,
        expected_revision: &str,
        request_key: Option<String>,
    ) -> Result<LabelDeletionPreview> {
        let normalized = NormalizedDeleteLabel::from_request(DeleteLabel {
            request_key,
            project_prefix: project_prefix.to_owned(),
            id: id.to_owned(),
            expected_revision: expected_revision.to_owned(),
            expected_scope: None,
        })?;
        self.read_snapshot(|db| current_label_deletion(db, &normalized).map(|(_, preview)| preview))
    }

    pub fn delete_label(&self, request: DeleteLabel) -> Result<LabelDeletionResult> {
        let normalized = NormalizedDeleteLabel::from_request(request)?;
        let fingerprint = fingerprint(&normalized)?;
        let mut connection = self.open_checked_connection()?;
        let transaction = match begin_optional_mutation::<LabelDeletionResult>(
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

        let (project, preview) = current_label_deletion(&transaction, &normalized)?;
        if let Some(expected_scope) = normalized.expected_scope.as_ref()
            && expected_scope != &preview.scope
        {
            return Err(CoreError::new(
                ErrorCode::RevisionConflict,
                "The label assignment scope changed since it was previewed.",
                json!({ "expected_scope": expected_scope, "current_scope": preview.scope }),
            ));
        }

        let timestamp = now();
        for reference in &preview.scope.affected_refs {
            let (_, number) = normalize_ticket_reference(reference)?;
            revise_ticket(&transaction, &project.id, number, &timestamp)?;
        }
        transaction
            .execute(
                "DELETE FROM task_labels WHERE project_id = ?1 AND label_id = ?2",
                params![project.id, normalized.id],
            )
            .map_err(map_sql_error)?;
        transaction
            .execute(
                "DELETE FROM labels WHERE project_id = ?1 AND id = ?2",
                params![project.id, normalized.id],
            )
            .map_err(map_sql_error)?;

        let result = LabelDeletionResult {
            affected_count: preview.affected_count,
            label: preview.label,
            scope: preview.scope,
            changed: true,
            replayed: false,
        };
        commit_optional_mutation(transaction, normalized.request_key.as_deref(), &fingerprint, result)
    }
}

#[derive(Serialize)]
struct NormalizedDeleteLabel {
    request_key: Option<String>,
    operation: &'static str,
    project_prefix: ProjectPrefix,
    id: String,
    expected_revision: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    expected_scope: Option<LabelDeletionScope>,
}

impl NormalizedDeleteLabel {
    fn from_request(request: DeleteLabel) -> Result<Self> {
        validate_expected_revision(&request.expected_revision)?;
        Ok(Self {
            request_key: request.request_key.map(normalize_key).transpose()?,
            operation: "label.delete",
            project_prefix: normalize_prefix(&request.project_prefix)?,
            id: normalize_label_id(&request.id)?,
            expected_revision: request.expected_revision,
            expected_scope: request.expected_scope.map(normalize_label_deletion_scope).transpose()?,
        })
    }
}

fn normalize_label_deletion_scope(mut scope: LabelDeletionScope) -> Result<LabelDeletionScope> {
    normalize_affected_refs(&mut scope.affected_refs)?;
    Ok(scope)
}

fn current_label_deletion(
    connection: &Connection,
    request: &NormalizedDeleteLabel,
) -> Result<(Project, LabelDeletionPreview)> {
    let project = require_unarchived_project(connection, &request.project_prefix)?;
    let label = require_label_revision(connection, &project, &request.id, &request.expected_revision)?;
    reject_required_label(connection, &project, &label)?;
    let scope = current_label_deletion_scope(connection, &project, &request.id)?;
    let preview = LabelDeletionPreview {
        affected_count: scope.affected_refs.len() as u32,
        label,
        scope,
    };
    Ok((project, preview))
}

fn current_label_deletion_scope(
    connection: &Connection,
    project: &Project,
    label_id: &str,
) -> Result<LabelDeletionScope> {
    let affected_refs = query_all(
        connection,
        "SELECT task_number FROM task_labels WHERE project_id = ?1 AND label_id = ?2 ORDER BY task_number",
        params![project.id, label_id],
        |row| Ok(format!("{}-{}", project.prefix, row.get::<_, i64>(0)?)),
    )?;
    Ok(LabelDeletionScope { affected_refs })
}
