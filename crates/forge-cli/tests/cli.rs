mod support;

use std::{
    io::Write,
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};
use support::{atlas_project, forge, store_path, store_with_atlas_project, write_legacy_store};

use forge_core::{
    ArchiveProject, ChangeState, CreateProject, CreateTicket, DataVersionMonitor, ForgeStore, ListTickets,
    RenameProject, TrashTicket,
};
use rusqlite::Connection;
use serde_json::Value;
use tempfile::TempDir;

fn output_json(command: &mut Command) -> (i32, Value, String) {
    parse_output(command.output().unwrap())
}

fn parse_output(output: Output) -> (i32, Value, String) {
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<_> = stdout.lines().collect();
    assert_eq!(
        lines.len(),
        1,
        "machine output must contain one JSON object: {stdout:?}"
    );
    (
        output.status.code().unwrap(),
        serde_json::from_str(lines[0]).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

fn object_keys(value: &Value) -> Vec<&str> {
    let mut keys: Vec<_> = value.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    keys
}

fn output_json_with_input(command: &mut Command, input: &str) -> (i32, Value, String) {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    parse_output(child.wait_with_output().unwrap())
}

#[test]
fn list_and_case_insensitive_get_use_the_isolated_store_from_any_cwd() {
    let data = TempDir::new().unwrap();
    let elsewhere = TempDir::new().unwrap();
    let store = ForgeStore::initialize(store_path(&data)).unwrap();
    let created = store.create_project(atlas_project("one")).unwrap();
    let renamed = store
        .rename_project(RenameProject {
            request_key: "rename".into(),
            name: "Atlas Next".into(),
            prefix: "AT".into(),
            expected_revision: created.project.revision,
        })
        .unwrap();
    assert!(
        Command::new("git")
            .arg("init")
            .arg("-q")
            .arg(elsewhere.path())
            .status()
            .unwrap()
            .success()
    );
    let repository = elsewhere.path().canonicalize().unwrap().to_str().unwrap().to_owned();
    store
        .set_project_repository(forge_core::SetProjectRepository {
            prefix: "AT".into(),
            expected_revision: renamed.project.revision.clone(),
            request_key: "repository".into(),
            repository: Some(repository.clone()),
        })
        .unwrap();
    drop(store);

    let (code, list, stderr) = output_json(
        forge(data.path())
            .current_dir(elsewhere.path())
            .args(["project", "list"]),
    );
    assert_eq!(code, 0);
    assert!(stderr.is_empty());
    assert_eq!(list["schema_version"], 1);
    assert_eq!(list["ok"], true);
    assert_eq!(list["data"][0]["prefix"], "AT");
    assert_eq!(list["data"][0]["name"], "Atlas Next");
    assert_eq!(list["data"][0]["id"], renamed.project.id);

    let (code, get, _) = output_json(forge(data.path()).args(["project", "get", "at"]));
    assert_eq!(code, 0);
    assert_eq!(get["data"]["prefix"], "AT");
    assert_eq!(get["data"]["id"], renamed.project.id);
    assert_eq!(get["data"]["repository"], repository);
    assert_eq!(list["data"][0]["repository"], repository);
    let (_, schema, _) = output_json(forge(data.path()).arg("schema"));
    assert_eq!(schema["data"]["types"]["Project"]["repository"], "string (optional)");

    let reopened = ForgeStore::open(store_path(&data)).unwrap();
    assert_eq!(reopened.get_project("AT").unwrap().id, renamed.project.id);
}

#[test]
fn project_archive_and_restore_are_guarded_keyed_cli_workflows() {
    let data = TempDir::new().unwrap();
    let store = ForgeStore::initialize(store_path(&data)).unwrap();
    let project = store.create_project(atlas_project("project")).unwrap().project;
    drop(store);

    let (code, archived, stderr) = output_json(forge(data.path()).args([
        "project",
        "archive",
        "AT",
        "--if-revision",
        &project.revision,
        "--request-key",
        "archive",
    ]));
    assert_eq!(code, 0);
    assert!(stderr.is_empty());
    assert_eq!(archived["data"]["project"]["archived"], true);
    assert_eq!(archived["data"]["changed"], true);

    let archived_revision = archived["data"]["project"]["revision"].as_str().unwrap();
    let restore_args = [
        "project",
        "restore",
        "AT",
        "--if-revision",
        archived_revision,
        "--request-key",
        "restore",
    ];
    let (code, restored, stderr) = output_json(forge(data.path()).args(restore_args));
    assert_eq!(code, 0);
    assert!(stderr.is_empty());
    assert_eq!(restored["data"]["project"]["archived"], false);
    assert_eq!(restored["data"]["changed"], true);

    let (code, replayed, _) = output_json(forge(data.path()).args(restore_args));
    assert_eq!(code, 0);
    assert_eq!(replayed["data"], restored["data"]);
}

#[test]
#[expect(clippy::too_many_lines)]
fn archived_projects_are_hidden_by_default_but_remain_inspectable_and_freeze_cli_ticket_updates() {
    let data = TempDir::new().unwrap();
    let store = ForgeStore::initialize(store_path(&data)).unwrap();
    let project = store.create_project(atlas_project("project")).unwrap().project;
    let label = store
        .create_label(forge_core::CreateLabel {
            request_key: "label".into(),
            project_prefix: "AT".into(),
            input: forge_core::LabelInput { name: "Backend".into() },
        })
        .unwrap()
        .label;
    let ticket = store
        .create_ticket(CreateTicket {
            request_key: "ticket".into(),
            project_prefix: "AT".into(),
            title: "Retained".into(),
            stage: Some(forge_core::Stage::Todo),
            description: None,
            parent_ref: None,
            label_ids: Some(vec![label.id.clone()]),
        })
        .unwrap()
        .ticket;
    let blocker = store
        .create_ticket(CreateTicket {
            request_key: "blocker".into(),
            project_prefix: "AT".into(),
            title: "Blocker".into(),
            stage: Some(forge_core::Stage::InProgress),
            description: None,
            parent_ref: None,
            label_ids: None,
        })
        .unwrap()
        .ticket;
    store
        .add_dependency(forge_core::ChangeDependency {
            request_key: Some("dependency".into()),
            blocker_ref: blocker.reference,
            dependent_ref: ticket.reference.clone(),
            expected_blocker_revision: blocker.revision,
            expected_dependent_revision: ticket.revision,
        })
        .unwrap();
    let child = store
        .create_ticket(CreateTicket {
            request_key: "child".into(),
            project_prefix: "AT".into(),
            title: "Trashed child".into(),
            stage: None,
            description: None,
            parent_ref: Some(ticket.reference.clone()),
            label_ids: Some(vec![label.id.clone()]),
        })
        .unwrap()
        .ticket;
    store
        .trash_ticket(TrashTicket {
            request_key: Some("trash".into()),
            reference: child.reference,
            expected_revision: child.revision,
            expected_scope: None,
        })
        .unwrap();
    let ticket = store.get_ticket(&ticket.reference).unwrap().ticket;
    store
        .archive_project(ArchiveProject {
            request_key: "archive".into(),
            prefix: "AT".into(),
            expected_revision: project.revision,
        })
        .unwrap();
    drop(store);

    let (_, normal, _) = output_json(forge(data.path()).args(["project", "list"]));
    assert_eq!(normal["data"], serde_json::json!([]));
    let (_, archived, _) = output_json(forge(data.path()).args(["project", "list", "--include-archived"]));
    assert_eq!(archived["data"][0]["archived"], true);
    let (_, inspected, _) = output_json(forge(data.path()).args(["ticket", "get", "AT-1"]));
    assert_eq!(inspected["data"]["title"], "Retained");
    assert_eq!(inspected["data"]["ready"], false);
    assert_eq!(inspected["data"]["blocker_refs"], serde_json::json!(["AT-2"]));
    assert_eq!(inspected["data"]["labels"][0]["name"], "Backend");
    let (_, labels, _) = output_json(forge(data.path()).args(["label", "list", "--project", "AT"]));
    assert_eq!(labels["data"][0]["id"], label.id);
    let (_, trash, _) = output_json(forge(data.path()).args(["ticket", "list", "--project", "AT", "--trash"]));
    assert_eq!(trash["data"]["tickets"][0]["title"], "Trashed child");

    let (code, frozen, _) = output_json_with_input(
        forge(data.path()).args([
            "ticket",
            "update",
            "AT-1",
            "--input",
            "-",
            "--if-revision",
            &ticket.revision,
        ]),
        "{\"title\":\"Retained\"}",
    );
    assert_eq!(code, 1);
    assert_eq!(frozen["error"]["code"], "domain_restriction");
    assert_eq!(frozen["error"]["details"]["project_prefix"], "AT");

    let (code, unavailable, _) = output_json(forge(data.path()).args(["project", "archive", "AT"]));
    assert_eq!(code, 2);
    assert_eq!(unavailable["error"]["code"], "invalid_input");
}

#[test]
fn empty_results_succeed_and_failures_use_stable_exit_categories() {
    let data = TempDir::new().unwrap();
    let (code, empty, _) = output_json(forge(data.path()).args(["project", "list"]));
    assert_eq!(code, 0);
    assert_eq!(empty["data"], serde_json::json!([]));

    let (code, invalid, _) = output_json(forge(data.path()).args(["project", "get", "bad-1"]));
    assert_eq!(code, 2);
    assert_eq!(invalid["error"]["code"], "invalid_input");

    let (code, missing, _) = output_json(forge(data.path()).args(["project", "get", "NOPE"]));
    assert_eq!(code, 1);
    assert_eq!(missing["error"]["code"], "not_found");
    assert_eq!(missing["error"]["retryable"], false);
}

#[test]
fn unsupported_schema_and_bad_syntax_are_json_and_do_not_touch_storage() {
    let data = TempDir::new().unwrap();
    let (code, unsupported, _) = output_json(forge(data.path()).args(["--schema-version", "2", "project", "list"]));
    assert_eq!(code, 2);
    assert_eq!(
        unsupported,
        serde_json::json!({
            "schema_version": 1,
            "ok": false,
            "error": {
                "code": "invalid_input",
                "message": "The requested schema version is not supported.",
                "details": { "requested": 2, "supported": [1] },
                "retryable": false
            }
        })
    );
    assert!(!store_path(&data).exists());

    let (code, syntax, _) = output_json(forge(data.path()).args(["project", "remove"]));
    assert_eq!(code, 2);
    assert_eq!(syntax["ok"], false);
}

#[test]
#[expect(clippy::too_many_lines)]
fn ticket_create_get_and_paginated_list_are_machine_readable() {
    let data = TempDir::new().unwrap();
    store_with_atlas_project(&data);

    let (code, created, stderr) = output_json_with_input(
        forge(data.path()).args([
            "ticket",
            "create",
            "--project",
            "at",
            "--input",
            "-",
            "--request-key",
            "ticket-1",
        ]),
        "{\n  \"title\": \"First ticket\", \"stage\": \"to-do\", \"description\": \"Notes\\n\\n- one\\n\\n```sh\\necho safe\\n```\"\n}",
    );
    assert_eq!(code, 0);
    assert!(stderr.is_empty());
    assert_eq!(created["data"]["ticket"]["ref"], "AT-1");
    assert_eq!(created["data"]["ticket"]["stage"], "to-do");
    assert_eq!(created["data"]["replayed"], false);
    assert_eq!(object_keys(&created), ["data", "meta", "ok", "schema_version"]);
    assert_eq!(object_keys(&created["data"]), ["replayed", "ticket"]);
    assert_eq!(
        object_keys(&created["data"]["ticket"]),
        [
            "blocked",
            "created_at",
            "direct_subticket_count",
            "labels",
            "parent_ref",
            "parent_title",
            "project_prefix",
            "ready",
            "ref",
            "revision",
            "stage",
            "title",
            "trashed_at",
            "updated_at"
        ]
    );
    assert_eq!(created["data"]["ticket"]["parent_ref"], Value::Null);
    assert_eq!(created["data"]["ticket"]["labels"], serde_json::json!([]));
    assert_eq!(created["data"]["ticket"]["trashed_at"], Value::Null);

    let input_path = data.path().join("ticket.json");
    std::fs::write(
        &input_path,
        "{\"description\":\"Notes\\n\\n- one\\n\\n```sh\\necho safe\\n```\",\"stage\":\"to-do\",\"title\":\" First ticket \"}",
    )
    .unwrap();
    let (code, replay, _) = output_json(forge(data.path()).args([
        "ticket",
        "create",
        "--project",
        "AT",
        "--input",
        input_path.to_str().unwrap(),
        "--request-key",
        "ticket-1",
    ]));
    assert_eq!(code, 0);
    assert_eq!(replay["data"]["replayed"], true);
    assert_eq!(replay["data"]["ticket"], created["data"]["ticket"]);

    let (code, get, _) = output_json(forge(data.path()).args(["ticket", "get", "at-1"]));
    assert_eq!(code, 0);
    let (code, schema, _) = output_json(forge(data.path()).arg("schema"));
    assert_eq!(code, 0);
    let types = &schema["data"]["types"];
    assert_eq!(
        object_keys(&types["TicketListItem"]),
        object_keys(&created["data"]["ticket"])
    );
    assert_eq!(object_keys(&types["TicketDetails"]), object_keys(&get["data"]));
    assert_eq!(get["data"]["ref"], "AT-1");
    assert_eq!(get["data"]["description"], "Notes\n\n- one\n\n```sh\necho safe\n```");
    assert_eq!(get["data"]["blocker_refs"], serde_json::json!([]));
    assert_eq!(
        object_keys(&get["data"]),
        [
            "ancestor_refs",
            "attachments",
            "blocked",
            "blocker_refs",
            "created_at",
            "dependent_refs",
            "description",
            "direct_subticket_count",
            "labels",
            "parent_ref",
            "parent_title",
            "project_prefix",
            "ready",
            "ref",
            "revision",
            "stage",
            "title",
            "trashed_at",
            "unmet_blocker_refs",
            "updated_at"
        ]
    );

    let (code, list, _) = output_json(forge(data.path()).args(["ticket", "list", "--project", "AT", "--limit", "1"]));
    assert_eq!(code, 0);
    assert_eq!(list["data"]["tickets"][0]["ref"], "AT-1");
}

#[test]
fn ticket_create_requires_a_key_and_rejects_unknown_input_fields_without_effects() {
    let data = TempDir::new().unwrap();
    store_with_atlas_project(&data);

    let (code, missing_key, _) = output_json_with_input(
        forge(data.path()).args(["ticket", "create", "--project", "AT", "--input", "-"]),
        "{\"title\":\"No key\"}",
    );
    assert_eq!(code, 2);
    assert_eq!(missing_key["error"]["code"], "invalid_input");

    let (code, unknown, _) = output_json_with_input(
        forge(data.path()).args([
            "ticket",
            "create",
            "--project",
            "AT",
            "--input",
            "-",
            "--request-key",
            "unused",
        ]),
        "{\"title\":\"No effect\",\"unexpected\":\"not supported\"}",
    );
    assert_eq!(code, 2);
    assert_eq!(unknown["error"]["code"], "invalid_input");

    let (_, list, _) = output_json(forge(data.path()).args(["ticket", "list", "--project", "AT"]));
    assert_eq!(list["data"]["tickets"], serde_json::json!([]));
}

#[test]
fn cli_creates_and_reparents_recursive_subtickets() {
    let data = TempDir::new().unwrap();
    store_with_atlas_project(&data);

    let (_, root, _) = output_json_with_input(
        forge(data.path()).args([
            "ticket",
            "create",
            "--project",
            "AT",
            "--input",
            "-",
            "--request-key",
            "root",
        ]),
        "{\"title\":\"Root\",\"stage\":\"done\"}",
    );
    let (_, child, _) = output_json_with_input(
        forge(data.path()).args([
            "ticket",
            "create",
            "--project",
            "AT",
            "--input",
            "-",
            "--request-key",
            "child",
        ]),
        "{\"title\":\"Child\",\"stage\":\"to-do\",\"parent_ref\":\"AT-1\"}",
    );
    assert_eq!(child["data"]["ticket"]["parent_ref"], "AT-1");
    assert_eq!(child["data"]["ticket"]["stage"], "to-do");

    let revision = child["data"]["ticket"]["revision"].as_str().unwrap();
    let (_, moved, _) = output_json_with_input(
        forge(data.path()).args(["ticket", "update", "AT-2", "--input", "-", "--if-revision", revision]),
        "{\"parent_ref\":null}",
    );
    assert_eq!(moved["data"]["ticket"]["parent_ref"], Value::Null);
    assert_eq!(moved["data"]["ticket"]["stage"], "to-do");
    assert_eq!(root["data"]["ticket"]["stage"], "done");
}

#[test]
#[expect(clippy::too_many_lines)]
fn ticket_update_is_guarded_partial_and_rejects_unknown_fields() {
    let data = TempDir::new().unwrap();
    let store = store_with_atlas_project(&data);
    let original = store
        .create_ticket(forge_core::CreateTicket {
            request_key: "ticket".into(),
            project_prefix: "AT".into(),
            title: "Original".into(),
            stage: None,
            description: None,
            parent_ref: None,
            label_ids: None,
        })
        .unwrap()
        .ticket;
    drop(store);

    let (code, updated, _) = output_json_with_input(
        forge(data.path()).args([
            "ticket",
            "update",
            "AT-1",
            "--input",
            "-",
            "--if-revision",
            &original.revision,
            "--request-key",
            "update-1",
        ]),
        "{\"stage\":\"done\",\"description\":\"Line one\\nLine two\"}",
    );
    assert_eq!(code, 0);
    assert_eq!(updated["data"]["changed"], true);
    assert_eq!(updated["data"]["ticket"]["title"], "Original");
    assert_eq!(updated["data"]["ticket"]["stage"], "done");
    assert_eq!(updated["data"]["description"], "Line one\nLine two");

    let updated_revision = updated["data"]["ticket"]["revision"].as_str().unwrap();
    let updated_at = updated["data"]["ticket"]["updated_at"].clone();
    let (code, no_op, _) = output_json_with_input(
        forge(data.path()).args([
            "ticket",
            "update",
            "AT-1",
            "--input",
            "-",
            "--if-revision",
            updated_revision,
        ]),
        "{\"stage\":\"done\"}",
    );
    assert_eq!(code, 0);
    assert_eq!(object_keys(&no_op), ["data", "meta", "ok", "schema_version"]);
    assert_eq!(no_op["data"]["changed"], false);
    assert_eq!(no_op["data"]["ticket"]["revision"], updated_revision);
    assert_eq!(no_op["data"]["ticket"]["updated_at"], updated_at);
    assert_eq!(no_op["data"]["description"], "Line one\nLine two");

    let (code, stale, _) = output_json_with_input(
        forge(data.path()).args([
            "ticket",
            "update",
            "AT-1",
            "--input",
            "-",
            "--if-revision",
            &original.revision,
        ]),
        "{\"title\":\"Stale\"}",
    );
    assert_eq!(code, 1);
    assert_eq!(stale["error"]["code"], "revision_conflict");
    assert_eq!(stale["error"]["details"]["expected_revision"], original.revision);
    assert_eq!(
        stale["error"]["details"]["current_revision"],
        updated["data"]["ticket"]["revision"]
    );

    let (code, unknown, _) = output_json_with_input(
        forge(data.path()).args([
            "ticket",
            "update",
            "AT-1",
            "--input",
            "-",
            "--if-revision",
            updated["data"]["ticket"]["revision"].as_str().unwrap(),
        ]),
        "{\"unexpected\":\"unsupported\"}",
    );
    assert_eq!(code, 2);
    assert_eq!(unknown["error"]["code"], "invalid_input");

    let (code, cleared, _) = output_json_with_input(
        forge(data.path()).args([
            "ticket",
            "update",
            "AT-1",
            "--input",
            "-",
            "--if-revision",
            updated_revision,
        ]),
        "{\"description\":null}",
    );
    assert_eq!(code, 0);
    assert_eq!(cleared["data"]["description"], Value::Null);
}

#[test]
fn dependency_add_remove_require_both_guards_and_refresh_ticket_reads() {
    let data = TempDir::new().unwrap();
    let store = ForgeStore::initialize(store_path(&data)).unwrap();
    store.create_project(atlas_project("project-dependencies")).unwrap();
    let blocker = store
        .create_ticket(CreateTicket {
            request_key: "cli-blocker".into(),
            project_prefix: "AT".into(),
            title: "Blocker".into(),
            stage: None,
            description: None,
            parent_ref: None,
            label_ids: None,
        })
        .unwrap()
        .ticket;
    let dependent = store
        .create_ticket(CreateTicket {
            request_key: "cli-dependent".into(),
            project_prefix: "AT".into(),
            title: "Dependent".into(),
            stage: Some(forge_core::Stage::Todo),
            description: None,
            parent_ref: None,
            label_ids: None,
        })
        .unwrap()
        .ticket;
    let mut monitor = DataVersionMonitor::new(store.clone());
    assert_eq!(monitor.poll().unwrap(), ChangeState::FreshConnection);

    let blocker_guard = format!("AT-1={}", blocker.revision);
    let dependent_guard = format!("AT-2={}", dependent.revision);
    let (code, added, _) = output_json(forge(data.path()).args([
        "dependency",
        "add",
        "AT-1",
        "AT-2",
        "--expect",
        &blocker_guard,
        "--expect",
        &dependent_guard,
        "--request-key",
        "cli-add",
    ]));
    assert_eq!(code, 0);
    assert_eq!(added["data"]["changed"], true);
    assert_eq!(added["data"]["dependent"]["blocked"], true);
    assert_eq!(added["data"]["dependent"]["ready"], false);
    let started = Instant::now();
    while monitor.poll().unwrap() != ChangeState::Changed {
        assert!(started.elapsed() < Duration::from_secs(1));
        thread::sleep(Duration::from_millis(25));
    }
    assert!(store.get_ticket("AT-2").unwrap().ticket.blocked);

    let (_, details, _) = output_json(forge(data.path()).args(["ticket", "get", "AT-2"]));
    assert_eq!(details["data"]["blocker_refs"], serde_json::json!(["AT-1"]));
    assert_eq!(details["data"]["unmet_blocker_refs"], serde_json::json!(["AT-1"]));

    let (code, missing_guard, _) = output_json(forge(data.path()).args([
        "dependency",
        "remove",
        "AT-1",
        "AT-2",
        "--expect",
        &format!("AT-1={}", added["data"]["blocker"]["revision"].as_str().unwrap()),
    ]));
    assert_eq!(code, 2);
    assert_eq!(missing_guard["error"]["code"], "invalid_input");

    let (code, self_link, _) = output_json(forge(data.path()).args([
        "dependency",
        "add",
        " at-1 ",
        "AT-1",
        "--expect",
        &format!("AT-1={}", added["data"]["blocker"]["revision"].as_str().unwrap()),
    ]));
    assert_eq!(code, 2);
    assert_eq!(self_link["error"]["code"], "invalid_input");
    assert_eq!(
        self_link["error"]["details"]["cycle_path"],
        serde_json::json!(["AT-1", "AT-1"])
    );

    let current_blocker = format!("AT-1={}", added["data"]["blocker"]["revision"].as_str().unwrap());
    let current_dependent = format!("AT-2={}", added["data"]["dependent"]["revision"].as_str().unwrap());
    let (code, removed, _) = output_json(forge(data.path()).args([
        "dependency",
        "remove",
        "AT-1",
        "AT-2",
        "--expect",
        &current_blocker,
        "--expect",
        &current_dependent,
    ]));
    assert_eq!(code, 0);
    assert_eq!(removed["data"]["changed"], true);
    assert_eq!(removed["data"]["dependent"]["ready"], true);
}

#[test]
fn label_commands_target_stable_ids_and_ticket_inputs_replace_assignments() {
    let data = TempDir::new().unwrap();
    let store = ForgeStore::initialize(store_path(&data)).unwrap();
    store.create_project(atlas_project("label-project")).unwrap();
    drop(store);

    let (code, created, _) = output_json_with_input(
        forge(data.path()).args([
            "label",
            "create",
            "--project",
            "AT",
            "--input",
            "-",
            "--request-key",
            "label-create",
        ]),
        "{\"name\":\"  Backend  \"}",
    );
    assert_eq!(code, 0);
    assert_eq!(created["data"]["label"]["name"], "Backend");
    let id = created["data"]["label"]["id"].as_str().unwrap();
    let revision = created["data"]["label"]["revision"].as_str().unwrap();

    let (_, listed, _) = output_json(forge(data.path()).args(["label", "list", "--project", "AT"]));
    assert_eq!(listed["data"][0]["id"], id);
    let (_, fetched, _) = output_json(forge(data.path()).args(["label", "get", id, "--project", "AT"]));
    assert_eq!(fetched["data"]["revision"], revision);

    let (code, renamed, _) = output_json_with_input(
        forge(data.path()).args([
            "label",
            "update",
            id,
            "--project",
            "AT",
            "--input",
            "-",
            "--if-revision",
            revision,
        ]),
        "{\"name\":\"Platform\"}",
    );
    assert_eq!(code, 0);
    assert_eq!(renamed["data"]["label"]["id"], id);
    assert_eq!(renamed["data"]["label"]["name"], "Platform");

    let (_, ticket, _) = output_json_with_input(
        forge(data.path()).args([
            "ticket",
            "create",
            "--project",
            "AT",
            "--input",
            "-",
            "--request-key",
            "labeled-ticket",
        ]),
        &format!("{{\"title\":\"Labeled\",\"label_ids\":[\"{id}\"]}}"),
    );
    assert_eq!(ticket["data"]["ticket"]["labels"][0]["id"], id);
    assert_eq!(ticket["data"]["ticket"]["labels"][0]["name"], "Platform");
    let ticket_revision = ticket["data"]["ticket"]["revision"].as_str().unwrap();
    let (_, cleared, _) = output_json_with_input(
        forge(data.path()).args([
            "ticket",
            "update",
            "AT-1",
            "--input",
            "-",
            "--if-revision",
            ticket_revision,
        ]),
        "{\"label_ids\":[]}",
    );
    assert_eq!(cleared["data"]["ticket"]["labels"], serde_json::json!([]));
}

#[test]
fn label_delete_dry_run_is_noninteractive_and_execution_uses_current_scope() {
    let data = TempDir::new().unwrap();
    let store = store_with_atlas_project(&data);
    let label = store
        .create_label(forge_core::CreateLabel {
            request_key: "label".into(),
            project_prefix: "AT".into(),
            input: forge_core::LabelInput { name: "Backend".into() },
        })
        .unwrap()
        .label;
    store
        .create_ticket(CreateTicket {
            request_key: "active".into(),
            project_prefix: "AT".into(),
            title: "Active".into(),
            stage: None,
            description: None,
            parent_ref: None,
            label_ids: Some(vec![label.id.clone()]),
        })
        .unwrap();
    drop(store);

    let (code, preview, _) = output_json(forge(data.path()).args([
        "label",
        "delete",
        &label.id,
        "--project",
        "AT",
        "--if-revision",
        &label.revision,
        "--request-key",
        "preview-key",
        "--dry-run",
    ]));
    assert_eq!(code, 0);
    assert_eq!(preview["data"]["affected_count"], 1);
    assert_eq!(preview["data"]["scope"]["affected_refs"], serde_json::json!(["AT-1"]));

    let store = ForgeStore::open(store_path(&data)).unwrap();
    store
        .create_ticket(CreateTicket {
            request_key: "later".into(),
            project_prefix: "AT".into(),
            title: "Later".into(),
            stage: None,
            description: None,
            parent_ref: None,
            label_ids: Some(vec![label.id.clone()]),
        })
        .unwrap();
    drop(store);
    let (code, deleted, stderr) = output_json(forge(data.path()).args([
        "label",
        "delete",
        &label.id,
        "--project",
        "AT",
        "--if-revision",
        &label.revision,
        "--request-key",
        "preview-key",
    ]));
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(deleted["data"]["affected_count"], 2);
    assert_eq!(deleted["data"]["changed"], true);
}

#[test]
fn label_delete_reports_that_a_required_label_is_kept() {
    let data = TempDir::new().unwrap();
    let store = store_with_atlas_project(&data);
    let label = store
        .create_label(forge_core::CreateLabel {
            request_key: "label".into(),
            project_prefix: "AT".into(),
            input: forge_core::LabelInput { name: "Backend".into() },
        })
        .unwrap()
        .label;
    store
        .set_label_requirement(forge_core::SetLabelRequirement {
            project_prefix: "AT".into(),
            action: forge_core::TicketAction::QueueWorkGroup,
            label_id: Some(label.id.clone()),
        })
        .unwrap();

    for dry_run in [&["--dry-run"][..], &[]] {
        let (code, refused, _) = output_json(
            forge(data.path())
                .args(["label", "delete", &label.id, "--project", "AT"])
                .args(["--if-revision", &label.revision, "--request-key", "delete"])
                .args(dry_run),
        );
        assert_ne!(code, 0);
        assert_eq!(refused["error"]["code"], "domain_restriction");
        assert_eq!(
            refused["error"]["message"],
            "The label \"Backend\" is required to queue work groups. Require another label or none first."
        );
        assert_eq!(store.get_label("AT", &label.id).unwrap(), label);
    }
}

#[test]
fn label_input_rejects_unknown_fields_and_foreign_ids() {
    let data = TempDir::new().unwrap();
    let store = ForgeStore::initialize(store_path(&data)).unwrap();
    store.create_project(atlas_project("at")).unwrap();
    store
        .create_project(CreateProject {
            request_key: "bt".into(),
            name: "Beta".into(),
            prefix: "BT".into(),
        })
        .unwrap();
    let foreign = store
        .create_label(forge_core::CreateLabel {
            request_key: "foreign".into(),
            project_prefix: "BT".into(),
            input: forge_core::LabelInput { name: "Foreign".into() },
        })
        .unwrap()
        .label;
    drop(store);

    let (code, unknown, _) = output_json_with_input(
        forge(data.path()).args([
            "label",
            "create",
            "--project",
            "AT",
            "--input",
            "-",
            "--request-key",
            "unused",
        ]),
        "{\"name\":\"One\",\"color\":\"red\"}",
    );
    assert_eq!(code, 2);
    assert_eq!(unknown["error"]["code"], "invalid_input");

    let (code, invalid, _) = output_json_with_input(
        forge(data.path()).args([
            "ticket",
            "create",
            "--project",
            "AT",
            "--input",
            "-",
            "--request-key",
            "invalid-ticket",
        ]),
        &format!("{{\"title\":\"No effect\",\"label_ids\":[\"{}\"]}}", foreign.id),
    );
    assert_eq!(code, 2);
    assert_eq!(invalid["error"]["details"]["field"], "label_ids");
}

#[test]
fn committed_cli_change_is_visible_to_a_retained_desktop_connection_within_one_second() {
    let data = TempDir::new().unwrap();
    let store = store_with_atlas_project(&data);
    let original = store
        .create_ticket(CreateTicket {
            request_key: "original-ticket".into(),
            project_prefix: "AT".into(),
            title: "Before CLI edit".into(),
            stage: None,
            description: None,
            parent_ref: None,
            label_ids: None,
        })
        .unwrap()
        .ticket;
    let mut monitor = DataVersionMonitor::new(store.clone());
    assert_eq!(monitor.poll().unwrap(), ChangeState::FreshConnection);

    let started = Instant::now();
    let (code, _, stderr) = output_json_with_input(
        forge(data.path()).args([
            "ticket",
            "update",
            "AT-1",
            "--input",
            "-",
            "--if-revision",
            &original.revision,
            "--request-key",
            "visibility-smoke",
        ]),
        "{\"title\":\"Committed in the CLI\",\"stage\":\"in-progress\"}",
    );
    assert_eq!(code, 0, "CLI stderr: {stderr}");

    loop {
        if monitor.poll().unwrap() == ChangeState::Changed {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(1));
        thread::sleep(Duration::from_millis(250));
    }
    let page = store
        .list_tickets(ListTickets {
            project_prefix: "AT".into(),
            cursor: None,
            limit: None,
        })
        .unwrap();
    assert_eq!(page.tickets[0].title, "Committed in the CLI");
    assert_eq!(page.tickets[0].stage, forge_core::Stage::InProgress);
    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_secs(1), "visibility took {elapsed:?}");
    eprintln!("two-process visibility smoke: {elapsed:?}");
}

#[test]
fn version_is_offline_and_separates_release_identity_from_compatibility_versions() {
    let data = TempDir::new().unwrap();
    let (code, version, stderr) = output_json(forge(data.path()).arg("version"));

    assert_eq!(code, 0);
    assert!(stderr.is_empty());
    assert!(!store_path(&data).exists());
    assert_eq!(version["data"]["release"], env!("CARGO_PKG_VERSION"));
    assert_eq!(version["data"]["build"], forge_core::BUILD_ID);
    assert!(version["data"].get("schema_version").is_none());
    assert!(version["data"].get("storage_version").is_none());
}

#[test]
fn a_developer_build_names_its_kind_and_commit() {
    let data = TempDir::new().unwrap();
    let (_, version, _) = output_json(forge(data.path()).arg("version"));

    assert_eq!(version["data"]["kind"], "developer");
    let commit = version["data"]["commit"].as_str().unwrap();
    assert!(commit.len() >= 7 && commit.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert!(version["data"]["uncommitted_changes"].is_boolean());
}

#[test]
fn a_developer_build_keeps_its_data_folders_and_overrides() {
    let home = TempDir::new().unwrap();
    let support = home.path().join("Library/Application Support");
    let list = |environment: &[(&str, &std::path::Path)]| {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_forge"));
        command
            .env_remove("FORGE_ENV")
            .env_remove("FORGE_DATA_DIR")
            .env("HOME", home.path())
            .envs(environment.iter().copied())
            .args(["project", "list"]);
        assert_eq!(output_json(&mut command).0, 0);
    };

    // Tests run a debug build, which keeps its isolated store.
    list(&[]);
    assert!(support.join("Forge/development/forge.sqlite3").exists());
    assert!(!support.join("Forge/forge.sqlite3").exists());

    list(&[("FORGE_ENV", "production".as_ref())]);
    assert!(support.join("Forge/forge.sqlite3").exists());
    assert!(!support.join("dev.danieljosef.forge").exists());

    let chosen = home.path().join("chosen");
    list(&[("FORGE_DATA_DIR", &chosen)]);
    assert!(chosen.join("forge.sqlite3").exists());
}

#[test]
fn workflows_are_out_of_reach_of_the_cli() {
    let data = tempfile::tempdir().unwrap();
    let (_, schema, _) = output_json(forge(data.path()).arg("schema"));
    let mentions = |part: &str| -> Vec<String> {
        let names = object_keys(&schema["data"][part])
            .into_iter()
            .map(|name| name.to_string());
        names.filter(|name| name.to_lowercase().contains("workflow")).collect()
    };
    assert_eq!(mentions("commands"), Vec::<String>::new());
    assert_eq!(mentions("types"), Vec::<String>::new());
    let (code, refused, _) = output_json(forge(data.path()).args(["workflow", "list"]));
    assert_ne!(code, 0);
    assert_eq!(refused["ok"], false);
}

#[test]
fn schema_is_offline_and_reports_a_fixed_sqlite_engine() {
    let data = TempDir::new().unwrap();
    let (code, schema, _) = output_json(forge(data.path()).arg("schema"));
    assert_eq!(code, 0);
    assert!(!store_path(&data).exists());
    let stages = "backlog|to-do|in-progress|done|canceled";
    assert_eq!(
        schema["data"]["commands"]["ticket.list"]["options"]["stage"],
        format!("{stages} (repeatable OR)")
    );
    for (option, type_name, choices) in [
        ("sort", "TicketSort", "created_at|updated_at|title|stage"),
        ("direction", "SortDirection", "asc|desc"),
    ] {
        assert_eq!(schema["data"]["commands"]["ticket.list"]["options"][option], choices);
        assert_eq!(schema["data"]["types"][type_name], choices);
    }
    for input in ["CreateTicketInput", "UpdateTicketInput"] {
        assert_eq!(schema["data"]["types"][input]["stage"], format!("{stages} (optional)"));
    }
    assert_eq!(schema["data"]["types"]["TicketLabel"]["id"], "string");
    assert_eq!(schema["data"]["types"]["ProjectMutation"]["project"], "Project");
    for command in ["project.archive", "project.restore"] {
        let output = schema["data"]["commands"][command]["output"].as_str().unwrap();
        assert!(schema["data"]["types"].get(output).is_some());
    }
    assert_eq!(
        schema["data"]["commands"]["label.delete"]["output"],
        "LabelDeletionPreview|LabelDeletionResult"
    );
    assert_eq!(schema["data"]["types"]["TicketDetails"]["ref"], "string");
    assert_eq!(
        schema["data"]["commands"]["dependency.add"]["output"],
        "DependencyMutation"
    );
    for endpoint in ["blocker", "dependent"] {
        assert_eq!(schema["data"]["types"]["DependencyMutation"][endpoint], "TaskListItem");
    }
    assert!(schema["data"]["types"]["TicketDetails"].get("TicketListItem").is_none());
    assert_eq!(schema["data"]["storage_compatibility_version"], 2);
    assert_eq!(schema["schema_version"], 1);
    assert!(schema["data"].get("release").is_none());
    let version = schema["data"]["sqlite_engine"].as_str().unwrap();
    let major_minor_patch: Vec<u32> = version.split('.').map(|part| part.parse().unwrap()).collect();
    assert!(major_minor_patch >= vec![3, 51, 3], "linked SQLite is {version}");
}

#[test]
fn cli_upgrades_a_recognized_store_before_serving_data() {
    let data = TempDir::new().unwrap();
    let path = write_legacy_store(&data, include_str!("../../forge-core/tests/fixtures/storage-v6.sql"));

    let (code, project, stderr) = output_json(forge(data.path()).args(["project", "get", "AT"]));
    assert_eq!(code, 0);
    assert!(stderr.is_empty());
    assert_eq!(project["data"]["name"], "Atlas");
    let connection = Connection::open(path).unwrap();
    assert_eq!(
        connection
            .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        21
    );
    assert_eq!(
        connection
            .query_row(
                "SELECT compatibility_version FROM storage_metadata WHERE id = 1",
                [],
                |row| row.get::<_, i64>(0),
            )
            .unwrap(),
        2
    );
}

#[test]
fn incompatible_storage_is_a_structured_failure() {
    let data = TempDir::new().unwrap();
    let store = ForgeStore::initialize(store_path(&data)).unwrap();
    store.create_project(atlas_project("existing-receipt")).unwrap();
    drop(store);
    let connection = Connection::open(store_path(&data)).unwrap();
    connection
        .execute("UPDATE storage_metadata SET compatibility_version = 99", [])
        .unwrap();
    connection.close().unwrap();

    let (code, failure, stderr) = output_json(forge(data.path()).args(["project", "get", "AT"]));
    assert_eq!(code, 1);
    assert!(stderr.is_empty());
    assert_eq!(failure["schema_version"], 1);
    assert_eq!(failure["ok"], false);
    assert_eq!(failure["error"]["code"], "storage_incompatible");
    assert!(
        failure["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Update or restart")
    );
}

#[test]
fn ticket_trash_dry_run_current_scope_and_trash_inspection_are_machine_readable() {
    let data = TempDir::new().unwrap();
    let store = store_with_atlas_project(&data);
    let root = store
        .create_ticket(CreateTicket {
            request_key: "root".into(),
            project_prefix: "AT".into(),
            title: "Root".into(),
            stage: None,
            description: None,
            parent_ref: None,
            label_ids: None,
        })
        .unwrap()
        .ticket;
    store
        .create_ticket(CreateTicket {
            request_key: "child".into(),
            project_prefix: "AT".into(),
            title: "Child".into(),
            stage: None,
            description: None,
            parent_ref: Some("AT-1".into()),
            label_ids: None,
        })
        .unwrap();
    drop(store);

    let (code, invalid_preview, _) = output_json(forge(data.path()).args([
        "ticket",
        "trash",
        "AT-1",
        "--if-revision",
        &root.revision,
        "--request-key",
        "",
        "--dry-run",
    ]));
    assert_eq!(code, 2);
    assert_eq!(invalid_preview["error"]["code"], "invalid_input");

    let (code, preview, _) = output_json(forge(data.path()).args([
        "ticket",
        "trash",
        "AT-1",
        "--if-revision",
        &root.revision,
        "--request-key",
        "trash",
        "--dry-run",
    ]));
    assert_eq!(code, 0);
    assert_eq!(
        preview["data"]["scope"]["affected_refs"],
        serde_json::json!(["AT-1", "AT-2"])
    );
    assert_eq!(preview["data"]["subtree_count"], 2);

    let (code, active, _) = output_json(forge(data.path()).args(["ticket", "list", "--project", "AT"]));
    assert_eq!(code, 0);
    assert_eq!(active["data"]["tickets"].as_array().unwrap().len(), 2);

    let (code, trashed, _) = output_json(forge(data.path()).args([
        "ticket",
        "trash",
        "AT-1",
        "--if-revision",
        &root.revision,
        "--request-key",
        "trash",
    ]));
    assert_eq!(code, 0);
    assert_eq!(trashed["data"]["changed"], true);
    assert_eq!(
        trashed["data"]["scope"]["affected_refs"],
        serde_json::json!(["AT-1", "AT-2"])
    );

    let (code, hidden, _) = output_json(forge(data.path()).args(["ticket", "get", "AT-1"]));
    assert_eq!(code, 1);
    assert_eq!(hidden["error"]["code"], "ticket_trashed");
    let (code, inspected, _) = output_json(forge(data.path()).args(["ticket", "get", "AT-1", "--include-trash"]));
    assert_eq!(code, 0);
    assert!(inspected["data"]["trashed_at"].is_string());
    let (code, trash_list, _) = output_json(forge(data.path()).args(["ticket", "list", "--project", "AT", "--trash"]));
    assert_eq!(code, 0);
    assert_eq!(trash_list["data"]["tickets"].as_array().unwrap().len(), 2);
}

#[test]
fn ticket_restore_reads_strict_multi_ticket_input_and_returns_explicit_effects() {
    let data = TempDir::new().unwrap();
    let store = store_with_atlas_project(&data);
    let root = store
        .create_ticket(CreateTicket {
            request_key: "root".into(),
            project_prefix: "AT".into(),
            title: "Authentication".into(),
            stage: Some(forge_core::Stage::Done),
            description: None,
            parent_ref: None,
            label_ids: None,
        })
        .unwrap()
        .ticket;
    store
        .create_ticket(CreateTicket {
            request_key: "child".into(),
            project_prefix: "AT".into(),
            title: "Password reset".into(),
            stage: Some(forge_core::Stage::Backlog),
            description: None,
            parent_ref: Some("AT-1".into()),
            label_ids: None,
        })
        .unwrap();
    store
        .trash_ticket(TrashTicket {
            request_key: Some("trash".into()),
            reference: "AT-1".into(),
            expected_revision: root.revision,
            expected_scope: None,
        })
        .unwrap();
    let root = store.get_ticket_including_trash("AT-1").unwrap().ticket;
    let child = store.get_ticket_including_trash("AT-2").unwrap().ticket;
    drop(store);

    let missing_ancestor_payload = serde_json::json!({
        "tickets": [{ "ref": "AT-2", "expected_revision": child.revision }]
    });
    let (code, rejected, _) = output_json_with_input(
        forge(data.path()).args(["ticket", "restore", "--input", "-"]),
        &missing_ancestor_payload.to_string(),
    );
    assert_eq!(code, 1);
    assert_eq!(rejected["error"]["code"], "domain_restriction");
    assert_eq!(
        rejected["error"]["details"]["missing_ancestors"],
        serde_json::json!([{ "ref": "AT-1", "title": "Authentication" }])
    );
    let unchanged = ForgeStore::open(store_path(&data)).unwrap();
    assert!(
        unchanged
            .get_ticket_including_trash("AT-1")
            .unwrap()
            .ticket
            .trashed_at
            .is_some()
    );
    assert!(
        unchanged
            .get_ticket_including_trash("AT-2")
            .unwrap()
            .ticket
            .trashed_at
            .is_some()
    );
    drop(unchanged);

    let payload = serde_json::json!({
        "tickets": [{ "ref": "AT-1", "expected_revision": root.revision }]
    });
    let (code, restored, stderr) = output_json_with_input(
        forge(data.path()).args(["ticket", "restore", "--input", "-", "--request-key", "restore"]),
        &payload.to_string(),
    );
    assert_eq!(code, 0);
    assert!(stderr.is_empty());
    assert_eq!(restored["data"]["selected_refs"], serde_json::json!(["AT-1"]));
    assert_eq!(restored["data"]["affected_refs"], serde_json::json!(["AT-1"]));
    assert_eq!(restored["data"]["tickets"][0]["stage"], "done");

    let (code, invalid, _) = output_json_with_input(
        forge(data.path()).args(["ticket", "restore", "--input", "-"]),
        r#"{"tickets":[{"ref":"AT-2","expected_revision":"r1","extra":true}]}"#,
    );
    assert_eq!(code, 2);
    assert_eq!(invalid["error"]["code"], "invalid_input");

    let (_, schema, _) = output_json(forge(data.path()).arg("schema"));
    assert_eq!(
        schema["data"]["commands"]["ticket.restore"]["input"],
        "RestoreTicketsInput"
    );
}

#[test]
fn ticket_list_exposes_exact_filters_sorts_and_query_bound_cursors() {
    let data = TempDir::new().unwrap();
    let store = store_with_atlas_project(&data);
    let label = store
        .create_label(forge_core::CreateLabel {
            request_key: "label".into(),
            project_prefix: "AT".into(),
            input: forge_core::LabelInput { name: "Backend".into() },
        })
        .unwrap()
        .label;
    let root = store
        .create_ticket(CreateTicket {
            request_key: "root".into(),
            project_prefix: "AT".into(),
            title: "Zulu".into(),
            stage: Some(forge_core::Stage::Todo),
            description: Some("Literal 100%_match".into()),
            parent_ref: None,
            label_ids: Some(vec![label.id.clone()]),
        })
        .unwrap()
        .ticket;
    store
        .create_ticket(CreateTicket {
            request_key: "child".into(),
            project_prefix: "AT".into(),
            title: "alpha".into(),
            stage: Some(forge_core::Stage::Done),
            description: None,
            parent_ref: Some(root.reference),
            label_ids: Some(vec![label.id.clone()]),
        })
        .unwrap();
    drop(store);

    let (code, filtered, _) = output_json(forge(data.path()).args([
        "ticket",
        "list",
        "--project",
        "AT",
        "--search",
        "%_MATCH",
        "--stage",
        "to-do",
        "--label",
        &label.id,
        "--roots",
        "--ready",
        "true",
        "--blocked",
        "false",
    ]));
    assert_eq!(code, 0);
    assert_eq!(filtered["data"]["tickets"][0]["ref"], "AT-1");

    let (_, first, _) = output_json(forge(data.path()).args([
        "ticket",
        "list",
        "--project",
        "AT",
        "--sort",
        "title",
        "--direction",
        "asc",
        "--limit",
        "1",
    ]));
    assert_eq!(first["data"]["tickets"][0]["ref"], "AT-2");
    let cursor = first["data"]["next_cursor"].as_str().unwrap();
    let (code, mismatch, _) = output_json(forge(data.path()).args([
        "ticket",
        "list",
        "--project",
        "AT",
        "--sort",
        "stage",
        "--direction",
        "asc",
        "--limit",
        "1",
        "--cursor",
        cursor,
    ]));
    assert_eq!(code, 2);
    assert_eq!(mismatch["error"]["details"]["reason"], "query_mismatch");

    let (code, conflict, _) =
        output_json(forge(data.path()).args(["ticket", "list", "--project", "AT", "--roots", "--parent", "AT-1"]));
    assert_eq!(code, 2);
    assert_eq!(conflict["error"]["code"], "invalid_input");
}
