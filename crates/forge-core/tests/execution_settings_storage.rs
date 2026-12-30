use forge_core::ForgeStore;

fn create_project(store: &ForgeStore) {
    store
        .create_project(forge_core::CreateProject {
            request_key: "project".into(),
            name: "Atlas".into(),
            prefix: "AT".into(),
        })
        .unwrap();
}

#[test]
fn migrating_v8_preserves_tickets_comments_and_receipts() {
    use forge_core::CreateProject;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("forge.sqlite3");
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection
        .execute_batch(include_str!("fixtures/storage-v7.sql"))
        .unwrap();
    connection.execute_batch(
        "CREATE TABLE comments (
            id TEXT PRIMARY KEY NOT NULL, project_id TEXT NOT NULL, ticket_number INTEGER NOT NULL,
            body TEXT NOT NULL, created_at TEXT NOT NULL, edited_at TEXT, revision TEXT NOT NULL,
            FOREIGN KEY (project_id, ticket_number) REFERENCES tasks(project_id, number)
        );
        CREATE INDEX comments_order ON comments(project_id, ticket_number, created_at DESC, id DESC);
        INSERT INTO comments VALUES ('comment-1', 'project-id', 1, 'Keep this comment', '2026-09-20T00:00:00.000Z', NULL, 'comment-revision');
        PRAGMA user_version = 8;"
    ).unwrap();
    drop(connection);
    let store = ForgeStore::open(&path).unwrap();
    assert_eq!(store.get_ticket("AT-1").unwrap().ticket.title, "Preserved task");
    assert_eq!(
        store.get_comment("comment-1", Some("AT-1"), false).unwrap().body,
        "Keep this comment"
    );
    assert_eq!(
        store
            .create_project(CreateProject {
                request_key: "preserved-project".into(),
                name: "Atlas".into(),
                prefix: "AT".into()
            })
            .unwrap()
            .project
            .id,
        "project-id"
    );
    let settings = store.project_execution_settings("AT").unwrap();
    assert_eq!(
        ForgeStore::open(path)
            .unwrap()
            .project_execution_settings("AT")
            .unwrap(),
        settings
    );
}

#[test]
fn competing_settings_writers_cannot_overwrite_each_other() {
    use forge_core::{ErrorCode, UpdateProjectExecutionSettings};
    let directory = tempfile::tempdir().unwrap();
    let store = ForgeStore::initialize(directory.path().join("forge.sqlite3")).unwrap();
    create_project(&store);
    let settings = store.project_execution_settings("AT").unwrap();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let writers: Vec<_> = ["first", "second"]
        .into_iter()
        .map(|name| {
            let store = store.clone();
            let mut settings = settings.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                settings.workflow.ticket[0].targets[0].target = name.into();
                barrier.wait();
                store.update_project_execution_settings(UpdateProjectExecutionSettings {
                    project_prefix: "AT".into(),
                    workflow_id: store.default_workflow("AT").unwrap().id,
                    request_key: name.into(),
                    expected_revision: settings.revision,
                    workflow: settings.workflow,
                })
            })
        })
        .collect();
    let results: Vec<_> = writers.into_iter().map(|writer| writer.join().unwrap()).collect();
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    assert_eq!(
        results.iter().find_map(|result| result.as_ref().err()).unwrap().code(),
        ErrorCode::RevisionConflict
    );
    assert_eq!(
        store.project_execution_settings("AT").unwrap(),
        results.into_iter().find_map(Result::ok).unwrap().settings
    );
}

#[test]
fn v9_profiles_migrate_once_to_the_default_workflow_and_obsolete_keys_cannot_save_new_settings() {
    use forge_core::{CreateProject, ErrorCode, UpdateProjectExecutionSettings, Workflow};
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("forge.sqlite3");
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection
        .execute_batch(include_str!("fixtures/storage-v9.sql"))
        .unwrap();
    let old_profiles: String = connection
        .query_row("SELECT profiles_json FROM role_profile_settings", [], |r| r.get(0))
        .unwrap();
    let old_result = format!(
        r#"{{"settings":{{"revision":"old-settings-revision","profiles":{old_profiles}}},"changed":true,"replayed":false}}"#
    );
    assert!(serde_json::from_str::<forge_core::ProjectExecutionMutation>(&old_result).is_err());
    let old_request = format!(
        r#"{{"request_key":"old-settings-save","expected_revision":"old-settings-revision","profiles":{old_profiles}}}"#
    );
    assert!(serde_json::from_str::<UpdateProjectExecutionSettings>(&old_request).is_err());
    connection
        .execute(
            "INSERT INTO receipts VALUES ('old-settings-save', 'old-fingerprint', ?1, '2026-09-20')",
            [&old_result],
        )
        .unwrap();
    drop(connection);

    let store = ForgeStore::open(&path).unwrap();
    let reset = store.project_execution_settings("AT").unwrap();
    assert_ne!(reset.revision, "old-settings-revision");
    assert_eq!(reset.workflow, Workflow::default());
    assert_eq!(store.get_ticket("AT-1").unwrap().ticket.title, "Preserved task");
    assert_eq!(
        store.get_comment("comment-1", Some("AT-1"), false).unwrap().body,
        "Keep this comment"
    );
    assert_eq!(
        store
            .create_project(CreateProject {
                request_key: "preserved-project".into(),
                name: "Atlas".into(),
                prefix: "AT".into()
            })
            .unwrap()
            .project
            .id,
        "project-id"
    );
    let request = UpdateProjectExecutionSettings {
        project_prefix: "AT".into(),
        workflow_id: store.default_workflow("AT").unwrap().id,
        request_key: "old-settings-save".into(),
        expected_revision: reset.revision.clone(),
        workflow: reset.workflow.clone(),
    };
    assert_eq!(
        store.update_project_execution_settings(request).unwrap_err().code(),
        ErrorCode::RequestConflict
    );
    assert_eq!(store.project_execution_settings("AT").unwrap(), reset);
    let mut edited = reset.workflow;
    edited.ticket[0].targets[0].target = "New implementation target".into();
    edited.combined[2].model = Some("native/new-model".into());
    let saved = store
        .update_project_execution_settings(UpdateProjectExecutionSettings {
            project_prefix: "AT".into(),
            workflow_id: store.default_workflow("AT").unwrap().id,
            request_key: "after-reset".into(),
            expected_revision: reset.revision,
            workflow: edited,
        })
        .unwrap();
    assert_eq!(
        ForgeStore::open(&path)
            .unwrap()
            .project_execution_settings("AT")
            .unwrap(),
        saved.settings
    );
    let connection = rusqlite::Connection::open(&path).unwrap();
    let retained: String = connection
        .query_row(
            "SELECT fingerprint FROM receipts WHERE request_key = 'old-settings-save'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(retained, "old-fingerprint");
    let retained_result: String = connection
        .query_row(
            "SELECT result_json FROM receipts WHERE request_key = 'old-settings-save'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(retained_result, old_result);
    let compatibility: i64 = connection
        .query_row("SELECT compatibility_version FROM storage_metadata", [], |r| r.get(0))
        .unwrap();
    assert_eq!(compatibility, 2);
}

#[test]
fn concurrent_profile_upgrades_return_one_complete_reset_revision() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("forge.sqlite3");
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection
        .execute_batch(include_str!("fixtures/storage-v9.sql"))
        .unwrap();
    drop(connection);
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(4));
    let openers: Vec<_> = (0..4)
        .map(|_| {
            let path = path.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                ForgeStore::open(path)
                    .unwrap()
                    .project_execution_settings("AT")
                    .unwrap()
            })
        })
        .collect();
    let settings: Vec<_> = openers.into_iter().map(|o| o.join().unwrap()).collect();
    assert_ne!(settings[0].revision, "old-settings-revision");
    assert_eq!(settings[0].workflow, forge_core::Workflow::default());
    assert!(settings.iter().all(|s| s == &settings[0]));
}

#[test]
fn opening_current_settings_is_read_only_and_keeps_the_revision() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("forge.sqlite3");
    let store = ForgeStore::initialize(&path).unwrap();
    create_project(&store);
    let settings = store.project_execution_settings("AT").unwrap();
    let observer = rusqlite::Connection::open(&path).unwrap();
    let version = || {
        observer
            .query_row("PRAGMA data_version", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    let before = version();
    assert_eq!(
        ForgeStore::open(&path)
            .unwrap()
            .project_execution_settings("AT")
            .unwrap(),
        settings
    );
    assert_eq!(version(), before, "opening a current store must not commit any write");
}
