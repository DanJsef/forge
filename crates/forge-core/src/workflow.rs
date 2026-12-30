//! A project's workflow: the steps its work groups run, and the rules that keep it from stalling.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{AgentRuntime, AgentSelection, CoreError, Result};

/// The part of the workflow a step belongs to; routes never cross parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowPart {
    Preparation,
    Ticket,
    Combined,
}

impl WorkflowPart {
    pub const ALL: [Self; 3] = [Self::Preparation, Self::Ticket, Self::Combined];

    pub fn title(self) -> &'static str {
        match self {
            Self::Preparation => "Preparation",
            Self::Ticket => "Ticket",
            Self::Combined => "Combined",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum StepRole {
    Implementer,
    Reviewer,
    /// Runs the step's `command` instead of an agent (ADR 0015).
    Command,
}

/// Whether a route into an Implementer step continues its earlier conversation or starts fresh.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum StepSession {
    #[default]
    Continue,
    Fresh,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct StepTarget {
    /// Labels a Reviewer's parallel target; a step's only target may leave it empty.
    pub name: String,
    pub target: String,
    /// A parallel target's own agent; None uses the step's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub agent: Option<AgentSelection>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct StepOutcome {
    pub name: String,
    pub hint: String,
    /// A step in the same part, or None for done.
    pub next: Option<String>,
    #[serde(default)]
    pub session: StepSession,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct WorkflowStep {
    pub name: String,
    pub role: StepRole,
    pub targets: Vec<StepTarget>,
    #[serde(default)]
    pub runtime: AgentRuntime,
    // Interpreted by `runtime` exactly as an `AgentSelection`'s.
    pub model: Option<String>,
    pub reasoning: Option<String>,
    #[serde(default = "default_max_runs")]
    pub max_runs: u32,
    /// A command step has one, `succeeded`, whose next is its next step.
    pub outcomes: Vec<StepOutcome>,
    /// The `/bin/sh -c` line of a command step; None for agent steps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub command: Option<String>,
}

fn default_max_runs() -> u32 {
    3
}

/// The only outcome of a command step: its command exited 0 and left the worktree clean.
pub const COMMAND_SUCCEEDED: &str = "succeeded";

impl WorkflowStep {
    /// A command step running `command`, then `next` (None for done). Its route is its single outcome.
    pub fn command(name: &str, command: &str, next: Option<&str>) -> Self {
        Self {
            command: Some(command.into()),
            ..step(
                name,
                StepRole::Command,
                vec![],
                vec![outcome(
                    COMMAND_SUCCEEDED,
                    "The command succeeded.",
                    next,
                    StepSession::Continue,
                )],
            )
        }
    }

    pub fn selection(&self) -> AgentSelection {
        AgentSelection {
            runtime: self.runtime,
            model: self.model.clone(),
            reasoning: self.reasoning.clone(),
        }
    }

    fn set_selection(&mut self, selection: AgentSelection) {
        (self.runtime, self.model, self.reasoning) = (selection.runtime, selection.model, selection.reasoning);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct MergerSettings {
    pub target: String,
    #[serde(default)]
    pub runtime: AgentRuntime,
    pub model: Option<String>,
    pub reasoning: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct Workflow {
    pub preparation: Vec<WorkflowStep>,
    pub ticket: Vec<WorkflowStep>,
    pub combined: Vec<WorkflowStep>,
    pub merger: MergerSettings,
}

impl MergerSettings {
    pub fn selection(&self) -> AgentSelection {
        AgentSelection {
            runtime: self.runtime,
            model: self.model.clone(),
            reasoning: self.reasoning.clone(),
        }
    }
}

/// The outcome every step can report to ask the operator; never declared.
pub const NEEDS_ATTENTION: &str = "needs_attention";

fn target(name: &str, target: &str) -> StepTarget {
    StepTarget {
        name: name.into(),
        target: target.into(),
        agent: None,
    }
}

fn outcome(name: &str, hint: &str, next: Option<&str>, session: StepSession) -> StepOutcome {
    StepOutcome {
        name: name.into(),
        hint: hint.into(),
        next: next.map(Into::into),
        session,
    }
}

fn step(name: &str, role: StepRole, targets: Vec<StepTarget>, outcomes: Vec<StepOutcome>) -> WorkflowStep {
    WorkflowStep {
        name: name.into(),
        role,
        targets,
        runtime: AgentRuntime::Pi,
        model: None,
        reasoning: None,
        max_runs: default_max_runs(),
        outcomes,
        command: None,
    }
}

fn explore_step() -> WorkflowStep {
    step(
        "Explore",
        StepRole::Reviewer,
        vec![target(
            "",
            "Explore the code and docs relevant to the ticket. Summarize what the implementers need to know.",
        )],
        vec![outcome("done", "Exploration is complete.", None, StepSession::Continue)],
    )
}

/// Fixes the suite failures Verify reports and returns to Verify, so Review always sees passing suites.
fn repair_step() -> WorkflowStep {
    step(
        "Repair",
        StepRole::Implementer,
        vec![target("", "Fix the suite failures below with /tdd. Commit.")],
        vec![outcome(
            "fixed",
            "Every suite failure is fixed and committed.",
            Some("Verify"),
            StepSession::Continue,
        )],
    )
}

impl Default for Workflow {
    fn default() -> Self {
        use StepRole::{Implementer, Reviewer};
        use StepSession::{Continue, Fresh};
        Self {
            preparation: vec![],
            ticket: vec![step(
                "Implement",
                Implementer,
                vec![target(
                    "",
                    "Implement the ticket with /tdd at approved test seams. Run focused tests and static checks for what you changed. Commit.",
                )],
                vec![outcome("done", "The ticket is implemented and committed.", None, Continue)],
            )],
            merger: MergerSettings {
                target: "Resolve the conflicts, keeping both sides' intent. Run focused tests for the files you resolved. Commit the merge.".into(),
                runtime: AgentRuntime::Pi,
                model: None,
                reasoning: None,
            },
            combined: vec![
                step(
                    "Verify",
                    Reviewer,
                    vec![target("", "Run the full suites.")],
                    vec![
                        outcome("passed", "Every suite passed.", Some("Review"), Continue),
                        outcome("failed", "A suite failed; list the failures.", Some("Repair"), Fresh),
                    ],
                ),
                repair_step(),
                step(
                    "Review",
                    Reviewer,
                    vec![
                        target(
                            "Standards",
                            "Review the diff from the base along the /code-review Standards axis.",
                        ),
                        target(
                            "Spec",
                            "Review the diff from the base along the /code-review Spec axis, against the parent ticket and every included subticket.",
                        ),
                    ],
                    vec![
                        outcome("changes_required", "Findings must be fixed; list them.", Some("Fix"), Fresh),
                        outcome("approved", "No findings need fixing.", Some("Ponytail"), Continue),
                    ],
                ),
                step(
                    "Ponytail",
                    Reviewer,
                    vec![target(
                        "",
                        "Run /ponytail-review on the diff from the base. List must-fix findings first.",
                    )],
                    vec![
                        outcome("ship", "The verdict is Ship.", None, Continue),
                        outcome("changes_required", "Findings must be fixed; list them.", Some("Fix"), Fresh),
                    ],
                ),
                step(
                    "Fix",
                    Implementer,
                    vec![target(
                        "",
                        "Fix the findings below with /tdd. Run the full suites. Commit.",
                    )],
                    vec![outcome("fixed", "Every finding is fixed and committed.", Some("Ponytail"), Continue)],
                ),
            ],
        }
    }
}

fn invalid(message: String) -> CoreError {
    CoreError::invalid("workflow", message)
}

fn check_selections(owner: &str, model: &Option<String>, reasoning: &Option<String>) -> Result<()> {
    for (field, selection) in [("model", model), ("reasoning", reasoning)] {
        if selection.as_ref().is_some_and(|value| value.trim().is_empty()) {
            return Err(CoreError::invalid(
                field,
                format!("{owner}: use native inheritance or a nonempty explicit {field}."),
            ));
        }
    }
    Ok(())
}

fn validate_step(part: WorkflowPart, step: &WorkflowStep, names: &HashSet<&str>) -> Result<()> {
    let owner = format!("{} step “{}”", part.title(), step.name);
    if step.role == StepRole::Command {
        return validate_command_step(part, step, &owner, names);
    }
    if step.command.is_some() {
        return Err(invalid(format!("{owner}: only a command step has a command.")));
    }
    match (step.role, step.targets.len()) {
        (_, 0) => return Err(invalid(format!("{owner} needs a target."))),
        (StepRole::Implementer, 1) | (StepRole::Reviewer, _) => {}
        (StepRole::Implementer, _) => return Err(invalid(format!("{owner}: an Implementer has one target."))),
        (StepRole::Command, _) => unreachable!(),
    }
    let mut target_names = HashSet::new();
    for target in &step.targets {
        if target.target.trim().is_empty() {
            return Err(invalid(format!("{owner} has an empty target.")));
        }
        if step.targets.len() > 1 && (target.name.trim().is_empty() || !target_names.insert(target.name.trim())) {
            return Err(invalid(format!("{owner}: parallel targets need distinct names.")));
        }
        if let Some(agent) = &target.agent {
            if step.targets.len() == 1 {
                return Err(invalid(format!("{owner}: its only target uses the step's agent.")));
            }
            let owner = format!("{owner}, target “{}”", target.name);
            check_selections(&owner, &agent.model, &agent.reasoning)?;
        }
    }
    check_selections(&owner, &step.model, &step.reasoning)?;
    if step.max_runs == 0 {
        return Err(invalid(format!("{owner}: max runs must be at least 1.")));
    }
    let mut outcome_names = HashSet::new();
    for outcome in &step.outcomes {
        let name = outcome.name.trim();
        if name.is_empty() {
            return Err(invalid(format!("{owner} has an unnamed outcome.")));
        }
        if name == NEEDS_ATTENTION {
            return Err(invalid(format!(
                "{owner}: needs_attention is always available and cannot be declared."
            )));
        }
        if !outcome_names.insert(name) {
            return Err(invalid(format!("{owner} declares outcome “{name}” twice.")));
        }
        if let Some(next) = &outcome.next
            && !names.contains(next.as_str())
        {
            return Err(invalid(format!(
                "{owner}: outcome “{name}” leads to “{next}”, which is not a {} step.",
                part.title().to_lowercase()
            )));
        }
    }
    Ok(())
}

fn validate_command_step(part: WorkflowPart, step: &WorkflowStep, owner: &str, names: &HashSet<&str>) -> Result<()> {
    if step.command.as_deref().is_none_or(|c| c.trim().is_empty()) {
        return Err(invalid(format!("{owner} needs a command.")));
    }
    if step.command.as_deref().is_some_and(|c| c.contains('\n')) {
        return Err(invalid(format!("{owner}: the command is one line.")));
    }
    if !step.targets.is_empty() || step.model.is_some() || step.reasoning.is_some() {
        return Err(invalid(format!(
            "{owner}: a command step has only a command, max runs and a next step."
        )));
    }
    if step.max_runs == 0 {
        return Err(invalid(format!("{owner}: max runs must be at least 1.")));
    }
    match step.outcomes.as_slice() {
        [only] if only.name == COMMAND_SUCCEEDED => match &only.next {
            Some(next) if !names.contains(next.as_str()) => Err(invalid(format!(
                "{owner} leads to “{next}”, which is not a {} step.",
                part.title().to_lowercase()
            ))),
            _ => Ok(()),
        },
        _ => Err(invalid(format!("{owner}: a command step has one next step."))),
    }
}

fn validate_part(part: WorkflowPart, steps: &[WorkflowStep]) -> Result<()> {
    let title = part.title();
    let mut names = HashSet::new();
    for step in steps {
        if step.name.trim().is_empty() {
            return Err(invalid(format!("Every {} step needs a name.", title.to_lowercase())));
        }
        if !names.insert(step.name.as_str()) {
            return Err(invalid(format!("{title} step names repeat: “{}”.", step.name)));
        }
    }
    for step in steps {
        validate_step(part, step, &names)?;
    }
    // A step stalls the part unless some chain of its outcomes reaches done.
    let mut finishing: HashSet<&str> = HashSet::new();
    loop {
        let before = finishing.len();
        for step in steps {
            if step
                .outcomes
                .iter()
                .any(|o| o.next.as_deref().is_none_or(|next| finishing.contains(next)))
            {
                finishing.insert(&step.name);
            }
        }
        if finishing.len() == before {
            break;
        }
    }
    if let Some(stuck) = steps.iter().find(|step| !finishing.contains(step.name.as_str())) {
        return Err(invalid(format!("{title} step “{}” can never reach done.", stuck.name)));
    }
    Ok(())
}

impl Workflow {
    pub fn steps(&self, part: WorkflowPart) -> &[WorkflowStep] {
        match part {
            WorkflowPart::Preparation => &self.preparation,
            WorkflowPart::Ticket => &self.ticket,
            WorkflowPart::Combined => &self.combined,
        }
    }

    pub(crate) fn validate(&self) -> Result<()> {
        if self.ticket.is_empty() {
            return Err(invalid("The ticket workflow needs at least one step.".into()));
        }
        for part in WorkflowPart::ALL {
            validate_part(part, self.steps(part))?;
        }
        if self.merger.target.trim().is_empty() {
            return Err(invalid("The Merger needs a target.".into()));
        }
        check_selections("Merger", &self.merger.model, &self.merger.reasoning)
    }

    /// Adds Repair to a combined part still on the pre-Repair default routing (Verify `failed` → Fix, Fix only
    /// `fixed` → Ponytail, no Repair), right after Verify, giving it Fix's selections. Returns whether the workflow changed.
    pub(crate) fn add_repair_to_pre_repair_routing(&mut self) -> bool {
        let find = |name: &str| self.combined.iter().position(|step| step.name == name);
        let (Some(verify), Some(fix), None) = (find("Verify"), find("Fix"), find("Repair")) else {
            return false;
        };
        let (verify_step, fix) = (&self.combined[verify], &self.combined[fix]);
        if verify_step.role != StepRole::Reviewer || fix.role != StepRole::Implementer {
            return false;
        }
        if !matches!(fix.outcomes.as_slice(), [only] if only.name == "fixed" && only.next.as_deref() == Some("Ponytail"))
        {
            return false;
        }
        let Some(failed) = verify_step
            .outcomes
            .iter()
            .position(|o| o.name == "failed" && o.next.as_deref() == Some("Fix"))
        else {
            return false;
        };
        let mut repair = repair_step();
        repair.set_selection(fix.selection());
        self.combined.insert(verify + 1, repair);
        let failed = &mut self.combined[verify].outcomes[failed];
        failed.next = Some("Repair".into());
        failed.session = StepSession::Fresh;
        true
    }

    /// The default workflow carrying the runtime, model and reasoning of the role profiles a historical store
    /// holds (`json`); old prompts are dropped. Exploration becomes a preparation Explore step.
    pub(crate) fn from_legacy_profiles(json: &str, explore: bool) -> Option<Self> {
        let profiles: legacy::RoleProfiles = serde_json::from_str(json).ok()?;
        let mut workflow = Self::default();
        if explore {
            let mut explore = explore_step();
            explore.set_selection(profiles.explorer.selection());
            workflow.preparation.push(explore);
        }
        workflow.ticket[0].set_selection(profiles.implementer.selection());
        for step in &mut workflow.combined {
            let profile = match step.name.as_str() {
                "Review" => &profiles.standards_spec_reviewer,
                "Ponytail" => &profiles.general_reviewer,
                _ => &profiles.implementer,
            };
            step.set_selection(profile.selection());
        }
        workflow.merger = MergerSettings {
            target: workflow.merger.target,
            runtime: profiles.merger.runtime,
            model: profiles.merger.model.clone(),
            reasoning: profiles.merger.reasoning.clone(),
        };
        Some(workflow)
    }
}

/// The fixed-role profiles stores held before workflows (storage version 15 and earlier), read only to migrate.
mod legacy {
    use crate::{AgentRuntime, AgentSelection};

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(super) struct RoleProfile {
        #[serde(default)]
        pub runtime: AgentRuntime,
        #[allow(dead_code)]
        pub prompt: String,
        pub model: Option<String>,
        pub reasoning: Option<String>,
    }

    impl RoleProfile {
        pub fn selection(&self) -> AgentSelection {
            AgentSelection {
                runtime: self.runtime,
                model: self.model.clone(),
                reasoning: self.reasoning.clone(),
            }
        }
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(super) struct RoleProfiles {
        pub implementer: RoleProfile,
        pub explorer: RoleProfile,
        pub standards_spec_reviewer: RoleProfile,
        pub general_reviewer: RoleProfile,
        pub merger: RoleProfile,
    }
}
