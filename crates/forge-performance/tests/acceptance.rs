use forge_performance::{
    AcceptancePlan, ContendedSample, ContentionOutcome, ReleaseSamples, ResourceSample, Verdict, evaluate_release,
    validate_release_plan,
};

fn repeated(value: f64) -> Vec<f64> {
    vec![value; 20]
}

#[test]
fn checked_in_plan_matches_the_compiled_release_contract() {
    let document: serde_json::Value =
        serde_json::from_str(include_str!("../../../performance-tests/acceptance-plan.json")).unwrap();
    let checked_in: AcceptancePlan = serde_json::from_value(document["acceptance"].clone()).unwrap();
    assert_eq!(checked_in, AcceptancePlan::release());
}

#[test]
fn release_plan_rejects_weakened_mandatory_budgets() {
    let mut weakened = AcceptancePlan::release();
    weakened.cli_p95_budget_ms = 10_000.0;
    assert!(validate_release_plan(&weakened).is_err());
}

#[test]
fn mandatory_gates_pass_on_conservative_values_while_resources_remain_report_only() {
    let report = evaluate_release(
        &AcceptancePlan::release(),
        &ReleaseSamples {
            cli_uncontended_read_ms: repeated(150.0),
            cli_uncontended_write_ms: repeated(180.0),
            contended: vec![ContendedSample {
                duration_ms: 4_900.0,
                outcome: ContentionOutcome::RetryableContention,
            }],
            idle_resources: vec![ResourceSample {
                memory_mib: 350.0,
                cpu_one_core_percent: 1.5,
            }],
        },
    );

    assert!(report.release_passed);
    let memory = report.gates.iter().find(|gate| gate.name == "idle_memory_mib").unwrap();
    assert_eq!(memory.verdict, Verdict::ReportOnly);
    assert_eq!(memory.observed, Some(350.0));
}

#[test]
fn mandatory_gates_pass_at_their_exact_budgets() {
    let plan = AcceptancePlan::release();
    let samples = ReleaseSamples {
        cli_uncontended_read_ms: repeated(plan.cli_p95_budget_ms),
        cli_uncontended_write_ms: repeated(plan.cli_p95_budget_ms),
        contended: vec![ContendedSample {
            duration_ms: plan.contention_budget_ms,
            outcome: ContentionOutcome::Success,
        }],
        idle_resources: vec![],
    };
    assert!(evaluate_release(&plan, &samples).release_passed);
}

#[test]
fn slow_contention_and_undersampled_cli_do_not_pass() {
    let report = evaluate_release(
        &AcceptancePlan::release(),
        &ReleaseSamples {
            cli_uncontended_read_ms: vec![100.0],
            cli_uncontended_write_ms: repeated(100.0),
            contended: vec![ContendedSample {
                duration_ms: 5_001.0,
                outcome: ContentionOutcome::Success,
            }],
            idle_resources: vec![],
        },
    );
    assert!(!report.release_passed);
    assert_eq!(report.gates[0].verdict, Verdict::Inconclusive);
    assert_eq!(report.gates[2].verdict, Verdict::Fail);
}

#[test]
fn non_gui_release_samples_do_not_require_retired_visible_endpoints() {
    let samples: ReleaseSamples = serde_json::from_value(serde_json::json!({
        "cli_uncontended_read_ms": vec![150.0; 30],
        "cli_uncontended_write_ms": vec![180.0; 30],
        "contended": [{"duration_ms": 4900.0, "outcome": "success"}],
        "idle_resources": []
    }))
    .unwrap();
    let report = evaluate_release(&AcceptancePlan::release(), &samples);
    assert!(report.release_passed);
    assert_eq!(report.gates.len(), 5);
}

#[test]
fn slow_cli_writes_still_fail_the_retained_budget() {
    let report = evaluate_release(
        &AcceptancePlan::release(),
        &ReleaseSamples {
            cli_uncontended_read_ms: repeated(150.0),
            cli_uncontended_write_ms: repeated(201.0),
            contended: vec![ContendedSample {
                duration_ms: 4900.0,
                outcome: ContentionOutcome::Success,
            }],
            idle_resources: vec![],
        },
    );
    assert!(!report.release_passed);
    assert_eq!(report.gates[1].verdict, Verdict::Fail);
}

#[test]
fn invalid_measurements_make_mandatory_gates_inconclusive_but_are_filtered_for_resources() {
    for invalid in [-1.0, f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
        let report = evaluate_release(
            &AcceptancePlan::release(),
            &ReleaseSamples {
                cli_uncontended_read_ms: repeated(invalid),
                cli_uncontended_write_ms: repeated(-0.0),
                contended: vec![ContendedSample {
                    duration_ms: invalid,
                    outcome: ContentionOutcome::Success,
                }],
                idle_resources: vec![ResourceSample {
                    memory_mib: invalid,
                    cpu_one_core_percent: -0.0,
                }],
            },
        );
        assert_eq!(report.gates[0].verdict, Verdict::Inconclusive);
        assert_eq!(report.gates[1].verdict, Verdict::Pass);
        assert_eq!(report.gates[2].verdict, Verdict::Inconclusive);
        assert_eq!(report.gates[3].observed, None);
        assert_eq!(report.gates[4].observed, Some(-0.0));
    }
}

#[test]
fn percentile_gates_use_nearest_rank_on_unsorted_samples() {
    let descending: Vec<_> = (1..=20).rev().map(f64::from).collect();
    let samples = ReleaseSamples {
        cli_uncontended_read_ms: descending.clone(),
        cli_uncontended_write_ms: vec![],
        contended: vec![],
        idle_resources: descending
            .iter()
            .map(|&memory_mib| ResourceSample {
                memory_mib,
                cpu_one_core_percent: 0.0,
            })
            .collect(),
    };
    let report = evaluate_release(&AcceptancePlan::release(), &samples);
    assert_eq!(report.gates[0].observed, Some(19.0));
    assert_eq!(report.gates[3].observed, Some(19.0));
}
