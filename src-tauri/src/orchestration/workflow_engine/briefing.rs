//! What Forge tells a step run: its briefing, and the outcomes its report may name.
use super::*;

pub(super) const REPORT_INSTRUCTION: &str =
    "Finish all work in this turn, then call forge_report_result with one outcome and a summary.\n";

/// The run's declared outcomes, without the implicit needs_attention.
pub(super) fn declared_outcomes(group: &GroupSnapshot, run: &StepRun) -> Vec<String> {
    if run.merger {
        return vec![MERGED.into()];
    }
    part_step(group, run.part, &run.step)
        .map(|s| s.outcomes.iter().map(|o| o.name.clone()).collect())
        .unwrap_or_default()
}

/// The report context both runtimes serve `forge_report_result` from: the step's outcomes plus needs_attention.
pub(in crate::orchestration) fn report_context(group: &GroupSnapshot, run: &StepRun) -> Value {
    let mut outcomes = declared_outcomes(group, run);
    outcomes.push(NEEDS_ATTENTION.into());
    json!({"outcomes": outcomes})
}

/// Host-side check of a submitted step report; the runtimes already rejected malformed ones in the turn.
pub(in crate::orchestration) fn parse_report(
    value: Value,
    group: &GroupSnapshot,
    run: &StepRun,
) -> Result<AssignmentReport, String> {
    let report: AssignmentReport = serde_json::from_value(value).map_err(|e| format!("Malformed step report: {e}"))?;
    let declared = declared_outcomes(group, run).contains(&report.outcome);
    if !declared && report.outcome != NEEDS_ATTENTION {
        return Err(format!("“{}” is not an outcome of step {}.", report.outcome, run.step));
    }
    if report.summary.trim().is_empty() {
        return Err("A step report needs a nonempty summary.".into());
    }
    Ok(report)
}

/// Forge's whole briefing for one step run.
pub(super) fn briefing(
    group: &GroupSnapshot,
    part: Part,
    ticket_ref: &str,
    step: &WorkflowStep,
    target: &StepTarget,
    workspace: &WorkspaceSnapshot,
    summary: Option<&str>,
) -> String {
    let parent = &group.scope.parent.ticket;
    let branch = workspace
        .reference
        .strip_prefix("refs/heads/")
        .unwrap_or(&workspace.reference);
    let target = &target.target;
    let mut text = format!(
        "Step: {}\nTicket: {ticket_ref}\nWork group: {} {}\n\nRead the ticket with `forge ticket get {ticket_ref}` and its comments with `forge ticket comment list {ticket_ref}`.\n",
        step.name, parent.reference, parent.title
    );
    if part == Part::Combined {
        let included: Vec<&str> = group
            .scope
            .included
            .iter()
            .map(|t| t.ticket.reference.as_str())
            .filter(|r| *r != parent.reference)
            .collect();
        if !included.is_empty() {
            text.push_str(&format!(
                "Included subtickets: {}. Read each the same way.\n",
                included.join(", ")
            ));
        }
    }
    text.push_str(&format!("\nWorktree: {}\nBranch: {branch}\n", workspace.path));
    // Ticket branches come from the feature branch, so only group-level parts name the base.
    let base = group.scope.starting_point.as_ref().and_then(|p| p.base_branch.as_ref());
    if let (Part::Preparation | Part::Combined, Some(base)) = (part, base) {
        text.push_str(&format!("Base branch: {base}\n"));
    }
    text.push_str(&format!("\nTarget:\n{target}\n"));
    if let Some(summary) = summary {
        text.push_str(&format!("\nSummary from the previous step:\n{summary}\n"));
    }
    text.push_str("\nOutcomes:\n");
    for outcome in &step.outcomes {
        text.push_str(&format!("- {}: {}\n", outcome.name, outcome.hint));
    }
    text.push_str(&format!(
        "- {NEEDS_ATTENTION}: You need the operator; state the question in the summary.\n\n{REPORT_INSTRUCTION}"
    ));
    text
}
