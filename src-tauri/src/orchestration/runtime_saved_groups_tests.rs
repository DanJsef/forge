//! Paused work groups survive Forge closing (ADR 0020). Reopening Forge is a second runtime on the same data folder.
use super::super::group_pause::{GROUP_RESUMED, WORKTREE_CHANGED};
use super::group_pause::{BlockingCommand, closed, implement_only, interrupted, named, paused, target, work};
use super::neutral::NeutralFixture;
use super::queue::{add, implementer, live, queue_fixture, root, until, waiting};
use super::workflow::{Engine, commit, implement_and_review, input, released, report, stop, turn, worktree};
use super::*;
use std::os::unix::fs::PermissionsExt;

/// Quits Forge as the app does, then opens it again.
pub(super) fn reopen(f: &mut NeutralFixture) {
    f.runtime.begin_shutdown();
    f.until(|_| f.runtime.can_quit());
    f.runtime.finish_shutdown().unwrap();
    open(f);
}

pub(super) fn open(f: &mut NeutralFixture) {
    let mut runtime = Orchestration::with_pi_runtime(f.store.clone(), f.agents.clone());
    runtime.claude_sessions = f.agents.clone();
    runtime.desktop_path = f.runtime.desktop_path.clone();
    runtime.agent_cli = f.runtime.agent_cli.clone();
    f.runtime = runtime;
}

/// What the operator can see of the group: its view and every run's whole conversation.
pub(super) fn shown(f: &Engine) -> Value {
    let mut group = f.runtime.snapshot().unwrap();
    // Counts refreshes, not something shown.
    group.revision = 0;
    let runs: Vec<_> = group
        .assignments
        .iter()
        .map(|run| {
            f.runtime
                .inspect_assignment(InspectAssignment {
                    target: AssignmentTarget {
                        group_id: group.id.clone(),
                        assignment_id: run.id.clone(),
                    },
                    offset: Some(0),
                    limit: 500,
                    conversation_only: None,
                })
                .unwrap()
                .assignment
        })
        .collect();
    json!([group, runs])
}

pub(super) fn folder(f: &Engine) -> std::path::PathBuf {
    f.store.data_dir().unwrap().join("work-groups")
}

pub(super) fn saved(f: &Engine) -> usize {
    std::fs::read_dir(folder(f)).map_or(0, |entries| entries.count())
}

/// Implement reported and Review was interrupted mid-turn with an operator's message on its way, then paused.
fn paused_in_review(f: &Engine) -> String {
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    named(&implementer, "implementer");
    let briefing = turn(&implementer, "", Some(report("done", "Built.")), |w| {
        commit(w, "a.txt", "a")
    });
    work(&reviewer, &input(&reviewer), "reviewer");
    let group = f.until(|s| s.assignments.last().unwrap().activity == "tool_started");
    let run = &group.assignments[1];
    f.runtime
        .send_message(SendMessage {
            target: AssignmentTarget {
                group_id: group.id.clone(),
                assignment_id: run.id.clone(),
            },
            expected_input_revision: 0,
            message: "Never received.".into(),
        })
        .unwrap();
    input(&reviewer);
    f.runtime.pause_group(target(f)).unwrap();
    closed(&implementer);
    interrupted(&reviewer);
    paused(f);
    briefing
}

#[test]
fn a_paused_group_is_there_after_reopening_and_resumes_to_completion() {
    let mut f = Engine::new(implement_and_review());
    let briefing = paused_in_review(&f);
    let before = shown(&f);
    assert!(before.to_string().contains("Never received."));

    reopen(&mut f);
    assert_eq!(shown(&f), before);
    assert_eq!(f.runtime.snapshot().unwrap().status, GroupStatus::Paused);
    assert_eq!(f.agents.launches().len(), 2, "opening Forge starts no agent");
    let queue = f.runtime.work_group_queue("RT").unwrap();
    assert!(!queue.starts_at_once, "it still takes its place in the limit");
    let refused = f.runtime.prepare_launch(f.request.clone()).unwrap_err().to_string();
    assert!(refused.contains("already owns"), "{refused}");

    let reviewer = f.agents.wire(Some("RT-2:Review"));
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    f.runtime.resume_group(target(&f)).unwrap();
    let told = turn(&reviewer, &briefing, Some(report("approved", "Fine.")), |_| {});
    assert_eq!(told, GROUP_RESUMED);
    assert_eq!(f.agents.sessions()[2..].iter().flatten().max().unwrap(), "reviewer");
    released(&reviewer);
    released(&implementer);
    assert_eq!(f.disposed().integrated.len(), 1);
    assert!(f.feature_has("a.txt"));
    assert_eq!(saved(&f), 0, "a completed group's saved copy is deleted");
}

#[test]
fn commits_made_while_forge_was_closed_are_kept_and_a_refusal_is_still_shown_after_reopening() {
    let mut f = Engine::new(implement_and_review());
    let briefing = paused_in_review(&f);
    let tree = worktree(&briefing);
    git(&tree, &["switch", "-qc", "elsewhere"]);
    let refused = f.runtime.resume_group(target(&f)).unwrap().resume_refused;
    assert!(refused[0].contains("no longer on branch"), "{refused:?}");

    reopen(&mut f);
    assert_eq!(paused(&f).resume_refused, refused);
    git(&tree, &["switch", "-q", "-"]);
    commit(&tree, "note.txt", "operator");

    let reviewer = f.agents.wire(Some("RT-2:Review"));
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let resumed = f.runtime.resume_group(target(&f)).unwrap();
    assert!(resumed.resume_refused.is_empty(), "{:?}", resumed.resume_refused);
    let told = turn(&reviewer, &briefing, Some(report("approved", "Fine.")), |_| {});
    assert_eq!(told, format!("{GROUP_RESUMED}{WORKTREE_CHANGED}"));
    released(&reviewer);
    released(&implementer);
    f.disposed();
    assert!(f.feature_has("note.txt"), "the operator's commit is integrated");
}

/// RT-2's agent was interrupted mid-turn; its worktree is returned.
fn paused_mid_turn(f: &Engine) -> std::path::PathBuf {
    let agent = f.agents.wire(None);
    f.start();
    let briefing = input(&agent);
    work(&agent, &briefing, "session-1");
    f.until(|s| s.assignment.as_ref().unwrap().activity == "tool_started");
    f.runtime.pause_group(target(f)).unwrap();
    interrupted(&agent);
    paused(f);
    worktree(&briefing.1)
}

#[test]
fn an_integrated_ticket_is_not_repeated_and_the_next_one_starts_after_reopening() {
    let mut f = Engine::new(implement_only());
    let third = f.add_child("Third");
    let agent = f.agents.wire(Some("RT-2:Implement"));
    let waiting = f.agents.wire(Some(&format!("{third}:Implement")));
    f.start();
    named(&waiting, "waiting");
    let question = turn(&waiting, "", Some(report("needs_attention", "Which colour?")), |_| {});
    turn(&agent, "", Some(report("done", "Built.")), |w| commit(w, "a.txt", "a"));
    released(&agent);
    f.until(|s| s.integrated.len() == 1 && s.status == GroupStatus::Attention);
    f.runtime.pause_group(target(&f)).unwrap();
    closed(&waiting);
    paused(&f);
    let before = shown(&f);

    // Paused, reopened and left alone, it is as good a second time.
    reopen(&mut f);
    reopen(&mut f);
    assert_eq!(shown(&f), before);

    let waiting = f.agents.wire(Some(&format!("{third}:Implement")));
    f.runtime.resume_group(target(&f)).unwrap();
    let group = f.until(|s| s.assignments.iter().any(|a| a.root == RootState::Owned));
    let asked = group.assignments.iter().find(|a| a.ticket_ref == third).unwrap();
    assert!(asked.attention[0].contains("Which colour?"), "{:?}", asked.attention);
    f.runtime
        .send_message(SendMessage {
            target: AssignmentTarget {
                group_id: group.id.clone(),
                assignment_id: asked.id.clone(),
            },
            expected_input_revision: 0,
            message: "Blue.".into(),
        })
        .unwrap();
    let told = turn(&waiting, &question, Some(report("done", "Blue.")), |w| {
        commit(w, "b.txt", "b")
    });
    assert_eq!(told, "Blue.");
    released(&waiting);
    assert_eq!(f.disposed().integrated.len(), 2);
    assert!(f.feature_has("a.txt") && f.feature_has("b.txt"));
    assert_eq!(f.agents.launches().len(), 3, "RT-2 ran once");
}

#[test]
fn a_command_ended_by_a_pause_runs_again_after_reopening() {
    let command = BlockingCommand::new();
    let mut steps = implement_only();
    steps.insert(
        0,
        forge_core::WorkflowStep::command("Setup", &command.line(), Some("Implement")),
    );
    let mut f = Engine::new(steps);
    f.start();
    command.child(1);
    f.runtime.pause_group(target(&f)).unwrap();
    paused(&f);
    let before = shown(&f);
    reopen(&mut f);
    assert_eq!(shown(&f), before);

    let agent = f.agents.wire(None);
    f.runtime.resume_group(target(&f)).unwrap();
    command.child(2);
    command.release();
    f.runtime.pause_group(target(&f)).unwrap();
    paused(&f);
    f.runtime.resume_group(target(&f)).unwrap();
    turn(&agent, "", Some(report("done", "Done.")), |w| commit(w, "a.txt", "a"));
    released(&agent);
    let done = f.disposed();
    let runs: Vec<_> = done.assignments.iter().map(|a| a.label.as_str()).collect();
    assert_eq!(runs, ["Setup", "Implement"], "the command stays one run");
}

#[test]
fn saved_groups_are_private_and_carry_a_format_version() {
    let f = Engine::new(implement_only());
    paused_mid_turn(&f);
    let mut pending = vec![folder(&f)];
    let mut files = 0;
    while let Some(path) = pending.pop() {
        let metadata = std::fs::metadata(&path).unwrap();
        let expected = if metadata.is_dir() { 0o700 } else { 0o600 };
        assert_eq!(metadata.permissions().mode() & 0o777, expected, "{}", path.display());
        if metadata.is_dir() {
            pending.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
        } else {
            files += 1;
        }
    }
    assert_eq!(files, 2, "the group and its one run");
    let group = folder(&f).join(target(&f).group_id).join("group.json");
    let group: Value = serde_json::from_slice(&std::fs::read(group).unwrap()).unwrap();
    assert_eq!(group["format"], 1);
}

#[test]
fn a_group_that_cannot_be_saved_says_so_and_is_paused_only_once_it_can() {
    let mut f = Engine::new(implement_only());
    // A file where the folder belongs.
    std::fs::write(folder(&f), "").unwrap();
    let agent = f.agents.wire(None);
    f.start();
    work(&agent, &input(&agent), "session-1");
    f.runtime.pause_group(target(&f)).unwrap();
    interrupted(&agent);
    let group = f.until(|s| !s.warnings.is_empty());
    assert_eq!(group.status, GroupStatus::Pausing);
    assert!(group.warnings[0].contains("could not be saved"), "{:?}", group.warnings);
    f.runtime.begin_shutdown();
    assert!(!f.runtime.can_quit(), "quitting would lose it");
    let blockers = f.runtime.quit_blockers();
    assert!(
        blockers.len() == 1 && blockers[0].contains("RT-1") && blockers[0].contains("could not be saved"),
        "{blockers:?}"
    );
    f.runtime.cancel_shutdown();

    std::fs::remove_file(folder(&f)).unwrap();
    assert!(paused(&f).warnings.is_empty());
    reopen(&mut f);
    assert!(paused(&f).warnings.is_empty());
}

#[test]
fn a_group_that_moved_on_from_its_pause_does_not_come_back_as_paused() {
    let mut f = Engine::new(implement_only());
    paused_mid_turn(&f);
    let agent = f.agents.wire(None);
    f.runtime.resume_group(target(&f)).unwrap();
    input(&agent);
    let running = f.runtime.clone();
    // Forge ends without a pause while the agent works.
    open(&mut f);
    assert_eq!(f.runtime.snapshot().unwrap().status, GroupStatus::Stopped);
    f.0.runtime = running;

    f.runtime.pause_group(target(&f)).unwrap();
    interrupted(&agent);
    paused(&f);
    reopen(&mut f);
    f.runtime.stop_group(target(&f)).unwrap();
    assert_eq!(f.runtime.snapshot().unwrap().status, GroupStatus::Stopped);
    open(&mut f);
    assert_eq!(f.runtime.snapshot().unwrap().status, GroupStatus::Stopped);
    f.runtime.dismiss_result(target(&f)).unwrap();
    assert_eq!(saved(&f), 0, "dismissing deletes the saved copy");
}

/// Saves `contents` as the group file of a group of its own.
fn save_as(f: &Engine, name: &str, contents: &str) {
    std::fs::create_dir(folder(f).join(name)).unwrap();
    std::fs::write(folder(f).join(name).join("group.json"), contents).unwrap();
}

#[test]
fn unreadable_saved_groups_are_listed_with_the_reason_until_dismissed_and_hold_up_no_other() {
    let mut f = Engine::new(implement_only());
    let tree = paused_mid_turn(&f);
    let group = target(&f).group_id;
    let copy = std::fs::read_to_string(folder(&f).join(&group).join("group.json")).unwrap();
    save_as(&f, "copied", &copy);
    save_as(&f, "damaged", "{\"format\":1,");
    std::fs::create_dir(folder(&f).join("empty")).unwrap();
    let mut newer: Value = serde_json::from_str(&copy).unwrap();
    newer["format"] = json!(2);
    newer["snapshot"]["status"] = json!("hibernating");
    save_as(&f, "newer", &newer.to_string());
    save_as(&f, "without-run", &copy.replace(&group, "without-run"));
    // Its group file is gone, and its run still tells the project.
    let runs = folder(&f).join("orphaned/runs");
    std::fs::create_dir_all(&runs).unwrap();
    let run = std::fs::read_dir(folder(&f).join(&group).join("runs")).unwrap().next();
    std::fs::copy(run.unwrap().unwrap().path(), runs.join("run.json")).unwrap();
    // Finder leaves such files; they are no group.
    std::fs::write(folder(&f).join(".DS_Store"), "").unwrap();

    reopen(&mut f);
    let listed: Vec<_> = f.runtime.current_groups().into_iter().map(|g| g.id).collect();
    assert_eq!(listed, [group]);
    assert_eq!(saved(&f), 8, "nothing is deleted");
    let unreadable = f.runtime.unreadable_groups();
    let known: Vec<_> = unreadable
        .iter()
        .map(|g| (g.id.as_str(), g.project_prefix.as_deref(), g.ticket_ref.as_deref()))
        .collect();
    assert_eq!(
        known,
        [
            ("copied", Some("RT"), Some("RT-1")),
            ("damaged", None, None),
            ("empty", None, None),
            ("newer", Some("RT"), Some("RT-1")),
            ("orphaned", Some("RT"), None),
            ("without-run", Some("RT"), Some("RT-1")),
        ]
    );
    let reasons = [
        "belongs to another group",
        "group.json is damaged",
        "group.json is missing",
        "newer Forge",
        "group.json is missing",
        ".json is missing",
    ];
    for (group, reason) in unreadable.iter().zip(reasons) {
        assert!(group.reason.contains(reason), "{group:?}");
    }

    let branches = git(f.repository(), &["branch", "--list"]);
    for (left, group) in unreadable.into_iter().enumerate() {
        assert_eq!(saved(&f), 8 - left);
        let target = GroupTarget { group_id: group.id };
        f.runtime.dismiss_result(target.clone()).unwrap();
        assert!(f.runtime.dismiss_result(target).is_err(), "it is gone");
    }
    assert!(f.runtime.unreadable_groups().is_empty());
    assert!(tree.exists());
    assert_eq!(git(f.repository(), &["branch", "--list"]), branches);
    reopen(&mut f);
    assert!(f.runtime.unreadable_groups().is_empty());
    let agent = f.agents.wire(None);
    f.runtime.resume_group(target(&f)).unwrap();
    input(&agent);
    stop(&f, &[&agent]);
}

#[test]
fn an_unreadable_group_of_a_known_project_keeps_its_place_until_dismissed() {
    let mut f = queue_fixture();
    let one = root(&f, "RT", "One");
    std::fs::create_dir(folder(&f)).unwrap();
    let parent = json!({"ref": "RT-1", "title": "Parent", "project_prefix": "RT"});
    let newer = json!({"format": 2, "snapshot": {"scope": {"parent": parent}}});
    save_as(&f, "known", &newer.to_string());
    save_as(&f, "unknown", "");
    save_as(&f, "gone", &newer.to_string().replace("\"RT\"", "\"NO\""));
    open(&mut f);
    let unreadable = f.runtime.unreadable_groups();
    let projects: Vec<_> = unreadable.iter().map(|g| g.project_prefix.as_deref()).collect();
    assert_eq!(projects, [None, Some("RT"), None], "no such project is not a known one");

    assert!(!f.runtime.work_group_queue("RT").unwrap().starts_at_once);
    assert!(add(&f, &one).is_none());
    assert_eq!(waiting(&f, "RT"), [one.as_str()]);
    let agent = implementer(&f, &one);
    let group_id = "known".into();
    f.runtime.dismiss_result(GroupTarget { group_id }).unwrap();
    until(&f, "the queued group starts", || live(&f) == [one.clone()]);
    input(&agent);
}

#[test]
fn a_group_whose_feature_worktree_failed_can_be_paused_reopened_and_resumed() {
    let mut f = Engine::new(implement_only());
    // The checkout fails and moves the new branch, so Forge cannot undo what it created.
    let repo = f.repository().to_path_buf();
    let baseline = git(&repo, &["rev-parse", "HEAD"]);
    std::fs::write(repo.join(".gitattributes"), "filtered filter=fail\n").unwrap();
    git(&repo, &["add", ".gitattributes"]);
    commit(&repo, "filtered", "filtered");
    let branch = f.request.scope.git.as_ref().unwrap().feature_branch.clone();
    let smudge = format!("git update-ref refs/heads/{branch} {baseline}; false");
    git(&repo, &["config", "filter.fail.smudge", &smudge]);
    git(&repo, &["config", "filter.fail.required", "true"]);
    f.start();
    let group = f.until(|s| s.status == GroupStatus::Attention);
    assert!(group.attention[0].contains("Workspace creation failed"), "{group:?}");
    f.runtime.pause_group(target(&f)).unwrap();
    paused(&f);
    reopen(&mut f);
    let resumed = f.runtime.resume_group(target(&f)).unwrap();
    assert_eq!(resumed.status, GroupStatus::Attention);
    assert_eq!(resumed.attention, group.attention);
}

#[test]
fn quitting_pauses_and_saves_every_live_group_and_waits_for_its_agents() {
    let mut f = Engine::new(implement_only());
    let agent = f.agents.wire(None);
    f.start();
    let briefing = input(&agent);
    work(&agent, &briefing, "session-1");
    f.until(|s| s.assignment.as_ref().unwrap().activity == "tool_started");
    f.runtime.begin_shutdown();
    assert_eq!(f.runtime.snapshot().unwrap().status, GroupStatus::Pausing);
    assert!(!f.runtime.can_quit(), "its agent still runs");
    interrupted(&agent);
    f.until(|_| f.runtime.can_quit());
    f.runtime.finish_shutdown().unwrap();
    open(&mut f);
    assert_eq!(f.runtime.snapshot().unwrap().status, GroupStatus::Paused);

    let agent = f.agents.wire(None);
    f.runtime.resume_group(target(&f)).unwrap();
    let told = turn(&agent, &briefing.1, Some(report("done", "Built.")), |w| {
        commit(w, "a.txt", "a")
    });
    assert_eq!(told, GROUP_RESUMED);
    released(&agent);
    f.disposed();
    assert!(f.feature_has("a.txt"));
}

#[test]
fn a_group_already_stopping_when_forge_quits_finishes_stopping() {
    let f = Engine::new(implement_only());
    let agent = f.agents.wire(None);
    f.start();
    input(&agent);
    f.runtime.stop_group(target(&f)).unwrap();
    assert!(f.runtime.groups_to_pause().is_empty());
    f.runtime.begin_shutdown();
    assert_eq!(f.runtime.snapshot().unwrap().status, GroupStatus::Stopping);
    let blockers = f.runtime.quit_blockers();
    assert!(blockers[0].contains("still ending"), "{blockers:?}");
    released(&agent);
    f.until(|_| f.runtime.can_quit());
    assert_eq!(f.runtime.snapshot().unwrap().status, GroupStatus::Stopped);
}

/// See the note beside the samples: later versions must keep opening them.
#[test]
fn every_version_opens_the_saved_group_samples() {
    let mut f = Engine::new(implement_only());
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/orchestration/saved-group-samples");
    let copied = std::process::Command::new("cp")
        .arg("-R")
        .args([&samples, &folder(&f)])
        .status();
    assert!(copied.unwrap().success());
    open(&mut f);
    assert!(
        f.runtime.unreadable_groups().is_empty(),
        "{:?}",
        f.runtime.unreadable_groups()
    );
    let groups = f.runtime.current_groups();
    for (id, status) in [
        ("9b112120-681a-4937-ad26-be64b09698a6", GroupStatus::Paused),
        ("e86bc9c3-9288-4bda-8ca3-8671b10ee46d", GroupStatus::Stopped),
    ] {
        let group = groups.iter().find(|g| g.id == id).unwrap();
        assert_eq!(group.status, status);
        assert!(!group.closed_unexpectedly);
        assert_eq!(group.scope.parent.ticket.reference, "RT-1");
        assert_eq!(group.integrated[0].ticket_ref, "RT-3");
        let runs: Vec<_> = group.assignments.iter().map(|a| (&*a.ticket_ref, &*a.label)).collect();
        for run in ["Setup", "Implement", "Review"] {
            assert!(
                runs.contains(&("RT-2", run)) && runs.contains(&("RT-3", run)),
                "{runs:?}"
            );
        }
        let review = group.assignments.last().unwrap();
        let page = f.runtime.inspect_assignment(InspectAssignment {
            target: AssignmentTarget {
                group_id: id.into(),
                assignment_id: review.id.clone(),
            },
            offset: Some(0),
            limit: 500,
            conversation_only: None,
        });
        let review = page.unwrap().assignment;
        assert_eq!(review.steering_messages[0].text, "Look at the edge cases too.");
        assert!(review.conversation.iter().any(|e| e.text == "Working on it."));
    }
}
