//! Completion through the actual runtime, real temporary SQLite and real retained Git artifacts.
use super::support::{self as n, Agent, Loop, ScriptedWire};
use super::workflow::{input, play, released, report, step};
use super::*;
use forge_core::{StepRole, UpdateTicket, UpdateTicketInput};

/// The default ticket workflow (Implement, done → done) and a combined workflow of one Review (approved → done),
/// whose session is wired.
fn reviewed_workflow(f: &Loop) -> ScriptedWire {
    let settings = f.store.project_execution_settings("RT").unwrap();
    f.store
        .update_project_execution_settings(forge_core::UpdateProjectExecutionSettings {
            project_prefix: "RT".into(),
            workflow_id: f.store.default_workflow("RT").unwrap().id,
            request_key: "reviewed-workflow".into(),
            expected_revision: settings.revision,
            workflow: forge_core::Workflow {
                combined: vec![step("Review", StepRole::Reviewer, "Review it.", &[("approved", None)])],
                ..settings.workflow
            },
        })
        .unwrap();
    n::wire(f, "feature:Review")
}

/// Starts; RT-2's run (committing `combined` when `changed`) reports done, Forge integrates it and releases the
/// session.
fn integrate(f: &Loop, changed: bool) {
    f.start();
    play(
        &f.agent,
        input(&f.agent),
        "",
        Some(report("done", "Implemented.")),
        |w| {
            if changed {
                std::fs::write(w.join("combined"), "combined outcome\n").unwrap();
                git(w, &["add", "."]);
                git(w, &["commit", "-qm", "included outcome"]);
            }
        },
    );
    f.until(|s| s.integrated.len() == 1);
    released(&f.agent);
}

fn finish_success_with_change(f: &Loop, changed: bool, before_review: impl FnOnce(&GroupSnapshot)) -> GroupSnapshot {
    let review = reviewed_workflow(f);
    integrate(f, changed);
    let delivered = input(&review);
    before_review(&f.runtime.snapshot().unwrap());
    play(&review, delivered, "", Some(report("approved", "Fine.")), |_| {});
    released(&review);
    f.until(|s| s.status == GroupStatus::Completed && f.runtime.can_quit())
}

fn finish_success(f: &Loop, before_review: impl FnOnce(&GroupSnapshot)) -> GroupSnapshot {
    finish_success_with_change(f, true, before_review)
}

/// Commits ignore rules for generated output, one inside an existing tracked directory, as a project's base would.
fn ignore_generated_output(f: &Loop) {
    let repo = Path::new(&f.request.scope.git.as_ref().unwrap().repository);
    std::fs::write(repo.join(".gitignore"), "node_modules/\n.husky/_/\n").unwrap();
    std::fs::create_dir(repo.join(".husky")).unwrap();
    std::fs::write(repo.join(".husky/pre-commit"), "npm test\n").unwrap();
    git(repo, &["add", ".gitignore", ".husky"]);
    git(repo, &["commit", "-qm", "ignore generated output"]);
}

fn child_path(s: &GroupSnapshot) -> &Path {
    Path::new(&s.assignment.as_ref().unwrap().workspace.as_ref().unwrap().path)
}

#[test]
fn standalone_changed_and_no_change_results_complete_without_duplicate_stage_writes() {
    for changed in [false, true] {
        let f = Loop::standalone();
        let done = finish_success_with_change(&f, changed, |integrated| {
            assert_eq!(integrated.scope.included.len(), 1);
            assert_eq!(integrated.integrated.len(), 1);
            assert_eq!(integrated.integrated[0].ticket_ref, "RT-2");
            assert_eq!(integrated.integrated[0].no_change, !changed);
            assert!(
                !integrated.warnings.iter().any(|w| w.contains("Stage synchronization")),
                "{:?}",
                integrated.warnings
            );
        });
        assert!(
            !done.warnings.iter().any(|w| w.contains("stage synchronization")),
            "{:?}",
            done.warnings
        );
        let ticket = f.store.get_ticket("RT-2").unwrap().ticket;
        assert_eq!(ticket.stage, Stage::Done);
        assert_eq!(ticket.parent_ref, None);
        assert_eq!(ticket.direct_subticket_count, 0);
        assert!(
            !f.runtime
                .discover_parents("RT")
                .unwrap()
                .iter()
                .any(|t| t.reference == "RT-2")
        );
        assert!(f.store.get_ticket("RT-3").is_err(), "no synthetic ticket");
        assert_eq!(f.store.get_ticket("RT-1").unwrap().ticket.stage, Stage::Todo);
        assert!(done.assignments.iter().all(|a| a.ticket_ref == "RT-2"));
        let repo = Path::new(&f.request.scope.git.as_ref().unwrap().repository);
        let feature = done.feature.as_ref().unwrap();
        assert!(
            git(repo, &["for-each-ref", "refs/heads/forge/"]).is_empty(),
            "ticket branch deleted"
        );
        assert_eq!(git(repo, &["rev-parse", &feature.reference]).trim(), feature.commit);
        assert!(!Path::new(&feature.path).exists(), "{:?}", done.warnings);
    }
}

#[test]
fn cleanup_removes_an_incorporated_child_and_preserves_its_commit() {
    for changed in [false, true] {
        let f = Loop::new();
        let done = finish_success_with_change(&f, changed, |_| {});
        let child = done.assignment.unwrap().workspace.unwrap();
        let feature = done.feature.unwrap();
        let repo = Path::new(&f.request.scope.git.as_ref().unwrap().repository);
        assert!(!Path::new(&child.path).exists(), "{:?}", done.warnings);
        assert!(!Path::new(&feature.path).exists(), "{:?}", done.warnings);
        assert!(
            git(repo, &["for-each-ref", &child.reference]).is_empty(),
            "ticket branch deleted"
        );
        assert_eq!(git(repo, &["rev-parse", &feature.reference]).trim(), feature.commit);
        git(
            repo,
            &[
                "merge-base",
                "--is-ancestor",
                &done.integrated[0].head,
                &feature.reference,
            ],
        );
        if changed {
            assert_eq!(
                git(repo, &["show", &format!("{}:combined", feature.reference)]),
                "combined outcome"
            );
        }
        let listed = git(repo, &["worktree", "list", "--porcelain"]);
        assert!(
            !listed.contains(&child.path) && !listed.contains(&feature.path),
            "{listed}"
        );
        assert!(done.warnings.is_empty(), "{:?}", done.warnings);
        assert_eq!(f.store.get_ticket("RT-1").unwrap().ticket.stage, Stage::Done);
        assert_eq!(
            std::fs::read_to_string(Path::new(&f.request.scope.git.as_ref().unwrap().repository).join("tracked"))
                .unwrap(),
            "operator dirty\n"
        );
    }
}

#[test]
fn cleanup_deletes_ignored_files_then_removes_the_child() {
    for changed in [false, true] {
        let f = Loop::new();
        ignore_generated_output(&f);
        let outside = f.dir().join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("target"), "not the worktree's\n").unwrap();
        let done = finish_success_with_change(&f, changed, |s| {
            let child = child_path(s);
            std::fs::create_dir_all(child.join("node_modules/pkg/lib")).unwrap();
            std::fs::write(child.join("node_modules/pkg/lib/index.js"), "installed\n").unwrap();
            std::os::unix::fs::symlink(&outside, child.join("node_modules/outside")).unwrap();
            std::fs::create_dir(child.join(".husky/_")).unwrap();
            std::fs::write(child.join(".husky/_/husky.sh"), "generated\n").unwrap();
        });
        let child = done.assignment.unwrap().workspace.unwrap();
        assert!(
            !Path::new(&child.path).exists(),
            "changed {changed}: {:?}",
            done.warnings
        );
        assert!(
            !done.warnings.iter().any(|w| w.contains("cleanup failed")),
            "{:?}",
            done.warnings
        );
        assert_eq!(
            std::fs::read_to_string(outside.join("target")).unwrap(),
            "not the worktree's\n",
            "a symlink is removed as a link"
        );
        let feature = done.feature.unwrap();
        assert!(!Path::new(&feature.path).exists());
        let repo = Path::new(&f.request.scope.git.as_ref().unwrap().repository);
        assert_eq!(git(repo, &["rev-parse", &feature.reference]).trim(), feature.commit);
    }
}

#[test]
fn cleanup_disposes_hazardous_children_but_keeps_a_locked_one() {
    for hazard in [
        "dirty",
        "moved branch",
        "locked",
        "nested repository",
        "commit message",
        "private reflog",
        "metadata",
    ] {
        let f = Loop::new();
        ignore_generated_output(&f);
        let done = finish_success(&f, |s| {
            let workspace = s.assignment.as_ref().unwrap().workspace.as_ref().unwrap();
            let child = Path::new(&workspace.path);
            match hazard {
                "commit message" | "private reflog" => {
                    let file = if hazard == "commit message" {
                        "COMMIT_EDITMSG"
                    } else {
                        "logs/HEAD"
                    };
                    let admin = git(child, &["rev-parse", "--absolute-git-dir"]);
                    std::fs::write(Path::new(&admin).join(file), "operator notes").unwrap();
                }
                "metadata" => {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(child.join("combined"), std::fs::Permissions::from_mode(0o600)).unwrap();
                }
                "dirty" => {
                    std::fs::write(child.join("precious"), "uncommitted work").unwrap();
                    std::fs::create_dir(child.join("node_modules")).unwrap();
                    std::fs::write(child.join("node_modules/installed"), "ignored").unwrap();
                }
                "moved branch" => {
                    std::fs::write(child.join("precious"), "new work").unwrap();
                    git(child, &["add", "."]);
                    git(child, &["commit", "-qm", "not incorporated"]);
                }
                "locked" => {
                    git(child, &["worktree", "lock", &workspace.path]);
                }
                "nested repository" => {
                    let nested = child.join("node_modules/vendored");
                    std::fs::create_dir_all(&nested).unwrap();
                    git(&nested, &["init", "-q"]);
                    std::fs::write(nested.join("work"), "nested work").unwrap();
                }
                _ => unreachable!(),
            }
        });
        let child = done.assignment.unwrap().workspace.unwrap();
        let repo = Path::new(&f.request.scope.git.as_ref().unwrap().repository);
        let branch = git(repo, &["for-each-ref", &child.reference]);
        assert_eq!(f.store.get_ticket("RT-1").unwrap().ticket.stage, Stage::Done);
        if hazard == "locked" {
            assert!(Path::new(&child.path).exists(), "locked child must be retained");
            assert!(!branch.is_empty(), "branch kept with its worktree");
            assert!(
                done.warnings
                    .iter()
                    .any(|w| w.contains("cleanup failed") && w.contains("RT-2") && w.contains(&child.path)),
                "{:?}",
                done.warnings
            );
        } else {
            assert!(!Path::new(&child.path).exists(), "{hazard}: {:?}", done.warnings);
            assert!(branch.is_empty(), "{hazard} branch deleted");
            assert!(done.warnings.is_empty(), "{hazard}: {:?}", done.warnings);
        }
    }
}

#[test]
fn cleanup_keeps_a_checked_out_ticket_branch_and_a_locked_feature_worktree() {
    let f = Loop::new();
    let elsewhere = f.dir().join("operator-worktree");
    let done = finish_success(&f, |s| {
        let workspace = s.assignment.as_ref().unwrap().workspace.as_ref().unwrap();
        let feature = s.feature.as_ref().unwrap();
        let child = Path::new(&workspace.path);
        let head = git(child, &["rev-parse", "HEAD"]);
        git(child, &["checkout", "-q", "--detach", &head]);
        let short = workspace.reference.strip_prefix("refs/heads/").unwrap();
        git(child, &["worktree", "add", "-q", elsewhere.to_str().unwrap(), short]);
        git(child, &["worktree", "lock", &feature.path]);
    });
    let child = done.assignment.unwrap().workspace.unwrap();
    let feature = done.feature.unwrap();
    let repo = Path::new(&f.request.scope.git.as_ref().unwrap().repository);
    assert_eq!(f.store.get_ticket("RT-1").unwrap().ticket.stage, Stage::Done);
    assert!(!Path::new(&child.path).exists(), "{:?}", done.warnings);
    assert!(!git(repo, &["for-each-ref", &child.reference]).is_empty());
    assert!(elsewhere.join("tracked").is_file());
    assert!(Path::new(&feature.path).exists());
    let short = child.reference.strip_prefix("refs/heads/").unwrap();
    assert!(
        done.warnings.iter().any(|w| w.contains("RT-2") && w.contains(short)),
        "{:?}",
        done.warnings
    );
    assert!(
        done.warnings.iter().any(|w| w.contains(&feature.path)),
        "{:?}",
        done.warnings
    );
}

#[test]
fn completion_leaves_an_unrelated_worktree_whose_folder_is_missing() {
    let f = Loop::new();
    let repo = Path::new(&f.request.scope.git.as_ref().unwrap().repository);
    let (own, unplugged) = (f.dir().join("operator-worktree"), f.dir().join("unplugged"));
    git(
        repo,
        &["worktree", "add", "-q", "-b", "operator", own.to_str().unwrap()],
    );
    std::fs::rename(&own, &unplugged).unwrap();
    let done = finish_success(&f, |_| {});
    assert!(done.warnings.is_empty(), "{:?}", done.warnings);
    std::fs::rename(&unplugged, &own).unwrap();
    assert_eq!(git(&own, &["symbolic-ref", "HEAD"]).trim(), "refs/heads/operator");
    assert!(git(&own, &["status", "--porcelain"]).is_empty());
}

#[test]
fn completion_ends_a_group_whose_own_worktree_folders_are_gone() {
    let f = Loop::new();
    let runtime = f.runtime.clone();
    let probe = move || {
        let group = runtime.snapshot().unwrap();
        std::fs::remove_dir_all(child_path(&group)).unwrap();
        std::fs::remove_dir_all(&group.feature.unwrap().path).unwrap();
    };
    f.runtime.live.lock().unwrap().workspace_cleanup_probe = Some(Arc::new(probe));
    let done = finish_success(&f, |_| {});
    assert_eq!(done.status, GroupStatus::Completed);
    assert!(done.warnings.is_empty(), "{:?}", done.warnings);
    let repo = Path::new(&f.request.scope.git.as_ref().unwrap().repository);
    let child = done.assignment.unwrap().workspace.unwrap();
    let listed = git(repo, &["worktree", "list", "--porcelain"]);
    assert_eq!(listed.matches("worktree ").count(), 1, "{listed}");
    assert!(git(repo, &["for-each-ref", &child.reference]).is_empty());
}

#[test]
#[expect(clippy::too_many_lines)]
fn dismissal_forgets_all_passes_but_never_git_or_durable_settings_and_restart_has_no_execution() {
    let f = Loop::new();
    let settings = f.store.project_execution_settings("RT").unwrap();
    let mut workflow = settings.workflow;
    workflow.ticket[0].targets[0].target = "Durable operator settings".into();
    f.store
        .update_project_execution_settings(forge_core::UpdateProjectExecutionSettings {
            project_prefix: "RT".into(),
            workflow_id: f.store.default_workflow("RT").unwrap().id,
            request_key: "retention-profile".into(),
            expected_revision: settings.revision,
            workflow,
        })
        .unwrap();
    let done = finish_success(&f, |_| {});
    f.until(|_| f.runtime.can_quit());
    let target = GroupTarget {
        group_id: done.id.clone(),
    };
    let prior = AssignmentTarget {
        group_id: done.id.clone(),
        assignment_id: done.assignments[0].id.clone(),
    };
    assert!(
        f.runtime
            .inspect_assignment(InspectAssignment {
                conversation_only: None,
                target: prior.clone(),
                offset: Some(0),
                limit: 50
            })
            .unwrap()
            .total
            > 0
    );
    assert!(
        f.runtime
            .assignment_changes(prior.clone())
            .unwrap()
            .patch
            .contains("combined outcome"),
        "removed worktree must not break exact prior-pass changes"
    );
    // Inspect actual durable writes, including receipts, rather than only a fresh runtime snapshot.
    let db =
        rusqlite::Connection::open_with_flags(f.dir().join("store.sqlite"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let tables: Vec<String> = db
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<std::result::Result<_, _>>()
        .unwrap();
    assert_eq!(
        tables,
        [
            "attachments",
            "comments",
            "dependencies",
            "label_requirements",
            "labels",
            "project_queues",
            "project_repositories",
            "projects",
            "queued_work_groups",
            "receipts",
            "storage_metadata",
            "task_labels",
            "task_sequences",
            "tasks",
            "workflows"
        ],
        "Only existing ticket/profile/storage tables are durable"
    );
    let mut durable_text = String::new();
    for table in tables {
        let mut statement = db.prepare(&format!("SELECT * FROM {table}")).unwrap();
        let columns = statement.column_count();
        let mut rows = statement.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for column in 0..columns {
                if let rusqlite::types::ValueRef::Text(text) | rusqlite::types::ValueRef::Blob(text) =
                    row.get_ref(column).unwrap()
                {
                    durable_text.push_str(&String::from_utf8_lossy(text));
                }
            }
        }
    }
    assert!(durable_text.contains("Durable operator settings"));
    assert!(!durable_text.contains(&done.id));
    assert!(!durable_text.contains(&prior.assignment_id));
    assert!(!durable_text.contains("Implemented."));
    let fresh = Orchestration::with_pi_runtime(
        ForgeStore::open(f.dir().join("store.sqlite")).unwrap(),
        f.agents.clone(),
    );
    assert!(
        fresh.snapshot().is_none(),
        "even an undismissed result is not reconstructed"
    );
    assert!(fresh.snapshot_for_group(target.clone()).is_err());
    let hints = f.runtime.subscribe();
    f.runtime.dismiss_result(target.clone()).unwrap();
    hints.recv_timeout(super::scripted_session::HANG_GUARD).unwrap();
    assert!(f.runtime.snapshot().is_none());
    assert!(f.runtime.snapshot_for_group(target).is_err());
    assert!(
        f.runtime
            .inspect_assignment(InspectAssignment {
                conversation_only: None,
                target: prior,
                offset: Some(0),
                limit: 50
            })
            .is_err()
    );
    let feature = done.feature.unwrap();
    let repo = Path::new(&f.request.scope.git.as_ref().unwrap().repository);
    assert_eq!(git(repo, &["rev-parse", &feature.reference]).trim(), feature.commit);
    let reopened = ForgeStore::open(f.dir().join("store.sqlite")).unwrap();
    assert_eq!(
        reopened.project_execution_settings("RT").unwrap().workflow.ticket[0].targets[0].target,
        "Durable operator settings"
    );
    assert_eq!(reopened.get_ticket("RT-1").unwrap().ticket.stage, Stage::Done);
    let restarted = Orchestration::with_pi_runtime(reopened, f.agents.clone());
    assert!(restarted.snapshot().is_none());
    assert!(restarted.snapshot_for_group(GroupTarget { group_id: done.id }).is_err());
}

#[test]
fn active_and_stopping_groups_cannot_be_dismissed_and_stop_retains_work() {
    let f = Loop::new();
    f.start();
    f.agent.prompt();
    let s = f.runtime.snapshot().unwrap();
    let target = GroupTarget { group_id: s.id.clone() };
    assert!(f.runtime.dismiss_result(target.clone()).is_err());
    let workspace = s.assignment.unwrap().workspace.unwrap();
    std::fs::write(Path::new(&workspace.path).join("precious"), "unfinished").unwrap();
    f.runtime.stop_group(target.clone()).unwrap();
    assert!(f.runtime.dismiss_result(target.clone()).is_err());
    f.agent.dispose();
    f.agent.exit();
    f.until(|s| s.status == GroupStatus::Stopped);
    let plan = f.runtime.inspect_retained_work(target.clone()).unwrap();
    assert!(plan.blocked.contains_key("RT-2"), "{plan:?}");
    assert!(plan.reusable.is_empty());
    f.runtime.dismiss_result(target.clone()).unwrap();
    assert!(f.runtime.inspect_retained_work(target).is_err());
    assert_eq!(
        std::fs::read_to_string(Path::new(&workspace.path).join("precious")).unwrap(),
        "unfinished"
    );
    assert_eq!(
        git(Path::new(&workspace.path), &["rev-parse", &workspace.reference]),
        workspace.commit
    );
}

#[test]
fn dismissing_a_prior_group_does_not_touch_the_new_active_group() {
    let mut f = Loop::new();
    let prior = finish_success(&f, |_| {});
    f.until(|_| f.runtime.can_quit());
    for reference in ["RT-1", "RT-2"] {
        f.store
            .update_ticket(UpdateTicket {
                request_key: None,
                reference: reference.into(),
                expected_revision: f.store.get_ticket(reference).unwrap().ticket.revision,
                input: UpdateTicketInput {
                    stage: Some(Stage::Todo),
                    title: None,
                    description: None,
                    parent_ref: None,
                    label_ids: None,
                },
            })
            .unwrap();
    }
    f.request.scope.git.as_mut().unwrap().feature_branch = "feature/next".into();
    // The next assignment has no scripted session; ordinary startup failure remains live attention.
    let next = f.start();
    f.until(|s| s.status == GroupStatus::Attention);
    let old_target = GroupTarget {
        group_id: prior.id.clone(),
    };
    assert_eq!(
        f.runtime.snapshot_for_group(old_target.clone()).unwrap().started_at,
        prior.started_at
    );
    assert!(
        chrono::DateTime::parse_from_rfc3339(&prior.started_at).unwrap()
            < chrono::DateTime::parse_from_rfc3339(&next.started_at).unwrap()
    );
    // An ended group records when it ended; a live group has no end time.
    let ended_at = f
        .runtime
        .snapshot_for_group(old_target.clone())
        .unwrap()
        .ended_at
        .unwrap();
    assert!(
        chrono::DateTime::parse_from_rfc3339(&ended_at).unwrap()
            >= chrono::DateTime::parse_from_rfc3339(&prior.started_at).unwrap()
    );
    assert!(f.runtime.snapshot().unwrap().ended_at.is_none());
    assert_eq!(
        f.runtime.retained_results().iter().map(|s| &s.id).collect::<Vec<_>>(),
        [&prior.id]
    );
    f.runtime.dismiss_result(old_target.clone()).unwrap();
    assert!(f.runtime.snapshot_for_group(old_target).is_err());
    assert!(f.runtime.retained_results().is_empty());
    assert_eq!(f.runtime.snapshot().unwrap().id, next.id);
    assert!(
        f.runtime
            .dismiss_result(GroupTarget {
                group_id: next.id.clone()
            })
            .is_err()
    );
    f.runtime.stop_group(GroupTarget { group_id: next.id }).unwrap();
    f.until(|s| s.status == GroupStatus::Stopped);
    let repo = Path::new(&f.request.scope.git.as_ref().unwrap().repository);
    let prior_feature = prior.feature.unwrap();
    assert_eq!(
        git(repo, &["rev-parse", &prior_feature.reference]).trim(),
        prior_feature.commit
    );
}

#[test]
fn stage_conflicts_are_partial_completion_warnings_not_code_failure_or_overwrites() {
    for conflict in ["RT-1", "RT-2"] {
        let f = Loop::new();
        let review = reviewed_workflow(&f);
        let store = f.store.clone();
        f.runtime.live.lock().unwrap().publication_probe = Some(Arc::new(runtime::PublicationProbe {
            admitted: Some(Box::new(move || {
                store
                    .update_ticket(UpdateTicket {
                        request_key: None,
                        reference: conflict.into(),
                        expected_revision: store.get_ticket(conflict).unwrap().ticket.revision,
                        input: UpdateTicketInput {
                            stage: Some(Stage::Todo),
                            title: None,
                            description: None,
                            parent_ref: None,
                            label_ids: None,
                        },
                    })
                    .unwrap();
            })),
            ..Default::default()
        }));
        integrate(&f, true);
        let delivered = input(&review);
        let edited = f.store.get_ticket(conflict).unwrap();
        assert_eq!(edited.ticket.stage, Stage::Todo);
        if conflict == "RT-2" {
            assert!(
                f.runtime
                    .snapshot()
                    .unwrap()
                    .warnings
                    .iter()
                    .any(|w| w.contains("observed stage Todo") && w.contains(conflict))
            );
        }
        let before = f.runtime.snapshot().unwrap();
        let feature = before.feature.unwrap();
        play(&review, delivered, "", Some(report("approved", "Fine.")), |_| {});
        released(&review);
        let done = f.until(|s| s.status == GroupStatus::Completed && !s.finishing_cleanup);
        assert!(
            done.warnings
                .iter()
                .any(|w| w.contains("Completion warning") && w.contains(conflict))
        );
        assert_eq!(
            f.store.get_ticket(conflict).unwrap().ticket.revision,
            edited.ticket.revision
        );
        assert_eq!(f.store.get_ticket(conflict).unwrap().ticket.stage, Stage::Todo);
        let other = if conflict == "RT-1" { "RT-2" } else { "RT-1" };
        assert_eq!(f.store.get_ticket(other).unwrap().ticket.stage, Stage::Done);
        // Completion removes the feature worktree; the accepted code stays on its branch.
        let repo = Path::new(&f.request.scope.git.as_ref().unwrap().repository);
        assert_eq!(git(repo, &["rev-parse", &feature.reference]).trim(), feature.commit);
        git(repo, &["cat-file", "-e", &format!("{}:combined", feature.reference)]);
        assert!(done.assignments.iter().all(|a| a.root == RootState::Exited));
        let target = GroupTarget {
            group_id: done.id.clone(),
        };
        let after = f.runtime.stop_group(target).unwrap();
        assert_eq!(
            after.status,
            GroupStatus::Completed,
            "late Stop cannot turn accepted code into failure"
        );
        let assignment_id = after.assignments.last().unwrap().id.clone();
        assert!(
            f.runtime
                .stop_assignment(AssignmentTarget {
                    group_id: done.id.clone(),
                    assignment_id: assignment_id.clone()
                })
                .is_err()
        );
        assert!(
            f.runtime
                .authorize_attempt(AuthorizeAttempt {
                    target: AssignmentTarget {
                        group_id: done.id,
                        assignment_id
                    },
                    expected_input_revision: 0
                })
                .is_err()
        );
        f.runtime.begin_shutdown();
        f.until(|_| f.runtime.can_quit());
    }
}

/// The combined Review approves, so only its root's exit stands between the group and completion.
fn approved_before_root_exit(f: &Loop) -> ScriptedWire {
    let review = reviewed_workflow(f);
    integrate(f, true);
    play(&review, input(&review), "", Some(report("approved", "Fine.")), |_| {});
    f.until(|s| {
        s.workflow_lanes
            .iter()
            .any(|l| l.part == WorkflowPart::Combined && l.step.is_none())
    });
    review
}

#[test]
fn a_group_paused_by_quitting_completes_only_after_resume() {
    let f = Loop::new();
    let review = approved_before_root_exit(&f);
    let runtime = f.runtime.clone();
    f.runtime.live.lock().unwrap().shutdown_probe = Some(Arc::new(move || {
        // Hold normal quit immediately after admission, letting the completion worker compete.
        let hints = runtime.subscribe();
        loop {
            let status = runtime.snapshot().unwrap().status;
            if matches!(
                status,
                GroupStatus::Pausing | GroupStatus::Paused | GroupStatus::Completed
            ) {
                assert_ne!(
                    status,
                    GroupStatus::Completed,
                    "normal quit was admitted before success bookkeeping"
                );
                break;
            }
            hints.recv_timeout(super::scripted_session::HANG_GUARD).unwrap();
        }
    }));
    f.runtime.begin_shutdown();
    f.runtime.live.lock().unwrap().shutdown_probe = None;
    released(&review);
    let group = f.until(|s| s.status == GroupStatus::Paused);
    assert_eq!(f.store.get_ticket("RT-1").unwrap().ticket.stage, Stage::InProgress);
    assert_eq!(f.store.get_ticket("RT-2").unwrap().ticket.stage, Stage::Done);
    f.runtime.cancel_shutdown();
    f.runtime.resume_group(GroupTarget { group_id: group.id }).unwrap();
    f.until(|s| s.status == GroupStatus::Completed && !s.finishing_cleanup);
    assert_eq!(f.store.get_ticket("RT-1").unwrap().ticket.stage, Stage::Done);
}

#[test]
fn stop_before_last_root_exit_prevents_success_bookkeeping_after_the_combined_workflow_is_done() {
    let f = Loop::new();
    let review = approved_before_root_exit(&f);
    let before = f.runtime.snapshot().unwrap();
    assert_eq!(before.status, GroupStatus::Running);
    let head = before.feature.unwrap();
    f.runtime.stop_group(GroupTarget { group_id: before.id }).unwrap();
    released(&review);
    f.until(|s| s.status == GroupStatus::Stopped);
    assert_eq!(f.store.get_ticket("RT-1").unwrap().ticket.stage, Stage::InProgress);
    assert_eq!(f.store.get_ticket("RT-2").unwrap().ticket.stage, Stage::Done);
    assert_eq!(git(Path::new(&head.path), &["rev-parse", "HEAD"]), head.commit);
}

#[test]
fn post_acceptance_cleanup_keeps_ownership_without_blocking_live_controls() {
    let f = Loop::new();
    let (entered, wait) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    let (timely, observed) = mpsc::channel();
    let resume = Mutex::new(resume);
    f.runtime.live.lock().unwrap().workspace_cleanup_probe = Some(Arc::new(move || {
        entered.send(()).unwrap();
        let responsive = resume.lock().unwrap().recv_timeout(Duration::from_secs(3)).is_ok();
        timely.send(responsive).unwrap();
    }));
    let runtime = f.runtime.clone();
    let request = f.request.clone();
    let observer = std::thread::spawn(move || {
        wait.recv_timeout(Duration::from_secs(30)).unwrap();
        let group = runtime.snapshot().unwrap();
        let target = GroupTarget {
            group_id: group.id.clone(),
        };
        assert!(group.finishing_cleanup);
        let stopped = runtime.stop_group(target.clone()).unwrap();
        let owned = runtime
            .prepare_launch(request)
            .unwrap_err()
            .message
            .contains("finishing cleanup")
            && runtime.dismiss_result(target).is_err();
        runtime.begin_shutdown();
        let quit = runtime.can_quit();
        let _ = release.send(());
        (group.status, stopped.status, owned, quit)
    });
    let done = finish_success(&f, |_| {});
    let observation = observer.join().unwrap();
    assert!(
        observed.recv().unwrap(),
        "snapshot/Stop/quit blocked behind checkout cleanup"
    );
    assert_eq!(
        observation,
        (GroupStatus::Completed, GroupStatus::Completed, true, false)
    );
    f.until(|_| f.runtime.can_quit());
    assert_eq!(f.runtime.snapshot().unwrap().id, done.id);
    assert!(!f.runtime.live.lock().unwrap().groups[&done.id].repository.is_some());
    assert!(!f.runtime.snapshot().unwrap().finishing_cleanup);
}

#[test]
fn combined_briefings_name_the_base_branch_and_ticket_briefings_do_not() {
    let f = Loop::standalone();
    let review = reviewed_workflow(&f);
    f.start();
    let ticket = input(&f.agent);
    assert!(!ticket.1.contains("Base branch:"), "{}", ticket.1);
    play(&f.agent, ticket, "", Some(report("done", "Implemented.")), |_| {});
    f.until(|s| s.integrated.len() == 1);
    released(&f.agent);
    let (_, combined) = input(&review);
    let lines: Vec<&str> = combined.lines().collect();
    let branch = lines.iter().position(|l| l.starts_with("Branch: ")).unwrap();
    assert_eq!(lines[branch + 1], "Base branch: main", "{combined}");
    review.exit();
}
