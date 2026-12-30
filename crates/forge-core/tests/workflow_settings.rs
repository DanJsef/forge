use forge_core::{
    AgentRuntime, AgentSelection, ErrorCode, ForgeStore, StepRole, StepSession, UpdateProjectExecutionSettings,
    Workflow,
};

fn store_with_project() -> (tempfile::TempDir, ForgeStore) {
    let directory = tempfile::tempdir().unwrap();
    let store = ForgeStore::initialize(directory.path().join("forge.sqlite3")).unwrap();
    store
        .create_project(forge_core::CreateProject {
            request_key: "project".into(),
            name: "Atlas".into(),
            prefix: "AT".into(),
        })
        .unwrap();
    (directory, store)
}

/// `name -> next` per outcome, with `done` for the end of the part.
fn routes(steps: &[forge_core::WorkflowStep]) -> Vec<(String, Vec<String>)> {
    steps
        .iter()
        .map(|step| {
            let outcomes = step
                .outcomes
                .iter()
                .map(|outcome| {
                    let next = outcome.next.clone().unwrap_or_else(|| "done".into());
                    let fresh = if outcome.session == StepSession::Fresh {
                        " [fresh]"
                    } else {
                        ""
                    };
                    format!("{} -> {next}{fresh}", outcome.name)
                })
                .collect();
            (step.name.clone(), outcomes)
        })
        .collect()
}

fn owned(pairs: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
    pairs
        .iter()
        .map(|(name, outcomes)| (name.to_string(), outcomes.iter().map(|o| o.to_string()).collect()))
        .collect()
}

#[test]
fn new_projects_receive_the_default_workflow() {
    let (_directory, store) = store_with_project();
    let workflow = store.project_execution_settings("AT").unwrap().workflow;
    assert!(workflow.preparation.is_empty());
    assert_eq!(routes(&workflow.ticket), owned(&[("Implement", &["done -> done"])]));
    assert_eq!(workflow.ticket[0].role, StepRole::Implementer);
    assert!(workflow.ticket[0].targets[0].target.contains("/tdd"));
    assert_eq!(
        routes(&workflow.combined),
        owned(&[
            ("Verify", &["passed -> Review", "failed -> Repair [fresh]"]),
            ("Repair", &["fixed -> Verify"]),
            ("Review", &["changes_required -> Fix [fresh]", "approved -> Ponytail"]),
            ("Ponytail", &["ship -> done", "changes_required -> Fix [fresh]"]),
            ("Fix", &["fixed -> Ponytail"]),
        ])
    );
    let review = &workflow.combined[2];
    assert_eq!(review.role, StepRole::Reviewer);
    assert_eq!(
        review.targets.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
        ["Standards", "Spec"]
    );
    assert!(review.targets.iter().all(|t| t.target.contains("/code-review")));
    assert!(workflow.combined[3].targets[0].target.contains("/ponytail-review"));
    assert_eq!(workflow.combined[4].role, StepRole::Implementer);
    let repair = &workflow.combined[1];
    assert_eq!(repair.role, StepRole::Implementer);
    assert!(repair.targets[0].target.contains("/tdd"));
    assert!(!repair.targets[0].target.contains("full suites"), "Verify reruns them");
    assert!(
        workflow
            .ticket
            .iter()
            .chain(&workflow.combined)
            .all(|step| step.max_runs == 3 && step.runtime == AgentRuntime::Pi && step.model.is_none())
    );
    assert!(workflow.merger.target.contains("conflicts"));
    assert_eq!(workflow, Workflow::default());
}

fn update(
    store: &ForgeStore,
    key: &str,
    revision: &str,
    workflow: Workflow,
) -> forge_core::Result<forge_core::ProjectExecutionMutation> {
    store.update_project_execution_settings(UpdateProjectExecutionSettings {
        project_prefix: "AT".into(),
        workflow_id: store.default_workflow("AT").unwrap().id,
        request_key: key.into(),
        expected_revision: revision.into(),
        workflow,
    })
}

#[test]
fn saving_rejects_workflows_that_would_stall_and_keeps_the_settings() {
    let (_directory, store) = store_with_project();
    let settings = store.project_execution_settings("AT").unwrap();
    type Edit = fn(&mut Workflow);
    let cases: [(&str, Edit, &str); 12] = [
        (
            "empty target",
            |w| w.ticket[0].targets[0].target = " ".into(),
            "empty target",
        ),
        (
            "empty merger target",
            |w| w.merger.target = "".into(),
            "Merger needs a target",
        ),
        (
            "duplicate step",
            |w| w.combined[3].name = "Verify".into(),
            "names repeat",
        ),
        (
            "duplicate outcome",
            |w| w.combined[0].outcomes[1].name = "passed".into(),
            "twice",
        ),
        (
            "missing next",
            |w| w.combined[0].outcomes[0].next = Some("Nowhere".into()),
            "not a combined step",
        ),
        (
            "next in another part",
            |w| w.ticket[0].outcomes[0].next = Some("Verify".into()),
            "not a ticket step",
        ),
        (
            "unreachable done",
            |w| w.combined[3].outcomes[0].next = Some("Fix".into()),
            "can never reach done",
        ),
        ("empty ticket workflow", |w| w.ticket.clear(), "at least one step"),
        (
            "declared needs_attention",
            |w| w.ticket[0].outcomes[0].name = "needs_attention".into(),
            "cannot be declared",
        ),
        (
            "blank model",
            |w| w.combined[2].model = Some(" ".into()),
            "explicit model",
        ),
        (
            "blank merger reasoning",
            |w| w.merger.reasoning = Some("".into()),
            "explicit reasoning",
        ),
        (
            "unnamed parallel target",
            |w| w.combined[2].targets[1].name = "".into(),
            "distinct names",
        ),
    ];
    for (case, edit, message) in cases {
        let mut workflow = settings.workflow.clone();
        edit(&mut workflow);
        let error = update(&store, case, &settings.revision, workflow).unwrap_err();
        assert_eq!(error.code(), ErrorCode::InvalidInput, "{case}");
        assert!(error.message.contains(message), "{case}: {}", error.message);
    }
    assert_eq!(store.project_execution_settings("AT").unwrap(), settings);
    // A rejected request never reserved its key.
    assert!(
        !update(&store, "empty target", &settings.revision, settings.workflow)
            .unwrap()
            .changed
    );
}

#[test]
fn workflow_updates_are_revision_guarded_replayable_and_durable() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("forge.sqlite3");
    let store = ForgeStore::initialize(&path).unwrap();
    store
        .create_project(forge_core::CreateProject {
            request_key: "project".into(),
            name: "Atlas".into(),
            prefix: "AT".into(),
        })
        .unwrap();
    let initial = store.project_execution_settings("AT").unwrap();
    let mut workflow = initial.workflow.clone();
    let mut explore = workflow.combined[0].clone();
    explore.name = "Explore".into();
    explore.outcomes.truncate(1);
    explore.outcomes[0].next = None;
    workflow.preparation.push(explore);
    workflow.combined[4].runtime = AgentRuntime::ClaudeCode;
    workflow.combined[4].model = Some("opus".into());
    let saved = update(&store, "edit", &initial.revision, workflow.clone()).unwrap();
    assert!(saved.changed);
    assert_ne!(saved.settings.revision, initial.revision);
    assert_eq!(saved.settings.workflow, workflow);
    let reopened = ForgeStore::open(&path).unwrap();
    assert_eq!(reopened.project_execution_settings("AT").unwrap(), saved.settings);
    assert!(
        update(&reopened, "edit", &initial.revision, workflow.clone())
            .unwrap()
            .replayed
    );
    assert_eq!(
        update(&reopened, "stale", &initial.revision, workflow.clone())
            .unwrap_err()
            .code(),
        ErrorCode::RevisionConflict
    );
    let noop = update(&reopened, "noop", &saved.settings.revision, workflow).unwrap();
    assert!(!noop.changed);
    assert_eq!(noop.settings.revision, saved.settings.revision);
}

fn selections(step: &forge_core::WorkflowStep) -> (AgentRuntime, Option<&str>, Option<&str>) {
    (step.runtime, step.model.as_deref(), step.reasoning.as_deref())
}

const V15_ATTACHMENTS: &str = "CREATE TABLE attachments (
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
);
CREATE INDEX attachments_order ON attachments(project_id, ticket_number, created_at DESC, id DESC);
PRAGMA user_version = 15;";

#[test]
fn stored_role_profiles_migrate_to_the_default_workflow_with_their_selections() {
    let profile = |runtime: &str, model: &str| serde_json::json!({"runtime": runtime, "prompt": "Old custom prompt", "model": model, "reasoning": "high"});
    let profiles = serde_json::json!({
        "implementer": profile("claude_code", "opus"),
        "explorer": profile("pi", "provider/explorer"),
        "standards_spec_reviewer": profile("pi", "provider/review"),
        "general_reviewer": profile("claude_code", "sonnet"),
        "merger": profile("pi", "provider/merge"),
    });
    for explore in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("forge.sqlite3");
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(include_str!("fixtures/storage-v14.sql")).unwrap();
        if explore {
            // Version 15 is version 14 plus attachments.
            db.execute_batch(V15_ATTACHMENTS).unwrap();
        }
        db.execute(
            "UPDATE project_execution_settings SET profiles_json=?, explore_before_implementation=?",
            rusqlite::params![profiles.to_string(), explore],
        )
        .unwrap();
        drop(db);

        let store = ForgeStore::open(&path).unwrap();
        let settings = store.project_execution_settings("AT").unwrap();
        assert_ne!(settings.revision, "settings-rev-1");
        let workflow = &settings.workflow;
        let opus = (AgentRuntime::ClaudeCode, Some("opus"), Some("high"));
        assert_eq!(selections(&workflow.ticket[0]), opus);
        let combined: Vec<_> = workflow.combined.iter().map(selections).collect();
        assert_eq!(
            combined,
            [
                opus,
                opus,
                (AgentRuntime::Pi, Some("provider/review"), Some("high")),
                (AgentRuntime::ClaudeCode, Some("sonnet"), Some("high")),
                opus,
            ]
        );
        assert_eq!(
            (workflow.merger.runtime, workflow.merger.model.as_deref()),
            (AgentRuntime::Pi, Some("provider/merge"))
        );
        // Old prompts give way to the default targets.
        let mut defaults = workflow.clone();
        for step in defaults
            .preparation
            .iter_mut()
            .chain(&mut defaults.ticket)
            .chain(&mut defaults.combined)
        {
            (step.runtime, step.model, step.reasoning) = (AgentRuntime::Pi, None, None);
        }
        (
            defaults.merger.runtime,
            defaults.merger.model,
            defaults.merger.reasoning,
        ) = (AgentRuntime::Pi, None, None);
        defaults
            .preparation
            .iter_mut()
            .for_each(|step| assert_eq!(step.name, "Explore"));
        defaults.preparation.clear();
        assert_eq!(defaults, Workflow::default());
        if explore {
            let [explore] = workflow.preparation.as_slice() else {
                panic!("expected one Explore step")
            };
            assert_eq!((explore.name.as_str(), explore.role), ("Explore", StepRole::Reviewer));
            assert_eq!(
                selections(explore),
                (AgentRuntime::Pi, Some("provider/explorer"), Some("high"))
            );
            assert_eq!(explore.outcomes[0].next, None);
        } else {
            assert!(workflow.preparation.is_empty());
        }
        assert_eq!(
            ForgeStore::open(&path)
                .unwrap()
                .project_execution_settings("AT")
                .unwrap(),
            settings
        );
        assert!(store.get_ticket("AT-1").is_ok());
    }
}

/// `workflow` with its combined part routed as every project stored before Repair existed: Verify `failed`
/// went straight to Fix.
fn without_repair(mut workflow: Workflow) -> Workflow {
    workflow.combined.retain(|step| step.name != "Repair");
    workflow.combined[0].outcomes[1].next = Some("Fix".into());
    workflow
}

fn old_routing() -> Workflow {
    without_repair(Workflow::default())
}

/// A version 16 store whose projects hold `workflow`.
fn v16_store_with(workflow: &Workflow) -> (tempfile::TempDir, std::path::PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("forge.sqlite3");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(include_str!("fixtures/storage-v18.sql")).unwrap();
    db.execute(
        "UPDATE project_execution_settings SET workflow_json=?",
        [serde_json::to_string(workflow).unwrap()],
    )
    .unwrap();
    db.execute_batch("DROP TABLE queued_work_groups; DROP TABLE project_queues; PRAGMA user_version = 16;")
        .unwrap();
    (directory, path)
}

/// The revision `v16_store_with` gives its AT project.
const V16_REVISION: &str = "dd510489-3deb-4d9e-9430-4ab41e37ebaa";

#[test]
fn opening_a_store_with_the_old_combined_routing_adds_repair_and_keeps_customizations() {
    let mut old = old_routing();
    old.preparation.push(forge_core::WorkflowStep {
        name: "Explore".into(),
        outcomes: vec![forge_core::StepOutcome {
            name: "done".into(),
            hint: "Explored.".into(),
            next: None,
            session: StepSession::Continue,
        }],
        ..old.combined[0].clone()
    });
    old.ticket[0].targets[0].target = "Custom implement".into();
    old.combined[0].targets[0].target = "Run make check.".into();
    old.combined[1].model = Some("provider/review".into());
    old.combined[3].targets[0].target = "Custom fix".into();
    (
        old.combined[3].runtime,
        old.combined[3].model,
        old.combined[3].reasoning,
    ) = (AgentRuntime::ClaudeCode, Some("opus".into()), Some("high".into()));
    old.combined[3].max_runs = 5;
    old.merger.model = Some("provider/merge".into());
    let (_directory, path) = v16_store_with(&old);

    let settings = ForgeStore::open(&path)
        .unwrap()
        .project_execution_settings("AT")
        .unwrap();

    let workflow = &settings.workflow;
    assert_eq!(
        routes(&workflow.combined),
        owned(&[
            ("Verify", &["passed -> Review", "failed -> Repair [fresh]"]),
            ("Repair", &["fixed -> Verify"]),
            ("Review", &["changes_required -> Fix [fresh]", "approved -> Ponytail"]),
            ("Ponytail", &["ship -> done", "changes_required -> Fix [fresh]"]),
            ("Fix", &["fixed -> Ponytail"]),
        ])
    );
    let repair = &workflow.combined[1];
    assert_eq!(
        selections(repair),
        (AgentRuntime::ClaudeCode, Some("opus"), Some("high"))
    );
    assert_eq!(
        repair,
        &forge_core::WorkflowStep {
            runtime: AgentRuntime::ClaudeCode,
            model: Some("opus".into()),
            reasoning: Some("high".into()),
            ..Workflow::default().combined[1].clone()
        }
    );
    assert_eq!(
        without_repair(workflow.clone()),
        old,
        "every other customization is kept"
    );
    assert_ne!(
        settings.revision, V16_REVISION,
        "open drafts of the old routing conflict"
    );
    assert_eq!(
        ForgeStore::open(&path)
            .unwrap()
            .project_execution_settings("AT")
            .unwrap(),
        settings
    );
}

#[test]
fn opening_a_store_with_customized_combined_routing_leaves_it_untouched() {
    type Edit = fn(&mut Workflow);
    let cases: [(&str, Edit); 5] = [
        ("Verify failed leads elsewhere", |w| {
            w.combined[0].outcomes[1].next = Some("Ponytail".into())
        }),
        ("Fix routes elsewhere", |w| {
            w.combined[3].outcomes[0].next = Some("Review".into())
        }),
        ("Fix has another outcome", |w| {
            let mut stuck = w.combined[3].outcomes[0].clone();
            stuck.name = "stuck".into();
            w.combined[3].outcomes.push(stuck)
        }),
        ("Verify is an Implementer", |w| {
            w.combined[0].role = StepRole::Implementer
        }),
        ("a Repair step exists", |w| {
            let mut repair = w.combined[2].clone();
            repair.name = "Repair".into();
            w.combined.push(repair)
        }),
    ];
    for (case, edit) in cases {
        let mut workflow = old_routing();
        edit(&mut workflow);
        let (_directory, path) = v16_store_with(&workflow);
        let settings = ForgeStore::open(&path)
            .unwrap()
            .project_execution_settings("AT")
            .unwrap();
        assert_eq!(settings.workflow, workflow, "{case}");
        assert_eq!(settings.revision, V16_REVISION, "{case}");
    }
}

#[test]
fn command_steps_save_in_every_part_and_reject_an_empty_command() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("forge.sqlite3");
    let store = ForgeStore::initialize(&path).unwrap();
    store
        .create_project(forge_core::CreateProject {
            request_key: "project".into(),
            name: "Atlas".into(),
            prefix: "AT".into(),
        })
        .unwrap();
    let initial = store.project_execution_settings("AT").unwrap();
    let mut workflow = initial.workflow.clone();
    workflow
        .preparation
        .push(forge_core::WorkflowStep::command("Install", "composer install", None));
    workflow.ticket.insert(
        0,
        forge_core::WorkflowStep::command("Setup", "./setup \"$FORGE_TICKET\"", Some("Implement")),
    );
    workflow.combined[3].outcomes[0].next = Some("Teardown".into());
    workflow
        .combined
        .push(forge_core::WorkflowStep::command("Teardown", "./teardown", None));
    let saved = update(&store, "commands", &initial.revision, workflow.clone()).unwrap();
    assert_eq!(saved.settings.workflow, workflow);
    let reopened = ForgeStore::open(&path).unwrap();
    assert_eq!(reopened.project_execution_settings("AT").unwrap().workflow, workflow);
    assert_eq!(workflow.ticket[0].role, StepRole::Command);

    type Edit = fn(&mut Workflow);
    let cases: [(&str, Edit, &str); 4] = [
        (
            "empty command",
            |w| w.ticket[0].command = Some("  ".into()),
            "needs a command",
        ),
        (
            "missing next",
            |w| w.ticket[0].outcomes[0].next = Some("Nowhere".into()),
            "not a ticket step",
        ),
        (
            "command with a target",
            |w| w.ticket[0].targets = w.ticket[1].targets.clone(),
            "only a command",
        ),
        (
            "agent with a command",
            |w| w.ticket[1].command = Some("ls".into()),
            "only a command step",
        ),
    ];
    for (case, edit, message) in cases {
        let mut broken = workflow.clone();
        edit(&mut broken);
        let error = update(&reopened, case, &saved.settings.revision, broken).unwrap_err();
        assert_eq!(error.code(), ErrorCode::InvalidInput, "{case}");
        assert!(error.message.contains(message), "{case}: {}", error.message);
    }
}

#[test]
fn workflow_json_saved_before_command_steps_still_parses() {
    let json = serde_json::to_value(Workflow::default()).unwrap();
    assert!(
        json["ticket"][0].get("command").is_none(),
        "agent steps serialize as before"
    );
    let parsed: Workflow = serde_json::from_value(json).unwrap();
    assert_eq!(parsed, Workflow::default());
}

#[test]
fn parallel_targets_save_their_own_agents_and_a_single_target_cannot() {
    let (_directory, store) = store_with_project();
    let initial = store.project_execution_settings("AT").unwrap();
    let own = |model: Option<&str>, reasoning: Option<&str>| {
        Some(AgentSelection {
            runtime: AgentRuntime::ClaudeCode,
            model: model.map(Into::into),
            reasoning: reasoning.map(Into::into),
        })
    };
    let mut workflow = initial.workflow.clone();
    workflow.combined[2].targets[1].agent = own(Some("opus"), None);
    let saved = update(&store, "agents", &initial.revision, workflow.clone()).unwrap();
    assert_eq!(saved.settings.workflow, workflow);
    assert_eq!(store.project_execution_settings("AT").unwrap().workflow, workflow);

    let mut empty_model = workflow.clone();
    empty_model.combined[2].targets[1].agent = own(Some(" "), None);
    let mut empty_reasoning = workflow.clone();
    empty_reasoning.combined[2].targets[1].agent = own(None, Some(""));
    let mut only_target = workflow.clone();
    only_target.combined[2].targets.remove(0);
    for (case, broken, message) in [
        ("empty model", empty_model, "Combined step “Review”, target “Spec”"),
        ("empty reasoning", empty_reasoning, "nonempty explicit reasoning"),
        ("only target", only_target, "only target uses the step's agent"),
    ] {
        let error = update(&store, case, &saved.settings.revision, broken).unwrap_err();
        assert_eq!(error.code(), ErrorCode::InvalidInput, "{case}");
        assert!(error.message.contains(message), "{case}: {}", error.message);
    }
}

#[test]
fn a_workflow_without_target_agents_is_stored_as_before() {
    let json = serde_json::to_value(Workflow::default()).unwrap();
    let target = json["combined"][1]["targets"][0].as_object().unwrap();
    assert_eq!(target.keys().collect::<Vec<_>>(), ["name", "target"]);
    assert_eq!(serde_json::from_value::<Workflow>(json).unwrap(), Workflow::default());
}
