use super::test_git::git_trimmed as git;
use super::{Orchestration, PrepareScope};
use forge_core::{CreateProject, CreateTicket, ForgeStore, Stage};

fn store() -> (tempfile::TempDir, ForgeStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = ForgeStore::initialize(dir.path().join("forge.sqlite3")).unwrap();
    store
        .create_project(CreateProject {
            request_key: "project".into(),
            name: "Scope".into(),
            prefix: "SC".into(),
        })
        .unwrap();
    store
        .create_label(forge_core::CreateLabel {
            request_key: "agent-label".into(),
            project_prefix: "SC".into(),
            input: forge_core::LabelInput {
                name: "ready-for-agent".into(),
            },
        })
        .unwrap();
    let label = store.list_labels("SC").unwrap().remove(0);
    require_label(&store, "SC", Some(&label.id));
    (dir, store)
}

/// Changes which label the project requires for queueing, or that none is needed.
pub(super) fn require_label(store: &ForgeStore, prefix: &str, label_id: Option<&str>) {
    store
        .set_label_requirement(forge_core::SetLabelRequirement {
            project_prefix: prefix.into(),
            action: forge_core::TicketAction::QueueWorkGroup,
            label_id: label_id.map(Into::into),
        })
        .unwrap();
}

pub(super) fn set_labels(store: &ForgeStore, reference: &str, labels: Vec<String>) {
    store
        .update_ticket(forge_core::UpdateTicket {
            request_key: None,
            reference: reference.into(),
            expected_revision: store.get_ticket(reference).unwrap().ticket.revision,
            input: forge_core::UpdateTicketInput {
                label_ids: Some(labels),
                title: None,
                description: None,
                parent_ref: None,
                stage: None,
            },
        })
        .unwrap();
}

/// Renames the project's required label and returns its ID.
pub(super) fn rename_required_label(store: &ForgeStore, prefix: &str, name: &str) -> String {
    let action = forge_core::TicketAction::QueueWorkGroup;
    let id = store.required_label(prefix, action).unwrap().unwrap().id;
    store
        .rename_label(forge_core::RenameLabel {
            request_key: None,
            project_prefix: prefix.into(),
            id: id.clone(),
            expected_revision: store.get_label(prefix, &id).unwrap().revision,
            input: forge_core::LabelInput { name: name.into() },
        })
        .unwrap();
    id
}

fn ticket(store: &ForgeStore, key: &str, parent: Option<&str>, stage: Stage) -> String {
    store
        .create_ticket(CreateTicket {
            request_key: key.into(),
            project_prefix: "SC".into(),
            title: key.into(),
            stage: Some(stage),
            description: Some(format!("Requirements for {key}")),
            parent_ref: parent.map(str::to_owned),
            label_ids: parent
                .is_none()
                .then(|| vec![store.list_labels("SC").unwrap()[0].id.clone()]),
        })
        .unwrap()
        .ticket
        .reference
}

fn prepare(runtime: &Orchestration, parent: &str) -> super::ScopePreview {
    runtime
        .prepare_scope(PrepareScope {
            parent_ref: parent.into(),
            git: None,
        })
        .unwrap()
}

#[test]
fn standalone_root_is_discovered_and_prepared_as_one_real_ticket() {
    let (_dir, store) = store();
    let root = ticket(&store, "Standalone", None, Stage::Backlog);
    let runtime = Orchestration::new(store.clone());
    assert_eq!(runtime.discover_parents("SC").unwrap()[0].reference, root);
    let preview = prepare(&runtime, &root);
    assert!(preview.problems.is_empty(), "{:?}", preview.problems);
    assert_eq!(preview.included.len(), 1);
    assert_eq!(preview.included[0].ticket.reference, root);
    assert_eq!(preview.included[0].ticket.parent_ref, None);
    assert_eq!(store.get_ticket(&root).unwrap().ticket.direct_subticket_count, 0);
}

#[test]
fn discovery_requires_root_label_and_nonterminal_stage_on_each_refresh() {
    for stage in [
        Stage::Backlog,
        Stage::Todo,
        Stage::InProgress,
        Stage::Done,
        Stage::Canceled,
    ] {
        let (_dir, store) = store();
        let root = ticket(&store, "Root", None, stage);
        let child = ticket(&store, "Child", Some(&root), Stage::Todo);
        let runtime = Orchestration::new(store.clone());
        assert_eq!(
            runtime.discover_parents("SC").unwrap().len(),
            usize::from(matches!(stage, Stage::Backlog | Stage::Todo))
        );
        for (reference, labels) in [
            (&root, vec![]),
            (&child, vec![store.list_labels("SC").unwrap()[0].id.clone()]),
        ] {
            set_labels(&store, reference, labels);
        }
        assert!(runtime.discover_parents("SC").unwrap().is_empty());
        assert!(
            prepare(&runtime, &root)
                .problems
                .iter()
                .any(|p| p.contains("ready-for-agent"))
        );
        assert!(
            prepare(&runtime, &child)
                .problems
                .iter()
                .any(|p| p.contains("top-level"))
        );
    }
}

#[test]
fn renaming_the_required_label_offers_the_same_tickets_and_a_refusal_names_the_ticket_and_label() {
    let (_dir, store) = store();
    let root = ticket(&store, "Root", None, Stage::Todo);
    let id = rename_required_label(&store, "SC", "Prepared");
    let old_name = store
        .create_label(forge_core::CreateLabel {
            request_key: "old name".into(),
            project_prefix: "SC".into(),
            input: forge_core::LabelInput {
                name: "ready-for-agent".into(),
            },
        })
        .unwrap()
        .label;
    let runtime = Orchestration::new(store.clone());
    assert_eq!(runtime.discover_parents("SC").unwrap()[0].reference, root);
    assert!(prepare(&runtime, &root).problems.is_empty());

    set_labels(&store, &root, vec![old_name.id]);
    assert!(runtime.discover_parents("SC").unwrap().is_empty());
    assert_eq!(
        prepare(&runtime, &root).problems,
        ["SC-1 needs the label Prepared before its work group can be queued."]
    );
    set_labels(&store, &root, vec![id]);
    assert_eq!(runtime.discover_parents("SC").unwrap().len(), 1);
}

#[test]
fn a_changed_requirement_offers_the_tickets_that_meet_it() {
    let (_dir, store) = store();
    let ready = ticket(&store, "Ready", None, Stage::Todo);
    let approved = ticket(&store, "Approved", None, Stage::Todo);
    let label = store
        .create_label(forge_core::CreateLabel {
            request_key: "approved".into(),
            project_prefix: "SC".into(),
            input: forge_core::LabelInput {
                name: "Approved".into(),
            },
        })
        .unwrap()
        .label;
    set_labels(&store, &approved, vec![label.id.clone()]);
    let runtime = Orchestration::new(store.clone());
    let offered = || {
        let tickets = runtime.discover_parents("SC").unwrap().into_iter();
        tickets.map(|t| t.reference).collect::<Vec<_>>()
    };
    assert_eq!(offered(), [&*ready]);
    require_label(&store, "SC", Some(&label.id));
    assert_eq!(offered(), [&*approved]);
    assert_eq!(
        prepare(&runtime, &ready).problems,
        ["SC-1 needs the label Approved before its work group can be queued."]
    );
    require_label(&store, "SC", None);
    let mut all = offered();
    all.sort();
    assert_eq!(all, [ready.clone(), approved]);
    assert!(prepare(&runtime, &ready).problems.is_empty());
}

#[test]
fn without_a_requirement_any_otherwise_eligible_ticket_is_offered() {
    let (_dir, store) = store();
    store
        .create_project(CreateProject {
            request_key: "new project".into(),
            name: "New".into(),
            prefix: "NEW".into(),
        })
        .unwrap();
    let create = |title: &str, parent: Option<&String>, stage| {
        let request = CreateTicket {
            request_key: title.into(),
            project_prefix: "NEW".into(),
            title: title.into(),
            stage: Some(stage),
            description: None,
            parent_ref: parent.cloned(),
            label_ids: None,
        };
        store.create_ticket(request).unwrap().ticket.reference
    };
    let open = create("Open", None, Stage::Todo);
    let blocked = create("Blocked", None, Stage::Todo);
    dependency(&store, &open, &blocked);
    let finished = create("Finished", None, Stage::Done);
    let running = create("Running", None, Stage::InProgress);
    let parent = create("Parent", None, Stage::Backlog);
    let child = create("Child", Some(&parent), Stage::Todo);
    let trashed = create("Trashed", None, Stage::Todo);
    store
        .trash_ticket(forge_core::TrashTicket {
            request_key: None,
            reference: trashed.clone(),
            expected_scope: None,
            expected_revision: store.get_ticket(&trashed).unwrap().ticket.revision,
        })
        .unwrap();

    let runtime = Orchestration::new(store.clone());
    let offered = runtime.discover_parents("NEW").unwrap().into_iter();
    let offered: Vec<_> = offered.map(|t| t.reference).collect();
    assert_eq!(offered, [open.clone(), parent.clone()]);
    for reference in [open, parent] {
        assert!(prepare(&runtime, &reference).problems.is_empty(), "{reference}");
    }
    for reference in [blocked, finished, running, child, trashed] {
        assert!(!prepare(&runtime, &reference).problems.is_empty(), "{reference}");
    }
}

#[test]
fn previews_every_backlog_and_todo_child_without_ready_filter_or_stage_changes() {
    let (_dir, store) = store();
    let parent = ticket(&store, "Parent specification", None, Stage::Todo);
    for i in 0..205 {
        ticket(&store, &format!("Child {i}"), Some(&parent), Stage::Backlog);
    }
    let done = ticket(&store, "Delivered", Some(&parent), Stage::Done);
    let canceled = ticket(&store, "Not pursued", Some(&parent), Stage::Canceled);
    let runtime = Orchestration::new(store.clone());
    assert_eq!(runtime.discover_parents("SC").unwrap().len(), 1);
    let preview = prepare(&runtime, &parent);
    assert!(preview.problems.is_empty());
    assert_eq!(preview.included.len(), 205);
    assert_eq!(
        preview
            .excluded
            .iter()
            .map(|t| t.ticket.reference.as_str())
            .collect::<Vec<_>>(),
        [done, canceled]
    );
    assert_eq!(store.get_ticket(&parent).unwrap().ticket.stage, Stage::Todo);
    assert!(preview.included.iter().all(|t| t.ticket.stage == Stage::Backlog));
}

fn dependency(store: &ForgeStore, blocker: &str, dependent: &str) {
    store
        .add_dependency(forge_core::ChangeDependency {
            request_key: None,
            blocker_ref: blocker.into(),
            dependent_ref: dependent.into(),
            expected_blocker_revision: store.get_ticket(blocker).unwrap().ticket.revision,
            expected_dependent_revision: store.get_ticket(dependent).unwrap().ticket.revision,
        })
        .unwrap();
}

#[test]
fn names_included_dependencies_and_accepts_done_external_work_without_certification() {
    let (_dir, store) = store();
    let parent = ticket(&store, "Parent", None, Stage::Todo);
    let a = ticket(&store, "First", Some(&parent), Stage::Backlog);
    let b = ticket(&store, "Second", Some(&parent), Stage::Todo);
    let external = ticket(&store, "External outcome", None, Stage::Done);
    dependency(&store, &a, &b);
    dependency(&store, &external, &a);
    let runtime = Orchestration::new(store.clone());
    let preview = prepare(&runtime, &parent);
    assert!(preview.problems.is_empty(), "{:?}", preview.problems);
    assert_eq!(preview.prerequisites.len(), 2);
    let internal = preview.prerequisites.iter().find(|p| !p.external).unwrap();
    assert_eq!(internal.ticket.ticket.reference, a);
    assert_eq!(internal.dependent_refs, [b]);
}

#[test]
fn rejects_unfinished_and_canceled_external_prerequisites() {
    for stage in [Stage::Backlog, Stage::Todo, Stage::InProgress, Stage::Canceled] {
        let (_dir, store) = store();
        let parent = ticket(&store, "Parent", None, Stage::Todo);
        let child = ticket(&store, "Child", Some(&parent), Stage::Todo);
        let external = ticket(&store, "External", None, stage);
        dependency(&store, &external, &child);
        let runtime = Orchestration::new(store);
        let preview = runtime
            .prepare_scope(PrepareScope {
                parent_ref: parent,
                git: None,
            })
            .unwrap();
        assert!(!preview.problems.is_empty(), "{stage:?} cannot count as delivered");
    }
}

#[test]
fn rejects_in_progress_nested_empty_non_root_archived_and_trashed_targets() {
    for stage in [Stage::Backlog, Stage::Todo, Stage::InProgress] {
        let (_dir, store) = store();
        let parent = ticket(&store, "Parent", None, Stage::Todo);
        let child = ticket(&store, "Child", Some(&parent), stage);
        if stage != Stage::InProgress {
            ticket(&store, "Nested", Some(&child), Stage::Done);
        }
        let runtime = Orchestration::new(store);
        assert!(!prepare(&runtime, &parent).problems.is_empty());
        assert!(!prepare(&runtime, &child).problems.is_empty());
    }
    let (_dir, store) = store();
    let parent = ticket(&store, "Empty", None, Stage::Todo);
    ticket(&store, "Done", Some(&parent), Stage::Done);
    ticket(&store, "Canceled", Some(&parent), Stage::Canceled);
    let runtime = Orchestration::new(store.clone());
    assert!(!prepare(&runtime, &parent).problems.is_empty());
    assert!(
        runtime
            .prepare_scope(PrepareScope {
                parent_ref: "not a ref".into(),
                git: None,
            })
            .is_err()
    );
    store
        .trash_ticket(forge_core::TrashTicket {
            request_key: None,
            reference: parent.clone(),
            expected_scope: None,
            expected_revision: store.get_ticket(&parent).unwrap().ticket.revision,
        })
        .unwrap();
    assert!(!prepare(&runtime, &parent).problems.is_empty());
    store
        .archive_project(forge_core::ArchiveProject {
            request_key: "archive".into(),
            prefix: "SC".into(),
            expected_revision: store.get_project("SC").unwrap().revision,
        })
        .unwrap();
    assert!(!prepare(&runtime, &parent).problems.is_empty());
    assert!(runtime.discover_parents("SC").unwrap().is_empty());
}

#[test]
fn checks_parent_prerequisites_and_does_not_treat_parent_completion_as_child_delivery() {
    let (_dir, store) = store();
    let parent = ticket(&store, "Parent", None, Stage::Todo);
    let child = ticket(&store, "Child", Some(&parent), Stage::Backlog);
    dependency(&store, &parent, &child);
    let runtime = Orchestration::new(store);
    let preview = prepare(&runtime, &parent);
    assert!(!preview.problems.is_empty());
}

#[test]
fn discovery_reads_later_pages_and_excludes_roots_with_unfinished_external_prerequisites() {
    let (_dir, store) = store();
    for i in 0..201 {
        ticket(&store, &format!("Empty root {i}"), None, Stage::Todo);
    }
    let parent = ticket(&store, "Later backlog parent", None, Stage::Backlog);
    ticket(&store, "Pending direct work", Some(&parent), Stage::Todo);
    let external = ticket(&store, "Unfinished prerequisite", None, Stage::Backlog);
    dependency(&store, &external, &parent);
    let runtime = Orchestration::new(store);
    let parents = runtime.discover_parents("SC").unwrap();
    assert_eq!(parents.len(), 202);
    assert!(!parents.iter().any(|t| t.reference == parent));
    assert!(parents.iter().any(|t| t.reference == external && !t.ready));
    assert!(
        prepare(&runtime, &parent)
            .problems
            .iter()
            .any(|problem| problem.contains(&external))
    );
}

#[test]
fn core_cycle_rejection_and_scope_use_the_same_explicit_graph() {
    let (_dir, store) = store();
    let parent = ticket(&store, "Parent", None, Stage::Todo);
    let a = ticket(&store, "First", Some(&parent), Stage::Backlog);
    let b = ticket(&store, "Second", Some(&parent), Stage::Todo);
    dependency(&store, &a, &b);
    let cycle = store.add_dependency(forge_core::ChangeDependency {
        request_key: None,
        blocker_ref: b.clone(),
        dependent_ref: a.clone(),
        expected_blocker_revision: store.get_ticket(&b).unwrap().ticket.revision,
        expected_dependent_revision: store.get_ticket(&a).unwrap().ticket.revision,
    });
    assert!(cycle.is_err());
    let preview = prepare(&Orchestration::new(store), &parent);
    assert!(preview.problems.is_empty());
    assert_eq!(preview.prerequisites.len(), 1);
    assert_eq!(preview.prerequisites[0].ticket.ticket.reference, a);
    assert_eq!(preview.prerequisites[0].dependent_refs, [b]);
}

#[test]
fn prepares_committed_start_without_touching_dirty_checkout_or_git_state() {
    let (dir, store) = store();
    let repo = dir.path().join("repo with trailing space ");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.email", "test@example.com"]);
    git(&repo, &["config", "user.name", "Test"]);
    std::fs::write(repo.join("tracked"), "committed").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-m", "baseline"]);
    let head = git(&repo, &["rev-parse", "HEAD"]);
    std::fs::write(repo.join("tracked"), "dirty").unwrap();
    std::fs::write(repo.join("untracked"), "keep").unwrap();
    let status = git(&repo, &["status", "--porcelain=v1"]);
    git(
        &repo,
        &["remote", "add", "origin", "https://invalid.example/no-network"],
    );
    let refs = git(&repo, &["show-ref"]);
    let git_state = files(&repo.join(".git"));
    let parent = ticket(&store, "Parent", None, Stage::Todo);
    ticket(&store, "Child", Some(&parent), Stage::Todo);
    let runtime = Orchestration::new(store);
    let preview = runtime
        .prepare_scope(PrepareScope {
            parent_ref: parent,
            git: Some(super::GitSelection {
                repository: repo.display().to_string(),
                starting_ref: "".into(),
                feature_branch: "feature/new".into(),
            }),
        })
        .unwrap();
    assert!(preview.problems.is_empty(), "{:?}", preview.problems);
    let start = preview.starting_point.unwrap();
    assert_eq!(start.repository, repo.canonicalize().unwrap().to_str().unwrap());
    assert_eq!(start.commit, head);
    assert_eq!(start.starting_ref, "HEAD");
    assert_eq!(git(&repo, &["status", "--porcelain=v1"]), status);
    assert_eq!(git(&repo, &["show-ref"]), refs);
    assert_eq!(std::fs::read_to_string(repo.join("tracked")).unwrap(), "dirty");
    assert_eq!(std::fs::read_to_string(repo.join("untracked")).unwrap(), "keep");
    assert_eq!(files(&repo.join(".git")), git_state);
    assert!(!repo.join(".git/FETCH_HEAD").exists());
    assert_eq!(
        git(&repo, &["worktree", "list", "--porcelain"])
            .matches("worktree ")
            .count(),
        1
    );
}

#[test]
fn validates_real_repository_refs_and_new_branch_names() {
    let (dir, store) = store();
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.email", "test@example.com"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["commit", "--allow-empty", "-m", "baseline"]);
    git(&repo, &["tag", "-a", "baseline", "-m", "tagged baseline"]);
    let parent = ticket(&store, "Parent", None, Stage::Todo);
    let child = ticket(&store, "Child", Some(&parent), Stage::Todo);
    let external = ticket(&store, "External", None, Stage::Done);
    dependency(&store, &external, &child);
    let runtime = Orchestration::new(store);
    let mut request = PrepareScope {
        parent_ref: parent,
        git: Some(super::GitSelection {
            repository: repo.display().to_string(),
            starting_ref: "HEAD".into(),
            feature_branch: "feature/new".into(),
        }),
    };
    let first = runtime.prepare_scope(request.clone()).unwrap();
    assert!(first.problems.is_empty());
    request.git.as_mut().unwrap().starting_ref = "baseline".into();
    assert_eq!(
        runtime
            .prepare_scope(request.clone())
            .unwrap()
            .starting_point
            .unwrap()
            .commit,
        first.starting_point.unwrap().commit
    );
    for reference in ["missing", "--all", "HEAD:missing"] {
        request.git.as_mut().unwrap().starting_ref = reference.into();
        let preview = runtime.prepare_scope(request.clone()).unwrap();
        assert!(preview.starting_point.is_none());
        assert!(preview.problems.iter().any(|p| p.contains("Starting ref")));
    }
    request.git.as_mut().unwrap().starting_ref = "HEAD".into();
    for branch in [
        "main",
        "main/nested",
        "forge",
        "",
        "bad name",
        "../escape",
        "-option",
        "HEAD",
        "x.lock",
        "feature//nested",
    ] {
        request.git.as_mut().unwrap().feature_branch = branch.into();
        let preview = runtime.prepare_scope(request.clone()).unwrap();
        assert!(preview.starting_point.is_none(), "{branch}");
    }
    request.git.as_mut().unwrap().feature_branch = "feature/new".into();
    request.git.as_mut().unwrap().repository = dir.path().display().to_string();
    assert!(runtime.prepare_scope(request.clone()).unwrap().starting_point.is_none());
    request.git.as_mut().unwrap().repository = dir.path().join("absent").display().to_string();
    assert!(runtime.prepare_scope(request).unwrap().starting_point.is_none());
}

fn files(path: &std::path::Path) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
    let mut result = std::collections::BTreeMap::new();
    for entry in std::fs::read_dir(path).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            result.extend(files(&path));
        } else {
            result.insert(path.clone(), std::fs::read(path).unwrap());
        }
    }
    result
}

#[test]
fn discovers_two_thousand_designated_roots_from_one_project() {
    let (dir, store) = store();
    let db = rusqlite::Connection::open(dir.path().join("forge.sqlite3")).unwrap();
    db.execute_batch("BEGIN;
        WITH RECURSIVE numbers(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM numbers WHERE n<2000)
        INSERT INTO tasks(project_id, number, title, stage, revision, created_at, updated_at)
        SELECT p.id, n, 'Eligible root', 'to-do', 'r'||n, '2026-01-01', '2026-01-01' FROM numbers, projects p;
        INSERT INTO task_labels SELECT t.project_id,t.number,l.id FROM tasks t JOIN labels l ON l.project_id=t.project_id;
        UPDATE task_sequences SET next_number=2001; COMMIT;").unwrap();
    drop(db);
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _fixture = dir;
        let _ = send.send(Orchestration::new(store).discover_parents("SC"));
    });
    let roots = receive
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("picker discovery repeatedly rescanned the project")
        .unwrap();
    assert_eq!(roots.len(), 2000);
    assert_eq!(roots.last().unwrap().reference, "SC-2000");
}
