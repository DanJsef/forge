//! Start runs work groups on the workflow engine: preparation checks every step, and the default workflow runs end
//! to end.
use super::super::scripted_session::ScriptedWire;
use super::neutral::NeutralFixture;
use super::workflow::{Engine, commit, implement_and_review, input, play, released, report, turn};
use super::*;

/// The frozen profile an assignment launched with, by its agent label.
fn launched_profile(f: &Engine, role: &str) -> EffectiveProfile {
    let state = f.runtime.live.lock().unwrap();
    let group = &state.current().unwrap().snapshot;
    group
        .iter_assignments()
        .find(|a| a.profile.label == role)
        .unwrap_or_else(|| panic!("no {role} assignment"))
        .profile
        .clone()
}

#[test]
fn preparation_checks_every_step_and_each_launches_with_its_own_selections() {
    let mut steps = implement_and_review();
    steps[1].reasoning = Some("high".into());
    let f = Engine::new(steps);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    let group = f.start();
    let checked: Vec<_> = group
        .native
        .profiles
        .iter()
        .map(|p| (p.label.as_str(), p.reasoning.as_deref()))
        .collect();
    assert_eq!(
        checked,
        [
            ("Ticket · Implement", Some("low")),
            ("Ticket · Review", Some("high")),
            ("Integration · Merger", Some("low")),
        ],
        "one preflight per step and the Merger, none per fixed role"
    );

    turn(&implementer, "", Some(report("done", "Added feature.txt.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    turn(&reviewer, "", Some(report("approved", "Fine.")), |_| {});
    assert_eq!(launched_profile(&f, "Review").reasoning.as_deref(), Some("high"));
    assert_eq!(launched_profile(&f, "Implement").reasoning.as_deref(), Some("low"));
    released(&implementer);
    released(&reviewer);
    f.until(|s| s.status == GroupStatus::Completed);
}

#[test]
fn the_default_workflow_runs_end_to_end() {
    let f = NeutralFixture::new();
    f.runtime.live.lock().unwrap().automatic_continuation_limit = None;
    let f = Engine(f);
    let implement = f.agents.wire(Some("RT-2:Implement"));
    let verify = f.agents.wire(Some("feature:Verify"));
    let standards = f.agents.wire(Some("feature:Review · Standards"));
    let spec = f.agents.wire(Some("feature:Review · Spec"));
    let ponytail = f.agents.wire(Some("feature:Ponytail"));
    let fix = f.agents.wire(Some("feature:Fix"));
    let shipping = f.agents.wire(Some("feature:Ponytail"));
    f.start();

    let briefing = turn(&implement, "", Some(report("done", "Implemented.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    assert!(briefing.contains("Implement the ticket with /tdd"), "{briefing}");
    f.until(|s| s.integrated.len() == 1);
    released(&implement);

    let verified = turn(&verify, "", Some(report("passed", "Every suite passed.")), |_| {});
    assert!(verified.contains("Run the full suites."), "{verified}");
    released(&verify);
    let lanes = f.until(|s| s.workflow_lanes.iter().any(|l| l.step.as_deref() == Some("Review")));
    let shown: Vec<_> = lanes
        .workflow_lanes
        .iter()
        .map(|l| (l.part, l.ticket_ref.as_str(), l.step.as_deref()))
        .collect();
    assert_eq!(
        shown,
        [
            (WorkflowPart::Ticket, "RT-2", None),
            (WorkflowPart::Combined, "RT-1", Some("Review"))
        ],
        "the live view sees each lane's current step"
    );
    let parts: Vec<_> = lanes
        .assignments
        .iter()
        .filter(|a| ["Implement", "Verify"].contains(&a.label.as_str()))
        .map(|a| (a.label.as_str(), a.part))
        .collect();
    assert_eq!(
        parts,
        [
            ("Implement", Some(WorkflowPart::Ticket)),
            ("Verify", Some(WorkflowPart::Combined))
        ],
        "each agent's summary names its part"
    );
    let (standards_input, spec_input) = (input(&standards), input(&spec));
    play(
        &standards,
        standards_input,
        "",
        Some(report("approved", "Standards hold.")),
        |_| {},
    );
    play(&spec, spec_input, "", Some(report("approved", "Spec met.")), |_| {});
    released(&standards);
    released(&spec);
    turn(
        &ponytail,
        "",
        Some(report("changes_required", "Inline the helper.")),
        |_| {},
    );
    released(&ponytail);
    let fixing = turn(&fix, "", Some(report("fixed", "Inlined.")), |w| {
        commit(w, "fix.txt", "fix\n")
    });
    assert!(
        fixing.contains("Inline the helper."),
        "Fix gets Ponytail's findings: {fixing}"
    );
    turn(&shipping, "", Some(report("ship", "Ship.")), |w| {
        assert!(w.join("fix.txt").exists(), "Ponytail reviews the fix")
    });
    released(&fix);
    released(&shipping);

    let done = f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(done.integrated.len(), 1);
    let mut launched: Vec<_> = f.agents.launches().into_iter().map(|(_, role)| role).collect();
    // The parallel Review targets launch on their own threads, in either order.
    launched[2..4].sort();
    assert_eq!(
        launched,
        [
            "Implement",
            "Verify",
            "Review · Spec",
            "Review · Standards",
            "Ponytail",
            "Fix",
            "Ponytail"
        ]
    );
    assert_eq!(f.store.get_ticket("RT-2").unwrap().ticket.stage, Stage::Done);
}

#[test]
fn a_failed_verify_is_repaired_and_reverified_before_review_and_ponytail() {
    let f = NeutralFixture::new();
    f.runtime.live.lock().unwrap().automatic_continuation_limit = None;
    let f = Engine(f);
    let implement = f.agents.wire(Some("RT-2:Implement"));
    let failing = f.agents.wire(Some("feature:Verify"));
    let repair = f.agents.wire(Some("feature:Repair"));
    let passing = f.agents.wire(Some("feature:Verify"));
    let standards = f.agents.wire(Some("feature:Review · Standards"));
    let spec = f.agents.wire(Some("feature:Review · Spec"));
    let ponytail = f.agents.wire(Some("feature:Ponytail"));
    f.start();

    turn(&implement, "", Some(report("done", "Implemented.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    f.until(|s| s.integrated.len() == 1);
    released(&implement);
    turn(&failing, "", Some(report("failed", "suite_x fails.")), |_| {});
    released(&failing);
    let repairing = turn(&repair, "", Some(report("fixed", "Fixed suite_x.")), |w| {
        commit(w, "repair.txt", "repair\n")
    });
    assert!(
        repairing.contains("suite_x fails."),
        "Repair gets Verify's failures: {repairing}"
    );
    assert!(
        !repairing.contains("Run the full suites"),
        "Verify reruns them: {repairing}"
    );
    turn(&passing, "", Some(report("passed", "Every suite passed.")), |w| {
        assert!(w.join("repair.txt").exists(), "Verify reruns on the repair")
    });
    released(&passing);
    let (standards_input, spec_input) = (input(&standards), input(&spec));
    play(
        &standards,
        standards_input,
        "",
        Some(report("approved", "Standards hold.")),
        |_| {},
    );
    play(&spec, spec_input, "", Some(report("approved", "Spec met.")), |_| {});
    released(&standards);
    released(&spec);
    turn(&ponytail, "", Some(report("ship", "Ship.")), |_| {});
    released(&repair);
    released(&ponytail);

    f.until(|s| s.status == GroupStatus::Completed);
    let mut launched: Vec<_> = f.agents.launches().into_iter().map(|(_, role)| role).collect();
    // The parallel Review targets launch on their own threads, in either order.
    launched[4..6].sort();
    assert_eq!(
        launched,
        [
            "Implement",
            "Verify",
            "Repair",
            "Verify",
            "Review · Spec",
            "Review · Standards",
            "Ponytail"
        ],
        "Review runs on the repaired work before Ponytail"
    );
}

/// RT-3 waits for RT-2; its workspace path is occupied before RT-2 integrates, so its start fails effect-free.
fn occupied_dependent(f: &Engine) -> (ScriptedWire, std::path::PathBuf) {
    let third = f.add_child("Dependent");
    super::support::block(f, "RT-2", &third);
    let second = f.agents.wire(Some("RT-2:Implement"));
    let group = f.start();
    let occupied = Path::new(&f.request.workspace_parent).join(format!("forge-{}-{third}", group.id));
    std::fs::create_dir(&occupied).unwrap();
    turn(&second, "", Some(report("done", "Done.")), |w| {
        commit(w, "a.txt", "a\n")
    });
    (second, occupied)
}

fn implement_only() -> Vec<forge_core::WorkflowStep> {
    implement_and_review()
        .into_iter()
        .take(1)
        .map(|mut s| {
            s.outcomes.truncate(1);
            s.outcomes[0].next = None;
            s
        })
        .collect()
}

#[test]
fn an_effect_free_start_failure_is_retried_twice_then_shown_on_the_ticket() {
    let f = Engine::new(implement_only());
    let (second, occupied) = occupied_dependent(&f);
    let s = f.until(|s| s.start_failures.contains_key("RT-3") && s.status == GroupStatus::Attention);
    let failure = &s.start_failures["RT-3"];
    assert!(
        failure.contains("Workspace creation for RT-3") && failure.contains("already exists"),
        "{failure}"
    );
    assert!(failure.contains("(3 attempts)"), "{failure}");
    assert_eq!(s.status, GroupStatus::Attention);
    assert!(s.attention.contains(failure), "{:?}", s.attention);
    assert!(occupied.exists(), "the operator's directory is never removed");
    released(&second);
}

#[test]
fn a_transient_start_failure_clears_within_the_retry_bound_and_starts_the_ticket() {
    let f = Engine::new(implement_only());
    let dependent = f.agents.wire(Some("RT-3:Implement"));
    let (second, occupied) = occupied_dependent(&f);
    f.until(|s| s.integrated.len() == 1);
    std::thread::sleep(std::time::Duration::from_millis(100));
    std::fs::remove_dir(&occupied).unwrap();
    turn(&dependent, "", Some(report("done", "Done.")), |w| {
        commit(w, "b.txt", "b\n")
    });
    let s = f.until(|s| s.integrated.len() == 2);
    assert!(s.attention.is_empty() && s.start_failures.is_empty(), "{s:?}");
    released(&second);
    released(&dependent);
    f.until(|s| s.status == GroupStatus::Completed);
}
