use forge_core::{AgentRuntime, CreateProject, ForgeStore, UpdateProjectExecutionSettings, Workflow};

#[test]
fn baseline_projects_inherit_once_but_new_projects_use_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("forge.sqlite3");
    let create = |store: &ForgeStore, prefix: &str| {
        store
            .create_project(CreateProject {
                request_key: prefix.into(),
                name: prefix.into(),
                prefix: prefix.into(),
            })
            .unwrap()
    };
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(include_str!("fixtures/storage-v11.sql")).unwrap();
    drop(db);
    let store = ForgeStore::open(&path).unwrap();
    let first = store.project_execution_settings("AT").unwrap();
    let second = store.project_execution_settings("TWO").unwrap();
    // The Forge-wide v11 profiles carry their selections into every project's workflow; profiles
    // stored before runtimes existed read as Pi.
    assert_eq!(first.workflow, second.workflow);
    assert_eq!(first.workflow.merger.model.as_deref(), Some("fixture/retained-model"));
    assert_eq!(first.workflow.merger.reasoning.as_deref(), Some("high"));
    assert_eq!(first.workflow.merger.runtime, AgentRuntime::Pi);
    assert!(first.workflow.preparation.is_empty());
    store
        .update_project_execution_settings(UpdateProjectExecutionSettings {
            project_prefix: "AT".into(),
            workflow_id: store.default_workflow("AT").unwrap().id,
            request_key: "edit".into(),
            expected_revision: first.revision,
            workflow: Workflow::default(),
        })
        .unwrap();
    let reopened = ForgeStore::open(&path).unwrap();
    assert_eq!(
        reopened.project_execution_settings("AT").unwrap().workflow,
        Workflow::default()
    );
    assert_eq!(reopened.project_execution_settings("TWO").unwrap(), second);
    create(&reopened, "NEW");
    assert_eq!(
        reopened.project_execution_settings("NEW").unwrap().workflow,
        Workflow::default()
    );
}

#[test]
fn repository_upgrade_preserves_configured_root_with_independent_settings() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("forge.sqlite3");
    let repo = dir.path().join("repo");
    assert!(
        std::process::Command::new("git")
            .args(["init", "-q"])
            .arg(&repo)
            .status()
            .unwrap()
            .success()
    );
    let root = repo.canonicalize().unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(include_str!("fixtures/storage-v11.sql")).unwrap();
    db.execute_batch(
        "CREATE TABLE project_repositories (
        project_id TEXT PRIMARY KEY NOT NULL REFERENCES projects(id), repository TEXT NOT NULL
    ); PRAGMA user_version=12;",
    )
    .unwrap();
    db.execute(
        "INSERT INTO project_repositories SELECT id, ? FROM projects WHERE prefix='AT'",
        [root.to_str().unwrap()],
    )
    .unwrap();
    drop(db);
    let store = ForgeStore::open(&path).unwrap();
    let settings = store.project_execution_settings("AT").unwrap();
    let other = store.project_execution_settings("TWO").unwrap();
    let mut edited = settings.workflow.clone();
    edited.ticket[0].targets[0].target = "Project-specific target".into();
    store
        .update_project_execution_settings(UpdateProjectExecutionSettings {
            project_prefix: "AT".into(),
            workflow_id: store.default_workflow("AT").unwrap().id,
            request_key: "project-settings".into(),
            expected_revision: settings.revision,
            workflow: edited.clone(),
        })
        .unwrap();
    let reopened = ForgeStore::open(&path).unwrap();
    assert_eq!(reopened.get_project("AT").unwrap().repository.as_deref(), root.to_str());
    assert_eq!(reopened.get_project("TWO").unwrap().repository, None);
    assert_eq!(reopened.project_execution_settings("AT").unwrap().workflow, edited);
    assert_eq!(reopened.project_execution_settings("TWO").unwrap(), other);
}

#[test]
fn archived_project_returns_settings_receipts_before_rejecting_uncommitted_requests() {
    let directory = tempfile::tempdir().unwrap();
    let store = ForgeStore::initialize(directory.path().join("store.sqlite")).unwrap();
    let project = store
        .create_project(CreateProject {
            prefix: "AT".into(),
            name: "Atlas".into(),
            request_key: "project".into(),
        })
        .unwrap()
        .project;
    let repository = forge_core::SetProjectRepository {
        prefix: project.prefix.clone(),
        repository: None,
        expected_revision: project.revision.clone(),
        request_key: "saved-root".into(),
    };
    let execution = UpdateProjectExecutionSettings {
        project_prefix: project.prefix.clone(),
        workflow_id: store.default_workflow(&project.prefix).unwrap().id,
        workflow: {
            let mut workflow = Workflow::default();
            workflow.merger.model = Some("provider/merge".into());
            workflow
        },
        expected_revision: store.project_execution_settings("AT").unwrap().revision,
        request_key: "saved-settings".into(),
    };
    let receipt = store.set_project_repository(repository.clone()).unwrap();
    store.update_project_execution_settings(execution.clone()).unwrap();
    store
        .archive_project(forge_core::ArchiveProject {
            prefix: project.prefix,
            expected_revision: project.revision,
            request_key: "archive".into(),
        })
        .unwrap();
    assert_eq!(store.set_project_repository(repository.clone()).unwrap(), receipt);
    assert!(
        store
            .update_project_execution_settings(execution.clone())
            .unwrap()
            .replayed
    );
    for rejection in [
        store
            .set_project_repository(forge_core::SetProjectRepository {
                request_key: "unsaved-root".into(),
                ..repository
            })
            .unwrap_err(),
        store
            .update_project_execution_settings(UpdateProjectExecutionSettings {
                request_key: "unsaved-settings".into(),
                ..execution
            })
            .unwrap_err(),
    ] {
        assert_eq!(rejection.code, forge_core::ErrorCode::DomainRestriction);
        assert_eq!(
            rejection.details,
            serde_json::json!({"archived":true,"project_prefix":"AT"})
        );
    }
}
