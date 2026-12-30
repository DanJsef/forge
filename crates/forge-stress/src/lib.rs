use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use forge_core::{FindTickets, ForgeStore, SortDirection, Stage, TicketDetails};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

pub const FIXTURE_VERSION: &str = "fg-81-v2";
pub const CLIENT_COUNT: usize = 4;

pub fn project_prefix(index: usize) -> String {
    format!("P{}", char::from(b'A' + index as u8))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FixturePlan {
    pub version: String,
    pub project_ticket_counts: Vec<usize>,
    pub relationship_count: usize,
    pub nesting_depth: usize,
    pub archived_projects: usize,
    pub trashed_tickets: usize,
}

impl FixturePlan {
    pub fn release() -> Self {
        let mut project_ticket_counts = vec![421; 20];
        project_ticket_counts[0] = 2_000;
        project_ticket_counts[1] = 422;
        Self {
            version: FIXTURE_VERSION.into(),
            project_ticket_counts,
            relationship_count: 10_000,
            nesting_depth: 10,
            archived_projects: 2,
            trashed_tickets: 20,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FixtureManifest {
    pub plan: FixturePlan,
    pub seed: u64,
    pub database: PathBuf,
    pub project_prefixes: Vec<String>,
    pub label_ids: HashMap<String, Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationKind {
    ReadTicket,
    ListSnapshot,
    UpdateTicket,
    StaleUpdate,
    Reparent,
    ChangeDependency,
    TrashOrRestore,
    IdenticalKeyedRetry,
    ArchivedRestriction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedOperation {
    pub index: usize,
    pub client: usize,
    pub kind: OperationKind,
    pub random: u64,
}

pub fn generate_operations(seed: u64, count: usize) -> Vec<PlannedOperation> {
    let mut random = SeededRandom::new(seed);
    (0..count)
        .map(|index| {
            let value = random.next();
            let bucket = value % 100;
            let kind = match bucket {
                0..=24 => OperationKind::ReadTicket,
                25..=39 => OperationKind::ListSnapshot,
                40..=59 => OperationKind::UpdateTicket,
                60..=67 => OperationKind::StaleUpdate,
                68..=77 => OperationKind::Reparent,
                78..=87 => OperationKind::ChangeDependency,
                88..=92 => OperationKind::TrashOrRestore,
                93..=96 => OperationKind::IdenticalKeyedRetry,
                _ => OperationKind::ArchivedRestriction,
            };
            PlannedOperation {
                index,
                client: index % CLIENT_COUNT,
                kind,
                random: value,
            }
        })
        .collect()
}

struct SeededRandom(u64);

impl SeededRandom {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    fn next(&mut self) -> u64 {
        let mut value = self.0;
        value ^= value << 13;
        value ^= value >> 7;
        value ^= value << 17;
        self.0 = value;
        value
    }
}

/// About 2,000 characters of Markdown, the length of a typical real ticket.
fn fixture_description(number: usize, seed: u64) -> String {
    let criterion = "- [ ] The operator sees the current state of the work, and an agent reading the ticket gets the same answer.\n";
    format!(
        "# Fixture ticket {number}\n\nMarkdown **body** for seed `{seed}`.\n\n## Acceptance criteria\n\n{}",
        criterion.repeat(18)
    )
}

#[expect(clippy::too_many_lines)]
pub fn create_release_fixture(directory: &Path, seed: u64) -> Result<FixtureManifest, String> {
    fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    let database = directory.join("forge.sqlite3");
    if database.exists() {
        fs::remove_file(&database).map_err(|error| error.to_string())?;
    }
    // Initialize through the product API, then load the immutable fixture in one
    // transaction. Runtime behavior and every invariant are observed only through
    // ForgeStore and actual CLI processes; this loader is fixture construction,
    // not a production batch API or an assertion against table layout.
    drop(ForgeStore::initialize(&database).map_err(display_core)?);
    let plan = FixturePlan::release();
    let project_count = plan.project_ticket_counts.len();
    let active_project_count = project_count - plan.archived_projects;
    let mut project_prefixes = Vec::with_capacity(project_count);
    let mut label_ids = HashMap::new();
    let mut connection = Connection::open(&database).map_err(|error| error.to_string())?;
    connection
        .execute_batch("PRAGMA foreign_keys = ON")
        .map_err(|error| error.to_string())?;
    let transaction = connection.transaction().map_err(|error| error.to_string())?;
    let timestamp = "2026-09-21T00:00:00.000Z";

    for (project_index, ticket_count) in plan.project_ticket_counts.iter().copied().enumerate() {
        let prefix = project_prefix(project_index);
        let project_id = format!("fixture-project-{project_index}");
        transaction
            .execute(
                "INSERT INTO projects (id, name, prefix, revision, created_at, updated_at, archived) VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6)",
                params![project_id, format!("Fixture Project {:02}", project_index + 1), prefix, format!("fixture-project-revision-{project_index}"), timestamp, project_index >= active_project_count],
            )
            .map_err(|error| error.to_string())?;
        transaction
            .execute(
                "INSERT INTO workflows (id, project_id, name, name_key, is_default, revision, workflow_json) VALUES (?1, ?2, 'Standard', 'standard', 1, ?3, ?4)",
                params![
                    format!("fixture-workflow-{project_index}"),
                    project_id,
                    format!("fixture-settings-{project_index}"),
                    serde_json::to_string(&forge_core::Workflow::default()).map_err(|error| error.to_string())?
                ],
            )
            .map_err(|error| error.to_string())?;
        transaction
            .execute("INSERT INTO project_queues (project_id) VALUES (?1)", [&project_id])
            .map_err(|error| error.to_string())?;
        transaction
            .execute(
                "INSERT INTO task_sequences (project_id, next_number) VALUES (?1, ?2)",
                params![project_id, (ticket_count + 1) as i64],
            )
            .map_err(|error| error.to_string())?;

        let mut project_labels = Vec::new();
        for label_index in 0..3 {
            let id = format!("fixture-label-{project_index}-{label_index}");
            let name = format!("Label {}", label_index + 1);
            transaction
                .execute(
                    "INSERT INTO labels (id, project_id, name, name_key, revision, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                    params![id, project_id, name, name.to_lowercase(), format!("fixture-label-revision-{project_index}-{label_index}"), timestamp],
                )
                .map_err(|error| error.to_string())?;
            project_labels.push(id);
        }

        for number in 1..=ticket_count {
            let stage = match number % 5 {
                0 => "to-do",
                1 => "in-progress",
                2 => "done",
                3 => "canceled",
                _ => "backlog",
            };
            let description = fixture_description(number, seed);
            let parent_number = (2..=plan.nesting_depth)
                .contains(&number)
                .then_some((number - 1) as i64);
            let trashed_at = (number == ticket_count).then_some(timestamp);
            transaction
                .execute(
                    "INSERT INTO tasks (project_id, number, title, description, stage, revision, created_at, updated_at, trashed_at, parent_number) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8, ?9)",
                    params![project_id, number as i64, format!("Fixture ticket {number:04}"), description, stage, format!("fixture-ticket-revision-{project_index}-{number}"), timestamp, trashed_at, parent_number],
                )
                .map_err(|error| error.to_string())?;
            let assigned = match number % 4 {
                0 => &project_labels[..2],
                1 => &project_labels[2..3],
                _ => &project_labels[0..0],
            };
            for label_id in assigned {
                transaction
                    .execute(
                        "INSERT INTO task_labels (project_id, task_number, label_id) VALUES (?1, ?2, ?3)",
                        params![project_id, number as i64, label_id],
                    )
                    .map_err(|error| error.to_string())?;
            }
        }

        // The trashed final ticket has no links. Chain links plus two extra forward
        // edges per project produce exactly 10,000 relationships.
        for dependent in 2..ticket_count {
            transaction
                .execute(
                    "INSERT INTO dependencies (project_id, blocker_number, dependent_number) VALUES (?1, ?2, ?3)",
                    params![project_id, (dependent - 1) as i64, dependent as i64],
                )
                .map_err(|error| error.to_string())?;
        }
        for dependent in [3, 4] {
            transaction
                .execute(
                    "INSERT INTO dependencies (project_id, blocker_number, dependent_number) VALUES (?1, 1, ?2)",
                    params![project_id, dependent],
                )
                .map_err(|error| error.to_string())?;
        }
        label_ids.insert(prefix.clone(), project_labels);
        project_prefixes.push(prefix);
    }
    transaction.commit().map_err(|error| error.to_string())?;
    drop(connection);

    let manifest = FixtureManifest {
        plan,
        seed,
        database,
        project_prefixes,
        label_ids,
    };
    fs::write(
        directory.join("fixture-manifest.json"),
        serde_json::to_vec_pretty(&manifest).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())?;
    Ok(manifest)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InvariantReport {
    pub projects: usize,
    pub tickets: usize,
    pub active_tickets: usize,
    pub trashed_tickets: usize,
    pub relationships: usize,
    pub archived_projects: usize,
    pub checks: Vec<String>,
}

#[expect(clippy::too_many_lines)]
pub fn verify_invariants(data_dir: &Path) -> Result<InvariantReport, String> {
    let store = ForgeStore::open(data_dir.join("forge.sqlite3")).map_err(display_core)?;
    let projects = store.list_projects(true).map_err(display_core)?;
    if projects.len() != 20 {
        return Err(format!("expected 20 projects, found {}", projects.len()));
    }
    let archived_projects = projects.iter().filter(|project| project.archived).count();
    if archived_projects != 2 {
        return Err(format!("expected 2 archived projects, found {archived_projects}"));
    }

    let label_ids_by_project: HashMap<_, _> = projects
        .iter()
        .map(|project| {
            store
                .list_labels(&project.prefix)
                .map(|labels| {
                    (
                        project.prefix.clone(),
                        labels.into_iter().map(|label| label.id).collect::<HashSet<_>>(),
                    )
                })
                .map_err(display_core)
        })
        .collect::<Result<_, _>>()?;
    let mut details = HashMap::<String, TicketDetails>::new();
    let mut active_tickets = 0;
    let mut trashed_tickets = 0;
    for project in &projects {
        for trash in [false, true] {
            let mut cursor = None;
            loop {
                let page = store
                    .find_tickets(FindTickets {
                        trash,
                        direction: SortDirection::Asc,
                        cursor,
                        limit: Some(200),
                        ..FindTickets::for_project(&project.prefix)
                    })
                    .map_err(display_core)?;
                for item in page.tickets {
                    if details.contains_key(&item.reference) {
                        return Err(format!("duplicate ticket in traversal: {}", item.reference));
                    }
                    let detail = store
                        .get_ticket_including_trash(&item.reference)
                        .map_err(display_core)?;
                    if detail.ticket.created_at > detail.ticket.updated_at {
                        return Err(format!("time ownership inverted for {}", item.reference));
                    }
                    if trash {
                        trashed_tickets += 1;
                    } else {
                        active_tickets += 1;
                    }
                    details.insert(item.reference, detail);
                }
                cursor = page.next_cursor;
                if cursor.is_none() {
                    break;
                }
            }
        }
    }

    for project in &projects {
        let project_index = project
            .prefix
            .as_bytes()
            .get(1)
            .copied()
            .filter(|letter| (b'A'..=b'T').contains(letter))
            .ok_or_else(|| format!("unexpected fixture prefix {}", project.prefix))?;
        let expected = FixturePlan::release().project_ticket_counts[(project_index - b'A') as usize];
        for number in 1..=expected {
            let reference = format!("{}-{number}", project.prefix);
            if !details.contains_key(&reference) {
                return Err(format!("lost acknowledged fixture ticket {reference}"));
            }
        }
    }

    let mut relationship_count = 0;
    for (reference, detail) in &details {
        let project = projects
            .iter()
            .find(|project| project.prefix == detail.ticket.project_prefix)
            .ok_or_else(|| format!("missing project for {reference}"))?;
        let expected_ready = detail.ticket.trashed_at.is_none()
            && !project.archived
            && detail.ticket.stage == Stage::Todo
            && detail.unmet_blocker_refs.is_empty();
        if detail.ticket.ready != expected_ready || detail.ticket.blocked != !detail.unmet_blocker_refs.is_empty() {
            return Err(format!("direct readiness is inconsistent for {reference}"));
        }
        if detail
            .ticket
            .labels
            .iter()
            .any(|label| !label_ids_by_project[&detail.ticket.project_prefix].contains(&label.id))
        {
            return Err(format!("cross-project label assignment on {reference}"));
        }
        relationship_count += detail.blocker_refs.len();
        if let Some(parent) = &detail.ticket.parent_ref
            && !details.contains_key(parent)
        {
            return Err(format!("missing parent {parent} for {reference}"));
        }
        for blocker in &detail.blocker_refs {
            let blocker_details = details
                .get(blocker)
                .ok_or_else(|| format!("missing blocker {blocker} for {reference}"))?;
            if !blocker_details.dependent_refs.contains(reference) {
                return Err(format!("one-sided dependency {blocker} -> {reference}"));
            }
        }
    }
    assert_acyclic(
        &details,
        |detail| Box::new(detail.ticket.parent_ref.iter().cloned()),
        "hierarchy",
    )?;
    assert_acyclic(
        &details,
        |detail| Box::new(detail.blocker_refs.iter().cloned()),
        "dependencies",
    )?;

    Ok(InvariantReport {
        projects: projects.len(),
        tickets: details.len(),
        active_tickets,
        trashed_tickets,
        relationships: relationship_count,
        archived_projects,
        checks: vec![
            "all fixture tickets retained".into(),
            "hierarchy is acyclic".into(),
            "dependency graph is acyclic".into(),
            "dependency endpoints exist in both directions".into(),
            "label assignments remain project-owned".into(),
            "readiness uses direct unmet blockers and project archive state".into(),
            "created_at is not owned by later revisions".into(),
        ],
    })
}

fn assert_acyclic<F>(details: &HashMap<String, TicketDetails>, edges: F, graph_name: &str) -> Result<(), String>
where
    F: Fn(&TicketDetails) -> Box<dyn Iterator<Item = String> + '_>,
{
    fn visit<F>(
        reference: &str,
        details: &HashMap<String, TicketDetails>,
        edges: &F,
        visiting: &mut HashSet<String>,
        visited: &mut HashSet<String>,
        graph_name: &str,
    ) -> Result<(), String>
    where
        F: Fn(&TicketDetails) -> Box<dyn Iterator<Item = String> + '_>,
    {
        if visited.contains(reference) {
            return Ok(());
        }
        if !visiting.insert(reference.into()) {
            return Err(format!("{graph_name} cycle at {reference}"));
        }
        if let Some(detail) = details.get(reference) {
            for next in edges(detail) {
                visit(&next, details, edges, visiting, visited, graph_name)?;
            }
        }
        visiting.remove(reference);
        visited.insert(reference.into());
        Ok(())
    }

    let mut visiting = HashSet::new();
    let mut visited = HashSet::new();
    for reference in details.keys() {
        visit(reference, details, &edges, &mut visiting, &mut visited, graph_name)?;
    }
    Ok(())
}

fn display_core(error: forge_core::CoreError) -> String {
    format!("{:?}: {} ({})", error.code, error.message, error.details)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_fixture_has_the_exact_versioned_shape() {
        let plan = FixturePlan::release();
        assert_eq!(plan.version, "fg-81-v2");
        assert_eq!(plan.project_ticket_counts.len(), 20);
        assert_eq!(plan.project_ticket_counts.iter().sum::<usize>(), 10_000);
        assert_eq!(plan.project_ticket_counts[0], 2_000);
        assert_eq!(plan.relationship_count, 10_000);
        assert_eq!(plan.nesting_depth, 10);
    }

    #[test]
    fn seeded_projects_have_the_builtin_execution_settings() {
        let directory = tempfile::tempdir().unwrap();
        let fixture = create_release_fixture(directory.path(), 81).unwrap();
        let store = ForgeStore::open(fixture.database).unwrap();
        for prefix in fixture.project_prefixes {
            let settings = store.project_execution_settings(&prefix).unwrap();
            assert_eq!(store.work_group_queue(&prefix).unwrap().limit, 1);
            assert_eq!(settings.workflow, forge_core::Workflow::default());
        }
    }

    #[test]
    fn operation_generation_is_seeded_and_balanced_across_four_clients() {
        let first = generate_operations(81, 10_000);
        let second = generate_operations(81, 10_000);
        assert_eq!(first, second);
        assert_eq!(first.len(), 10_000);
        let mut per_client = [0; 4];
        for operation in first {
            per_client[operation.client] += 1;
        }
        assert_eq!(per_client, [2_500; 4]);
    }
}
