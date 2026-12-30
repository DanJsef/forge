use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::{Arc, Barrier},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use clap::Parser;
use forge_stress::{
    CLIENT_COUNT, FIXTURE_VERSION, FixtureManifest, OperationKind, PlannedOperation, create_release_fixture,
    generate_operations, project_prefix, verify_invariants,
};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const ACCEPTANCE_OPERATIONS_PER_MODE: usize = 10_000;
const INVOCATION_BUDGET: Duration = Duration::from_secs(5);

#[derive(Parser)]
#[command(about = "Run the versioned FG-81 four-client acceptance workload")]
struct Args {
    #[arg(long)]
    forge_binary: PathBuf,
    #[arg(long)]
    desktop_binary: PathBuf,
    #[arg(long, default_value = "target/stress-evidence")]
    evidence_root: PathBuf,
    #[arg(long, default_value_t = 81)]
    seed: u64,
    #[arg(long, default_value_t = ACCEPTANCE_OPERATIONS_PER_MODE)]
    operations: usize,
    #[arg(long, help = "Permit a reduced non-acceptance smoke run")]
    allow_reduced: bool,
}

#[derive(Debug, Clone, Serialize)]
struct Invocation {
    args: Vec<String>,
    stdin: Option<Value>,
    exit_code: i32,
    duration_ms: u128,
    output: Value,
    stderr: String,
}

#[derive(Debug, Serialize)]
struct OperationRecord {
    fixture_version: &'static str,
    seed: u64,
    mode: String,
    operation: PlannedOperation,
    started_unix_ms: u128,
    total_duration_ns: u128,
    invocations: Vec<Invocation>,
    durable_readback: Option<Value>,
    accepted: bool,
    note: String,
}

#[derive(Debug, Serialize)]
struct RunManifest {
    fixture_version: &'static str,
    seed: u64,
    operations_per_mode: usize,
    clients: usize,
    forge_binary: PathBuf,
    forge_sha256: String,
    desktop_binary: PathBuf,
    desktop_sha256: String,
    forge_version: Value,
    operating_system: String,
    evidence_directory: PathBuf,
    acceptance_workload: bool,
}

fn main() {
    if let Err(error) = run() {
        eprintln!("forge-stress failed: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args = Args::parse();
    let acceptance_workload = args.operations == ACCEPTANCE_OPERATIONS_PER_MODE;
    if !acceptance_workload && !args.allow_reduced {
        return Err(
            "the acceptance workload is exactly 10,000 operations per mode; use --allow-reduced only for a smoke run"
                .into(),
        );
    }
    require_executable(&args.forge_binary, "CLI")?;
    require_executable(&args.desktop_binary, "desktop")?;

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_secs();
    let evidence = args.evidence_root.join(format!("{stamp}-seed-{}", args.seed));
    if evidence.exists() {
        return Err(format!("evidence directory already exists: {}", evidence.display()));
    }
    fs::create_dir_all(&evidence).map_err(|error| error.to_string())?;

    let fixture_directory = evidence.join("fixture");
    println!("Creating {FIXTURE_VERSION} fixture at {}", fixture_directory.display());
    let fixture = create_release_fixture(&fixture_directory, args.seed)?;
    let fixture_report = verify_invariants(&fixture_directory)?;
    if fixture_report.tickets != 10_000 || fixture_report.relationships != 10_000 {
        return Err(format!(
            "fixture oracle rejected exact size: {} tickets, {} relationships",
            fixture_report.tickets, fixture_report.relationships
        ));
    }
    write_json(evidence.join("fixture-report.json"), &fixture_report)?;

    let version = invoke(&args.forge_binary, &fixture_directory, vec!["version".into()], None)?;
    ensure_success(&version, "forge version")?;
    let manifest = RunManifest {
        fixture_version: FIXTURE_VERSION,
        seed: args.seed,
        operations_per_mode: args.operations,
        clients: CLIENT_COUNT,
        forge_binary: canonical(&args.forge_binary)?,
        forge_sha256: sha256(&args.forge_binary)?,
        desktop_binary: canonical(&args.desktop_binary)?,
        desktop_sha256: sha256(&args.desktop_binary)?,
        forge_version: version.output["data"].clone(),
        operating_system: command_text("uname", &["-a"]),
        evidence_directory: canonical(&evidence)?,
        acceptance_workload,
    };
    write_json(evidence.join("run-manifest.json"), &manifest)?;

    let operations = generate_operations(args.seed, args.operations);
    let closed = run_mode("desktop-closed", &args, &fixture, &evidence, &operations, false);
    let open = run_mode("desktop-open", &args, &fixture, &evidence, &operations, true);
    write_json(
        evidence.join("run-status.json"),
        &json!({
            "desktop_closed": closed.as_ref().err(),
            "desktop_open": open.as_ref().err(),
            "passed": closed.is_ok() && open.is_ok()
        }),
    )?;
    println!("Stress evidence retained at {}", evidence.display());
    closed.and(open)
}

#[expect(clippy::too_many_lines)]
fn run_mode(
    mode: &str,
    args: &Args,
    fixture: &FixtureManifest,
    evidence: &Path,
    operations: &[PlannedOperation],
    desktop_open: bool,
) -> Result<(), String> {
    let mode_dir = evidence.join(mode);
    let data_dir = mode_dir.join("data");
    fs::create_dir_all(&data_dir).map_err(|error| error.to_string())?;
    fs::copy(&fixture.database, data_dir.join("forge.sqlite3")).map_err(|error| error.to_string())?;

    let mut desktop = if desktop_open {
        let child = Command::new(&args.desktop_binary)
            .env("FORGE_ENV", "production")
            .env("FORGE_DATA_DIR", &data_dir)
            .stdin(Stdio::null())
            .stdout(File::create(mode_dir.join("desktop.stdout.log")).map_err(|error| error.to_string())?)
            .stderr(File::create(mode_dir.join("desktop.stderr.log")).map_err(|error| error.to_string())?)
            .spawn()
            .map_err(|error| format!("could not launch isolated desktop: {error}"))?;
        thread::sleep(Duration::from_secs(2));
        Some(child)
    } else {
        None
    };
    if let Some(child) = desktop.as_mut()
        && let Some(status) = child.try_wait().map_err(|error| error.to_string())?
    {
        let error = format!("isolated desktop exited before workload: {status}");
        if let Ok(report) = verify_invariants(&data_dir) {
            write_json(mode_dir.join("final-invariant-report.json"), &report)?;
        }
        write_json(
            mode_dir.join("mode-status.json"),
            &json!({ "passed": false, "error": &error }),
        )?;
        return Err(error);
    }

    let result = (|| {
        run_deterministic_cases(mode, &args.forge_binary, &data_dir, &mode_dir)?;
        let barrier = Arc::new(Barrier::new(CLIENT_COUNT));
        let mut handles = Vec::new();
        for client in 0..CLIENT_COUNT {
            let client_operations: Vec<_> = operations
                .iter()
                .filter(|operation| operation.client == client)
                .cloned()
                .collect();
            let binary = args.forge_binary.clone();
            let data = data_dir.clone();
            let path = mode_dir.join(format!("client-{client}.jsonl"));
            let mode = mode.to_owned();
            let barrier = barrier.clone();
            let seed = args.seed;
            handles.push(thread::spawn(move || -> Result<(), String> {
                let file = File::create(path).map_err(|error| error.to_string())?;
                let mut history = BufWriter::new(file);
                barrier.wait();
                let mut first_failure = None;
                for operation in client_operations {
                    let operation_for_failure = operation.clone();
                    let record = execute_operation(&binary, &data, &mode, seed, operation).unwrap_or_else(|error| {
                        OperationRecord {
                            fixture_version: FIXTURE_VERSION,
                            seed,
                            mode: mode.clone(),
                            operation: operation_for_failure,
                            started_unix_ms: unix_time_ms(),
                            total_duration_ns: 0,
                            invocations: vec![],
                            durable_readback: None,
                            accepted: false,
                            note: format!("operation execution failed: {error}"),
                        }
                    });
                    serde_json::to_writer(&mut history, &record).map_err(|error| error.to_string())?;
                    history.write_all(b"\n").map_err(|error| error.to_string())?;
                    history.flush().map_err(|error| error.to_string())?;
                    if !record.accepted && first_failure.is_none() {
                        first_failure = Some(record.note);
                    }
                }
                history.flush().map_err(|error| error.to_string())?;
                first_failure.map_or(Ok(()), Err)
            }));
        }
        let mut client_failures = Vec::new();
        for handle in handles {
            match handle.join() {
                Ok(Ok(())) => {}
                Ok(Err(error)) => client_failures.push(error),
                Err(_) => client_failures.push("a CLI client thread panicked".to_owned()),
            }
        }
        if client_failures.is_empty() {
            Ok::<(), String>(())
        } else {
            Err(client_failures.join("; "))
        }
    })();

    if let Some(mut child) = desktop {
        stop_desktop(&mut child);
    }
    let oracle = verify_invariants(&data_dir);
    match &oracle {
        Ok(report) => write_json(mode_dir.join("final-invariant-report.json"), report)?,
        Err(error) => write_json(mode_dir.join("final-invariant-error.json"), &json!({ "error": error }))?,
    }
    let combined = result.and(oracle.map(|_| ()));
    write_json(
        mode_dir.join("mode-status.json"),
        &json!({ "passed": combined.is_ok(), "error": combined.as_ref().err() }),
    )?;
    combined
}

fn unix_time_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or_default()
}

#[expect(clippy::too_many_lines)]
fn execute_operation(
    binary: &Path,
    data_dir: &Path,
    mode: &str,
    seed: u64,
    operation: PlannedOperation,
) -> Result<OperationRecord, String> {
    let started_unix_ms = unix_time_ms();
    let operation_started = Instant::now();
    let project_index = operation.random as usize % 18;
    let prefix = project_prefix(project_index);
    let ticket_number = operation.random as usize % 300 + 20;
    let reference = format!("{prefix}-{ticket_number}");
    let mut invocations = Vec::new();
    let mut durable_readback = None;
    let note;

    match operation.kind {
        OperationKind::ReadTicket => {
            invocations.push(get_ticket(binary, data_dir, reference)?);
            note = "snapshot ticket read".into();
        }
        OperationKind::ListSnapshot => {
            let mut command = vec![
                "ticket".into(),
                "list".into(),
                "--project".into(),
                prefix,
                "--limit".into(),
                "100".into(),
                "--sort".into(),
                "updated_at".into(),
                "--direction".into(),
                if operation.random & 1 == 0 {
                    "asc".into()
                } else {
                    "desc".into()
                },
            ];
            if operation.random & 2 == 0 {
                command.extend(["--ready".into(), "true".into()]);
            }
            invocations.push(invoke(binary, data_dir, command, None)?);
            note = "single-query snapshot read; no frozen concurrent cursor claim".into();
        }
        OperationKind::UpdateTicket => {
            let current = get_ticket(binary, data_dir, reference.clone())?;
            let revision = ticket_revision(&current)?;
            invocations.push(current);
            let input = json!({
                "title": format!("Operation {} client {}", operation.index, operation.client),
                "description": format!("# Seeded edit\n\nseed={seed}; operation={}", operation.index),
                "label_ids": [format!("fixture-label-{project_index}-{}", operation.random % 3)]
            });
            invocations.push(invoke(
                binary,
                data_dir,
                update_ticket_args(
                    reference.clone(),
                    revision,
                    Some(format!("{mode}-update-{}", operation.index)),
                ),
                Some(input),
            )?);
            durable_readback = Some(get_ticket(binary, data_dir, reference)?.output);
            note = "guarded Markdown edit with durable readback".into();
        }
        OperationKind::StaleUpdate => {
            let stale_reference = format!("{prefix}-{}", operation.random as usize % 10 + 400);
            let before = get_ticket(binary, data_dir, stale_reference.clone())?;
            invocations.push(before);
            invocations.push(invoke(
                binary,
                data_dir,
                update_ticket_args(stale_reference.clone(), format!("stale-{seed}"), None),
                Some(json!({"title": "must not overwrite"})),
            )?);
            durable_readback = Some(get_ticket(binary, data_dir, stale_reference)?.output);
            note = "contract-defined stale revision conflict".into();
        }
        OperationKind::Reparent => {
            let parent = format!("{prefix}-{}", operation.random as usize % 40 + 20);
            let current = get_ticket(binary, data_dir, reference.clone())?;
            let revision = ticket_revision(&current)?;
            invocations.push(current);
            invocations.push(invoke(
                binary,
                data_dir,
                update_ticket_args(reference.clone(), revision, None),
                Some(json!({"parent_ref": parent})),
            )?);
            durable_readback = Some(get_ticket(binary, data_dir, reference)?.output);
            note = "guarded hierarchy change".into();
        }
        OperationKind::ChangeDependency => {
            let blocker = format!("{prefix}-{}", operation.random as usize % 40 + 100);
            let dependent = format!("{prefix}-{}", operation.random.rotate_left(9) as usize % 40 + 160);
            let blocker_ticket = get_ticket(binary, data_dir, blocker.clone())?;
            let dependent_ticket = get_ticket(binary, data_dir, dependent.clone())?;
            let blocker_revision = ticket_revision(&blocker_ticket)?;
            let dependent_revision = ticket_revision(&dependent_ticket)?;
            invocations.extend([blocker_ticket, dependent_ticket]);
            let action = if operation.random & 1 == 0 { "add" } else { "remove" };
            invocations.push(invoke(
                binary,
                data_dir,
                dependency_args(
                    action,
                    (&blocker, &blocker_revision),
                    (&dependent, &dependent_revision),
                    format!("{mode}-dependency-{}", operation.index),
                ),
                None,
            )?);
            durable_readback = Some(get_ticket(binary, data_dir, dependent)?.output);
            note = "two-endpoint guarded dependency change".into();
        }
        OperationKind::TrashOrRestore => {
            let reference = format!("{prefix}-{}", operation.random as usize % 40 + 350);
            let current = get_ticket_including_trash(binary, data_dir, reference.clone())?;
            let revision = ticket_revision(&current)?;
            let trashed = !current.output["data"]["trashed_at"].is_null();
            invocations.push(current);
            if trashed {
                invocations.push(invoke(
                    binary,
                    data_dir,
                    restore_tickets_args(format!("{mode}-restore-{}", operation.index)),
                    Some(json!({"tickets": [{"ref": reference, "expected_revision": revision}]})),
                )?);
            } else {
                invocations.push(invoke(
                    binary,
                    data_dir,
                    vec![
                        "ticket".into(),
                        "trash".into(),
                        reference.clone(),
                        "--if-revision".into(),
                        revision,
                        "--request-key".into(),
                        format!("{mode}-trash-{}", operation.index),
                    ],
                    None,
                )?);
            }
            durable_readback = Some(get_ticket_including_trash(binary, data_dir, reference)?.output);
            note = "explicit trash/restoration selection".into();
        }
        OperationKind::IdenticalKeyedRetry => {
            let request_key = format!("{mode}-retry-{}", operation.index);
            let input = json!({"title": format!("Retry ticket {}", operation.index)});
            let command = create_ticket_args(prefix, request_key);
            invocations.push(invoke(binary, data_dir, command.clone(), Some(input.clone()))?);
            invocations.push(invoke(binary, data_dir, command, Some(input))?);
            if invocations[0].output["data"]["ticket"]["ref"] != invocations[1].output["data"]["ticket"]["ref"]
                || invocations[1].output["data"]["replayed"] != true
            {
                return Err(format!("duplicate keyed creation at operation {}", operation.index));
            }
            let created_ref = invocations[0].output["data"]["ticket"]["ref"]
                .as_str()
                .unwrap()
                .to_owned();
            durable_readback = Some(get_ticket(binary, data_dir, created_ref)?.output);
            note = "identical keyed creation replayed once".into();
        }
        OperationKind::ArchivedRestriction => {
            let prefix = if operation.random & 1 == 0 { "PS" } else { "PT" };
            let reference = format!("{prefix}-20");
            let current = get_ticket(binary, data_dir, reference.clone())?;
            let revision = ticket_revision(&current)?;
            invocations.push(current);
            invocations.push(invoke(
                binary,
                data_dir,
                update_ticket_args(reference.clone(), revision, None),
                Some(json!({"title": "archive must freeze this"})),
            )?);
            durable_readback = Some(get_ticket(binary, data_dir, reference)?.output);
            note = "archived project write restriction".into();
        }
    }

    let accepted = operation_is_accepted(&operation, &invocations, durable_readback.as_ref());
    Ok(OperationRecord {
        fixture_version: FIXTURE_VERSION,
        seed,
        mode: mode.into(),
        operation,
        started_unix_ms,
        total_duration_ns: operation_started.elapsed().as_nanos(),
        invocations,
        durable_readback,
        accepted,
        note,
    })
}

fn operation_is_accepted(
    operation: &PlannedOperation,
    invocations: &[Invocation],
    durable_readback: Option<&Value>,
) -> bool {
    let allowed_errors: &[&str] = match operation.kind {
        OperationKind::ReadTicket | OperationKind::ListSnapshot | OperationKind::IdenticalKeyedRetry => &[],
        OperationKind::UpdateTicket | OperationKind::ChangeDependency | OperationKind::StaleUpdate => {
            &["revision_conflict"]
        }
        OperationKind::Reparent => &["revision_conflict", "invalid_input"],
        OperationKind::TrashOrRestore => &["revision_conflict", "ticket_trashed"],
        OperationKind::ArchivedRestriction => &["domain_restriction"],
    };
    if !invocations
        .iter()
        .all(|invocation| accepted_invocation(invocation, allowed_errors))
    {
        return false;
    }

    let readback = durable_readback.and_then(|value| value.get("data"));
    match operation.kind {
        OperationKind::ReadTicket | OperationKind::ListSnapshot => true,
        OperationKind::StaleUpdate => {
            has_error(invocations, "revision_conflict")
                && readback == invocations.first().and_then(|call| call.output.get("data"))
        }
        OperationKind::ArchivedRestriction => {
            has_error(invocations, "domain_restriction")
                && readback == invocations.first().and_then(|call| call.output.get("data"))
        }
        OperationKind::UpdateTicket => {
            if has_error(invocations, "revision_conflict") {
                return readback.and_then(|data| data.get("title"))
                    != Some(&json!(format!(
                        "Operation {} client {}",
                        operation.index, operation.client
                    )));
            }
            let Some((before, mutation, input)) = mutation_evidence(invocations) else {
                return false;
            };
            let ticket = &mutation["ticket"];
            ticket["title"] == input["title"]
                && mutation["description"] == input["description"]
                && ticket["labels"]
                    .as_array()
                    .is_some_and(|labels| labels.len() == 1 && labels[0]["id"] == input["label_ids"][0])
                && valid_revision_time_transition(before, ticket, mutation)
        }
        OperationKind::Reparent => {
            if has_any_error(invocations) {
                return true;
            }
            let Some((before, mutation, input)) = mutation_evidence(invocations) else {
                return false;
            };
            let ticket = &mutation["ticket"];
            ticket["parent_ref"] == input["parent_ref"] && valid_revision_time_transition(before, ticket, mutation)
        }
        OperationKind::ChangeDependency => {
            if has_any_error(invocations) {
                return true;
            }
            let Some(after) = readback else { return false };
            let mutation = &invocations[2];
            let blocker = mutation.args.get(2).map(String::as_str).unwrap_or("");
            let is_add = mutation.args.get(1).is_some_and(|value| value == "add");
            let contains = after["blocker_refs"]
                .as_array()
                .is_some_and(|refs| refs.iter().any(|reference| reference == blocker));
            contains == is_add
        }
        OperationKind::TrashOrRestore => {
            if has_any_error(invocations) {
                return true;
            }
            if readback.is_none() {
                return false;
            }
            let was_trashed = !invocations[0].output["data"]["trashed_at"].is_null();
            let mutation = &invocations[1].output["data"];
            let ticket = if was_trashed {
                &mutation["tickets"][0]
            } else {
                &mutation["root"]
            };
            (!ticket["trashed_at"].is_null()) != was_trashed
                && valid_revision_time_transition(&invocations[0].output["data"], ticket, mutation)
        }
        OperationKind::IdenticalKeyedRetry => {
            let Some(after) = readback else { return false };
            invocations.len() == 2
                && invocations[0].output["data"]["ticket"]["ref"] == after["ref"]
                && invocations[0].output["data"]["ticket"]["title"] == after["title"]
                && invocations[1].output["data"]["replayed"] == true
        }
    }
}

fn mutation_evidence(invocations: &[Invocation]) -> Option<(&Value, &Value, &Value)> {
    Some((
        invocations.first()?.output.get("data")?,
        invocations.get(1)?.output.get("data")?,
        invocations.get(1)?.stdin.as_ref()?,
    ))
}

fn valid_revision_time_transition(before: &Value, after: &Value, mutation: &Value) -> bool {
    if before["created_at"] != after["created_at"] {
        return false;
    }
    if mutation["changed"] == false {
        return before["revision"] == after["revision"] && before["updated_at"] == after["updated_at"];
    }
    before["revision"] != after["revision"] && before["updated_at"].as_str() <= after["updated_at"].as_str()
}

fn has_any_error(invocations: &[Invocation]) -> bool {
    invocations.iter().any(|invocation| invocation.output["ok"] != true)
}

fn ticket_revision(invocation: &Invocation) -> Result<String, String> {
    invocation.output["data"]["revision"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("ticket read omitted revision: {}", invocation.output))
}

fn accepted_invocation(invocation: &Invocation, allowed_errors: &[&str]) -> bool {
    if invocation.output["ok"] == true {
        return true;
    }
    let code = invocation.output["error"]["code"].as_str().unwrap_or("");
    allowed_errors.contains(&code)
        || (code == "contention"
            && invocation.output["error"]["retryable"] == true
            && invocation.duration_ms <= INVOCATION_BUDGET.as_millis())
}

fn has_error(invocations: &[Invocation], expected: &str) -> bool {
    invocations
        .iter()
        .any(|invocation| invocation.output["error"]["code"] == expected)
}

#[expect(clippy::too_many_lines)]
fn run_deterministic_cases(mode: &str, binary: &Path, data_dir: &Path, mode_dir: &Path) -> Result<(), String> {
    let mut records = Vec::new();
    write_json(mode_dir.join("deterministic-cases.json"), &records)?;
    let create_input = json!({"title": "Original receipt result"});
    let create_command = create_ticket_args("PA".into(), format!("{mode}-receipt-replay"));
    let original = invoke(binary, data_dir, create_command.clone(), Some(create_input.clone()))?;
    ensure_success(&original, "deterministic receipt create")?;
    let reference = original.output["data"]["ticket"]["ref"].as_str().unwrap().to_owned();
    let revision = original.output["data"]["ticket"]["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    let changed = invoke(
        binary,
        data_dir,
        update_ticket_args(reference.clone(), revision, None),
        Some(json!({"title": "Later durable value"})),
    )?;
    ensure_success(&changed, "deterministic later edit")?;
    let replay = invoke(binary, data_dir, create_command, Some(create_input))?;
    ensure_success(&replay, "deterministic receipt replay")?;
    let durable = get_ticket(binary, data_dir, reference)?;
    if replay.output["data"]["ticket"]["title"] != "Original receipt result"
        || replay.output["data"]["replayed"] != true
        || durable.output["data"]["title"] != "Later durable value"
    {
        return Err("receipt replay did not preserve the original result after a later change".into());
    }
    records.extend([original, changed, replay, durable]);
    write_json(mode_dir.join("deterministic-cases.json"), &records)?;

    // Two fresh endpoints let opposite hierarchy and dependency changes race
    // without inheriting paths from the fixture's dependency chain.
    let mut cycle_tickets = Vec::new();
    for side in ["a", "b"] {
        let created = invoke(
            binary,
            data_dir,
            create_ticket_args("PA".into(), format!("{mode}-cycle-{side}")),
            Some(json!({"title": format!("Cycle endpoint {side}")})),
        )?;
        ensure_success(&created, "create deterministic cycle endpoint")?;
        cycle_tickets.push((
            created.output["data"]["ticket"]["ref"].as_str().unwrap().to_owned(),
            created.output["data"]["ticket"]["revision"]
                .as_str()
                .unwrap()
                .to_owned(),
        ));
        records.push(created);
        write_json(mode_dir.join("deterministic-cases.json"), &records)?;
    }
    let mut race_handles = Vec::new();
    for (child, parent, revision) in [
        (
            cycle_tickets[0].0.clone(),
            cycle_tickets[1].0.clone(),
            cycle_tickets[0].1.clone(),
        ),
        (
            cycle_tickets[1].0.clone(),
            cycle_tickets[0].0.clone(),
            cycle_tickets[1].1.clone(),
        ),
    ] {
        let binary = binary.to_owned();
        let data_dir = data_dir.to_owned();
        race_handles.push(thread::spawn(move || {
            invoke(
                &binary,
                &data_dir,
                update_ticket_args(child, revision, None),
                Some(json!({"parent_ref": parent})),
            )
        }));
    }
    let race_errors = [
        "revision_conflict",
        "domain_restriction",
        "ticket_trashed",
        "invalid_input",
    ];
    for handle in race_handles {
        let result = handle.join().map_err(|_| "reparent race panicked".to_owned())??;
        if !accepted_invocation(&result, &race_errors) {
            return Err(format!(
                "opposite reparent race returned an unexpected result: {}",
                result.output
            ));
        }
        records.push(result);
        write_json(mode_dir.join("deterministic-cases.json"), &records)?;
    }

    let left = get_ticket(binary, data_dir, cycle_tickets[0].0.clone())?;
    let right = get_ticket(binary, data_dir, cycle_tickets[1].0.clone())?;
    let left_revision = left.output["data"]["revision"].as_str().unwrap().to_owned();
    let right_revision = right.output["data"]["revision"].as_str().unwrap().to_owned();
    records.extend([left, right]);
    write_json(mode_dir.join("deterministic-cases.json"), &records)?;
    let mut link_handles = Vec::new();
    let left_endpoint = (cycle_tickets[0].0.as_str(), left_revision.as_str());
    let right_endpoint = (cycle_tickets[1].0.as_str(), right_revision.as_str());
    for (blocker, dependent, key) in [
        (left_endpoint, right_endpoint, "a"),
        (right_endpoint, left_endpoint, "b"),
    ] {
        let binary = binary.to_owned();
        let data_dir = data_dir.to_owned();
        let args = dependency_args("add", blocker, dependent, format!("{mode}-opposite-link-{key}"));
        link_handles.push(thread::spawn(move || invoke(&binary, &data_dir, args, None)));
    }
    for handle in link_handles {
        let result = handle.join().map_err(|_| "dependency race panicked".to_owned())??;
        if !accepted_invocation(&result, &race_errors) {
            return Err(format!(
                "opposite dependency race returned an unexpected result: {}",
                result.output
            ));
        }
        records.push(result);
        write_json(mode_dir.join("deterministic-cases.json"), &records)?;
    }
    let endpoint_guard = invoke(
        binary,
        data_dir,
        vec![
            "dependency".into(),
            "add".into(),
            cycle_tickets[0].0.clone(),
            cycle_tickets[1].0.clone(),
            "--expect".into(),
            format!("{}={left_revision}", cycle_tickets[0].0),
        ],
        None,
    )?;
    if endpoint_guard.output["error"]["code"] != "invalid_input" {
        return Err("dependency endpoint guard case was not rejected".into());
    }
    records.push(endpoint_guard);
    write_json(mode_dir.join("deterministic-cases.json"), &records)?;

    // A dry-run is advisory rather than a reservation: add a child after the
    // preview, then prove execution uses and reports the current explicit scope.
    let root = get_ticket(binary, data_dir, "PA-50".into())?;
    let root_revision = root.output["data"]["revision"].as_str().unwrap().to_owned();
    let preview = invoke(
        binary,
        data_dir,
        vec![
            "ticket".into(),
            "trash".into(),
            "PA-50".into(),
            "--if-revision".into(),
            root_revision.clone(),
            "--dry-run".into(),
        ],
        None,
    )?;
    let child = invoke(
        binary,
        data_dir,
        create_ticket_args("PA".into(), format!("{mode}-scope-child")),
        Some(json!({"title": "Scope child", "parent_ref": "PA-50"})),
    )?;
    ensure_success(&child, "create changed-scope child")?;
    let child_ref = child.output["data"]["ticket"]["ref"].as_str().unwrap().to_owned();
    let trashed = invoke(
        binary,
        data_dir,
        vec![
            "ticket".into(),
            "trash".into(),
            "PA-50".into(),
            "--if-revision".into(),
            root_revision,
            "--request-key".into(),
            format!("{mode}-scope-trash"),
        ],
        None,
    )?;
    ensure_success(&trashed, "trash current confirmation scope")?;
    if preview.output["data"]["scope"]["affected_refs"]
        .as_array()
        .unwrap()
        .contains(&json!(child_ref))
        || !trashed.output["data"]["scope"]["affected_refs"]
            .as_array()
            .unwrap()
            .contains(&json!(child_ref))
    {
        return Err("trash execution did not distinguish preview scope from current scope".into());
    }
    records.extend([root, preview, child, trashed]);
    write_json(mode_dir.join("deterministic-cases.json"), &records)?;
    let trashed_root = get_ticket_including_trash(binary, data_dir, "PA-50".into())?;
    let trashed_child = get_ticket_including_trash(binary, data_dir, child_ref.clone())?;
    let restore = invoke(
        binary,
        data_dir,
        restore_tickets_args(format!("{mode}-scope-restore")),
        Some(json!({"tickets": [
            {"ref": "PA-50", "expected_revision": trashed_root.output["data"]["revision"]},
            {"ref": child_ref, "expected_revision": trashed_child.output["data"]["revision"]}
        ]})),
    )?;
    ensure_success(&restore, "restore explicit changed scope")?;
    let restored_root = get_ticket(binary, data_dir, "PA-50".into())?;
    let restored_child = get_ticket(binary, data_dir, child_ref)?;
    if !restored_root.output["data"]["trashed_at"].is_null()
        || !restored_child.output["data"]["trashed_at"].is_null()
        || restored_child.output["data"]["parent_ref"] != "PA-50"
    {
        return Err("explicit changed-scope restoration readback was incorrect".into());
    }
    records.extend([trashed_root, trashed_child, restore, restored_root, restored_child]);

    write_json(mode_dir.join("deterministic-cases.json"), &records)
}

fn create_ticket_args(project: String, request_key: String) -> Vec<String> {
    vec![
        "ticket".into(),
        "create".into(),
        "--project".into(),
        project,
        "--input".into(),
        "-".into(),
        "--request-key".into(),
        request_key,
    ]
}

fn update_ticket_args(reference: String, revision: String, request_key: Option<String>) -> Vec<String> {
    let mut args = vec![
        "ticket".into(),
        "update".into(),
        reference,
        "--input".into(),
        "-".into(),
        "--if-revision".into(),
        revision,
    ];
    if let Some(key) = request_key {
        args.extend(["--request-key".into(), key]);
    }
    args
}

fn dependency_args(
    action: &str,
    (blocker, blocker_revision): (&str, &str),
    (dependent, dependent_revision): (&str, &str),
    request_key: String,
) -> Vec<String> {
    vec![
        "dependency".into(),
        action.into(),
        blocker.into(),
        dependent.into(),
        "--expect".into(),
        format!("{blocker}={blocker_revision}"),
        "--expect".into(),
        format!("{dependent}={dependent_revision}"),
        "--request-key".into(),
        request_key,
    ]
}

fn restore_tickets_args(request_key: String) -> Vec<String> {
    vec![
        "ticket".into(),
        "restore".into(),
        "--input".into(),
        "-".into(),
        "--request-key".into(),
        request_key,
    ]
}

fn get_ticket_including_trash(binary: &Path, data_dir: &Path, reference: String) -> Result<Invocation, String> {
    invoke(
        binary,
        data_dir,
        vec!["ticket".into(), "get".into(), reference, "--include-trash".into()],
        None,
    )
}

fn get_ticket(binary: &Path, data_dir: &Path, reference: String) -> Result<Invocation, String> {
    invoke(binary, data_dir, vec!["ticket".into(), "get".into(), reference], None)
}

fn invoke(binary: &Path, data_dir: &Path, args: Vec<String>, input: Option<Value>) -> Result<Invocation, String> {
    let started = Instant::now();
    let mut command = Command::new(binary);
    command
        .env("FORGE_ENV", "production")
        .env("FORGE_DATA_DIR", data_dir)
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if input.is_some() {
        command.stdin(Stdio::piped());
    } else {
        command.stdin(Stdio::null());
    }
    let mut child = command.spawn().map_err(|error| format!("could not run CLI: {error}"))?;
    if let Some(value) = &input {
        let bytes = serde_json::to_vec(value).map_err(|error| error.to_string())?;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(&bytes)
            .map_err(|error| error.to_string())?;
    }
    let output = wait_with_timeout(child, INVOCATION_BUDGET)?;
    let duration_ms = started.elapsed().as_millis();
    let stdout = String::from_utf8(output.stdout).map_err(|error| error.to_string())?;
    if stdout.lines().count() != 1 {
        return Err(format!("CLI emitted non-machine output for {args:?}: {stdout:?}"));
    }
    let envelope = serde_json::from_str(stdout.trim()).map_err(|error| error.to_string())?;
    Ok(Invocation {
        args,
        stdin: input,
        exit_code: output.status.code().unwrap_or(-1),
        duration_ms,
        output: envelope,
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

fn wait_with_timeout(mut child: Child, timeout: Duration) -> Result<Output, String> {
    let deadline = Instant::now() + timeout;
    loop {
        if child.try_wait().map_err(|error| error.to_string())?.is_some() {
            return child.wait_with_output().map_err(|error| error.to_string());
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "CLI invocation exceeded the total {} ms contention budget",
                timeout.as_millis()
            ));
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn ensure_success(invocation: &Invocation, context: &str) -> Result<(), String> {
    if invocation.exit_code == 0 && invocation.output["ok"] == true {
        Ok(())
    } else {
        Err(format!("{context} failed: {}", invocation.output))
    }
}

fn stop_desktop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn require_executable(path: &Path, name: &str) -> Result<(), String> {
    if path.is_file() {
        Ok(())
    } else {
        Err(format!("{name} binary not found: {}", path.display()))
    }
}

fn write_json(path: PathBuf, value: &impl Serialize) -> Result<(), String> {
    fs::write(
        path,
        serde_json::to_vec_pretty(value).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())
}

fn sha256(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|error| error.to_string())?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

fn canonical(path: &Path) -> Result<PathBuf, String> {
    path.canonicalize().map_err(|error| error.to_string())
}

fn command_text(program: &str, args: &[&str]) -> String {
    Command::new(program)
        .args(args)
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_else(|error| format!("unavailable: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stress_evidence_retains_exact_cli_arguments() {
        assert_eq!(
            create_ticket_args("PA".into(), "key".into()),
            [
                "ticket",
                "create",
                "--project",
                "PA",
                "--input",
                "-",
                "--request-key",
                "key"
            ]
        );
        assert_eq!(
            dependency_args("remove", ("PA-2", "rev2"), ("PA-1", "rev1"), "key".into()),
            [
                "dependency",
                "remove",
                "PA-2",
                "PA-1",
                "--expect",
                "PA-2=rev2",
                "--expect",
                "PA-1=rev1",
                "--request-key",
                "key"
            ]
        );
        assert_eq!(
            restore_tickets_args("key".into()),
            ["ticket", "restore", "--input", "-", "--request-key", "key"]
        );
        let base = ["ticket", "update", "PA-1", "--input", "-", "--if-revision", "rev"];
        assert_eq!(update_ticket_args("PA-1".into(), "rev".into(), None), base);
        let mut keyed = base.to_vec();
        keyed.extend(["--request-key", "key"]);
        assert_eq!(
            update_ticket_args("PA-1".into(), "rev".into(), Some("key".into())),
            keyed
        );
    }

    #[test]
    fn contention_must_be_retryable_and_within_the_inclusive_invocation_budget() {
        let mut invocation = Invocation {
            args: vec![],
            stdin: None,
            exit_code: 1,
            stderr: String::new(),
            duration_ms: 5_000,
            output: json!({"ok": false, "error": {"code": "contention", "retryable": true}}),
        };
        assert!(accepted_invocation(&invocation, &[]));
        invocation.duration_ms += 1;
        assert!(!accepted_invocation(&invocation, &[]));
        invocation.duration_ms = 1;
        invocation.output["error"]["retryable"] = json!(false);
        assert!(!accepted_invocation(&invocation, &[]));
        invocation.output["error"]["code"] = json!("revision_conflict");
        assert!(!accepted_invocation(&invocation, &[]));
        assert!(accepted_invocation(&invocation, &["revision_conflict"]));
    }

    #[test]
    fn cli_processes_are_stopped_at_the_total_invocation_budget() {
        let child = Command::new("/bin/sh")
            .args(["-c", "sleep 1"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();

        let error = wait_with_timeout(child, Duration::from_millis(20)).unwrap_err();
        assert!(error.contains("20 ms"));
    }
}
