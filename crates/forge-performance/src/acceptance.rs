use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentionOutcome {
    Success,
    RetryableContention,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContendedSample {
    pub duration_ms: f64,
    pub outcome: ContentionOutcome,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResourceSample {
    pub memory_mib: f64,
    pub cpu_one_core_percent: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AcceptancePlan {
    pub minimum_samples_for_percentile: usize,
    pub cli_p95_budget_ms: f64,
    pub contention_budget_ms: f64,
    pub idle_memory_target_mib: f64,
    pub idle_cpu_target_one_core_percent: f64,
}

impl AcceptancePlan {
    pub fn release() -> Self {
        Self {
            minimum_samples_for_percentile: 20,
            cli_p95_budget_ms: 200.0,
            contention_budget_ms: 5_000.0,
            idle_memory_target_mib: 300.0,
            idle_cpu_target_one_core_percent: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReleaseSamples {
    pub cli_uncontended_read_ms: Vec<f64>,
    pub cli_uncontended_write_ms: Vec<f64>,
    pub contended: Vec<ContendedSample>,
    pub idle_resources: Vec<ResourceSample>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Pass,
    Fail,
    Inconclusive,
    ReportOnly,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GateResult {
    pub name: String,
    pub verdict: Verdict,
    pub budget_or_target: f64,
    pub observed: Option<f64>,
    pub sample_count: usize,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AcceptanceReport {
    pub release_passed: bool,
    pub gates: Vec<GateResult>,
}

pub fn validate_release_plan(plan: &AcceptancePlan) -> Result<(), String> {
    if plan == &AcceptancePlan::release() {
        Ok(())
    } else {
        Err("the release acceptance budgets and suitability thresholds are fixed".into())
    }
}

pub fn evaluate_release(plan: &AcceptancePlan, samples: &ReleaseSamples) -> AcceptanceReport {
    let mut gates = vec![
        cli_percentile_gate("cli_uncontended_read_ms", &samples.cli_uncontended_read_ms, plan),
        cli_percentile_gate("cli_uncontended_write_ms", &samples.cli_uncontended_write_ms, plan),
        contention_gate(&samples.contended, plan.contention_budget_ms),
    ];
    gates.extend(resource_gates(plan, samples));

    let release_passed = gates
        .iter()
        .all(|gate| matches!(gate.verdict, Verdict::Pass | Verdict::ReportOnly));
    AcceptanceReport { release_passed, gates }
}

fn resource_gates(plan: &AcceptancePlan, samples: &ReleaseSamples) -> [GateResult; 2] {
    [
        resource_gate(
            "idle_memory_mib",
            samples.idle_resources.iter().map(|sample| sample.memory_mib),
            plan.idle_memory_target_mib,
        ),
        resource_gate(
            "idle_cpu_one_core_percent",
            samples.idle_resources.iter().map(|sample| sample.cpu_one_core_percent),
            plan.idle_cpu_target_one_core_percent,
        ),
    ]
}

fn valid_measurement(value: f64) -> bool {
    value.is_finite() && value >= 0.0
}

fn cli_percentile_gate(name: &str, samples: &[f64], plan: &AcceptancePlan) -> GateResult {
    let budget = plan.cli_p95_budget_ms;
    if samples.len() < plan.minimum_samples_for_percentile || samples.iter().any(|sample| !valid_measurement(*sample)) {
        return gate(
            name,
            Verdict::Inconclusive,
            budget,
            None,
            samples.len(),
            "insufficient or invalid samples",
        );
    }
    let observed = percentile_95(&mut samples.to_vec());
    gate(
        name,
        budget_verdict(observed, budget),
        budget,
        Some(observed),
        samples.len(),
        "nearest-rank p95",
    )
}

fn contention_gate(samples: &[ContendedSample], budget: f64) -> GateResult {
    if samples.is_empty() || samples.iter().any(|sample| !valid_measurement(sample.duration_ms)) {
        return gate(
            "contended_invocation_ms",
            Verdict::Inconclusive,
            budget,
            None,
            samples.len(),
            "no valid contention observations",
        );
    }
    let observed = samples.iter().map(|sample| sample.duration_ms).fold(0.0, f64::max);
    gate(
        "contended_invocation_ms",
        budget_verdict(observed, budget),
        budget,
        Some(observed),
        samples.len(),
        "maximum complete operation time; outcomes are typed as success or retryable_contention",
    )
}

fn resource_gate(name: &str, samples: impl Iterator<Item = f64>, target: f64) -> GateResult {
    let mut values: Vec<_> = samples.filter(|sample| valid_measurement(*sample)).collect();
    let observed = (!values.is_empty()).then(|| percentile_95(&mut values));
    gate(
        name,
        Verdict::ReportOnly,
        target,
        observed,
        values.len(),
        "report-only p95 target; never blocks release",
    )
}

fn percentile_95(samples: &mut [f64]) -> f64 {
    let rank = ((samples.len() as f64 * 0.95).ceil() as usize).saturating_sub(1);
    let (_, observed, _) = samples.select_nth_unstable_by(rank, f64::total_cmp);
    *observed
}

fn budget_verdict(observed: f64, budget: f64) -> Verdict {
    if observed <= budget {
        Verdict::Pass
    } else {
        Verdict::Fail
    }
}

fn gate(
    name: &str,
    verdict: Verdict,
    budget_or_target: f64,
    observed: Option<f64>,
    sample_count: usize,
    note: &str,
) -> GateResult {
    GateResult {
        name: name.into(),
        verdict,
        budget_or_target,
        observed,
        sample_count,
        note: note.into(),
    }
}
