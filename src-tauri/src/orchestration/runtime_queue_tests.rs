//! A project's queue starts its groups in order while the work group limit leaves room (ADR 0018).
use super::super::scripted_session::ScriptedWire;
use super::workflow::{Engine, commit, input, play, released, report, step};
use super::*;
use forge_core::{QueueHolder, StepRole, UpdateTicket, UpdateTicketInput};

pub(super) fn queue_fixture() -> Engine {
    let f = Engine::new(vec![step(
        "Implement",
        StepRole::Implementer,
        "Implement the ticket.",
        &[("done", None)],
    )]);
    let data_dir = f.store.data_dir().unwrap();
    std::fs::create_dir(super::super::workspace_parent(data_dir)).unwrap();
    f
}

/// A labelled top-level ticket ready to queue; its own Implement run is the group's only work.
pub(super) fn root(f: &Engine, prefix: &str, title: &str) -> String {
    let label = f
        .store
        .list_labels(prefix)
        .unwrap()
        .into_iter()
        .find(|l| l.name == "ready-for-agent")
        .unwrap();
    f.store
        .create_ticket(CreateTicket {
            request_key: format!("{prefix}-{title}"),
            project_prefix: prefix.into(),
            title: title.into(),
            stage: Some(Stage::Todo),
            description: Some(format!("{title} requirements")),
            parent_ref: None,
            label_ids: Some(vec![label.id]),
        })
        .unwrap()
        .ticket
        .reference
}

pub(super) fn request(f: &Engine, ticket: &str) -> PrepareLaunch {
    let mut request = f.request.clone();
    request.scope.parent_ref = ticket.into();
    let (prefix, _) = ticket.rsplit_once('-').unwrap();
    request.workflow_id = f.store.default_workflow(prefix).unwrap().id;
    request.scope.git.as_mut().unwrap().feature_branch = format!("feature/{ticket}");
    request
}

pub(super) fn add_request(f: &Engine, request: PrepareLaunch) -> forge_core::Result<Option<GroupSnapshot>> {
    let prepared = f.runtime.prepare_launch(request)?;
    f.runtime.queue_work_group(StartGroup {
        preparation_id: prepared.id,
    })
}

#[track_caller]
pub(super) fn add(f: &Engine, ticket: &str) -> Option<GroupSnapshot> {
    add_request(f, request(f, ticket)).unwrap()
}

pub(super) fn implementer(f: &Engine, ticket: &str) -> ScriptedWire {
    f.agents.wire(Some(&format!("{ticket}:Implement")))
}

pub(super) fn waiting(f: &Engine, prefix: &str) -> Vec<String> {
    let queue = f.runtime.work_group_queue(prefix).unwrap();
    queue.entries.into_iter().map(|e| e.group.ticket_ref).collect()
}

pub(super) fn live(f: &Engine) -> Vec<String> {
    let groups = f.runtime.live_groups().into_iter();
    groups.map(|g| g.scope.parent.ticket.reference).collect()
}

fn stage(f: &Engine, ticket: &str) -> Stage {
    f.store.get_ticket(ticket).unwrap().ticket.stage
}

#[track_caller]
pub(super) fn until(f: &Engine, what: &str, predicate: impl Fn() -> bool) {
    let hints = f.runtime.subscribe();
    let deadline = std::time::Instant::now() + HANG_GUARD;
    while !predicate() {
        assert!(std::time::Instant::now() < deadline, "never happened: {what}");
        let _ = hints.recv_timeout(Duration::from_millis(50));
    }
}

pub(super) fn entry_state(f: &Engine, ticket: &str) -> (bool, Option<String>) {
    let queue = f.runtime.work_group_queue("RT").unwrap();
    let entry = queue.entries.into_iter().find(|e| e.group.ticket_ref == ticket);
    entry.map(|e| (e.starting, e.reason)).unwrap_or_default()
}

/// The agent delivers its ticket and exits; the group ends and cleans up.
#[track_caller]
pub(super) fn deliver(agent: &ScriptedWire, file: &str) {
    deliver_from(agent, input(agent), file);
}
#[track_caller]
pub(super) fn deliver_from(agent: &ScriptedWire, input: (String, String), file: &str) {
    play(agent, input, "", Some(report("done", file)), |w| {
        commit(w, file, "done\n")
    });
    released(agent);
}

pub(super) fn stop(f: &Engine, group: &GroupSnapshot) {
    let group_id = group.id.clone();
    f.runtime.stop_group(GroupTarget { group_id }).unwrap();
}

/// Stops the group, lets its agent exit and dismisses it, which leaves its place to the queue.
#[track_caller]
pub(super) fn stop_and_dismiss(f: &Engine, group: &GroupSnapshot, agent: &ScriptedWire) {
    stop(f, group);
    agent.exit();
    until(f, "the stopped group is dismissed", || {
        let group_id = group.id.clone();
        f.runtime.dismiss_result(GroupTarget { group_id }).is_ok()
    });
}

fn block_by_new_ticket(f: &Engine, ticket: &str) -> String {
    let blocker = root(f, "RT", &format!("Blocks {ticket}"));
    super::support::block(f, &blocker, ticket);
    blocker
}

fn retitle(f: &Engine, ticket: &str, title: &str) {
    f.store
        .update_ticket(UpdateTicket {
            request_key: None,
            reference: ticket.into(),
            expected_revision: f.store.get_ticket(ticket).unwrap().ticket.revision,
            input: UpdateTicketInput {
                title: Some(title.into()),
                description: None,
                stage: None,
                parent_ref: None,
                label_ids: None,
            },
        })
        .unwrap();
}

#[test]
fn three_added_groups_run_one_after_another_in_order() {
    let f = queue_fixture();
    let refs = ["First", "Second", "Third"].map(|title| root(&f, "RT", title));
    let agents = refs.each_ref().map(|ticket| implementer(&f, ticket));

    assert!(f.runtime.work_group_queue("RT").unwrap().starts_at_once);
    let first = add(&f, &refs[0]).expect("with room, an added group starts right away");
    assert_eq!(first.scope.parent.ticket.reference, refs[0]);
    assert!(!f.runtime.work_group_queue("RT").unwrap().starts_at_once);
    assert!(add(&f, &refs[1]).is_none());
    assert!(add(&f, &refs[2]).is_none());
    assert_eq!(waiting(&f, "RT"), [refs[1].clone(), refs[2].clone()]);
    assert_eq!(live(&f), [refs[0].clone()]);
    assert_eq!(stage(&f, &refs[1]), Stage::Todo, "a queued ticket keeps its stage");

    deliver(&agents[0], "first.txt");
    until(&f, "the second group starts", || live(&f) == [refs[1].clone()]);
    assert_eq!(waiting(&f, "RT"), [refs[2].clone()]);
    until(&f, "the started ticket is staged", || {
        stage(&f, &refs[1]) == Stage::InProgress
    });
    deliver(&agents[1], "second.txt");
    until(&f, "the third group starts", || live(&f) == [refs[2].clone()]);
    assert!(waiting(&f, "RT").is_empty());
    deliver(&agents[2], "third.txt");
    until(&f, "every group ended", || live(&f).is_empty());
}

#[test]
fn raising_the_limit_starts_as_many_groups_as_fit_and_lowering_it_stops_none() {
    let f = queue_fixture();
    let refs = ["One", "Two", "Three", "Four", "Five"].map(|title| root(&f, "RT", title));
    let agents = refs.each_ref().map(|ticket| implementer(&f, ticket));
    for ticket in &refs {
        add(&f, ticket);
    }
    assert_eq!(live(&f), refs[..1]);
    assert!(f.runtime.set_work_group_limit("RT", 0).is_err());

    assert_eq!(f.runtime.set_work_group_limit("RT", 3).unwrap().limit, 3);
    until(&f, "two more groups start", || live(&f) == refs[..3]);
    assert_eq!(waiting(&f, "RT"), refs[3..]);

    f.runtime.set_work_group_limit("RT", 1).unwrap();
    // Two of the three finish: one still works, so the limit is full and nothing starts.
    deliver(&agents[0], "one.txt");
    deliver(&agents[1], "two.txt");
    until(&f, "two groups ended", || live(&f) == refs[2..3]);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(live(&f), refs[2..3]);
    assert_eq!(waiting(&f, "RT"), refs[3..]);

    deliver(&agents[2], "three.txt");
    until(&f, "the next group starts", || live(&f) == refs[3..4]);
    input(&agents[3]);
    assert_eq!(waiting(&f, "RT"), refs[4..]);
}

#[test]
fn adding_is_refused_with_the_reason_and_leaves_the_queue_as_it_was() {
    let f = queue_fixture();
    let [one, two, blocked, other] = ["One", "Two", "Blocked", "Other"].map(|t| root(&f, "RT", t));
    let agent = implementer(&f, &one);
    let blocker = block_by_new_ticket(&f, &blocked);
    add(&f, &one).unwrap();
    input(&agent);
    add(&f, &two);

    let refused = |request| add_request(&f, request).unwrap_err().message;
    assert!(refused(request(&f, &one)).contains("already owns the live work group"));
    assert_eq!(refused(request(&f, &two)), format!("{two} is already queued."));
    assert!(refused(request(&f, &blocked)).contains(&format!("{blocker} is an external prerequisite")));
    let mut same_branch = request(&f, &other);
    same_branch.scope.git.as_mut().unwrap().feature_branch = format!("feature/{two}");
    assert!(refused(same_branch).contains(&format!("{two} is queued with the branch feature/{two}")));
    let mut no_ref = request(&f, &other);
    no_ref.scope.git.as_mut().unwrap().starting_ref = "missing".into();
    assert!(refused(no_ref).contains("Starting ref must resolve"));
    assert_eq!(waiting(&f, "RT"), [two]);
}

#[test]
fn head_is_saved_as_its_branch_or_as_its_commit_when_detached() {
    let f = queue_fixture();
    let repo = f.repository();
    git(repo, &["branch", "-M", "trunk"]);
    let [one, two, three, four] = ["One", "Two", "Three", "Four"].map(|t| root(&f, "RT", t));
    let agent = implementer(&f, &one);
    add(&f, &one).unwrap();
    input(&agent);
    let saved = |ticket: &str| {
        add(&f, ticket);
        let entries = f.runtime.work_group_queue("RT").unwrap().entries;
        entries.last().unwrap().group.starting_ref.clone()
    };
    assert_eq!(saved(&two), "trunk");
    // A tag of the same name would make the short name ambiguous when the group starts.
    git(repo, &["tag", "trunk"]);
    assert_eq!(saved(&three), "refs/heads/trunk");
    git(repo, &["checkout", "-q", "--detach"]);
    assert_eq!(saved(&four), git(repo, &["rev-parse", "HEAD"]));
}

#[test]
fn a_ref_relative_to_head_is_saved_as_its_commit_and_other_refs_as_typed() {
    let f = queue_fixture();
    let repo = f.repository();
    git(repo, &["branch", "-M", "trunk"]);
    git(repo, &["commit", "--allow-empty", "-qm", "second"]);
    git(repo, &["branch", "HEADER"]);
    let [tip, parent] = ["trunk", "trunk~1"].map(|r| git(repo, &["rev-parse", r]));
    git(repo, &["checkout", "-qb", "elsewhere"]);
    git(repo, &["checkout", "-q", "trunk"]);
    f.runtime.set_work_group_queue_held("RT", true).unwrap();

    for (typed, expected) in [
        ("HEAD~1", parent.as_str()),
        ("HEAD^", &parent),
        ("HEAD@{0}", &tip),
        ("@~1", &parent),
        ("@^", &parent),
        ("@{-1}", &tip),
        ("trunk~1", "trunk~1"),
        ("HEADER", "HEADER"),
    ] {
        let mut request = request(&f, &root(&f, "RT", typed));
        request.scope.git.as_mut().unwrap().starting_ref = typed.into();
        add_request(&f, request).unwrap();
        let entries = f.runtime.work_group_queue("RT").unwrap().entries;
        assert_eq!(entries.last().unwrap().group.starting_ref, expected, "{typed}");
    }
}

#[test]
fn a_queued_group_starts_from_its_ticket_subtickets_and_starting_ref_as_they_are_then() {
    let f = queue_fixture();
    let (one, two) = (root(&f, "RT", "One"), root(&f, "RT", "Two"));
    let first_agent = implementer(&f, &one);
    add(&f, &one).unwrap();
    // Its start has settled, so the changes below reach only the queued group.
    let first_input = input(&first_agent);
    add(&f, &two);

    retitle(&f, &two, "Two, revised");
    let child = f
        .store
        .create_ticket(CreateTicket {
            request_key: "late child".into(),
            project_prefix: "RT".into(),
            title: "Late child".into(),
            stage: Some(Stage::Todo),
            description: None,
            parent_ref: Some(two.clone()),
            label_ids: None,
        })
        .unwrap()
        .ticket
        .reference;
    super::workflow::set_ticket_workflow(
        &f.store,
        vec![step("Build", StepRole::Implementer, "Build it.", &[("done", None)])],
    );
    let repo = f.repository();
    git(repo, &["commit", "--allow-empty", "-qm", "moved on"]);
    let moved = git(repo, &["rev-parse", "HEAD"]);
    git(repo, &["checkout", "-qb", "elsewhere"]);
    git(repo, &["commit", "--allow-empty", "-qm", "elsewhere"]);

    let agent = f.agents.wire(Some(&format!("{child}:Build")));
    deliver_from(&first_agent, first_input, "one.txt");
    until(&f, "the second group starts", || live(&f) == [two.clone()]);
    input(&agent);
    let started = f.runtime.live_groups().remove(0);
    assert_eq!(started.scope.parent.ticket.title, "Two, revised");
    assert_eq!(started.scope.included[0].ticket.reference, child);
    assert_eq!(started.scope.starting_point.unwrap().commit, moved);
}

#[test]
fn an_entry_being_checked_shows_starting_and_one_that_fails_keeps_its_place_while_the_next_starts() {
    let f = queue_fixture();
    let [one, two, three] = ["One", "Two", "Three"].map(|t| root(&f, "RT", t));
    let (first_agent, third_agent) = (implementer(&f, &one), implementer(&f, &three));
    let first = add(&f, &one).unwrap();
    input(&first_agent);
    add(&f, &two);
    add(&f, &three);
    let blocker = block_by_new_ticket(&f, &two);

    let checks = f.agents.checks.lock().unwrap();
    stop_and_dismiss(&f, &first, &first_agent);
    until(&f, "the third entry is being checked", || entry_state(&f, &three).0);
    let (starting, reason) = entry_state(&f, &two);
    assert!(!starting);
    assert!(
        reason
            .unwrap()
            .contains(&format!("{blocker} is an external prerequisite"))
    );
    assert_eq!(waiting(&f, "RT"), [two.clone(), three.clone()]);
    drop(checks);

    until(&f, "the third group starts", || live(&f) == [three.clone()]);
    input(&third_agent);
    assert_eq!(waiting(&f, "RT"), [two.as_str()]);
    assert!(entry_state(&f, &two).1.is_some());
}

fn edit(f: &Engine, ticket: &str, branch: &str) -> forge_core::Result<()> {
    let mut request = request(f, ticket);
    request.scope.git.as_mut().unwrap().feature_branch = branch.into();
    let confirmation = f.runtime.begin_confirmation();
    let repository = request.scope.git.as_ref().unwrap().repository.clone();
    f.runtime
        .open_confirmation(confirmation.clone(), ticket.into(), repository)?;
    let prepared = f.runtime.prepare_confirmation(
        request.scope,
        request.workflow_id,
        request.workspace_parent,
        confirmation,
    )?;
    f.runtime.edit_queued_work_group(StartGroup {
        preparation_id: prepared.id,
    })
}

#[test]
fn the_order_the_operator_sets_decides_what_starts_next() {
    let f = queue_fixture();
    let [one, two, three, four] = ["One", "Two", "Three", "Four"].map(|t| root(&f, "RT", t));
    let (first_agent, third_agent) = (implementer(&f, &one), implementer(&f, &three));
    add(&f, &one).unwrap();
    let first_input = input(&first_agent);
    for ticket in [&two, &three, &four] {
        add(&f, ticket);
    }
    let moved = f.runtime.move_queued_work_group("RT", &three, Some(&two)).unwrap();
    assert_eq!(moved.entries[0].group.ticket_ref, three);
    let removed = f.runtime.remove_queued_work_group("RT", &two).unwrap();
    assert_eq!(removed.entries.len(), 2);
    assert_eq!(waiting(&f, "RT"), [three.clone(), four.clone()]);

    deliver_from(&first_agent, first_input, "one.txt");
    until(&f, "the moved group starts", || live(&f) == [three.clone()]);
    input(&third_agent);
    assert_eq!(waiting(&f, "RT"), [four]);
}

#[test]
fn an_edited_entry_keeps_its_place_and_starts_on_its_new_branch() {
    let f = queue_fixture();
    let [one, two, three] = ["One", "Two", "Three"].map(|t| root(&f, "RT", t));
    let (first_agent, second_agent) = (implementer(&f, &one), implementer(&f, &two));
    add(&f, &one).unwrap();
    let first_input = input(&first_agent);
    add(&f, &two);
    add(&f, &three);

    let taken = edit(&f, &two, &format!("feature/{three}")).unwrap_err();
    assert!(taken.message.contains(&format!("{three} is queued with the branch")));
    // The same checks as adding.
    let live_branch = edit(&f, &two, &format!("feature/{one}")).unwrap_err();
    assert!(
        live_branch.message.contains("already exists"),
        "{}",
        live_branch.message
    );
    edit(&f, &two, "feature/renamed").unwrap();
    assert_eq!(waiting(&f, "RT"), [two.clone(), three]);

    deliver_from(&first_agent, first_input, "one.txt");
    until(&f, "the edited group starts", || live(&f) == [two.clone()]);
    input(&second_agent);
    let git = f.runtime.live_groups().remove(0).feature.unwrap();
    assert!(git.reference.ends_with("feature/renamed"), "{}", git.reference);
}

#[test]
fn editing_an_entry_that_cannot_start_clears_its_reason_and_tries_it_again() {
    let f = queue_fixture();
    let one = root(&f, "RT", "One");
    let agent = implementer(&f, &one);
    f.runtime.begin_shutdown();
    f.store
        .queue_work_group(forge_core::QueueWorkGroup {
            ticket_ref: one.clone(),
            starting_ref: "missing".into(),
            feature_branch: "feature/one".into(),
            workflow_id: f.store.default_workflow("RT").unwrap().id,
        })
        .unwrap();
    f.runtime.cancel_shutdown();
    until(&f, "the entry cannot start", || entry_state(&f, &one).1.is_some());
    edit(&f, &one, "feature/one").unwrap();
    until(&f, "the edited group starts", || live(&f) == [one.clone()]);
    input(&agent);
}

#[test]
fn an_entry_being_checked_or_just_started_refuses_every_change() {
    let f = queue_fixture();
    let [one, two, three] = ["One", "Two", "Three"].map(|t| root(&f, "RT", t));
    let (first_agent, second_agent) = (implementer(&f, &one), implementer(&f, &two));
    let first = add(&f, &one).unwrap();
    input(&first_agent);
    add(&f, &two);
    add(&f, &three);
    let prepared = f.runtime.prepare_launch(request(&f, &two)).unwrap();
    let refuses = |what: &str| {
        let refusals = [
            f.runtime.move_queued_work_group("RT", &two, None).err(),
            f.runtime.remove_queued_work_group("RT", &two).err(),
            f.runtime
                .edit_queued_work_group(StartGroup {
                    preparation_id: prepared.id.clone(),
                })
                .err(),
        ];
        for refusal in refusals {
            let message = refusal.expect(what).message;
            assert_eq!(
                message,
                format!("{two} has just started, so it can no longer be changed.")
            );
        }
    };

    let checks = f.agents.checks.lock().unwrap();
    stop_and_dismiss(&f, &first, &first_agent);
    until(&f, "the second entry is being checked", || entry_state(&f, &two).0);
    refuses("being checked");
    assert_eq!(waiting(&f, "RT"), [two.clone(), three.clone()]);
    drop(checks);
    until(&f, "the second group starts", || live(&f) == [two.clone()]);
    refuses("started");
    input(&second_agent);
    let behind = f
        .runtime
        .move_queued_work_group("RT", &three, Some(&two))
        .err()
        .unwrap();
    assert!(behind.message.contains(&format!("{three} was not moved")));
    assert_eq!(waiting(&f, "RT"), [three]);
}

#[test]
fn an_installation_being_saved_delays_a_start_without_a_reason() {
    let f = queue_fixture();
    let one = root(&f, "RT", "One");
    let agent = implementer(&f, &one);
    f.runtime.begin_shutdown();
    f.store
        .queue_work_group(forge_core::QueueWorkGroup {
            ticket_ref: one.clone(),
            starting_ref: "HEAD".into(),
            feature_branch: "feature/one".into(),
            workflow_id: f.store.default_workflow("RT").unwrap().id,
        })
        .unwrap();
    f.runtime.live.lock().unwrap().shutting_down = false;

    let saving = f.agents.saving.lock().unwrap();
    let runtime = f.runtime.clone();
    // Refused only while another preparation, such as the read below, is running.
    let save = std::thread::spawn(move || {
        while let Err(e) = runtime.select_native_runtime(None) {
            if !e.message.contains("Wait for native discovery") {
                break;
            }
        }
    });
    until(&f, "the installation is being saved", || {
        let settings = f.runtime.native_runtime_settings();
        settings.is_err_and(|e| e.message.contains("being saved"))
    });
    // Keeping Forge open lets the queue start again.
    f.runtime.cancel_shutdown();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(waiting(&f, "RT"), [one.as_str()]);
    assert_eq!(entry_state(&f, &one).1, None);
    drop(saving);
    save.join().unwrap();
    until(&f, "the delayed group starts", || live(&f) == [one.clone()]);
    input(&agent);
}

#[test]
fn settings_saved_during_the_checks_are_no_reason_and_the_entry_starts_with_them() {
    let f = queue_fixture();
    let (one, two) = (root(&f, "RT", "One"), root(&f, "RT", "Two"));
    let first_agent = implementer(&f, &one);
    let first = add(&f, &one).unwrap();
    input(&first_agent);
    add(&f, &two);

    let agent = f.agents.wire(Some(&format!("{two}:Build")));
    let checks = f.agents.checks.lock().unwrap();
    stop_and_dismiss(&f, &first, &first_agent);
    until(&f, "the entry is being checked", || entry_state(&f, &two).0);
    super::workflow::set_ticket_workflow(
        &f.store,
        vec![step("Build", StepRole::Implementer, "Build it.", &[("done", None)])],
    );
    drop(checks);
    until(&f, "the group starts", || {
        assert_eq!(entry_state(&f, &two).1, None);
        live(&f) == [two.clone()]
    });
    input(&agent);
}

#[test]
fn two_projects_queues_do_not_hold_each_other_up() {
    let f = queue_fixture();
    f.store
        .create_project(CreateProject {
            request_key: "other project".into(),
            prefix: "OT".into(),
            name: "Other".into(),
        })
        .unwrap();
    f.store
        .set_project_repository(forge_core::SetProjectRepository {
            prefix: "OT".into(),
            expected_revision: f.store.get_project("OT").unwrap().revision,
            request_key: "other repository".into(),
            repository: Some(f.repository().display().to_string()),
        })
        .unwrap();
    f.store
        .create_label(forge_core::CreateLabel {
            request_key: "other label".into(),
            project_prefix: "OT".into(),
            input: forge_core::LabelInput {
                name: "ready-for-agent".into(),
            },
        })
        .unwrap();
    let settings = f.store.project_execution_settings("OT").unwrap();
    f.store
        .update_project_execution_settings(forge_core::UpdateProjectExecutionSettings {
            project_prefix: "OT".into(),
            workflow_id: f.store.default_workflow("OT").unwrap().id,
            request_key: "other workflow".into(),
            expected_revision: settings.revision,
            workflow: f.store.project_execution_settings("RT").unwrap().workflow,
        })
        .unwrap();
    let (one, two) = (root(&f, "RT", "One"), root(&f, "RT", "Two"));
    let (first, second) = (root(&f, "OT", "First"), root(&f, "OT", "Second"));
    let agents = [&one, &first, &second].map(|ticket| implementer(&f, ticket));

    add(&f, &one).unwrap();
    add(&f, &two);
    add(&f, &first).expect("the other project's group does not count here");
    add(&f, &second);
    input(&agents[0]);
    deliver(&agents[1], "first.txt");
    until(&f, "the other project moves on", || {
        live(&f) == [one.clone(), second.clone()]
    });
    input(&agents[2]);
    assert_eq!(waiting(&f, "RT"), [two]);
    assert!(waiting(&f, "OT").is_empty());
}

#[test]
fn nothing_starts_while_quitting_and_live_groups_do_not_return_to_the_queue() {
    let f = queue_fixture();
    let [one, two, three] = ["One", "Two", "Three"].map(|t| root(&f, "RT", t));
    let first_agent = implementer(&f, &one);
    let first = add(&f, &one).unwrap();
    input(&first_agent);
    add(&f, &two);
    add(&f, &three);

    // Quitting during the checks abandons that start.
    let checks = f.agents.checks.lock().unwrap();
    stop_and_dismiss(&f, &first, &first_agent);
    until(&f, "the second entry is being checked", || entry_state(&f, &two).0);
    f.runtime.begin_shutdown();
    assert!(!f.runtime.can_quit(), "running checks finish before Forge quits");
    drop(checks);
    until(&f, "Forge can quit", || f.runtime.can_quit());
    assert!(live(&f).is_empty());
    assert_eq!(entry_state(&f, &two), (false, None));
    let saved: Vec<_> = f.store.work_group_queue("RT").unwrap().entries.into_iter().collect();
    assert_eq!(saved.iter().map(|e| &e.ticket_ref).collect::<Vec<_>>(), [&two, &three]);
}

#[test]
fn quitting_pauses_the_live_group_and_nothing_starts_even_if_forge_stays_open() {
    let f = queue_fixture();
    let (one, two) = (root(&f, "RT", "One"), root(&f, "RT", "Two"));
    let agent = implementer(&f, &one);
    add(&f, &one).unwrap();
    input(&agent);
    add(&f, &two);
    f.runtime.begin_shutdown();
    agent.exit();
    until(&f, "Forge can quit", || f.runtime.can_quit());
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(waiting(&f, "RT"), [two.as_str()]);
    f.runtime.cancel_shutdown();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(waiting(&f, "RT"), [two]);
    assert_eq!(live(&f), [one]);
    assert_eq!(f.runtime.live_groups()[0].status, GroupStatus::Paused);
}

#[test]
fn continuing_retained_work_skips_the_queue_and_limit_and_counts_towards_it() {
    let f = queue_fixture();
    let [one, two, three] = ["One", "Two", "Three"].map(|t| root(&f, "RT", t));
    let (first_agent, second_agent) = (implementer(&f, &one), implementer(&f, &two));
    let first = add(&f, &one).unwrap();
    input(&first_agent);
    add(&f, &two);
    add(&f, &three);
    stop(&f, &first);
    first_agent.exit();
    until(&f, "the first group ends", || live(&f).is_empty());
    f.runtime.set_work_group_limit("RT", 2).unwrap();
    until(&f, "the second group starts", || live(&f) == [two.clone()]);
    input(&second_agent);
    f.runtime.set_work_group_limit("RT", 1).unwrap();

    // The limit is full, yet retained work continues at once.
    let target = GroupTarget {
        group_id: first.id.clone(),
    };
    let continued_agent = implementer(&f, &one);
    let plan = f.runtime.inspect_retained_work(target.clone()).unwrap();
    f.runtime.continue_retained_work(target, plan).unwrap();
    input(&continued_agent);
    let running = f.runtime.live_groups();
    assert_eq!(running.len(), 2);

    // It counts: with the second group gone the limit is still full.
    let second = running.iter().find(|g| g.scope.parent.ticket.reference == two).unwrap();
    stop_and_dismiss(&f, second, &second_agent);
    until(&f, "the second group ends", || live(&f) == [one.clone()]);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(waiting(&f, "RT"), [three]);
}

#[test]
fn a_queued_ticket_refuses_retained_work_and_another_entry() {
    let f = queue_fixture();
    let (one, two) = (root(&f, "RT", "One"), root(&f, "RT", "Two"));
    let (first_agent, second_agent) = (implementer(&f, &one), implementer(&f, &two));
    let first = add(&f, &one).unwrap();
    input(&first_agent);
    stop(&f, &first);
    first_agent.exit();
    until(&f, "the first group ends", || live(&f).is_empty());
    let target = GroupTarget { group_id: first.id };
    let plan = f.runtime.inspect_retained_work(target.clone()).unwrap();
    assert!(plan.problems.is_empty(), "{plan:?}");

    f.runtime.set_work_group_limit("RT", 2).unwrap();
    add(&f, &two).unwrap();
    input(&second_agent);
    f.runtime.set_work_group_limit("RT", 1).unwrap();
    f.store
        .queue_work_group(forge_core::QueueWorkGroup {
            ticket_ref: one.clone(),
            starting_ref: "HEAD".into(),
            feature_branch: "feature/again".into(),
            workflow_id: f.store.default_workflow("RT").unwrap().id,
        })
        .unwrap();
    let inspected = f.runtime.inspect_retained_work(target.clone()).unwrap();
    assert!(
        inspected.problems[0].contains(&format!("{one} is queued")),
        "{inspected:?}"
    );
    assert!(f.runtime.continue_retained_work(target, plan).is_err());

    let three = root(&f, "RT", "Three");
    assert!(add(&f, &three).is_none());
    let refused = add_request(&f, request(&f, &three)).unwrap_err();
    assert!(
        refused.message.contains(&format!("{three} is already queued")),
        "{}",
        refused.message
    );
    assert_eq!(waiting(&f, "RT"), [one, three]);
}

#[test]
fn adding_one_preparation_twice_at_once_starts_one_group() {
    let f = queue_fixture();
    let one = root(&f, "RT", "One");
    let agent = implementer(&f, &one);
    let prepared = f.runtime.prepare_launch(request(&f, &one)).unwrap();
    let gate = Arc::new(std::sync::Barrier::new(2));
    let added = [(); 2]
        .map(|()| {
            let (runtime, gate, preparation_id) = (f.runtime.clone(), gate.clone(), prepared.id.clone());
            std::thread::spawn(move || {
                gate.wait();
                runtime.queue_work_group(StartGroup { preparation_id })
            })
        })
        .map(|worker| worker.join().unwrap());
    assert_eq!(added.iter().filter(|a| matches!(a, Ok(Some(_)))).count(), 1);
    assert_eq!(added.iter().filter(|a| a.is_err()).count(), 1);
    input(&agent);
    assert_eq!(live(&f), [one]);
    assert!(waiting(&f, "RT").is_empty());
}

fn held_by(f: &Engine) -> Option<QueueHolder> {
    f.runtime.work_group_queue("RT").unwrap().held_by
}

#[test]
fn a_held_queue_starts_nothing_with_room_and_resuming_starts_what_now_fits() {
    let f = queue_fixture();
    let refs = ["One", "Two", "Three"].map(|title| root(&f, "RT", title));
    let agents = refs.each_ref().map(|ticket| implementer(&f, ticket));

    let held = f.runtime.set_work_group_queue_held("RT", true).unwrap();
    assert_eq!(held.held_by, Some(QueueHolder::Operator));
    assert!(!held.starts_at_once);
    for ticket in &refs {
        assert!(add(&f, ticket).is_none());
    }
    f.runtime.set_work_group_limit("RT", 2).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(live(&f).is_empty());
    assert_eq!(waiting(&f, "RT"), refs);

    let resumed = f.runtime.set_work_group_queue_held("RT", false).unwrap();
    assert_eq!(resumed.held_by, None);
    until(&f, "two groups start", || live(&f) == refs[..2]);
    input(&agents[0]);
    input(&agents[1]);
    assert_eq!(waiting(&f, "RT"), refs[2..]);
}

#[test]
fn holding_during_the_checks_abandons_that_start_and_keeps_the_entry_in_place() {
    let f = queue_fixture();
    let [one, two, three] = ["One", "Two", "Three"].map(|t| root(&f, "RT", t));
    let (first_agent, second_agent) = (implementer(&f, &one), implementer(&f, &two));
    let first = add(&f, &one).unwrap();
    input(&first_agent);
    add(&f, &two);
    add(&f, &three);

    let checks = f.agents.checks.lock().unwrap();
    stop_and_dismiss(&f, &first, &first_agent);
    until(&f, "the second entry is being checked", || entry_state(&f, &two).0);
    f.runtime.set_work_group_queue_held("RT", true).unwrap();
    assert_eq!(entry_state(&f, &two), (false, None));
    let refused = f.runtime.remove_queued_work_group("RT", &two).err().unwrap();
    assert!(refused.message.contains("still running"), "{}", refused.message);
    drop(checks);
    std::thread::sleep(Duration::from_millis(800));
    assert!(live(&f).is_empty());
    assert_eq!(entry_state(&f, &two), (false, None));
    assert_eq!(waiting(&f, "RT"), [two.clone(), three]);

    f.runtime.set_work_group_queue_held("RT", false).unwrap();
    until(&f, "the entry starts", || live(&f) == [two.clone()]);
    input(&second_agent);
}

#[test]
fn archiving_during_the_checks_abandons_that_start_without_a_reason() {
    let f = queue_fixture();
    let (one, two) = (root(&f, "RT", "One"), root(&f, "RT", "Two"));
    let first_agent = implementer(&f, &one);
    let first = add(&f, &one).unwrap();
    input(&first_agent);
    add(&f, &two);

    let checks = f.agents.checks.lock().unwrap();
    stop_and_dismiss(&f, &first, &first_agent);
    until(&f, "the entry is being checked", || entry_state(&f, &two).0);
    f.store
        .archive_project(forge_core::ArchiveProject {
            request_key: "archive".into(),
            prefix: "RT".into(),
            expected_revision: f.store.get_project("RT").unwrap().revision,
        })
        .unwrap();
    drop(checks);
    std::thread::sleep(Duration::from_millis(800));
    assert!(live(&f).is_empty());
    assert_eq!(waiting(&f, "RT"), [two.as_str()]);
    assert_eq!(entry_state(&f, &two), (false, None));
}

#[test]
fn a_queue_held_on_opening_starts_nothing_until_resumed() {
    let f = queue_fixture();
    let (one, two) = (root(&f, "RT", "One"), root(&f, "RT", "Two"));
    let agent = implementer(&f, &one);
    f.store
        .queue_work_group(forge_core::QueueWorkGroup {
            ticket_ref: one.clone(),
            starting_ref: "HEAD".into(),
            feature_branch: "feature/one".into(),
            workflow_id: f.store.default_workflow("RT").unwrap().id,
        })
        .unwrap();
    f.store.hold_queues_on_opening().unwrap();
    assert_eq!(held_by(&f), Some(QueueHolder::Forge));
    assert!(add(&f, &two).is_none());
    std::thread::sleep(Duration::from_millis(800));
    assert!(live(&f).is_empty());

    f.runtime.set_work_group_queue_held("RT", false).unwrap();
    until(&f, "the first entry starts", || live(&f) == [one.clone()]);
    input(&agent);
    assert_eq!(waiting(&f, "RT"), [two]);
}

#[test]
fn retained_work_continues_at_once_while_the_queue_is_held() {
    let f = queue_fixture();
    let one = root(&f, "RT", "One");
    let first_agent = implementer(&f, &one);
    let first = add(&f, &one).unwrap();
    input(&first_agent);
    f.runtime.set_work_group_queue_held("RT", true).unwrap();
    assert_eq!(live(&f), [one.as_str()], "live groups carry on");
    stop(&f, &first);
    first_agent.exit();
    until(&f, "the group ends", || live(&f).is_empty());

    let target = GroupTarget { group_id: first.id };
    let agent = implementer(&f, &one);
    let plan = f.runtime.inspect_retained_work(target.clone()).unwrap();
    f.runtime.continue_retained_work(target, plan).unwrap();
    input(&agent);
    assert_eq!(live(&f), [one]);
    assert_eq!(held_by(&f), Some(QueueHolder::Operator));
}

/// Saves an entry behind the runtime's back, as if queued before something it needs broke.
pub(super) fn save_entry(f: &Engine, ticket: &str, starting_ref: &str) {
    f.store
        .queue_work_group(forge_core::QueueWorkGroup {
            ticket_ref: ticket.into(),
            starting_ref: starting_ref.into(),
            feature_branch: format!("feature/{ticket}"),
            workflow_id: f.store.default_workflow("RT").unwrap().id,
        })
        .unwrap();
}

fn blocked(f: &Engine) -> u32 {
    f.runtime.queue_attention().get("RT").copied().unwrap_or(0)
}

pub(super) fn set_stage(f: &Engine, ticket: &str, stage: Stage) {
    f.store
        .update_ticket(UpdateTicket {
            request_key: None,
            reference: ticket.into(),
            expected_revision: f.store.get_ticket(ticket).unwrap().ticket.revision,
            input: UpdateTicketInput {
                title: None,
                description: None,
                stage: Some(stage),
                parent_ref: None,
                label_ids: None,
            },
        })
        .unwrap();
}

#[test]
fn an_entry_that_cannot_start_needs_attention_until_its_ticket_changes() {
    let f = queue_fixture();
    let one = root(&f, "RT", "One");
    let agent = implementer(&f, &one);
    let blocker = block_by_new_ticket(&f, &one);
    save_entry(&f, &one, "HEAD");
    assert_eq!(blocked(&f), 0);
    f.runtime.advance_queues();
    until(&f, "the entry cannot start", || entry_state(&f, &one).1.is_some());
    assert_eq!(blocked(&f), 1);

    set_stage(&f, &blocker, Stage::Done);
    f.runtime.advance_queues();
    until(&f, "the entry starts", || live(&f) == [one.clone()]);
    input(&agent);
    assert_eq!(blocked(&f), 0);
}

#[test]
fn a_changed_requirement_leaves_live_groups_alone_and_holds_up_the_queued_groups_without_its_label() {
    use super::super::tests::{require_label, set_labels};
    for remedy in ["label", "requirement"] {
        let f = queue_fixture();
        let [one, two, three] = ["One", "Two", "Three"].map(|t| root(&f, "RT", t));
        let agents = [&one, &two, &three].map(|ticket| implementer(&f, ticket));
        let approved = f.store.create_label(forge_core::CreateLabel {
            request_key: "approved".into(),
            project_prefix: "RT".into(),
            input: forge_core::LabelInput {
                name: "Approved".into(),
            },
        });
        let approved = approved.unwrap().label.id;
        add(&f, &one).unwrap();
        for ticket in [&two, &three] {
            assert!(add(&f, ticket).is_none());
        }
        set_labels(&f.store, &three, vec![approved.clone()]);

        require_label(&f.store, "RT", Some(&approved));
        f.runtime.advance_queues();
        assert_eq!(live(&f), [&*one]);
        assert_eq!(waiting(&f, "RT"), [two.clone(), three.clone()]);

        deliver(&agents[0], "one.txt");
        until(&f, "the group with the label starts", || live(&f) == [three.clone()]);
        assert_eq!(stage(&f, &one), Stage::Done);
        assert_eq!(waiting(&f, "RT"), [&*two]);
        let needs = format!("{two} needs the label Approved before its work group can be queued.");
        assert_eq!(entry_state(&f, &two), (false, Some(needs)));
        assert_eq!(blocked(&f), 1);

        match remedy {
            "label" => set_labels(&f.store, &two, vec![approved]),
            _ => require_label(&f.store, "RT", None),
        }
        f.runtime.advance_queues();
        until(&f, remedy, || entry_state(&f, &two).1.is_none());
        deliver(&agents[2], "three.txt");
        until(&f, "the held up group starts", || live(&f) == [two.clone()]);
        input(&agents[1]);
    }
}

#[test]
fn a_group_that_starts_as_it_is_added_never_needs_attention_as_a_queued_one() {
    // The queue thread checks the entry the add starts itself. Which wake-up hits that gap varies, so try several.
    for wake_after in 4..=10 {
        let f = queue_fixture();
        let one = root(&f, "RT", "One");
        let agent = implementer(&f, &one);
        let prepared = f.runtime.prepare_launch(request(&f, &one)).unwrap();
        std::thread::scope(|threads| {
            threads.spawn(|| {
                std::thread::sleep(Duration::from_millis(wake_after));
                f.runtime.advance_queues();
            });
            f.runtime
                .queue_work_group(StartGroup {
                    preparation_id: prepared.id,
                })
                .unwrap();
        });
        until(&f, "the group starts", || live(&f) == [one.clone()]);
        input(&agent);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(blocked(&f), 0, "woken after {wake_after} ms");
    }
}

#[test]
fn a_change_elsewhere_does_not_try_an_entry_again_but_retry_does() {
    let f = queue_fixture();
    let (one, other) = (root(&f, "RT", "One"), root(&f, "RT", "Other"));
    let agent = implementer(&f, &one);
    save_entry(&f, &one, "later");
    f.runtime.advance_queues();
    until(&f, "the entry cannot start", || entry_state(&f, &one).1.is_some());

    // Fixing Git is nothing Forge watches.
    git(f.repository(), &["branch", "later"]);
    retitle(&f, &other, "Other, revised");
    f.runtime.advance_queues();
    std::thread::sleep(Duration::from_millis(500));
    assert!(entry_state(&f, &one).1.is_some());
    assert!(live(&f).is_empty());

    f.runtime.retry_queued_work_group("RT", &one).unwrap();
    until(&f, "the entry starts", || live(&f) == [one.clone()]);
    input(&agent);
}

#[test]
fn an_entry_is_tried_again_when_the_settings_or_the_queue_change_or_room_opens() {
    for event in ["settings", "queue", "room"] {
        let f = queue_fixture();
        let [one, two, three] = ["One", "Two", "Three"].map(|t| root(&f, "RT", t));
        let label = if event == "settings" { "Build" } else { "Implement" };
        let agent = f.agents.wire(Some(&format!("{two}:{label}")));
        let first_agent = implementer(&f, &one);
        f.runtime.set_work_group_limit("RT", 2).unwrap();
        let first = add(&f, &one).unwrap();
        input(&first_agent);
        save_entry(&f, &two, "later");
        f.runtime.advance_queues();
        until(&f, "the entry cannot start", || entry_state(&f, &two).1.is_some());
        git(f.repository(), &["branch", "later"]);
        match event {
            "settings" => {
                super::workflow::set_ticket_workflow(
                    &f.store,
                    vec![step("Build", StepRole::Implementer, "Build it.", &[("done", None)])],
                );
                f.runtime.advance_queues();
            }
            "queue" => {
                save_entry(&f, &three, "missing");
                f.runtime.move_queued_work_group("RT", &three, Some(&two)).unwrap();
            }
            _ => {
                stop_and_dismiss(&f, &first, &first_agent);
            }
        }
        until(&f, event, || live(&f).contains(&two));
        input(&agent);
    }
}

#[test]
fn retrying_without_room_or_while_held_checks_the_entry_and_only_clears_its_reason() {
    for held in [false, true] {
        let f = queue_fixture();
        let (one, two) = (root(&f, "RT", "One"), root(&f, "RT", "Two"));
        let (first_agent, second_agent) = (implementer(&f, &one), implementer(&f, &two));
        f.runtime.set_work_group_limit("RT", 2).unwrap();
        let first = add(&f, &one).unwrap();
        input(&first_agent);
        save_entry(&f, &two, "later");
        f.runtime.advance_queues();
        until(&f, "the entry cannot start", || entry_state(&f, &two).1.is_some());
        if held {
            f.runtime.set_work_group_queue_held("RT", true).unwrap();
        } else {
            f.runtime.set_work_group_limit("RT", 1).unwrap();
        }

        git(f.repository(), &["branch", "later"]);
        let checks = f.agents.checks.lock().unwrap();
        let checking = f.runtime.retry_queued_work_group("RT", &two).unwrap();
        let entry = &checking.entries[0];
        assert!(entry.checking && !entry.starting && entry.reason.is_some());
        assert_eq!(blocked(&f), 1, "it counts until the checks pass");
        // Order says nothing about the checks, so the entry can still move.
        f.runtime.move_queued_work_group("RT", &two, None).unwrap();
        drop(checks);
        until(&f, "the reason clears", || entry_state(&f, &two) == (false, None));
        assert_eq!(blocked(&f), 0);
        assert_eq!(live(&f), [one.as_str()]);
        assert_eq!(waiting(&f, "RT"), [two.as_str()]);

        f.runtime.set_work_group_queue_held("RT", false).unwrap();
        stop_and_dismiss(&f, &first, &first_agent);
        until(&f, "it starts with room", || live(&f).contains(&two));
        input(&second_agent);
    }
}

/// Locks the branch once the next start's checks have passed, so creating it fails without an effect.
pub(super) fn reject_next_start(f: &Engine, branch: &str) -> std::path::PathBuf {
    let lock = f.repository().join(format!(".git/refs/heads/{branch}.lock"));
    let locked = lock.clone();
    f.runtime.live.lock().unwrap().before_feature_creation = Some(Arc::new(move || {
        std::fs::create_dir_all(locked.parent().unwrap()).unwrap();
        std::fs::write(&locked, "operator lock").unwrap();
    }));
    lock
}

#[test]
fn an_entry_and_the_group_it_starts_name_the_projects_default_workflow() {
    let f = queue_fixture();
    let (one, two) = (root(&f, "RT", "One"), root(&f, "RT", "Two"));
    let agent = implementer(&f, &one);
    let workflow = f.store.default_workflow("RT").unwrap();
    let group = add(&f, &one).unwrap();
    input(&agent);
    assert_eq!(
        (group.workflow_id, group.workflow_name),
        (workflow.id.clone(), "Standard".into())
    );
    assert!(add(&f, &two).is_none());
    let entry = f.runtime.work_group_queue("RT").unwrap().entries.remove(0).group;
    assert_eq!((entry.ticket_ref, entry.workflow_id), (two, workflow.id));
}

#[test]
fn a_start_rejected_before_any_effect_returns_to_its_place_with_the_reason_and_leaves_no_result() {
    let f = queue_fixture();
    let [one, two, three, four] = ["One", "Two", "Three", "Four"].map(|t| root(&f, "RT", t));
    let agents = [&one, &two, &three].map(|ticket| implementer(&f, ticket));
    let first = add(&f, &one).unwrap();
    input(&agents[0]);
    for ticket in [&two, &three, &four] {
        add(&f, ticket);
    }
    let lock = reject_next_start(&f, &format!("feature/{two}"));
    stop_and_dismiss(&f, &first, &agents[0]);
    until(&f, "the next group starts instead", || live(&f) == [three.clone()]);
    input(&agents[2]);
    assert_eq!(waiting(&f, "RT"), [two.clone(), four]);
    let returned = f.runtime.work_group_queue("RT").unwrap().entries.remove(0).group;
    assert_eq!(returned.workflow_id, f.store.default_workflow("RT").unwrap().id);
    let (starting, reason) = entry_state(&f, &two);
    assert!(!starting);
    assert!(reason.unwrap().contains(lock.to_str().unwrap()));
    assert_eq!(blocked(&f), 1);
    let left = f
        .runtime
        .current_groups()
        .into_iter()
        .chain(f.runtime.retained_results());
    assert!(left.into_iter().all(|g| g.scope.parent.ticket.reference != two));
    assert_eq!(stage(&f, &two), Stage::Todo);

    std::fs::remove_file(lock).unwrap();
    f.runtime.set_work_group_limit("RT", 2).unwrap();
    until(&f, "the returned group starts", || live(&f).contains(&two));
    input(&agents[1]);
}

#[test]
fn entries_whose_starts_keep_being_rejected_do_not_retry_each_other() {
    use std::os::unix::fs::PermissionsExt;
    let f = queue_fixture();
    let refs = ["One", "Two"].map(|t| root(&f, "RT", t));
    // The checks do not see that no worktree can be created here.
    let worktrees = super::super::workspace_parent(f.store.data_dir().unwrap());
    std::fs::set_permissions(&worktrees, std::fs::Permissions::from_mode(0o555)).unwrap();
    f.runtime.set_work_group_queue_held("RT", true).unwrap();
    for ticket in &refs {
        save_entry(&f, ticket, "HEAD");
    }
    f.runtime.set_work_group_queue_held("RT", false).unwrap();
    until(&f, "both were rejected", || blocked(&f) == 2);
    std::thread::sleep(Duration::from_millis(200));
    let hints = f.runtime.subscribe();
    std::thread::sleep(Duration::from_millis(800));
    assert!(hints.try_recv().is_err(), "nothing tries them again");
    assert_eq!(waiting(&f, "RT"), refs);
    assert!(f.runtime.current_groups().is_empty());
}

#[test]
fn a_ticket_changed_during_the_start_is_no_reason_and_the_group_starts_with_the_change() {
    let f = queue_fixture();
    let one = root(&f, "RT", "One");
    let agent = implementer(&f, &one);
    let prepared = f.runtime.prepare_launch(request(&f, &one)).unwrap();
    retitle(&f, &one, "One, revised");
    f.runtime
        .queue_work_group(StartGroup {
            preparation_id: prepared.id,
        })
        .unwrap();
    until(&f, "the group starts with the new title", || {
        let groups = f.runtime.live_groups();
        groups.iter().any(|g| g.scope.parent.ticket.title == "One, revised")
    });
    input(&agent);
    assert_eq!(entry_state(&f, &one), (false, None));
}

#[test]
fn a_group_stopped_while_starting_does_not_return_to_the_queue() {
    let f = queue_fixture();
    let one = root(&f, "RT", "One");
    let lock = reject_next_start(&f, &format!("feature/{one}"));
    let runtime = f.runtime.clone();
    let locks = f.runtime.live.lock().unwrap().before_feature_creation.take().unwrap();
    f.runtime.live.lock().unwrap().before_feature_creation = Some(Arc::new(move || {
        locks();
        let group_id = runtime.snapshot().unwrap().id;
        runtime.stop_group(GroupTarget { group_id }).unwrap();
    }));
    add(&f, &one).unwrap();
    until(&f, "the group stopped", || {
        live(&f).is_empty() && f.runtime.snapshot().is_some_and(|g| g.status == GroupStatus::Stopped)
    });
    assert!(lock.exists());
    assert!(waiting(&f, "RT").is_empty());
    assert_eq!(blocked(&f), 0);
}

#[test]
fn a_rejected_start_leaves_the_tickets_earlier_result_current() {
    let f = queue_fixture();
    let one = root(&f, "RT", "One");
    let agent = implementer(&f, &one);
    let first = add(&f, &one).unwrap();
    input(&agent);
    stop(&f, &first);
    agent.exit();
    until(&f, "the group ends", || live(&f).is_empty());
    set_stage(&f, &one, Stage::Todo);

    let mut again = request(&f, &one);
    again.scope.git.as_mut().unwrap().feature_branch = "feature/again".into();
    reject_next_start(&f, "feature/again");
    add_request(&f, again).unwrap();
    until(&f, "the start was rejected", || blocked(&f) == 1);
    let current: Vec<_> = f.runtime.current_groups().into_iter().map(|g| g.id).collect();
    assert_eq!(current, [first.id]);
    assert!(f.runtime.retained_results().is_empty());
}
