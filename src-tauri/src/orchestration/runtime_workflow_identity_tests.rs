//! Work group identity that outlasts Forge: a second runtime recognizes the worktrees from recorded facts alone.
use super::super::{runtime::identity, workspaces};
use super::workflow::{Engine, commit, implement_and_review, input, play, released, report, stop, turn};
use super::*;

/// A stopped group with a feature worktree and RT-2's worktree, holding one commit.
fn stopped() -> (Engine, GroupSnapshot) {
    let f = Engine::new(implement_and_review());
    let implement = f.agents.wire(Some("RT-2:Implement"));
    let review = f.agents.wire(Some("RT-2:Review"));
    f.start();
    let first = input(&implement);
    play(&implement, first, "", Some(report("done", "Done.")), |w| {
        commit(w, "a.txt", "a\n")
    });
    input(&review);
    stop(&f, &[&implement, &review]);
    let group = f.runtime.live.lock().unwrap().current().unwrap().snapshot.clone();
    (f, group)
}

/// Replaces the runtime with a new one that knows the group only from its snapshot and its record as JSON.
fn reopen(f: &mut Engine, group: &GroupSnapshot) {
    let (saved, snapshot) = {
        let live = f.runtime.live.lock().unwrap();
        let group = &live.groups[&group.id];
        let record = group.repository.as_ref().unwrap().record().unwrap();
        (serde_json::to_string(&record).unwrap(), group.snapshot.clone())
    };
    let mut runtime = Orchestration::with_pi_runtime(f.store.clone(), f.agents.clone());
    runtime.desktop_path = f.runtime.desktop_path.clone();
    runtime.agent_cli = f.runtime.agent_cli.clone();
    f.0.runtime = runtime;
    let mut restored = super::super::runtime::Group::new(snapshot);
    restored.worker_finished = true;
    restored.repository = Some(Arc::new(workspaces::Repository::restore(
        serde_json::from_str(&saved).unwrap(),
    )));
    f.runtime.live.lock().unwrap().admit(restored);
}

fn inspect(f: &Engine, group: &GroupSnapshot) -> RetainedWorkPlan {
    let target = GroupTarget {
        group_id: group.id.clone(),
    };
    f.runtime.inspect_retained_work(target).unwrap()
}

#[test]
fn a_second_runtime_continues_the_untouched_worktrees_to_completion() {
    let (mut f, group) = stopped();
    reopen(&mut f, &group);
    // A record taken from a rebuilt runtime is as good as the first one.
    reopen(&mut f, &group);
    let plan = inspect(&f, &group);
    assert!(plan.problems.is_empty() && plan.blocked.is_empty(), "{plan:?}");
    assert!(plan.reusable.contains_key("RT-2"), "{plan:?}");
    // Used once, the rebuilt ownership can be recorded again.
    reopen(&mut f, &group);

    let implement = f.agents.wire(Some("RT-2:Implement"));
    let review = f.agents.wire(Some("RT-2:Review"));
    let plan = inspect(&f, &group);
    let target = GroupTarget {
        group_id: group.id.clone(),
    };
    f.runtime.continue_retained_work(target, plan).unwrap();
    turn(&implement, "", Some(report("done", "Again.")), |w| {
        commit(w, "b.txt", "b\n")
    });
    turn(&review, "", Some(report("approved", "Fine.")), |_| {});
    released(&implement);
    released(&review);
    f.disposed();
    assert!(f.feature_has("a.txt") && f.feature_has("b.txt"));
}

#[test]
fn a_second_runtime_refuses_a_changed_worktree_and_names_the_reason() {
    type Change = fn(&Path, &Path);
    let changes: [(&str, Change); 6] = [
        ("was replaced", |_, path| {
            // The same files at the same path, still registered: only the directory itself is another one.
            let aside = path.with_extension("aside");
            std::fs::rename(path, &aside).unwrap();
            std::fs::create_dir(path).unwrap();
            for entry in std::fs::read_dir(&aside).unwrap() {
                let entry = entry.unwrap();
                std::fs::rename(entry.path(), path.join(entry.file_name())).unwrap();
            }
        }),
        ("was replaced", |_, path| {
            let aside = path.with_extension("aside");
            std::fs::rename(path, &aside).unwrap();
            std::os::unix::fs::symlink(&aside, path).unwrap();
        }),
        ("was moved or removed", |repo, path| {
            let moved = path.with_extension("moved");
            git(
                repo,
                &["worktree", "move", path.to_str().unwrap(), moved.to_str().unwrap()],
            );
        }),
        ("is locked", |repo, path| {
            git(repo, &["worktree", "lock", path.to_str().unwrap()]);
        }),
        ("is no longer registered", |_, path| {
            let admin = git(path, &["rev-parse", "--absolute-git-dir"]);
            std::fs::remove_dir_all(admin).unwrap();
        }),
        ("is no longer on branch", |_, path| {
            git(path, &["switch", "--detach"]);
        }),
    ];
    std::thread::scope(|scope| {
        for (reason, change) in changes {
            scope.spawn(move || {
                let (mut f, group) = stopped();
                reopen(&mut f, &group);
                let ticket = group.retained_candidates["RT-2"].workspace.clone().unwrap().path;
                let feature = group.feature.clone().unwrap().path;
                for path in [&ticket, &feature] {
                    change(f.repository(), Path::new(path));
                }
                let plan = inspect(&f, &group);
                for (who, path) in [("RT-2: ", &ticket), ("Retained feature: ", &feature)] {
                    assert!(
                        plan.problems
                            .iter()
                            .any(|p| p.starts_with(who) && p.contains(reason) && p.contains(path)),
                        "{who}{reason}: {plan:?}"
                    );
                }
            });
        }
    });
}

#[test]
fn a_second_runtime_refuses_a_replaced_repository() {
    let (mut f, group) = stopped();
    reopen(&mut f, &group);
    let common = f.repository().join(".git");
    let aside = f.repository().join("aside");
    std::fs::rename(&common, &aside).unwrap();
    std::fs::create_dir(&common).unwrap();
    for entry in std::fs::read_dir(&aside).unwrap() {
        let entry = entry.unwrap();
        std::fs::rename(entry.path(), common.join(entry.file_name())).unwrap();
    }
    let plan = inspect(&f, &group);
    assert!(
        plan.problems.iter().any(|p| p.contains("repository identity changed")),
        "{plan:?}"
    );
}

#[test]
fn ids_hold_nothing_a_later_launch_can_repeat_and_name_branches() {
    let id = identity();
    assert_eq!(uuid::Uuid::parse_str(&id).unwrap().get_version_num(), 4, "{id}");
    assert_ne!(id, identity());
    git(
        Path::new("."),
        &["check-ref-format", "--branch", &format!("forge/{id}/RT-2")],
    );
}
