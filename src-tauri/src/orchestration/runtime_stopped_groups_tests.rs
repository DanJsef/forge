//! Stopped work groups survive Forge closing, and one that was running when Forge ended without a pause or a stop
//! comes back stopped from its last save (ADR 0020). A crash is a second runtime on the data folder of a running one.
use super::group_pause::{implement_only, interrupted, paused, target, work};
use super::saved_groups::{open, reopen, saved, shown};
use super::workflow::{Engine, commit, implement_and_review, input, play, released, report, stop, turn, worktree};
use super::workflow_restart::restart;
use super::*;
use std::time::{Duration, Instant};

/// Forge ends without closing normally once its last save satisfies `kept`, and opens again.
#[track_caller]
fn crash(f: &mut Engine, kept: impl Fn(&GroupSnapshot) -> bool) -> GroupSnapshot {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        open(f);
        if let Some(group) = f.runtime.snapshot().filter(&kept) {
            return group;
        }
        assert!(Instant::now() < deadline, "never saved: {:?}", f.runtime.snapshot());
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_stopped_group_is_there_after_reopening_and_its_work_continues() {
    let mut f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    turn(&implementer, "", Some(report("done", "Built.")), |w| {
        commit(w, "a.txt", "a")
    });
    input(&reviewer);
    stop(&f, &[&implementer, &reviewer]);
    let before = shown(&f);

    reopen(&mut f);
    reopen(&mut f);
    assert_eq!(shown(&f), before);
    let group = f.runtime.snapshot().unwrap();
    assert_eq!(group.status, GroupStatus::Stopped);
    assert!(!group.closed_unexpectedly);

    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    let (plan, _) = restart(&f);
    assert!(plan.reusable.contains_key("RT-2"), "{plan:?}");
    turn(&implementer, "", Some(report("done", "Again.")), |w| {
        assert!(w.join("a.txt").exists(), "in its retained worktree");
        commit(w, "b.txt", "b")
    });
    // The new group's saved copy has taken over from the one it continues.
    reopened_groups(&f, 1);
    turn(&reviewer, "", Some(report("approved", "Fine.")), |_| {});
    released(&implementer);
    released(&reviewer);
    f.disposed();
    assert!(f.feature_has("a.txt") && f.feature_has("b.txt"));
    assert_eq!(saved(&f), 0);
}

/// Waits until opening Forge now would list this many groups.
#[track_caller]
fn reopened_groups(f: &Engine, count: usize) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Orchestration::with_pi_runtime(f.store.clone(), f.agents.clone())
        .current_groups()
        .len()
        != count
        || saved(f) != count
    {
        assert!(Instant::now() < deadline, "{} saved", saved(f));
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_group_running_when_forge_crashed_comes_back_stopped_and_can_be_continued() {
    let mut f = Engine::new(implement_and_review());
    let third = f.add_child("Third");
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    let other = f.agents.wire(Some(&format!("{third}:Implement")));
    f.start();
    turn(&implementer, "", Some(report("done", "Built.")), |w| {
        commit(w, "a.txt", "a")
    });
    turn(&reviewer, "", Some(report("approved", "Fine.")), |_| {});
    let briefing = input(&other);
    work(&other, &briefing, "other-session");
    released(&implementer);
    released(&reviewer);
    commit(&worktree(&briefing.1), "b.txt", "b");

    let group = crash(&mut f, |s| s.integrated.len() == 1);
    assert_eq!(group.status, GroupStatus::Stopped);
    assert!(group.closed_unexpectedly);
    assert!(group.attention[0].contains("did not close normally"), "{group:?}");
    assert!(group.ended_at.is_some());
    assert!(group.assignments.iter().all(|a| a.root.is_released()), "{group:?}");

    let implement = f.agents.wire(Some(&format!("{third}:Implement")));
    let review = f.agents.wire(Some(&format!("{third}:Review")));
    let (plan, next) = restart(&f);
    assert_eq!(plan.integrated, ["RT-2"]);
    assert!(!next.closed_unexpectedly && next.attention.is_empty(), "{next:?}");
    turn(&implement, "", Some(report("done", "Again.")), |w| {
        assert!(w.join("b.txt").exists(), "commits since the last save are kept");
        commit(w, "c.txt", "c")
    });
    turn(&review, "", Some(report("approved", "Fine.")), |_| {});
    released(&implement);
    released(&review);
    f.disposed();
    assert!(f.feature_has("a.txt") && f.feature_has("b.txt") && f.feature_has("c.txt"));
    assert_eq!(saved(&f), 0);
}

#[test]
fn a_group_stopped_before_its_newest_run_was_saved_comes_back_after_a_crash() {
    let mut f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    let briefing = input(&implementer);
    let running = f.runtime.clone();
    crash(&mut f, |s| s.assignments.len() == 1);
    f.0.runtime = running.clone();

    // Another group's save keeps this one waiting.
    let saving = running.saved.begin();
    play(&implementer, briefing, "", Some(report("done", "Built.")), |w| {
        commit(w, "a.txt", "a")
    });
    input(&reviewer);
    running.stop_group(target(&f)).unwrap();
    open(&mut f);
    assert_eq!(f.runtime.unreadable_groups().len(), 0);
    let group = f.runtime.snapshot().unwrap();
    assert_eq!(group.status, GroupStatus::Stopped);
    assert_eq!(group.assignments.len(), 2);

    drop(saving);
    f.0.runtime = running;
    stop(&f, &[&implementer, &reviewer]);
}

#[test]
fn uncommitted_changes_still_refuse_continuing_after_a_crash() {
    let mut f = Engine::new(implement_only());
    let agent = f.agents.wire(None);
    f.start();
    let briefing = input(&agent);
    work(&agent, &briefing, "session-1");
    std::fs::write(worktree(&briefing.1).join("half.txt"), "half").unwrap();
    crash(&mut f, |s| !s.assignments.is_empty());
    let plan = f.runtime.inspect_retained_work(target(&f)).unwrap();
    assert!(plan.problems.is_empty() && plan.reusable.is_empty(), "{plan:?}");
    assert!(plan.blocked.contains_key("RT-2"), "{plan:?}");
}

#[test]
fn a_group_paused_before_a_crash_comes_back_paused_and_resumes() {
    let mut f = Engine::new(implement_only());
    let agent = f.agents.wire(None);
    f.start();
    let briefing = input(&agent);
    work(&agent, &briefing, "session-1");
    f.until(|s| s.assignment.as_ref().unwrap().activity == "tool_started");
    f.runtime.pause_group(target(&f)).unwrap();
    interrupted(&agent);
    paused(&f);

    open(&mut f);
    let group = f.runtime.snapshot().unwrap();
    assert_eq!(group.status, GroupStatus::Paused);
    assert!(!group.closed_unexpectedly && group.attention.is_empty(), "{group:?}");
    let agent = f.agents.wire(None);
    f.runtime.resume_group(target(&f)).unwrap();
    turn(&agent, &briefing.1, Some(report("done", "Built.")), |w| {
        commit(w, "a.txt", "a")
    });
    released(&agent);
    f.disposed();
}

#[test]
fn a_save_begun_before_a_pause_does_not_replace_the_paused_copy() {
    let mut f = Engine::new(implement_only());
    let agent = f.agents.wire(None);
    let (entered, enter) = std::sync::mpsc::channel();
    let (release, resume) = std::sync::mpsc::channel::<()>();
    let resume = Mutex::new(resume);
    f.runtime.live.lock().unwrap().before_milestone_save = Some(Arc::new(move || {
        entered.send(()).unwrap();
        let _ = resume.lock().unwrap().recv();
    }));
    f.start();
    enter.recv_timeout(Duration::from_secs(20)).unwrap();
    work(&agent, &input(&agent), "session-1");
    f.until(|s| s.assignment.as_ref().unwrap().activity == "tool_started");
    f.runtime.pause_group(target(&f)).unwrap();
    interrupted(&agent);
    paused(&f);

    release.send(()).unwrap();
    // Long enough for the held save to be written, were it not dropped.
    std::thread::sleep(Duration::from_millis(300));
    open(&mut f);
    let group = f.runtime.snapshot().unwrap();
    assert_eq!(group.status, GroupStatus::Paused);
    assert!(!group.closed_unexpectedly, "{group:?}");
}

#[test]
fn a_dismissed_group_does_not_come_back_after_a_crash_or_a_stop() {
    let mut f = Engine::new(implement_only());
    let agent = f.agents.wire(None);
    f.start();
    work(&agent, &input(&agent), "session-1");
    let running = f.runtime.clone();
    crash(&mut f, |s| s.assignments.iter().any(|a| a.activity == "root exited"));
    f.runtime.dismiss_result(target(&f)).unwrap();
    assert_eq!(saved(&f), 0);
    open(&mut f);
    assert!(f.runtime.snapshot().is_none());

    f.0.runtime = running;
    stop(&f, &[&agent]);
    f.runtime.dismiss_result(target(&f)).unwrap();
    open(&mut f);
    assert!(f.runtime.snapshot().is_none());
}

/// A process that outlives the crash until it is killed.
struct Leftover(std::process::Child);
impl Leftover {
    fn end(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
impl Drop for Leftover {
    fn drop(&mut self) {
        self.end();
    }
}

#[test]
fn continuing_after_a_crash_waits_until_its_agents_have_exited() {
    let mut f = Engine::new(implement_only());
    let mut leftover = Leftover(std::process::Command::new("sleep").arg("600").spawn().unwrap());
    *f.agents.process.lock().unwrap() = Some(leftover.0.id());
    let agent = f.agents.wire(None);
    f.start();
    work(&agent, &input(&agent), "session-1");
    crash(&mut f, |s| s.assignments.iter().any(|a| a.activity == "root exited"));
    *f.agents.process.lock().unwrap() = None;

    let refused = |f: &Engine| {
        let plan = f.runtime.inspect_retained_work(target(f)).unwrap();
        assert!(f.runtime.continue_retained_work(target(f), plan.clone()).is_err());
        plan.problems
    };
    let problems = refused(&f);
    assert_eq!(problems.len(), 1, "{problems:?}");
    let process = format!("process {}", leftover.0.id());
    assert!(
        problems[0].contains("still running") && problems[0].contains(&process),
        "{problems:?}"
    );
    assert!(leftover.0.try_wait().unwrap().is_none(), "Forge does not end it");

    leftover.end();
    let agent = f.agents.wire(None);
    restart(&f);
    input(&agent);
    stop(&f, &[&agent]);
}

#[test]
fn a_group_replaced_by_a_fresh_start_of_its_ticket_stays_replaced_after_reopening() {
    let mut f = Engine::new(implement_only());
    let agent = f.agents.wire(None);
    f.start();
    work(&agent, &input(&agent), "session-1");
    let first = crash(&mut f, |s| s.assignments.iter().any(|a| a.activity == "root exited")).id;
    f.0.request.scope.git.as_mut().unwrap().feature_branch = "feature/again".into();
    for reference in ["RT-1", "RT-2"] {
        f.store
            .update_ticket(forge_core::UpdateTicket {
                request_key: None,
                reference: reference.into(),
                expected_revision: f.store.get_ticket(reference).unwrap().ticket.revision,
                input: forge_core::UpdateTicketInput {
                    stage: Some(Stage::Todo),
                    title: None,
                    description: None,
                    parent_ref: None,
                    label_ids: None,
                },
            })
            .unwrap();
    }
    let agent = f.agents.wire(None);
    f.start();
    input(&agent);
    stop(&f, &[&agent]);
    let second = target(&f).group_id;

    reopen(&mut f);
    let ids = |groups: Vec<GroupSnapshot>| groups.into_iter().map(|g| g.id).collect::<Vec<_>>();
    assert_eq!(ids(f.runtime.current_groups()), [second]);
    let replaced = f.runtime.retained_results();
    assert!(!replaced[0].closed_unexpectedly, "it no longer needs attention");
    assert_eq!(ids(replaced), [first]);
}

#[test]
fn a_running_group_that_cannot_be_saved_warns_and_runs_on() {
    let f = Engine::new(implement_only());
    // A file where the folder belongs.
    std::fs::write(super::saved_groups::folder(&f), "").unwrap();
    let agent = f.agents.wire(None);
    f.start();
    let given = input(&agent);
    let group = f.until(|s| !s.warnings.is_empty());
    assert!(group.warnings[0].contains("could not be saved"), "{:?}", group.warnings);
    assert_ne!(group.status, GroupStatus::Attention);
    std::fs::remove_file(super::saved_groups::folder(&f)).unwrap();
    f.until(|s| s.warnings.is_empty());
    play(&agent, given, "", Some(report("done", "Built.")), |w| {
        commit(w, "a.txt", "a")
    });
    released(&agent);
    f.disposed();
}
