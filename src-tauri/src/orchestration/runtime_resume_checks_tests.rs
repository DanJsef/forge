//! What Resume checks before a paused group continues (ADR 0020), and what the operator may change meanwhile.
use super::super::group_pause::{GROUP_RESUMED, WORKTREE_CHANGED};
use super::group_pause::{closed, implement_only, interrupted, named, pause, paused, target, work};
use super::support::{Loop, NeutralFixture, ScriptedWire, stop};
use super::workflow::{Engine, commit, implement_and_review, input, play, released, report, turn, worktree};
use super::workflow_parallel::parallel_review;
use super::*;
use forge_core::StepSession;

/// Resumes the group, whose checks must pass.
#[track_caller]
fn resume(f: &NeutralFixture) {
    let group = f.runtime.resume_group(target(f)).unwrap();
    assert_eq!(group.resume_refused, [""; 0]);
    assert!(!group.status.is_paused());
}

/// Resumes the group, whose checks must refuse; returns the reasons.
#[track_caller]
fn refused(f: &NeutralFixture) -> Vec<String> {
    let launches = f.agents.launches().len();
    let group = f.runtime.resume_group(target(f)).unwrap();
    assert_eq!(group.status, GroupStatus::Paused);
    assert_eq!(f.agents.launches().len(), launches, "no agent starts");
    assert_eq!(f.runtime.snapshot().unwrap().resume_refused, group.resume_refused);
    group.resume_refused
}

#[track_caller]
fn names(reasons: &[String], expected: &[&str]) {
    assert_eq!(reasons.len(), expected.len(), "{reasons:?}");
    for (reason, part) in reasons.iter().zip(expected) {
        assert!(reason.contains(part), "{part:?} is not in {reason:?}");
    }
}

/// A group paused while its only agent works in the returned worktree, on session-1.
fn paused_at_work(f: &NeutralFixture, agent: &ScriptedWire) -> std::path::PathBuf {
    f.start();
    let briefing = input(agent);
    work(agent, &briefing, "session-1");
    f.until(|s| s.assignment.as_ref().unwrap().activity == "tool_started");
    pause(f);
    interrupted(agent);
    paused(f);
    worktree(&briefing.1)
}

fn set_repository(f: &NeutralFixture, repository: &str) {
    let project = f.store.get_project("RT").unwrap();
    f.store
        .set_project_repository(forge_core::SetProjectRepository {
            prefix: project.prefix,
            request_key: project.revision.clone(),
            expected_revision: project.revision,
            repository: Some(repository.into()),
        })
        .unwrap();
}

#[test]
fn a_refused_resume_lists_every_reason_and_works_once_they_are_fixed() {
    let f = Engine::new(implement_only());
    let agent = f.agents.wire(None);
    let tree = paused_at_work(&f, &agent);
    let feature = std::path::PathBuf::from(f.runtime.snapshot().unwrap().feature.unwrap().path);
    let aside = feature.with_extension("aside");

    let repository = f.repository().to_owned();
    let other = tempfile::tempdir().unwrap();
    git(other.path(), &["init", "-q"]);
    set_repository(&f, std::fs::canonicalize(other.path()).unwrap().to_str().unwrap());
    let project = f.store.get_project("RT").unwrap();
    f.store
        .archive_project(forge_core::ArchiveProject {
            request_key: "archive".into(),
            prefix: "RT".into(),
            expected_revision: project.revision,
        })
        .unwrap();
    std::fs::rename(&feature, &aside).unwrap();
    git(&tree, &["switch", "-qc", "elsewhere"]);
    names(
        &refused(&f),
        &[
            "archived",
            "another repository",
            "moved or removed",
            "no longer on branch",
        ],
    );

    f.store
        .restore_project(forge_core::RestoreProject {
            request_key: "restore".into(),
            prefix: "RT".into(),
            expected_revision: f.store.get_project("RT").unwrap().revision,
        })
        .unwrap();
    set_repository(&f, repository.to_str().unwrap());
    std::fs::rename(&aside, &feature).unwrap();
    names(&refused(&f), &["no longer on branch"]);

    git(&tree, &["switch", "-q", "-"]);
    let reopened = f.agents.wire(None);
    resume(&f);
    assert_eq!(
        input(&reopened).1,
        GROUP_RESUMED,
        "the worktree is as the pause left it"
    );
    stop(&f, &[&reopened]);
}

#[test]
fn a_worktree_git_no_longer_knows_and_a_replaced_repository_refuse_resume() {
    let f = Engine::new(implement_only());
    let agent = f.agents.wire(None);
    let tree = paused_at_work(&f, &agent);
    let git_dir = std::path::PathBuf::from(git(&tree, &["rev-parse", "--absolute-git-dir"]).trim());
    let aside = f.repository().join("aside");
    std::fs::rename(&git_dir, &aside).unwrap();
    names(&refused(&f), &["no longer registered"]);
    std::fs::rename(&aside, &git_dir).unwrap();

    let moved = f.repository().with_extension("moved");
    std::fs::rename(f.repository(), &moved).unwrap();
    names(&refused(&f), &["was moved or replaced"]);
    std::fs::rename(&moved, f.repository()).unwrap();
    f.runtime.stop_group(target(&f)).unwrap();
    let stopped = f.until(|s| s.status == GroupStatus::Stopped);
    assert!(stopped.resume_refused.is_empty(), "a stopped group no longer asks");
}

#[test]
fn a_recorded_commit_gone_from_its_branch_refuses_resume() {
    let f = Engine::new(implement_only());
    let agent = f.agents.wire(None);
    f.start();
    named(&agent, "session-1");
    let briefing = turn(&agent, "", Some(report("needs_attention", "Which colour?")), |w| {
        commit(w, "a.txt", "a")
    });
    f.until(|s| s.status == GroupStatus::Attention);
    pause(&f);
    closed(&agent);
    paused(&f);
    let tree = worktree(&briefing);
    let recorded = git(&tree, &["rev-parse", "HEAD"]).trim().to_owned();
    git(&tree, &["reset", "-q", "--hard", "HEAD~1"]);
    names(
        &refused(&f),
        &[&format!("no longer contains commit {}", &recorded[..12])],
    );

    git(&tree, &["reset", "-q", "--hard", &recorded]);
    let reopened = f.agents.wire(None);
    resume(&f);
    f.until(|s| s.assignment.as_ref().unwrap().root == RootState::Owned);
    stop(&f, &[&reopened]);
}

#[test]
fn a_failing_agent_runtime_check_refuses_resume_until_it_passes() {
    let f = Loop::new();
    super::workflow::set_ticket_workflow(&f.store, implement_only());
    paused_at_work(&f, &f.agent);
    *f.hooks.preflight_error.lock().unwrap() = Some("Signed out.".into());
    names(
        &refused(&f),
        &["Ticket · Implement: Signed out.", "Integration · Merger: Signed out."],
    );
    *f.hooks.preflight_error.lock().unwrap() = None;
    let reopened = f.agents.wire(None);
    resume(&f);
    input(&reopened);
    stop(&f, &[&reopened]);
}

#[test]
fn edits_and_commits_made_while_paused_are_kept_and_the_interrupted_reviewer_is_told() {
    let f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    let briefing = turn(&implementer, "", Some(report("done", "Built.")), |w| {
        commit(w, "a.txt", "a")
    });
    work(&reviewer, &input(&reviewer), "reviewer");
    f.until(|s| s.assignments.iter().any(|a| a.activity == "tool_started"));
    let tree = worktree(&briefing);
    std::fs::write(tree.join("note.txt"), "agent").unwrap();
    pause(&f);
    closed(&implementer);
    interrupted(&reviewer);
    paused(&f);

    // Editing a file that was already uncommitted counts too.
    std::fs::write(tree.join("note.txt"), "operator").unwrap();
    let again = f.agents.wire(Some("RT-2:Review"));
    resume(&f);
    let told = input(&again);
    assert_eq!(told.1, format!("{GROUP_RESUMED}{WORKTREE_CHANGED}"));
    assert_eq!(std::fs::read_to_string(tree.join("note.txt")).unwrap(), "operator");
    work(&again, &told, "reviewer");
    pause(&f);
    interrupted(&again);
    paused(&f);

    commit(&tree, "note.txt", "operator");
    let last = f.agents.wire(Some("RT-2:Review"));
    resume(&f);
    let told = turn(&last, &briefing, Some(report("approved", "Fine.")), |_| {});
    assert_eq!(told, format!("{GROUP_RESUMED}{WORKTREE_CHANGED}"));
    released(&last);
    f.disposed();
    assert!(f.feature_has("note.txt"), "the operator's commit is integrated");
}

#[test]
fn commits_on_a_finished_ticket_and_on_the_feature_branch_are_integrated_after_resume() {
    let f = Engine::new(implement_only());
    let agent = f.agents.wire(None);
    f.start();
    named(&agent, "session-1");
    let briefing = input(&agent);
    let (runtime, group) = (f.runtime.clone(), target(&f));
    // Pauses between the ticket's last step and its integration.
    f.runtime.live.lock().unwrap().publication_probe = Some(Arc::new(super::super::runtime::PublicationProbe {
        before_admission: Some(Box::new(move || {
            let _ = runtime.pause_group(group.clone());
        })),
        ..Default::default()
    }));
    let briefing = play(&agent, briefing, "", Some(report("done", "Built.")), |w| {
        commit(w, "a.txt", "a")
    });
    closed(&agent);
    let feature = paused(&f).feature.unwrap();
    f.runtime.live.lock().unwrap().publication_probe = None;
    commit(&worktree(&briefing), "ticket.txt", "operator");
    commit(Path::new(&feature.path), "feature.txt", "operator");

    // Its conversation is gone, but a finished ticket no longer needs it.
    resume(&f);
    let done = f.disposed();
    assert!(done.assignment.unwrap().attention.is_empty());
    for file in ["a.txt", "ticket.txt", "feature.txt"] {
        assert!(f.feature_has(file), "{file}");
    }
}

#[test]
fn a_resumed_group_keeps_the_workflow_it_started_with() {
    let f = Engine::new(implement_and_review());
    let agent = f.agents.wire(Some("RT-2:Implement"));
    let tree = paused_at_work(&f, &agent);
    super::workflow::set_ticket_workflow(&f.store, implement_only());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    resume(&f);
    let briefing = format!("Worktree: {}", tree.display());
    turn(&implementer, &briefing, Some(report("done", "Built.")), |w| {
        commit(w, "a.txt", "a")
    });
    turn(&reviewer, "", Some(report("approved", "Fine.")), |_| {});
    released(&implementer);
    released(&reviewer);
    f.disposed();
}

#[test]
fn the_installation_can_change_only_while_every_live_group_is_paused_and_resume_uses_the_new_one() {
    let f = Loop::new();
    super::workflow::set_ticket_workflow(&f.store, implement_only());
    let second = f
        .store
        .create_ticket(CreateTicket {
            request_key: "second".into(),
            project_prefix: "RT".into(),
            title: "Second".into(),
            stage: Some(Stage::Todo),
            description: None,
            parent_ref: None,
            label_ids: Some(vec![f.store.list_labels("RT").unwrap()[0].id.clone()]),
        })
        .unwrap()
        .ticket
        .reference;
    paused_at_work(&f, &f.agent);
    let first = target(&f);
    let other = f.agents.wire(Some(&second));
    let mut request = f.request.clone();
    request.scope.parent_ref = second;
    request.scope.git.as_mut().unwrap().feature_branch = "feature/second".into();
    let prepared = f.runtime.prepare_launch(request).unwrap();
    f.runtime
        .start(StartGroup {
            preparation_id: prepared.id,
        })
        .unwrap();
    work(&other, &input(&other), "second");
    let refusal = f.runtime.select_native_runtime(None).unwrap_err().to_string();
    assert!(refusal.contains("Pause or stop active work"), "{refusal}");
    f.runtime.pause_group(target(&f)).unwrap();
    interrupted(&other);
    paused(&f);

    f.runtime.select_native_runtime(None).unwrap();
    let mut updated = f.runtime.snapshot().unwrap().native.tuple.unwrap();
    updated.executable = "/scripted/updated".into();
    *f.hooks.tuple.lock().unwrap() = Some(updated.clone());
    let reopened = f.agents.wire(None);
    let resumed = f.runtime.resume_group(first.clone()).unwrap();
    assert_eq!(resumed.native.tuple, Some(updated));
    input(&reopened);
    assert!(f.runtime.select_native_runtime(None).is_err(), "it works again");

    f.runtime.stop_group(target(&f)).unwrap();
    f.runtime.stop_group(first).unwrap();
    reopened.exit();
    f.until(|_| f.runtime.can_quit());
}

#[test]
fn a_conversation_that_is_gone_asks_on_its_run_alone_and_run_again_starts_a_new_one() {
    let f = Loop::new();
    super::workflow::set_ticket_workflow(&f.store, implement_only());
    let tree = paused_at_work(&f, &f.agent);
    std::fs::write(tree.join("half.txt"), "half").unwrap();
    *f.hooks.initialize_error.lock().unwrap() = Some("No conversation found.".into());
    let gone = f.agents.wire(None);
    resume(&f);
    closed(&gone);
    let group = f.until(|s| s.status == GroupStatus::Attention);
    let run = group.assignment.unwrap();
    names(&run.attention, &["No conversation found."]);
    assert!(run.attention[0].contains("Run again starts a new one"));
    assert!(group.attention.is_empty() && run.root == RootState::Exited);
    assert_eq!(run.steering_messages.last().unwrap().state, SteeringState::Cleared);

    let fresh = f.agents.wire(None);
    f.runtime
        .authorize_attempt(AuthorizeAttempt {
            target: AssignmentTarget {
                group_id: group.id,
                assignment_id: run.id,
            },
            expected_input_revision: run.input_revision,
        })
        .unwrap();
    let (_, briefing) = input(&fresh);
    assert!(briefing.starts_with("Step: Implement"), "{briefing}");
    assert_eq!(worktree(&briefing), tree);
    assert!(tree.join("half.txt").exists());
    assert_eq!(f.agents.sessions(), [None, Some("session-1".into()), None]);
    stop(&f, &[&fresh]);
}

#[test]
fn a_kept_implementer_conversation_that_is_gone_makes_its_continue_route_start_fresh() {
    let mut steps = implement_and_review();
    for outcome in steps.iter_mut().flat_map(|s| &mut s.outcomes) {
        outcome.session = StepSession::Continue;
    }
    let f = Engine::new(steps);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    named(&implementer, "implementer");
    let briefing = turn(&implementer, "", Some(report("done", "First.")), |w| {
        commit(w, "a.txt", "a")
    });
    work(&reviewer, &input(&reviewer), "reviewer");
    pause(&f);
    closed(&implementer);
    interrupted(&reviewer);
    paused(&f);

    let reviewer = f.agents.wire(Some("RT-2:Review"));
    resume(&f);
    let opened = input(&reviewer);
    f.until(|s| s.assignment.as_ref().unwrap().root == RootState::NoSpawn);
    assert_eq!(f.runtime.snapshot().unwrap().status, GroupStatus::Running);
    let fresh = f.agents.wire(Some("RT-2:Implement"));
    play(
        &reviewer,
        opened,
        &briefing,
        Some(report("changes_required", "Add b.txt.")),
        |_| {},
    );
    released(&reviewer);
    let (_, text) = input(&fresh);
    assert!(
        text.starts_with("Step: Implement") && text.contains("Add b.txt."),
        "{text}"
    );
    assert_eq!(f.agents.sessions().last().unwrap(), &None);
    stop(&f, &[&fresh]);
}

#[test]
fn a_parallel_target_that_reported_keeps_its_outcome_when_its_conversation_is_gone() {
    let f = Engine::new(parallel_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let standards = f.agents.wire(Some("RT-2:Review · Standards"));
    let spec = f.agents.wire(Some("RT-2:Review · Spec"));
    f.start();
    let briefing = turn(&implementer, "", Some(report("done", "Built.")), |w| {
        commit(w, "a.txt", "a")
    });
    named(&standards, "standards");
    turn(&standards, "", Some(report("approved", "Clean.")), |_| {});
    work(&spec, &input(&spec), "spec");
    f.until(|s| s.assignments.iter().any(|a| a.waits_for_targets));
    f.until(|s| s.assignments.iter().any(|a| a.activity == "tool_started"));
    pause(&f);
    closed(&implementer);
    closed(&standards);
    interrupted(&spec);
    paused(&f);

    let spec = f.agents.wire(Some("RT-2:Review · Spec"));
    resume(&f);
    turn(&spec, &briefing, Some(report("approved", "Fine.")), |_| {});
    released(&spec);
    f.disposed();
}
