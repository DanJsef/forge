use rusqlite::{Connection, OptionalExtension};
use serde_json::json;

use super::map_compatibility_error;
use crate::{CoreError, ErrorCode, Result};

pub(super) const APPLICATION_ID: i64 = 0x464F_5247;
pub(super) const SCHEMA_VERSION: i64 = 21;
/// Has no index for finding a ticket's subtickets or its blockers.
pub(super) const STORAGE_WITHOUT_TICKET_INDEXES: i64 = 20;
/// Queues work groups only for tickets with a label named ready-for-agent.
pub(super) const STORAGE_WITHOUT_LABEL_REQUIREMENTS: i64 = 19;
/// Stores one unnamed workflow per project, and queue entries that do not refer to it.
pub(super) const STORAGE_WITHOUT_NAMED_WORKFLOWS: i64 = 18;
pub(super) const STORAGE_WITHOUT_WORK_GROUP_QUEUES: i64 = 17;
/// Stores project workflows whose combined part may still route a failed Verify straight to Fix.
pub(super) const STORAGE_WITHOUT_REPAIR_STEP: i64 = 16;
pub(super) const STORAGE_WITH_ROLE_PROFILE_EXECUTION_SETTINGS: i64 = 15;
pub(super) const STORAGE_WITHOUT_ATTACHMENTS_SCHEMA_VERSION: i64 = 14;
pub(super) const ATTACHMENTS_SCHEMA: &str = "CREATE TABLE attachments (
    id TEXT PRIMARY KEY NOT NULL,
    project_id TEXT NOT NULL,
    ticket_number INTEGER NOT NULL,
    name TEXT NOT NULL,
    name_key TEXT NOT NULL,
    original_name TEXT NOT NULL,
    media_type TEXT NOT NULL,
    size_bytes INTEGER NOT NULL CHECK (size_bytes >= 0),
    created_at TEXT NOT NULL,
    FOREIGN KEY (project_id, ticket_number) REFERENCES tasks(project_id, number),
    UNIQUE (project_id, ticket_number, name_key)
)";
pub(super) const ATTACHMENTS_INDEX: &str =
    "CREATE INDEX attachments_order ON attachments(project_id, ticket_number, created_at DESC, id DESC)";
/// The one workflow of each project before workflows had names.
pub(super) const PROJECT_EXECUTION_SCHEMA: &str = "CREATE TABLE project_execution_settings (
    project_id TEXT PRIMARY KEY NOT NULL REFERENCES projects(id),
    revision TEXT NOT NULL,
    workflow_json TEXT NOT NULL
)";
/// `held_by` is null while the queue is not held.
pub(super) const PROJECT_QUEUES_SCHEMA: &str = "CREATE TABLE project_queues (
    project_id TEXT PRIMARY KEY NOT NULL REFERENCES projects(id),
    work_group_limit INTEGER NOT NULL DEFAULT 1 CHECK (work_group_limit >= 1),
    answer_window_minutes INTEGER NOT NULL DEFAULT 5 CHECK (answer_window_minutes >= 0),
    held_by TEXT CHECK (held_by IN ('operator', 'forge'))
)";
/// A project's named workflows; `name_key` is the case-folded name. `WORKFLOWS_DEFAULT_INDEX` allows one default.
pub(super) const WORKFLOWS_SCHEMA: &str = "CREATE TABLE workflows (
    id TEXT PRIMARY KEY NOT NULL,
    project_id TEXT NOT NULL REFERENCES projects(id),
    name TEXT NOT NULL CHECK (name <> '' AND name = trim(name)),
    name_key TEXT NOT NULL,
    is_default INTEGER NOT NULL DEFAULT 0 CHECK (is_default IN (0, 1)),
    revision TEXT NOT NULL,
    workflow_json TEXT NOT NULL,
    UNIQUE (project_id, name_key),
    UNIQUE (project_id, id)
)";
pub(super) const WORKFLOWS_DEFAULT_INDEX: &str =
    "CREATE UNIQUE INDEX workflows_default ON workflows(project_id) WHERE is_default = 1";
/// Branch names ignore case, as the desktop's file system does for refs.
pub(super) const QUEUED_WORK_GROUPS_SCHEMA: &str = "CREATE TABLE queued_work_groups (
    project_id TEXT NOT NULL,
    ticket_number INTEGER NOT NULL,
    position INTEGER NOT NULL,
    starting_ref TEXT NOT NULL,
    feature_branch TEXT NOT NULL COLLATE NOCASE,
    workflow_id TEXT NOT NULL,
    PRIMARY KEY (project_id, ticket_number),
    UNIQUE (project_id, feature_branch),
    FOREIGN KEY (project_id, ticket_number) REFERENCES tasks(project_id, number),
    FOREIGN KEY (project_id, workflow_id) REFERENCES workflows(project_id, id)
)";
pub(super) const QUEUED_WORK_GROUPS_WITHOUT_WORKFLOW_SCHEMA: &str = "CREATE TABLE queued_work_groups (
    project_id TEXT NOT NULL,
    ticket_number INTEGER NOT NULL,
    position INTEGER NOT NULL,
    starting_ref TEXT NOT NULL,
    feature_branch TEXT NOT NULL COLLATE NOCASE,
    PRIMARY KEY (project_id, ticket_number),
    UNIQUE (project_id, feature_branch),
    FOREIGN KEY (project_id, ticket_number) REFERENCES tasks(project_id, number)
)";
pub(super) const ROLE_PROFILE_EXECUTION_SCHEMA: &str = "CREATE TABLE project_execution_settings (
    project_id TEXT PRIMARY KEY NOT NULL REFERENCES projects(id),
    revision TEXT NOT NULL,
    profiles_json TEXT NOT NULL,
    explore_before_implementation INTEGER NOT NULL DEFAULT 0 CHECK (explore_before_implementation IN (0,1))
)";
pub(super) const STORAGE_WITH_FULL_SUITE_ROLE_PROMPTS: i64 = 13;
pub(super) const STORAGE_WITHOUT_PROJECT_EXECUTION_SETTINGS: i64 = 12;
pub(super) const STORAGE_WITHOUT_PROJECT_REPOSITORIES: i64 = 11;
pub(super) const PROJECT_REPOSITORIES_SCHEMA: &str = "CREATE TABLE project_repositories (
    project_id TEXT PRIMARY KEY NOT NULL REFERENCES projects(id),
    repository TEXT NOT NULL
)";
pub(super) const STORAGE_WITH_VERBOSE_ROLE_PROMPTS_SCHEMA_VERSION: i64 = 10;
pub(super) const STORAGE_WITH_OLD_ROLE_PROFILES_SCHEMA_VERSION: i64 = 9;
pub(super) const STORAGE_WITHOUT_ROLE_PROFILES_SCHEMA_VERSION: i64 = 8;
pub(super) const ROLE_PROFILE_SETTINGS_SCHEMA: &str = "CREATE TABLE role_profile_settings (
    id INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    revision TEXT NOT NULL,
    profiles_json TEXT NOT NULL
)";
pub(super) const STORAGE_WITHOUT_COMMENTS_SCHEMA_VERSION: i64 = 7;
pub(super) const STORAGE_COMPATIBILITY_VERSION: i64 = 2;
pub(super) const PROJECTS_ONLY_SCHEMA_VERSION: i64 = 1;
pub(super) const TICKETS_WITHOUT_DESCRIPTION_SCHEMA_VERSION: i64 = 2;
pub(super) const TICKETS_WITHOUT_HIERARCHY_SCHEMA_VERSION: i64 = 3;
pub(super) const TICKETS_WITHOUT_DEPENDENCIES_SCHEMA_VERSION: i64 = 4;
pub(super) const TICKETS_WITHOUT_LABELS_SCHEMA_VERSION: i64 = 5;
pub(super) const STORAGE_WITHOUT_COMPATIBILITY_METADATA_SCHEMA_VERSION: i64 = 6;
pub(super) const COMMENTS_SCHEMA: &str = "CREATE TABLE comments (
    id TEXT PRIMARY KEY NOT NULL,
    project_id TEXT NOT NULL,
    ticket_number INTEGER NOT NULL,
    body TEXT NOT NULL,
    created_at TEXT NOT NULL,
    edited_at TEXT,
    revision TEXT NOT NULL,
    FOREIGN KEY (project_id, ticket_number) REFERENCES tasks(project_id, number)
)";
pub(super) const COMMENTS_INDEX: &str =
    "CREATE INDEX comments_order ON comments(project_id, ticket_number, created_at DESC, id DESC)";
pub(super) const STORAGE_METADATA_SCHEMA: &str = "CREATE TABLE storage_metadata (
    id INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    compatibility_version INTEGER NOT NULL
)";
pub(super) const PROJECTS_SCHEMA: &str = "CREATE TABLE projects (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    prefix TEXT NOT NULL COLLATE NOCASE UNIQUE,
    revision TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    archived INTEGER NOT NULL DEFAULT 0 CHECK (archived IN (0, 1))
)";
pub(super) const RECEIPTS_SCHEMA: &str = "CREATE TABLE receipts (
    request_key TEXT PRIMARY KEY NOT NULL,
    fingerprint TEXT NOT NULL,
    result_json TEXT NOT NULL,
    committed_at TEXT NOT NULL
)";
pub(super) const TICKET_SEQUENCES_SCHEMA: &str = "CREATE TABLE task_sequences (
    project_id TEXT PRIMARY KEY NOT NULL REFERENCES projects(id),
    next_number INTEGER NOT NULL CHECK (next_number > 0)
)";
pub(super) const TICKETS_SCHEMA: &str = "CREATE TABLE tasks (
    project_id TEXT NOT NULL REFERENCES projects(id),
    number INTEGER NOT NULL CHECK (number > 0),
    title TEXT NOT NULL,
    description TEXT,
    stage TEXT NOT NULL CHECK (stage IN ('backlog', 'to-do', 'in-progress', 'done', 'canceled')),
    revision TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    trashed_at TEXT,
    parent_number INTEGER,
    PRIMARY KEY (project_id, number),
    FOREIGN KEY (project_id, parent_number) REFERENCES tasks(project_id, number)
)";
/// Find a ticket's subtickets and its blockers without reading the whole project.
pub(super) const TICKET_INDEXES: &str = "CREATE INDEX tasks_parent ON tasks(project_id, parent_number);
    CREATE INDEX dependencies_dependent ON dependencies(project_id, dependent_number, blocker_number)";
const TICKETS_WITHOUT_HIERARCHY_SCHEMA: &str = "CREATE TABLE tasks (
    project_id TEXT NOT NULL REFERENCES projects(id),
    number INTEGER NOT NULL CHECK (number > 0),
    title TEXT NOT NULL,
    description TEXT,
    stage TEXT NOT NULL CHECK (stage IN ('backlog', 'to-do', 'in-progress', 'done', 'canceled')),
    revision TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    trashed_at TEXT,
    PRIMARY KEY (project_id, number)
)";
const TICKETS_WITHOUT_DESCRIPTION_SCHEMA: &str = "CREATE TABLE tasks (
    project_id TEXT NOT NULL REFERENCES projects(id),
    number INTEGER NOT NULL CHECK (number > 0),
    title TEXT NOT NULL,
    stage TEXT NOT NULL CHECK (stage IN ('backlog', 'to-do', 'in-progress', 'done', 'canceled')),
    revision TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    trashed_at TEXT,
    PRIMARY KEY (project_id, number)
)";
pub(super) const DEPENDENCIES_SCHEMA: &str = "CREATE TABLE dependencies (
    project_id TEXT NOT NULL REFERENCES projects(id),
    blocker_number INTEGER NOT NULL,
    dependent_number INTEGER NOT NULL,
    PRIMARY KEY (project_id, blocker_number, dependent_number),
    FOREIGN KEY (project_id, blocker_number) REFERENCES tasks(project_id, number),
    FOREIGN KEY (project_id, dependent_number) REFERENCES tasks(project_id, number),
    CHECK (blocker_number <> dependent_number)
)";
pub(super) const LABELS_SCHEMA: &str = "CREATE TABLE labels (
    id TEXT PRIMARY KEY NOT NULL,
    project_id TEXT NOT NULL REFERENCES projects(id),
    name TEXT NOT NULL,
    name_key TEXT NOT NULL,
    revision TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (project_id, name_key),
    UNIQUE (project_id, id)
)";
pub(super) const TICKET_LABELS_SCHEMA: &str = "CREATE TABLE task_labels (
    project_id TEXT NOT NULL,
    task_number INTEGER NOT NULL,
    label_id TEXT NOT NULL,
    PRIMARY KEY (project_id, task_number, label_id),
    FOREIGN KEY (project_id, task_number) REFERENCES tasks(project_id, number),
    FOREIGN KEY (project_id, label_id) REFERENCES labels(project_id, id)
)";
/// `action` is a `TicketAction` key.
pub(super) const LABEL_REQUIREMENTS_SCHEMA: &str = "CREATE TABLE label_requirements (
    project_id TEXT NOT NULL,
    action TEXT NOT NULL,
    label_id TEXT NOT NULL,
    PRIMARY KEY (project_id, action),
    FOREIGN KEY (project_id, label_id) REFERENCES labels(project_id, id)
)";

pub(super) fn read_storage_identity(connection: &Connection) -> Result<(i64, i64)> {
    let application_id = connection
        .query_row("PRAGMA application_id", [], |row| row.get(0))
        .map_err(|error| {
            map_compatibility_error(
                error,
                "The Forge data file is corrupt or not a recognized SQLite database.",
            )
        })?;
    let version = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|error| map_compatibility_error(error, "The Forge data file format cannot be read."))?;
    Ok((application_id, version))
}

pub(super) fn is_historical_version(version: i64) -> bool {
    matches!(
        version,
        PROJECTS_ONLY_SCHEMA_VERSION
            | TICKETS_WITHOUT_DESCRIPTION_SCHEMA_VERSION
            | TICKETS_WITHOUT_HIERARCHY_SCHEMA_VERSION
            | TICKETS_WITHOUT_DEPENDENCIES_SCHEMA_VERSION
            | TICKETS_WITHOUT_LABELS_SCHEMA_VERSION
            | STORAGE_WITHOUT_COMPATIBILITY_METADATA_SCHEMA_VERSION
            | STORAGE_WITHOUT_COMMENTS_SCHEMA_VERSION
            | STORAGE_WITHOUT_ROLE_PROFILES_SCHEMA_VERSION
            | STORAGE_WITH_OLD_ROLE_PROFILES_SCHEMA_VERSION
            | STORAGE_WITHOUT_PROJECT_REPOSITORIES
            | STORAGE_WITH_VERBOSE_ROLE_PROMPTS_SCHEMA_VERSION
            | STORAGE_WITHOUT_PROJECT_EXECUTION_SETTINGS
            | STORAGE_WITH_FULL_SUITE_ROLE_PROMPTS
            | STORAGE_WITHOUT_ATTACHMENTS_SCHEMA_VERSION
            | STORAGE_WITH_ROLE_PROFILE_EXECUTION_SETTINGS
            | STORAGE_WITHOUT_REPAIR_STEP
            | STORAGE_WITHOUT_WORK_GROUP_QUEUES
            | STORAGE_WITHOUT_NAMED_WORKFLOWS
            | STORAGE_WITHOUT_LABEL_REQUIREMENTS
            | STORAGE_WITHOUT_TICKET_INDEXES
    )
}

pub(super) fn validate_historical_schema(connection: &Connection, current_version: i64) -> Result<()> {
    quick_check(connection)?;
    if current_version >= STORAGE_WITHOUT_PROJECT_EXECUTION_SETTINGS {
        validate_schema(connection, "project_repositories", PROJECT_REPOSITORIES_SCHEMA)?;
    }
    if current_version >= STORAGE_WITHOUT_LABEL_REQUIREMENTS {
        validate_schema(connection, "workflows", WORKFLOWS_SCHEMA)?;
    } else if current_version >= STORAGE_WITHOUT_REPAIR_STEP {
        validate_schema(connection, "project_execution_settings", PROJECT_EXECUTION_SCHEMA)?;
    } else if current_version >= STORAGE_WITH_FULL_SUITE_ROLE_PROMPTS {
        validate_schema(connection, "project_execution_settings", ROLE_PROFILE_EXECUTION_SCHEMA)?;
    } else if current_version >= STORAGE_WITH_OLD_ROLE_PROFILES_SCHEMA_VERSION {
        validate_schema(connection, "role_profile_settings", ROLE_PROFILE_SETTINGS_SCHEMA)?;
    }
    if current_version >= STORAGE_WITHOUT_COMMENTS_SCHEMA_VERSION {
        validate_schema(connection, "storage_metadata", STORAGE_METADATA_SCHEMA)?;
        let compatibility: i64 = connection
            .query_row(
                "SELECT compatibility_version FROM storage_metadata WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .map_err(super::map_sql_error)?;
        let expected = if current_version >= STORAGE_WITH_VERBOSE_ROLE_PROMPTS_SCHEMA_VERSION {
            2
        } else {
            1
        };
        if compatibility != expected {
            return Err(CoreError::storage_incompatible(
                "Unsupported storage compatibility version.",
            ));
        }
    }
    validate_schema(connection, "projects", PROJECTS_SCHEMA)?;
    validate_schema(connection, "receipts", RECEIPTS_SCHEMA)?;
    if current_version >= TICKETS_WITHOUT_DESCRIPTION_SCHEMA_VERSION {
        validate_schema(connection, "task_sequences", TICKET_SEQUENCES_SCHEMA)?;
        validate_schema(
            connection,
            "tasks",
            if current_version == TICKETS_WITHOUT_DESCRIPTION_SCHEMA_VERSION {
                TICKETS_WITHOUT_DESCRIPTION_SCHEMA
            } else if current_version == TICKETS_WITHOUT_HIERARCHY_SCHEMA_VERSION {
                TICKETS_WITHOUT_HIERARCHY_SCHEMA
            } else {
                TICKETS_SCHEMA
            },
        )?;
    }
    if current_version > TICKETS_WITHOUT_DEPENDENCIES_SCHEMA_VERSION {
        validate_schema(connection, "dependencies", DEPENDENCIES_SCHEMA)?;
    }
    if current_version > TICKETS_WITHOUT_LABELS_SCHEMA_VERSION {
        validate_schema(connection, "labels", LABELS_SCHEMA)?;
        validate_schema(connection, "task_labels", TICKET_LABELS_SCHEMA)?;
    }
    if current_version >= STORAGE_WITHOUT_ROLE_PROFILES_SCHEMA_VERSION {
        validate_schema(connection, "comments", COMMENTS_SCHEMA)?;
    }
    if current_version >= STORAGE_WITH_ROLE_PROFILE_EXECUTION_SETTINGS {
        validate_schema(connection, "attachments", ATTACHMENTS_SCHEMA)?;
    }
    if current_version >= STORAGE_WITHOUT_NAMED_WORKFLOWS {
        validate_schema(connection, "project_queues", PROJECT_QUEUES_SCHEMA)?;
        validate_schema(
            connection,
            "queued_work_groups",
            if current_version >= STORAGE_WITHOUT_LABEL_REQUIREMENTS {
                QUEUED_WORK_GROUPS_SCHEMA
            } else {
                QUEUED_WORK_GROUPS_WITHOUT_WORKFLOW_SCHEMA
            },
        )?;
    }
    if current_version > STORAGE_WITHOUT_LABEL_REQUIREMENTS {
        validate_schema(connection, "label_requirements", LABEL_REQUIREMENTS_SCHEMA)?;
    }
    Ok(())
}

pub(crate) fn validate_operation_compatibility(connection: &Connection) -> Result<()> {
    let (application_id, version) = read_storage_identity(connection)?;
    if application_id != APPLICATION_ID || version != SCHEMA_VERSION {
        return Err(CoreError::new(
            ErrorCode::StorageIncompatible,
            "The Forge data file uses an unsupported format.",
            json!({ "application_id": application_id, "schema_version": version, "supported_schema_version": SCHEMA_VERSION }),
        ));
    }
    validate_schema_shapes(connection)?;
    let compatibility_version: i64 = connection
        .query_row(
            "SELECT compatibility_version FROM storage_metadata WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| map_compatibility_error(error, "The Forge storage compatibility metadata cannot be read."))?
        .ok_or_else(|| CoreError::storage_incompatible("The Forge storage compatibility metadata is missing."))?;
    if compatibility_version != STORAGE_COMPATIBILITY_VERSION {
        return Err(CoreError::new(
            ErrorCode::StorageIncompatible,
            "This Forge process is incompatible with the stored data. Update or restart Forge.",
            json!({
                "compatibility_version": compatibility_version,
                "supported_compatibility_version": STORAGE_COMPATIBILITY_VERSION,
            }),
        ));
    }
    Ok(())
}

pub(super) fn validate_compatibility(connection: &Connection) -> Result<()> {
    validate_operation_compatibility(connection)?;
    quick_check(connection)
}

fn validate_schema_shapes(connection: &Connection) -> Result<()> {
    validate_schema(connection, "workflows", WORKFLOWS_SCHEMA)?;
    validate_schema(connection, "project_repositories", PROJECT_REPOSITORIES_SCHEMA)?;
    validate_schema(connection, "storage_metadata", STORAGE_METADATA_SCHEMA)?;
    validate_schema(connection, "projects", PROJECTS_SCHEMA)?;
    validate_schema(connection, "receipts", RECEIPTS_SCHEMA)?;
    validate_schema(connection, "task_sequences", TICKET_SEQUENCES_SCHEMA)?;
    validate_schema(connection, "tasks", TICKETS_SCHEMA)?;
    validate_schema(connection, "dependencies", DEPENDENCIES_SCHEMA)?;
    validate_schema(connection, "labels", LABELS_SCHEMA)?;
    validate_schema(connection, "task_labels", TICKET_LABELS_SCHEMA)?;
    validate_schema(connection, "comments", COMMENTS_SCHEMA)?;
    validate_schema(connection, "attachments", ATTACHMENTS_SCHEMA)?;
    validate_schema(connection, "project_queues", PROJECT_QUEUES_SCHEMA)?;
    validate_schema(connection, "queued_work_groups", QUEUED_WORK_GROUPS_SCHEMA)?;
    validate_schema(connection, "label_requirements", LABEL_REQUIREMENTS_SCHEMA)
}

fn quick_check(connection: &Connection) -> Result<()> {
    let integrity: String = connection
        .query_row("PRAGMA quick_check(1)", [], |row| row.get(0))
        .map_err(|error| map_compatibility_error(error, "The Forge data file failed its integrity check."))?;
    if integrity != "ok" {
        return Err(CoreError::storage_corrupt(
            "The Forge data file failed its integrity check and was preserved.",
        ));
    }
    Ok(())
}

fn validate_schema(connection: &Connection, object: &str, expected: &str) -> Result<()> {
    let actual: Option<String> = connection
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE type = 'table' AND name = ?1",
            [object],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| map_compatibility_error(error, "The Forge data schema cannot be read."))?;
    if actual.as_deref().map(normalize_schema) != Some(normalize_schema(expected)) {
        return Err(CoreError::storage_incompatible(format!(
            "The Forge {object} table has an unsupported shape."
        )));
    }
    Ok(())
}

fn normalize_schema(sql: &str) -> String {
    sql.chars().filter(|character| !character.is_whitespace()).collect()
}
