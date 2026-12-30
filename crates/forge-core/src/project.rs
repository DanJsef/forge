use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;
use uuid::Uuid;

use crate::mutation::{
    MutationStart, begin_mutation, commit_mutation, fingerprint, normalize_key, now, validate_expected_revision,
};
use crate::storage::{is_unique_constraint, map_sql_error, query_all};
use crate::{CoreError, ErrorCode, ForgeStore, Result};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub prefix: String,
    pub revision: String,
    pub created_at: String,
    pub updated_at: String,
    pub archived: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub repository: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ProjectMutation {
    pub project: Project,
    pub changed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct CreateProject {
    pub request_key: String,
    pub name: String,
    pub prefix: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct RenameProject {
    pub request_key: String,
    pub prefix: String,
    pub name: String,
    pub expected_revision: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ArchiveProject {
    pub request_key: String,
    pub prefix: String,
    pub expected_revision: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SetProjectRepository {
    pub request_key: String,
    pub prefix: String,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub repository: Option<String>,
    pub expected_revision: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct RestoreProject {
    pub request_key: String,
    pub prefix: String,
    pub expected_revision: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ProjectTicketCount {
    pub project_prefix: String,
    pub unfinished_count: u32,
}

impl ForgeStore {
    pub fn create_project(&self, request: CreateProject) -> Result<ProjectMutation> {
        let normalized = NormalizedCreate::from_request(request)?;
        let fingerprint = fingerprint(&normalized)?;
        let mut connection = self.open_checked_connection()?;
        let transaction = match begin_mutation(&mut connection, &normalized.request_key, &fingerprint)? {
            MutationStart::Replay(result) => return Ok(result),
            MutationStart::Execute(transaction) => transaction,
        };

        let now = now();
        let project = Project {
            id: Uuid::new_v4().to_string(),
            name: normalized.name,
            prefix: normalized.prefix.into_string(),
            revision: Uuid::new_v4().to_string(),
            created_at: now.clone(),
            updated_at: now,
            archived: false,
            repository: None,
        };
        transaction
            .execute(
                "INSERT INTO projects (id, name, prefix, revision, created_at, updated_at, archived)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0)",
                params![
                    project.id,
                    project.name,
                    project.prefix,
                    project.revision,
                    project.created_at,
                    project.updated_at
                ],
            )
            .map_err(|error| {
                if is_unique_constraint(&error) {
                    CoreError::new(
                        ErrorCode::PrefixTaken,
                        "That project prefix is already in use.",
                        json!({ "prefix": project.prefix }),
                    )
                } else {
                    map_sql_error(error)
                }
            })?;
        crate::project_execution::insert_standard_workflow(
            &transaction,
            &project.id,
            &crate::project_execution::new_revision(),
            &serde_json::to_string(&crate::Workflow::default()).map_err(CoreError::serialization)?,
        )?;
        crate::work_group_queue::insert_project_queue(&transaction, &project.id)?;
        let result = ProjectMutation { project, changed: true };
        commit_mutation(transaction, &normalized.request_key, &fingerprint, result)
    }

    pub fn rename_project(&self, request: RenameProject) -> Result<ProjectMutation> {
        let normalized = NormalizedRename::from_request(request)?;
        let fingerprint = fingerprint(&normalized)?;
        let mut connection = self.open_checked_connection()?;
        let transaction = match begin_mutation(&mut connection, &normalized.request_key, &fingerprint)? {
            MutationStart::Replay(result) => return Ok(result),
            MutationStart::Execute(transaction) => transaction,
        };

        let mut project = require_unarchived_project(&transaction, &normalized.prefix)?;
        require_project_revision(&project, &normalized.expected_revision)?;

        let changed = project.name != normalized.name;
        if changed {
            project.name = normalized.name;
            project.revision = Uuid::new_v4().to_string();
            project.updated_at = now();
            transaction
                .execute(
                    "UPDATE projects SET name = ?1, revision = ?2, updated_at = ?3 WHERE id = ?4",
                    params![project.name, project.revision, project.updated_at, project.id],
                )
                .map_err(map_sql_error)?;
        }
        let result = ProjectMutation { project, changed };
        commit_mutation(transaction, &normalized.request_key, &fingerprint, result)
    }

    pub fn set_project_repository(&self, mut request: SetProjectRepository) -> Result<ProjectMutation> {
        request.request_key = normalize_key(request.request_key)?;
        let prefix = normalize_prefix(&request.prefix)?;
        validate_expected_revision(&request.expected_revision)?;
        let fingerprint = fingerprint(&("project.repository", &request))?;
        // Check the filesystem outside the writer lock; a replay uses its committed receipt.
        let repository = request.repository.as_deref().map(validate_repository_root).transpose();
        let mut connection = self.open_checked_connection()?;
        let transaction = match begin_mutation(&mut connection, &request.request_key, &fingerprint)? {
            MutationStart::Replay(result) => return Ok(result),
            MutationStart::Execute(transaction) => transaction,
        };
        let mut project = require_unarchived_project(&transaction, &prefix)?;
        require_project_revision(&project, &request.expected_revision)?;
        let repository = repository?;
        let changed = project.repository != repository;
        if changed {
            if let Some(root) = &repository {
                transaction.execute("INSERT INTO project_repositories VALUES (?1, ?2) ON CONFLICT(project_id) DO UPDATE SET repository = excluded.repository", params![project.id, root]).map_err(map_sql_error)?;
            } else {
                transaction
                    .execute("DELETE FROM project_repositories WHERE project_id = ?1", [&project.id])
                    .map_err(map_sql_error)?;
            }
            project.repository = repository;
            project.revision = Uuid::new_v4().to_string();
            project.updated_at = now();
            transaction
                .execute(
                    "UPDATE projects SET revision = ?1, updated_at = ?2 WHERE id = ?3",
                    params![project.revision, project.updated_at, project.id],
                )
                .map_err(map_sql_error)?;
        }
        commit_mutation(
            transaction,
            &request.request_key,
            &fingerprint,
            ProjectMutation { project, changed },
        )
    }

    pub fn archive_project(&self, request: ArchiveProject) -> Result<ProjectMutation> {
        self.change_project_archived(NormalizedProjectArchive::from_archive(request)?)
    }

    pub fn restore_project(&self, request: RestoreProject) -> Result<ProjectMutation> {
        self.change_project_archived(NormalizedProjectArchive::from_restore(request)?)
    }

    fn change_project_archived(&self, normalized: NormalizedProjectArchive) -> Result<ProjectMutation> {
        let fingerprint = fingerprint(&normalized)?;
        let mut connection = self.open_checked_connection()?;
        let transaction = match begin_mutation(&mut connection, &normalized.request_key, &fingerprint)? {
            MutationStart::Replay(result) => return Ok(result),
            MutationStart::Execute(transaction) => transaction,
        };
        let mut project = require_project(&transaction, &normalized.prefix)?;
        require_project_revision(&project, &normalized.expected_revision)?;
        let changed = project.archived != normalized.archived;
        if changed {
            project.archived = normalized.archived;
            project.revision = Uuid::new_v4().to_string();
            project.updated_at = now();
            transaction
                .execute(
                    "UPDATE projects SET archived = ?1, revision = ?2, updated_at = ?3 WHERE id = ?4",
                    params![project.archived, project.revision, project.updated_at, project.id],
                )
                .map_err(map_sql_error)?;
            if project.archived {
                crate::work_group_queue::hold_archived_queue(&transaction, &project.id)?;
            }
        }
        let result = ProjectMutation { project, changed };
        commit_mutation(transaction, &normalized.request_key, &fingerprint, result)
    }

    pub fn list_projects(&self, include_archived: bool) -> Result<Vec<Project>> {
        let filter = if include_archived { "" } else { " WHERE archived = 0" };
        let sql = format!("{PROJECT_SELECT}{filter} ORDER BY name COLLATE NOCASE, prefix");
        self.read_snapshot(|db| query_all(db, &sql, [], project_from_row))
    }

    /// Sidebar projection: each non-trashed ticket's own stage determines its contribution.
    /// Read all project aggregates in one snapshot, independent of ticket-list pagination.
    pub fn project_ticket_counts(&self) -> Result<Vec<ProjectTicketCount>> {
        self.read_snapshot(|db| {
            query_all(
                db,
                "SELECT p.prefix, COUNT(t.number) FROM projects p
             LEFT JOIN tasks t ON t.project_id = p.id AND t.trashed_at IS NULL
                AND t.stage NOT IN ('done', 'canceled')
             GROUP BY p.id ORDER BY p.prefix",
                [],
                |row| {
                    Ok(ProjectTicketCount {
                        project_prefix: row.get(0)?,
                        unfinished_count: row.get(1)?,
                    })
                },
            )
        })
    }

    pub fn get_project(&self, prefix: &str) -> Result<Project> {
        let prefix = normalize_prefix(prefix)?;
        self.read_snapshot(|db| require_project(db, &prefix))
    }
}

#[derive(Serialize)]
#[serde(transparent)]
pub(crate) struct ProjectPrefix(String);

impl ProjectPrefix {
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    fn into_string(self) -> String {
        self.0
    }
}

#[derive(Serialize)]
struct NormalizedCreate {
    request_key: String,
    operation: &'static str,
    name: String,
    prefix: ProjectPrefix,
}
impl NormalizedCreate {
    fn from_request(request: CreateProject) -> Result<Self> {
        Ok(Self {
            request_key: normalize_key(request.request_key)?,
            operation: "project.create",
            name: normalize_name(request.name)?,
            prefix: normalize_prefix(&request.prefix)?,
        })
    }
}

#[derive(Serialize)]
struct NormalizedRename {
    request_key: String,
    operation: &'static str,
    prefix: ProjectPrefix,
    name: String,
    expected_revision: String,
}
impl NormalizedRename {
    fn from_request(request: RenameProject) -> Result<Self> {
        validate_expected_revision(&request.expected_revision)?;
        Ok(Self {
            request_key: normalize_key(request.request_key)?,
            operation: "project.rename",
            prefix: normalize_prefix(&request.prefix)?,
            name: normalize_name(request.name)?,
            expected_revision: request.expected_revision,
        })
    }
}

#[derive(Serialize)]
struct NormalizedProjectArchive {
    request_key: String,
    operation: &'static str,
    prefix: ProjectPrefix,
    expected_revision: String,
    archived: bool,
}

impl NormalizedProjectArchive {
    fn from_archive(request: ArchiveProject) -> Result<Self> {
        Self::new(request.request_key, request.prefix, request.expected_revision, true)
    }

    fn from_restore(request: RestoreProject) -> Result<Self> {
        Self::new(request.request_key, request.prefix, request.expected_revision, false)
    }

    fn new(request_key: String, prefix: String, expected_revision: String, archived: bool) -> Result<Self> {
        validate_expected_revision(&expected_revision)?;
        Ok(Self {
            request_key: normalize_key(request_key)?,
            operation: if archived { "project.archive" } else { "project.restore" },
            prefix: normalize_prefix(&prefix)?,
            expected_revision,
            archived,
        })
    }
}

/// Git terminates a path with one newline; whitespace before it belongs to the path.
pub fn decode_git_path(output: &[u8]) -> Option<&str> {
    std::str::from_utf8(output.strip_suffix(b"\n")?).ok()
}

fn validate_repository_root(repository: &str) -> Result<String> {
    let invalid = || {
        CoreError::invalid(
            "repository",
            "Enter the absolute path to a local Git working repository root, not a subdirectory.",
        )
    };
    let path = std::path::Path::new(repository);
    if !path.is_absolute() {
        return Err(invalid());
    }
    let root = path.canonicalize().map_err(|_| invalid())?;
    let mut git = std::process::Command::new("git");
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            git.env_remove(name);
        }
    }
    let output = git
        .arg("-C")
        .arg(&root)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .map_err(|_| CoreError::invalid("repository", "Git could not run. Install Git and retry."))?;
    let root = root.into_os_string().into_string().map_err(|_| invalid())?;
    if !output.status.success() || decode_git_path(&output.stdout) != Some(root.as_str()) {
        return Err(invalid());
    }
    Ok(root)
}

fn require_project_revision(project: &Project, expected_revision: &str) -> Result<()> {
    if project.revision != expected_revision {
        return Err(CoreError::new(
            ErrorCode::RevisionConflict,
            "The project changed since it was loaded.",
            json!({ "expected_revision": expected_revision, "current_revision": project.revision }),
        ));
    }
    Ok(())
}

pub(crate) fn reject_archived_project(project: &Project) -> Result<()> {
    if project.archived {
        Err(CoreError::new(
            ErrorCode::DomainRestriction,
            "Restore the archived project before changing it.",
            json!({ "project_prefix": project.prefix, "archived": true }),
        ))
    } else {
        Ok(())
    }
}

fn normalize_name(name: String) -> Result<String> {
    let name = name.trim().to_owned();
    if name.is_empty() {
        return Err(CoreError::invalid("name", "Project name cannot be blank."));
    }
    Ok(name)
}

pub(crate) fn normalize_prefix(prefix: &str) -> Result<ProjectPrefix> {
    let prefix = prefix.trim().to_ascii_uppercase();
    if prefix.is_empty() || prefix.len() > 10 || !prefix.bytes().all(|byte| byte.is_ascii_uppercase()) {
        return Err(CoreError::invalid("prefix", "Prefix must contain 1–10 letters A–Z."));
    }
    Ok(ProjectPrefix(prefix))
}

pub(crate) fn require_project(connection: &Connection, prefix: &ProjectPrefix) -> Result<Project> {
    query_project(connection, prefix.as_str())?.ok_or_else(|| {
        CoreError::new(
            ErrorCode::NotFound,
            "Project not found.",
            json!({ "prefix": prefix.as_str() }),
        )
    })
}

pub(crate) fn require_unarchived_project(connection: &Connection, prefix: &ProjectPrefix) -> Result<Project> {
    let project = require_project(connection, prefix)?;
    reject_archived_project(&project)?;
    Ok(project)
}

const PROJECT_SELECT: &str = "SELECT id, name, prefix, revision, created_at, updated_at, archived, (SELECT repository FROM project_repositories WHERE project_id = projects.id) FROM projects";

pub(crate) fn query_project(connection: &Connection, prefix: &str) -> Result<Option<Project>> {
    connection
        .query_row(
            &format!("{PROJECT_SELECT} WHERE prefix = ?1 COLLATE NOCASE"),
            [prefix],
            project_from_row,
        )
        .optional()
        .map_err(map_sql_error)
}

fn project_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Project> {
    Ok(Project {
        id: row.get(0)?,
        name: row.get(1)?,
        prefix: {
            let mut prefix: String = row.get(2)?;
            prefix.make_ascii_uppercase();
            prefix
        },
        revision: row.get(3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
        archived: row.get(6)?,
        repository: row.get(7)?,
    })
}
