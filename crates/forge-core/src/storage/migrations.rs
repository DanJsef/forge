//! Atomic upgrades of recognized historical stores, with version rechecking
//! after acquisition of the writer lock.

use rusqlite::Connection;

use super::schema::{
    APPLICATION_ID, ATTACHMENTS_INDEX, ATTACHMENTS_SCHEMA, COMMENTS_INDEX, COMMENTS_SCHEMA, DEPENDENCIES_SCHEMA,
    LABEL_REQUIREMENTS_SCHEMA, LABELS_SCHEMA, PROJECT_QUEUES_SCHEMA, PROJECTS_ONLY_SCHEMA_VERSION,
    QUEUED_WORK_GROUPS_SCHEMA, SCHEMA_VERSION, STORAGE_COMPATIBILITY_VERSION, STORAGE_METADATA_SCHEMA,
    STORAGE_WITH_FULL_SUITE_ROLE_PROMPTS, STORAGE_WITH_OLD_ROLE_PROFILES_SCHEMA_VERSION,
    STORAGE_WITH_ROLE_PROFILE_EXECUTION_SETTINGS, STORAGE_WITH_VERBOSE_ROLE_PROMPTS_SCHEMA_VERSION,
    STORAGE_WITHOUT_COMPATIBILITY_METADATA_SCHEMA_VERSION, STORAGE_WITHOUT_LABEL_REQUIREMENTS,
    STORAGE_WITHOUT_NAMED_WORKFLOWS, STORAGE_WITHOUT_REPAIR_STEP, STORAGE_WITHOUT_ROLE_PROFILES_SCHEMA_VERSION,
    TICKET_INDEXES, TICKET_LABELS_SCHEMA, TICKET_SEQUENCES_SCHEMA, TICKETS_SCHEMA,
    TICKETS_WITHOUT_DEPENDENCIES_SCHEMA_VERSION, TICKETS_WITHOUT_DESCRIPTION_SCHEMA_VERSION,
    TICKETS_WITHOUT_HIERARCHY_SCHEMA_VERSION, TICKETS_WITHOUT_LABELS_SCHEMA_VERSION, WORKFLOWS_DEFAULT_INDEX,
    WORKFLOWS_SCHEMA, is_historical_version, read_storage_identity, validate_historical_schema,
};
use super::{begin_write, commit, map_sql_error};
use crate::mutation::test_fault_point;
use crate::{ForgeStore, Result};

impl ForgeStore {
    #[expect(clippy::too_many_lines)]
    pub(super) fn migrate_if_needed(&self) -> Result<()> {
        let mut connection = self.open_existing_connection()?;
        let (application_id, version) = read_storage_identity(&connection)?;
        if application_id != APPLICATION_ID || version == SCHEMA_VERSION {
            return Ok(());
        }
        if !is_historical_version(version) {
            return Ok(());
        }

        migration_before_lock_interleaving_point();
        let transaction = begin_write(&mut connection)?;
        migration_interleaving_point();
        let (application_id, current_version) = read_storage_identity(&transaction)?;
        if application_id != APPLICATION_ID || current_version == SCHEMA_VERSION {
            return commit(transaction);
        }
        if !is_historical_version(current_version) {
            return Ok(());
        }
        validate_historical_schema(&transaction, current_version)?;
        let backup = self.copy_before_format_change()?;
        let metadata_upgrade = format!(
            "{STORAGE_METADATA_SCHEMA};
             INSERT INTO storage_metadata (id, compatibility_version) VALUES (1, {STORAGE_COMPATIBILITY_VERSION});"
        );
        match current_version {
            PROJECTS_ONLY_SCHEMA_VERSION => transaction
                .execute_batch(&format!(
                    "{TICKET_SEQUENCES_SCHEMA}; {TICKETS_SCHEMA}; {DEPENDENCIES_SCHEMA}; {LABELS_SCHEMA}; {TICKET_LABELS_SCHEMA}; {metadata_upgrade}"
                ))
                .map_err(map_sql_error)?,
            TICKETS_WITHOUT_DESCRIPTION_SCHEMA_VERSION => transaction
                .execute_batch(&format!(
                    "ALTER TABLE tasks RENAME TO tasks_without_description;
                     {TICKETS_SCHEMA};
                     INSERT INTO tasks (project_id, number, title, description, stage, revision, created_at, updated_at, trashed_at, parent_number)
                     SELECT project_id, number, title, NULL, stage, revision, created_at, updated_at, trashed_at, NULL
                     FROM tasks_without_description;
                     DROP TABLE tasks_without_description;
                     {DEPENDENCIES_SCHEMA}; {LABELS_SCHEMA}; {TICKET_LABELS_SCHEMA}; {metadata_upgrade}"
                ))
                .map_err(map_sql_error)?,
            TICKETS_WITHOUT_HIERARCHY_SCHEMA_VERSION => transaction
                .execute_batch(&format!(
                    "ALTER TABLE tasks RENAME TO tasks_without_hierarchy;
                     {TICKETS_SCHEMA};
                     INSERT INTO tasks (project_id, number, title, description, stage, revision, created_at, updated_at, trashed_at, parent_number)
                     SELECT project_id, number, title, description, stage, revision, created_at, updated_at, trashed_at, NULL
                     FROM tasks_without_hierarchy;
                     DROP TABLE tasks_without_hierarchy;
                     {DEPENDENCIES_SCHEMA}; {LABELS_SCHEMA}; {TICKET_LABELS_SCHEMA}; {metadata_upgrade}"
                ))
                .map_err(map_sql_error)?,
            TICKETS_WITHOUT_DEPENDENCIES_SCHEMA_VERSION => transaction
                .execute_batch(&format!(
                    "{DEPENDENCIES_SCHEMA}; {LABELS_SCHEMA}; {TICKET_LABELS_SCHEMA}; {metadata_upgrade}"
                ))
                .map_err(map_sql_error)?,
            TICKETS_WITHOUT_LABELS_SCHEMA_VERSION => transaction
                .execute_batch(&format!(
                    "{LABELS_SCHEMA}; {TICKET_LABELS_SCHEMA}; {metadata_upgrade}"
                ))
                .map_err(map_sql_error)?,
            STORAGE_WITHOUT_COMPATIBILITY_METADATA_SCHEMA_VERSION => transaction
                .execute_batch(&metadata_upgrade)
                .map_err(map_sql_error)?,
            _ => {}
        }
        if current_version < STORAGE_WITHOUT_ROLE_PROFILES_SCHEMA_VERSION {
            transaction
                .execute_batch(&format!("{COMMENTS_SCHEMA}; {COMMENTS_INDEX};"))
                .map_err(map_sql_error)?;
        }
        if current_version <= super::schema::STORAGE_WITHOUT_PROJECT_REPOSITORIES {
            transaction
                .execute_batch(super::schema::PROJECT_REPOSITORIES_SCHEMA)
                .map_err(map_sql_error)?;
        }
        if current_version <= STORAGE_WITHOUT_NAMED_WORKFLOWS {
            name_project_workflows(&transaction, current_version)?;
        }
        if current_version == STORAGE_WITHOUT_REPAIR_STEP {
            crate::project_execution::add_repair_to_stored_workflows(&transaction)?;
        }
        if current_version < STORAGE_WITH_ROLE_PROFILE_EXECUTION_SETTINGS {
            transaction
                .execute_batch(&format!("{ATTACHMENTS_SCHEMA}; {ATTACHMENTS_INDEX};"))
                .map_err(map_sql_error)?;
        }
        let queue_upgrade = if current_version < STORAGE_WITHOUT_NAMED_WORKFLOWS {
            format!(
                "{PROJECT_QUEUES_SCHEMA}; {QUEUED_WORK_GROUPS_SCHEMA};
                 INSERT INTO project_queues (project_id) SELECT id FROM projects;"
            )
        } else if current_version == STORAGE_WITHOUT_NAMED_WORKFLOWS {
            format!(
                "ALTER TABLE queued_work_groups RENAME TO queued_work_groups_without_workflow;
                 {QUEUED_WORK_GROUPS_SCHEMA};
                 INSERT INTO queued_work_groups (project_id, ticket_number, position, starting_ref, feature_branch, workflow_id)
                 SELECT q.project_id, q.ticket_number, q.position, q.starting_ref, q.feature_branch, w.id
                 FROM queued_work_groups_without_workflow q
                 JOIN workflows w ON w.project_id = q.project_id AND w.is_default = 1;
                 DROP TABLE queued_work_groups_without_workflow;"
            )
        } else {
            String::new()
        };
        transaction.execute_batch(&queue_upgrade).map_err(map_sql_error)?;
        if current_version <= STORAGE_WITHOUT_LABEL_REQUIREMENTS {
            require_ready_for_agent(&transaction)?;
        }
        transaction.execute_batch(TICKET_INDEXES).map_err(map_sql_error)?;
        transaction.execute_batch(&format!(
            "UPDATE storage_metadata SET compatibility_version = {STORAGE_COMPATIBILITY_VERSION} WHERE id = 1; PRAGMA user_version = {SCHEMA_VERSION};"
        )).map_err(map_sql_error)?;
        migration_fault_after_upgrade()?;
        backup.keep()?;
        commit(transaction)
    }
}

/// Queueing used to need a label with this name, so each project that has one now requires it.
fn require_ready_for_agent(db: &Connection) -> Result<()> {
    db.execute_batch(LABEL_REQUIREMENTS_SCHEMA).map_err(map_sql_error)?;
    db.execute(
        "INSERT INTO label_requirements (project_id, action, label_id)
         SELECT project_id, ?1, id FROM labels WHERE name_key = 'ready-for-agent'",
        [crate::TicketAction::QueueWorkGroup.key()],
    )
    .map_err(map_sql_error)?;
    Ok(())
}

/// Turns each project's stored workflow, or its older role profiles, into its default workflow named Standard.
fn name_project_workflows(db: &Connection, version: i64) -> Result<()> {
    let stored: Vec<(String, String, String)> = if version < STORAGE_WITHOUT_REPAIR_STEP {
        legacy_workflows(db, version)?
            .into_iter()
            .map(|(project_id, workflow)| {
                let json = serde_json::to_string(&workflow).map_err(crate::CoreError::serialization)?;
                Ok((project_id, crate::project_execution::new_revision(), json))
            })
            .collect::<Result<_>>()?
    } else {
        super::query_all(
            db,
            "SELECT project_id, revision, workflow_json FROM project_execution_settings",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?
    };
    if version >= STORAGE_WITH_FULL_SUITE_ROLE_PROMPTS {
        db.execute_batch("DROP TABLE project_execution_settings")
            .map_err(map_sql_error)?;
    } else if version >= STORAGE_WITH_OLD_ROLE_PROFILES_SCHEMA_VERSION {
        db.execute_batch("DROP TABLE role_profile_settings")
            .map_err(map_sql_error)?;
    }
    db.execute_batch(&format!("{WORKFLOWS_SCHEMA}; {WORKFLOWS_DEFAULT_INDEX};"))
        .map_err(map_sql_error)?;
    for (project_id, revision, json) in &stored {
        crate::project_execution::insert_standard_workflow(db, project_id, revision, json)?;
    }
    Ok(())
}

/// Each project's workflow converted from the role profiles a historical store holds: per project
/// from version 13, Forge-wide from version 10, and defaults before that.
fn legacy_workflows(db: &Connection, version: i64) -> Result<Vec<(String, crate::Workflow)>> {
    let unreadable = || crate::CoreError::storage_incompatible("The stored role profiles cannot be read.");
    let workflow = |json: &str, explore| crate::Workflow::from_legacy_profiles(json, explore).ok_or_else(unreadable);
    let project_ids =
        || -> Result<Vec<String>> { super::query_all(db, "SELECT id FROM projects", [], |row| row.get(0)) };
    if version >= STORAGE_WITH_FULL_SUITE_ROLE_PROMPTS {
        let rows: Vec<(String, String, bool)> = super::query_all(
            db,
            "SELECT project_id, profiles_json, explore_before_implementation FROM project_execution_settings",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        return rows
            .into_iter()
            .map(|(id, json, explore)| Ok((id, workflow(&json, explore)?)))
            .collect();
    }
    let workflow = if version >= STORAGE_WITH_VERBOSE_ROLE_PROMPTS_SCHEMA_VERSION {
        let json: String = db
            .query_row(
                "SELECT profiles_json FROM role_profile_settings WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .map_err(map_sql_error)?;
        workflow(&json, false)?
    } else {
        crate::Workflow::default()
    };
    Ok(project_ids()?.into_iter().map(|id| (id, workflow.clone())).collect())
}

#[cfg(test)]
thread_local! {
    static FAIL_MIGRATION_AFTER_UPGRADE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
static MIGRATION_INTERLEAVING_BARRIER: std::sync::Mutex<Option<std::sync::Arc<std::sync::Barrier>>> =
    std::sync::Mutex::new(None);

#[cfg(test)]
static MIGRATION_BEFORE_LOCK_BARRIER: std::sync::Mutex<Option<std::sync::Arc<std::sync::Barrier>>> =
    std::sync::Mutex::new(None);

fn migration_before_lock_interleaving_point() {
    test_fault_point("migration-before-lock");
    #[cfg(test)]
    let barrier = MIGRATION_BEFORE_LOCK_BARRIER.lock().unwrap().take();
    #[cfg(test)]
    if let Some(barrier) = barrier {
        barrier.wait();
        barrier.wait();
    }
}

fn migration_interleaving_point() {
    #[cfg(test)]
    if let Some(barrier) = MIGRATION_INTERLEAVING_BARRIER.lock().unwrap().take() {
        barrier.wait();
        barrier.wait();
    }
}

fn migration_fault_after_upgrade() -> Result<()> {
    #[cfg(test)]
    if FAIL_MIGRATION_AFTER_UPGRADE.get() {
        return Err(crate::CoreError::new(
            crate::ErrorCode::Storage,
            "Injected migration failure.",
            serde_json::json!({}),
        ));
    }
    test_fault_point("migration-before-commit");
    Ok(())
}

#[cfg(test)]
mod migration_tests {
    use super::super::OPERATION_AFTER_OPEN_BARRIER;
    use super::*;
    use crate::ErrorCode;
    use rusqlite::Connection;
    use std::path::PathBuf;

    static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn recognized_v6_store() -> (tempfile::TempDir, PathBuf) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("forge.sqlite3");
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(include_str!("../../tests/fixtures/storage-v6.sql"))
            .unwrap();
        connection.close().unwrap();
        (directory, path)
    }

    #[test]
    fn failed_upgrade_rolls_back_schema_and_compatibility_metadata_together() {
        let _guard = TEST_LOCK.lock().unwrap();
        let (_directory, path) = recognized_v6_store();

        FAIL_MIGRATION_AFTER_UPGRADE.set(true);
        let error = ForgeStore::open(&path).unwrap_err();
        FAIL_MIGRATION_AFTER_UPGRADE.set(false);
        assert_eq!(error.code(), ErrorCode::Storage);

        let connection = Connection::open(&path).unwrap();
        assert_eq!(
            connection
                .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
                .unwrap(),
            6
        );
        assert_eq!(
            connection
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_schema WHERE type = 'table' AND name = 'storage_metadata'",
                    [],
                    |row| row.get::<_, i64>(0),
                )
                .unwrap(),
            0
        );
    }

    #[test]
    fn failed_upgrade_keeps_the_earlier_backup() {
        let _guard = TEST_LOCK.lock().unwrap();
        let (directory, path) = recognized_v6_store();
        let backup = directory.path().join("forge.sqlite3.before-format-change");
        std::fs::write(&backup, "earlier copy").unwrap();

        FAIL_MIGRATION_AFTER_UPGRADE.set(true);
        let error = ForgeStore::open(&path).unwrap_err();
        FAIL_MIGRATION_AFTER_UPGRADE.set(false);

        assert_eq!(error.message, "Injected migration failure.");
        assert_eq!(std::fs::read(&backup).unwrap(), b"earlier copy");
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 2);
    }

    #[test]
    fn upgrade_is_rolled_back_when_the_backup_cannot_be_kept() {
        let _guard = TEST_LOCK.lock().unwrap();
        let (directory, path) = recognized_v6_store();
        let original = std::fs::read(&path).unwrap();
        std::fs::create_dir(directory.path().join("forge.sqlite3.before-format-change")).unwrap();

        let error = ForgeStore::open(&path).unwrap_err();

        assert_eq!(error.code(), ErrorCode::Storage);
        assert!(error.message.contains("could not back up its data"), "{error}");
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }

    #[test]
    fn competing_upgrade_rechecks_the_version_after_waiting_for_the_writer() {
        let _guard = TEST_LOCK.lock().unwrap();
        let (_directory, path) = recognized_v6_store();
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        *MIGRATION_INTERLEAVING_BARRIER.lock().unwrap() = Some(barrier.clone());

        let first_path = path.clone();
        let first = std::thread::spawn(move || ForgeStore::open(first_path));
        barrier.wait();

        let before_lock = std::sync::Arc::new(std::sync::Barrier::new(2));
        *MIGRATION_BEFORE_LOCK_BARRIER.lock().unwrap() = Some(before_lock.clone());
        let second_path = path.clone();
        let second = std::thread::spawn(move || ForgeStore::open(second_path));
        before_lock.wait();
        barrier.wait();
        before_lock.wait();

        assert!(first.join().unwrap().is_ok());
        assert!(second.join().unwrap().is_ok());
    }

    fn customized_v9_store() -> (tempfile::TempDir, PathBuf) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("forge.sqlite3");
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(include_str!("../../tests/fixtures/storage-v9.sql"))
            .unwrap();
        drop(connection);
        (directory, path)
    }

    #[test]
    fn failed_profile_reset_rolls_back_prompts_revision_and_compatibility() {
        let _guard = TEST_LOCK.lock().unwrap();
        let (_directory, path) = customized_v9_store();
        let original = std::fs::read(&path).unwrap();
        FAIL_MIGRATION_AFTER_UPGRADE.set(true);
        let error = ForgeStore::open(&path).unwrap_err();
        FAIL_MIGRATION_AFTER_UPGRADE.set(false);
        assert_eq!(error.code(), ErrorCode::Storage);
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let reset = ForgeStore::open(&path)
            .unwrap()
            .project_execution_settings("AT")
            .unwrap();
        assert_eq!(reset.workflow, crate::Workflow::default());
        assert_ne!(reset.revision, "old-settings-revision");
    }

    #[test]
    fn failed_repair_upgrade_rolls_back_workflows_and_schema_version_together() {
        let _guard = TEST_LOCK.lock().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("forge.sqlite3");
        let mut old = crate::Workflow::default();
        old.combined.retain(|step| step.name != "Repair");
        old.combined[0].outcomes[1].next = Some("Fix".into());
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(include_str!("../../tests/fixtures/storage-v18.sql"))
            .unwrap();
        connection
            .execute(
                "UPDATE project_execution_settings SET workflow_json = ?",
                [serde_json::to_string(&old).unwrap()],
            )
            .unwrap();
        connection
            .execute_batch(&format!(
                "DROP TABLE queued_work_groups; DROP TABLE project_queues;
                 PRAGMA user_version = {STORAGE_WITHOUT_REPAIR_STEP};"
            ))
            .unwrap();
        drop(connection);
        let original = std::fs::read(&path).unwrap();

        FAIL_MIGRATION_AFTER_UPGRADE.set(true);
        let error = ForgeStore::open(&path).unwrap_err();
        FAIL_MIGRATION_AFTER_UPGRADE.set(false);
        assert_eq!(error.code(), ErrorCode::Storage);
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let upgraded = ForgeStore::open(&path)
            .unwrap()
            .project_execution_settings("AT")
            .unwrap();
        assert_eq!(upgraded.workflow, crate::Workflow::default());
    }

    #[test]
    fn failed_workflow_upgrade_changes_nothing() {
        let _guard = TEST_LOCK.lock().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("forge.sqlite3");
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(include_str!("../../tests/fixtures/storage-v18.sql"))
            .unwrap();
        drop(connection);
        let original = std::fs::read(&path).unwrap();

        FAIL_MIGRATION_AFTER_UPGRADE.set(true);
        let error = ForgeStore::open(&path).unwrap_err();
        FAIL_MIGRATION_AFTER_UPGRADE.set(false);
        assert_eq!(error.code(), ErrorCode::Storage);
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(
            ForgeStore::open(&path)
                .unwrap()
                .work_group_queue("AT")
                .unwrap()
                .entries
                .len(),
            2
        );
    }

    #[test]
    fn failed_label_requirement_upgrade_changes_nothing() {
        let _guard = TEST_LOCK.lock().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("forge.sqlite3");
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(include_str!("../../tests/fixtures/storage-v19.sql"))
            .unwrap();
        drop(connection);
        let original = std::fs::read(&path).unwrap();

        FAIL_MIGRATION_AFTER_UPGRADE.set(true);
        let error = ForgeStore::open(&path).unwrap_err();
        FAIL_MIGRATION_AFTER_UPGRADE.set(false);
        assert_eq!(error.code(), ErrorCode::Storage);
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let required = ForgeStore::open(&path)
            .unwrap()
            .required_label("AT", crate::TicketAction::QueueWorkGroup)
            .unwrap();
        assert_eq!(required.unwrap().name, "Ready-For-Agent");
    }

    #[test]
    fn failed_index_upgrade_changes_nothing() {
        let _guard = TEST_LOCK.lock().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("forge.sqlite3");
        Connection::open(&path)
            .unwrap()
            .execute_batch(include_str!("../../tests/fixtures/storage-v20.sql"))
            .unwrap();
        let original = std::fs::read(&path).unwrap();

        FAIL_MIGRATION_AFTER_UPGRADE.set(true);
        let error = ForgeStore::open(&path).unwrap_err();
        FAIL_MIGRATION_AFTER_UPGRADE.set(false);
        assert_eq!(error.message, "Injected migration failure.");
        assert_eq!(std::fs::read(&path).unwrap(), original);
        ForgeStore::open(&path).unwrap();
    }

    #[test]
    fn waiting_profile_migration_preserves_edits_committed_by_the_winning_upgrade() {
        let _guard = TEST_LOCK.lock().unwrap();
        let (_directory, path) = customized_v9_store();
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        *MIGRATION_BEFORE_LOCK_BARRIER.lock().unwrap() = Some(barrier.clone());
        let waiting_path = path.clone();
        let waiting = std::thread::spawn(move || ForgeStore::open(waiting_path));
        barrier.wait();
        let winner = ForgeStore::open(&path).unwrap();
        let initial = winner.project_execution_settings("AT").unwrap();
        let mut workflow = initial.workflow;
        workflow.ticket[0].targets[0].target = "Preserve the winning writer's new draft".into();
        let saved = winner
            .update_project_execution_settings(crate::UpdateProjectExecutionSettings {
                project_prefix: "AT".into(),
                workflow_id: winner.default_workflow("AT").unwrap().id,
                request_key: "winning-writer".into(),
                expected_revision: initial.revision,
                workflow,
            })
            .unwrap();
        barrier.wait();
        assert_eq!(
            waiting
                .join()
                .unwrap()
                .unwrap()
                .project_execution_settings("AT")
                .unwrap(),
            saved.settings
        );
    }

    #[test]
    fn profile_migration_rechecks_compatibility_under_the_writer_lock() {
        let _guard = TEST_LOCK.lock().unwrap();
        let (_directory, path) = customized_v9_store();
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        *MIGRATION_BEFORE_LOCK_BARRIER.lock().unwrap() = Some(barrier.clone());
        let waiting_path = path.clone();
        let waiting = std::thread::spawn(move || ForgeStore::open(waiting_path));
        barrier.wait();
        let connection = Connection::open(&path).unwrap();
        connection
            .execute("UPDATE storage_metadata SET compatibility_version = 99", [])
            .unwrap();
        let preserved = std::fs::read(&path).unwrap();
        barrier.wait();
        assert_eq!(
            waiting.join().unwrap().unwrap_err().code(),
            ErrorCode::StorageIncompatible
        );
        assert_eq!(std::fs::read(&path).unwrap(), preserved);
    }

    #[test]
    fn opened_settings_connections_reject_compatibility_changes_before_read_or_replay() {
        let _guard = TEST_LOCK.lock().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("forge.sqlite3");
        let store = ForgeStore::initialize(&path).unwrap();
        store
            .create_project(crate::CreateProject {
                request_key: "project".into(),
                name: "Atlas".into(),
                prefix: "AT".into(),
            })
            .unwrap();
        let initial = store.project_execution_settings("AT").unwrap();
        let request = crate::UpdateProjectExecutionSettings {
            project_prefix: "AT".into(),
            workflow_id: store.default_workflow("AT").unwrap().id,
            request_key: "retained-settings-receipt".into(),
            expected_revision: initial.revision,
            workflow: initial.workflow,
        };
        let saved = store.update_project_execution_settings(request.clone()).unwrap();
        for replay in [false, true] {
            let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
            *OPERATION_AFTER_OPEN_BARRIER.lock().unwrap() = Some(barrier.clone());
            let stale = store.clone();
            let request = request.clone();
            let operation = std::thread::spawn(move || {
                if replay {
                    stale.update_project_execution_settings(request).map(|r| r.settings)
                } else {
                    stale.project_execution_settings("AT")
                }
            });
            barrier.wait();
            let connection = Connection::open(&path).unwrap();
            connection
                .execute("UPDATE storage_metadata SET compatibility_version = 99", [])
                .unwrap();
            barrier.wait();
            assert_eq!(
                operation.join().unwrap().unwrap_err().code(),
                ErrorCode::StorageIncompatible
            );
            connection
                .execute("UPDATE storage_metadata SET compatibility_version = 2", [])
                .unwrap();
            assert_eq!(store.project_execution_settings("AT").unwrap(), saved.settings);
        }
    }

    #[test]
    fn read_rechecks_schema_shape_in_its_snapshot_after_opening() {
        let _guard = TEST_LOCK.lock().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("forge.sqlite3");
        let store = ForgeStore::initialize(&path).unwrap();
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        *OPERATION_AFTER_OPEN_BARRIER.lock().unwrap() = Some(barrier.clone());

        let reader = std::thread::spawn(move || store.list_projects(false));
        barrier.wait();
        let connection = Connection::open(&path).unwrap();
        connection
            .execute("ALTER TABLE projects ADD COLUMN unexpected TEXT", [])
            .unwrap();
        connection.close().unwrap();
        barrier.wait();

        let error = reader.join().unwrap().unwrap_err();
        assert_eq!(error.code(), ErrorCode::StorageIncompatible);
    }
}
