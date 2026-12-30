//! Timing evidence at the approved production runtime seam, not a speed gate.
use super::support::{Disposition, Loop, ack};
use super::*;

#[test]
fn startup_measurements_report_preparation_launch_and_prompt_readiness() {
    let f = Loop::new();
    f.runtime.begin_measurement();
    f.start();
    let p = f.prompt();
    f.emit(ack(&p.input, Disposition::Started));
    f.until(|s| s.assignment.as_ref().unwrap().input == InputState::Accepted);
    f.stop();
    let records = f.runtime.measurement_records();
    for name in [
        "prepare_launch",
        "start_admitted",
        "start_validation",
        "session_launch",
        "session_initialize",
        "first_prompt_delivery",
        "prompt_accepted",
        "disposal_requested",
        "root_exit_observed",
    ] {
        assert!(records.iter().any(|r| r.phase == name), "missing {name}: {records:?}");
    }
    for record in &records {
        assert!(record.end_ms >= record.start_ms);
    }
    let assignment = records
        .iter()
        .find(|r| r.phase == "session_launch")
        .unwrap()
        .assignment_id
        .as_ref()
        .unwrap();
    assert!(
        records
            .iter()
            .any(|r| r.phase == "prompt_accepted" && r.assignment_id.as_ref() == Some(assignment))
    );
    let done = f.runtime.snapshot().unwrap();
    let report = report(&f.runtime, &done);
    assert_eq!(report["assignments"][0]["role"], "Implement");
    assert_eq!(
        report["assignments"][0]["settlement_ms"],
        Value::Null,
        "unobserved is not a zero sample"
    );
    assert!(report["startup_admitted_to_ready_ms"].is_number());
}

fn report(runtime: &Orchestration, done: &GroupSnapshot) -> Value {
    let records = runtime.measurement_records();
    let event = |phase: &str, id: Option<&str>| {
        records
            .iter()
            .find(|r| r.phase == phase && r.assignment_id.as_deref() == id)
            .map(|r| r.start_ms)
    };
    let elapsed = |start: Option<f64>, end: Option<f64>| start.zip(end).map(|(s, e)| e - s);
    let mut previous = Vec::<String>::new();
    let mut ordered: Vec<_> = done.assignments.iter().collect();
    ordered.sort_by(|a, b| {
        event("session_launch", Some(&a.id))
            .partial_cmp(&event("session_launch", Some(&b.id)))
            .unwrap()
    });
    let assignments: Vec<_> = ordered.into_iter().map(|a| {
        let id = Some(a.id.as_str());
        let predecessors = previous.clone();
        let predecessor_settled = predecessors.iter().map(|p| event("turn_ended_observed", Some(p))).collect::<Option<Vec<_>>>().and_then(|times| times.into_iter().reduce(f64::max));
        let ready = event("prompt_accepted", id);
        previous = vec![a.id.clone()];
        json!({"id":a.id,"role":a.label,"predecessors":predecessors,
            "first_prompt_delivered_ms":records.iter().find(|r| r.phase == "first_prompt_delivery" && r.assignment_id.as_deref() == id).map(|r| r.end_ms),
            "ready_ms":ready,"transition_from_predecessor_settled_to_ready_ms":elapsed(predecessor_settled, ready),
            "prompt_ack_observed_to_settled_observed_ms":elapsed(ready, event("turn_ended_observed", id)),
            "settlement_ms":elapsed(event("turn_ended_observed", id), event("settlement_reconciled", id)),
            "disposal_to_root_observation_ms":elapsed(event("disposal_requested", id), event("root_exit_observed", id))})
    }).collect();
    json!({"schema_version":1,"session_kind":"scripted","native_identity":done.native.tuple,
        "real_installed_runtime":false,"real_provider":false,"packaged_gui":false,
        "status":done.status,"start_admitted_to_completed_ms":elapsed(event("start_admitted", None), event("group_completed_observed", None)),
        "startup_admitted_to_ready_ms":elapsed(event("start_admitted", None), assignments.first().and_then(|a| a["ready_ms"].as_f64())),
        "assignments":assignments,"records":records})
}
