//! Operator actions on a workflow step at Needs attention. Choose outcome routes the step as if it had reported
//! the chosen outcome; Additional attempt reruns it fresh, one run past its max runs. On a parallel step's target
//! that asks for itself, both act on that target alone, within the step's current run. Both target one assignment at
//! its current input revision, and leave launches and session release to the engine loop.
use super::*;
use forge_core::{CoreError, Result};

const STALE: &str = "This step does not need attention, is still working, or this action is stale.";

impl GroupSnapshot {
    /// The outcomes Choose outcome offers for `a`: its step's declared outcomes; none for the Merger.
    pub(in crate::orchestration) fn choosable_outcomes(&self, a: &AssignmentSnapshot) -> Vec<String> {
        a.step
            .as_ref()
            .filter(|run| !run.merger)
            .map(|run| declared_outcomes(self, run))
            .unwrap_or_default()
    }

    /// Every current assignment of `a`'s step run: each started target of a parallel step, else `a` alone.
    pub(super) fn run_targets(&self, a: &AssignmentSnapshot) -> Vec<String> {
        let run = a.step.as_ref().unwrap();
        if run.target.is_none() {
            return vec![a.id.clone()];
        }
        self.iter_assignments()
            .filter(|t| {
                t.ticket_ref == a.ticket_ref
                    && t.step
                        .as_ref()
                        .is_some_and(|s| s.part == run.part && s.step == run.step && s.run == run.run && !s.replaced)
            })
            .map(|t| t.id.clone())
            .collect()
    }

    /// Whether `a` is a parallel step's target asking for itself: the step only asks once every target has an outcome.
    fn target_asks(&self, a: &AssignmentSnapshot) -> bool {
        a.step.as_ref().is_some_and(|run| run.target.is_some()) && self.join_step(&a.id).is_none()
    }

    /// The step run `target` names, when it needs attention as its workflow's current run (or as the Merger
    /// holding the integration slot), it has settled, and the input revision is current.
    fn step_at_attention(&self, target: &AssignmentTarget, expected: u32) -> Result<&AssignmentSnapshot> {
        let a = self
            .assignment_by_id(&target.assignment_id)
            .filter(|_| self.id == target.group_id)
            .ok_or_else(|| CoreError::from_cli(STALE))?;
        let run = a.step.as_ref().ok_or_else(|| CoreError::from_cli(STALE))?;
        let current = if run.merger {
            self.integration_slot
                .as_ref()
                .is_some_and(|s| s.assignment_id == a.id && !s.publishing)
        } else {
            self.instance(run.part, &a.ticket_ref).is_some_and(|w| {
                w.run_id.as_deref() == Some(&a.id) || w.run_id.is_some() && self.unrouted_parallel_target(&a.id)
            })
        };
        if !current
            || run.replaced
            || a.attention.is_empty()
            || a.input_revision != expected
            || !(a.settled || a.root.is_released())
        {
            return Err(CoreError::from_cli(STALE));
        }
        // The Merger publishes only while its ticket's done run stays done, and keeps the slot until then.
        if !run.merger
            && self
                .integration_slot
                .as_ref()
                .is_some_and(|s| s.ticket_ref == a.ticket_ref)
        {
            return Err(CoreError::from_cli(
                "Its ticket's integration cannot finish; stop the group and restart on retained work.",
            ));
        }
        Ok(a)
    }

    /// Back to Running once nothing on the group needs attention.
    pub(in crate::orchestration) fn attention_resolved(&mut self) {
        if self.status == GroupStatus::Attention
            && self.attention.is_empty()
            && self.iter_assignments().all(|a| a.attention.is_empty())
        {
            self.status = GroupStatus::Running;
        }
    }

    /// Additional attempt on a step run: reruns its step fresh, or the step its outcome routed to when that step
    /// had used its max runs, allowing one run past max runs. A Merger's attempt hands the slot back to the done
    /// run, which starts a fresh Merger in the same worktree. Any other rerun starts from `operator_head` if given.
    /// A target asking for itself runs again alone, or with every target when `run_head`, the worktree's HEAD, has
    /// moved past the commit the step's run started from. Neither counts as a run of the step.
    pub(in crate::orchestration) fn authorize_step_attempt(
        &mut self,
        request: &AuthorizeAttempt,
        operator_head: Option<String>,
        run_head: Option<String>,
    ) -> Result<()> {
        let a = self.step_at_attention(&request.target, request.expected_input_revision)?;
        let run = a.step.clone().unwrap();
        let id = a.id.clone();
        let ticket = a.ticket_ref.clone();
        if self.target_asks(a) {
            let targets = self.run_targets(a);
            let instance = self.instance_mut(run.part, &ticket);
            if let Some(head) = run_head.filter(|head| *head != instance.workspace.commit) {
                instance.workspace.commit = head.clone();
                instance.run_id = None;
                instance.session = StepSession::Fresh;
                self.advance_feature_tip(run.part, &head);
                self.replace_runs(targets);
            } else {
                self.replace_runs(vec![id]);
            }
            return Ok(());
        }
        let head = operator_head.or_else(|| {
            a.result
                .as_ref()
                .and_then(|r| r.observed_git.as_ref())
                .map(|g| g.head.clone())
        });
        // The operator's chosen outcome routes as the step's report; else only an accepted run's outcome routes,
        // and a run Git observation rejected reruns its own step.
        let chosen = a
            .operator_choice
            .as_ref()
            .filter(|c| c.input_revision == a.input_revision && !c.target_only)
            .map(|c| c.report.clone());
        // A succeeded command routes without a report; its implied one routes the same way.
        let report = current_report(a)
            .cloned()
            .or_else(|| {
                (run.role == forge_core::StepRole::Command).then(|| AssignmentReport {
                    outcome: forge_core::COMMAND_SUCCEEDED.into(),
                    summary: self
                        .instance(run.part, &ticket)
                        .and_then(|w| w.summary.clone())
                        .unwrap_or_default(),
                })
            })
            .filter(|_| a.result.as_ref().is_some_and(|r| r.candidate_ready));
        let targets = self.run_targets(a);
        if run.merger {
            let writer = a.integration.as_ref().unwrap().implementer_id.clone();
            self.integration_slot.as_mut().unwrap().assignment_id = writer;
        } else {
            let joined = match chosen {
                Some(c) => Some((c.outcome, c.summary)),
                None if run.target.is_some() => self.join_step(&id),
                None => report.map(|r| (r.outcome, r.summary)),
            };
            let instance = self.instance(run.part, &ticket).unwrap();
            let (step, summary) = match joined.and_then(|(outcome, summary)| {
                match route(self.workflow.steps(run.part), &run.step, &outcome, &instance.runs) {
                    Some(Route::Exceeded(next, _)) => Some((next, summary)),
                    _ => None,
                }
            }) {
                Some((next, summary)) => (next, Some(summary)),
                None => (run.step.clone(), instance.summary.clone()),
            };
            if let Some(head) = &head {
                self.advance_feature_tip(run.part, head);
            }
            let instance = self.instance_mut(run.part, &ticket);
            *instance.runs.entry(step.clone()).or_default() += 1;
            instance.step = Some(step);
            instance.summary = summary;
            instance.run_id = None;
            instance.session = StepSession::Fresh;
            if let Some(head) = head {
                instance.workspace.commit = head;
            }
        }
        self.replace_runs(targets);
        Ok(())
    }

    fn replace_runs(&mut self, ids: Vec<String>) {
        for id in ids {
            let a = self.assignment_mut(&id);
            a.attention.clear();
            a.activity = "replaced by another run".into();
            // Any other role's session may be kept for a later continue route; a target's only has to end.
            if let Some(run) = a.step.as_mut().filter(|run| run.target.is_some()) {
                run.replaced = true;
                a.input_open = false;
                a.pause = None;
            }
        }
        self.attention_resolved();
    }
}

/// The step run a Choose outcome request names, when the group can still route it and it declares the outcome.
fn chosen_run<'a>(state: &'a runtime::State, request: &ChooseOutcome) -> Result<&'a AssignmentSnapshot> {
    let live = state
        .groups
        .get(&request.target.group_id)
        .filter(|g| !g.snapshot.superseded);
    if state.shutting_down || live.is_some_and(|g| g.stop.load(Ordering::SeqCst)) {
        return Err(CoreError::from_cli("Work group is stopping; no outcome can be chosen."));
    }
    let group = live
        .map(|g| &g.snapshot)
        .filter(|g| matches!(g.status, GroupStatus::Running | GroupStatus::Attention))
        .ok_or_else(|| CoreError::from_cli("Stale or ended work group."))?;
    let a = group.step_at_attention(&request.target, request.expected_input_revision)?;
    let run = a.step.as_ref().unwrap();
    if run.merger {
        return Err(CoreError::from_cli(
            "A Merger's merge is published only after it reports merged and passes Git observation. Answer it or run it again.",
        ));
    }
    if !declared_outcomes(group, run).contains(&request.outcome) {
        return Err(CoreError::from_cli(format!(
            "“{}” is not an outcome of step {}.",
            request.outcome, run.step
        )));
    }
    Ok(a)
}

impl Orchestration {
    /// The head a step run at Needs attention continues or reruns from: its worktree's HEAD, read outside the lock,
    /// when that contains the observed head of the run's still valid or report-less result, since the operator may
    /// have committed there. None for a Merger, a run whose result Git observation rejected or was since invalidated (it keeps its
    /// start), or when HEAD lost that commit: the next report's Git observation then refuses it.
    pub(in crate::orchestration) fn operator_head(&self, target: &AssignmentTarget) -> Option<String> {
        let (repository, workspace) = {
            let state = self.live.lock().unwrap();
            let live = state.groups.get(&target.group_id).filter(|g| !g.snapshot.superseded)?;
            let group = &live.snapshot;
            let a = group.assignment_by_id(&target.assignment_id)?;
            a.step.as_ref().filter(|run| !run.merger && !a.attention.is_empty())?;
            // Commits past a head Git observation rejected, or past a result since invalidated, may be the agent's own:
            // only a head Git observation passed whose result's sole possible problem is a missing report is trusted.
            let git = a
                .result
                .as_ref()
                .filter(|r| r.problems.len() == usize::from(r.missing_report))?
                .observed_git
                .as_ref()?;
            let mut workspace = workspaces::Workspace::from(a.workspace.as_ref()?);
            workspace.commit = git.head.clone();
            (live.repository.clone()?, workspace)
        };
        repository.head_containing(&workspace)
    }

    /// The HEAD of the worktree a parallel step's target runs in, when it contains the commit the step's run started
    /// from. Unlike `operator_head` it trusts any commit there: every target then reviews it again.
    pub(in crate::orchestration) fn run_head(&self, target: &AssignmentTarget) -> Option<String> {
        let (repository, workspace) = {
            let state = self.live.lock().unwrap();
            let live = state.groups.get(&target.group_id).filter(|g| !g.snapshot.superseded)?;
            let a = live.snapshot.assignment_by_id(&target.assignment_id)?;
            let run = a.step.as_ref().filter(|run| run.target.is_some())?;
            let instance = live.snapshot.instance(run.part, &a.ticket_ref)?;
            (
                live.repository.clone()?,
                workspaces::Workspace::from(&instance.workspace),
            )
        };
        repository.head_containing(&workspace)
    }

    /// Choose outcome: routes a step at Needs attention as if it had reported `outcome`, forwarding the note (or
    /// a line naming the choice) as its summary. Forge observes the worktree now under the step role's rules and
    /// routes from that head: the operator may have changed it since the run's report. On a parallel step's target
    /// asking for itself it only gives that target its outcome, and the step routes once every target has one.
    pub fn choose_outcome(&self, request: ChooseOutcome) -> Result<GroupSnapshot> {
        let operator_head = self.operator_head(&request.target);
        let (repository, a) = {
            let state = self.live.lock().unwrap();
            let a = chosen_run(&state, &request)?;
            let repository = state.groups[&request.target.group_id].repository.clone().unwrap();
            (repository, a.clone())
        };
        // Git is read outside the lock.
        let mut workspace = workspaces::Workspace::from(a.workspace.as_ref().unwrap());
        let reviewer = a.step.as_ref().unwrap().role == StepRole::Reviewer;
        // A Reviewer is judged from the operator's commits, as Send message and Additional attempt do.
        if let Some(head) = operator_head.filter(|_| reviewer) {
            workspace.commit = head;
        }
        let observed = repository.observe_step(&workspace, reviewer).map_err(|e| {
            CoreError::from_cli(format!("{e} Fix the worktree and choose again, or run the step again."))
        })?;
        let mut guard = self.live.lock().unwrap();
        let state = &mut *guard;
        let a = chosen_run(state, &request)?;
        let id = a.id.clone();
        let group_id = request.target.group_id.as_str();
        let target_only = state.groups[group_id].snapshot.target_asks(a);
        let targets = if target_only {
            vec![id.clone()]
        } else {
            state.groups[group_id].snapshot.run_targets(a)
        };
        // `OutcomeChoice` in src/ConversationMessage.tsx matches this sentence to tell a missing note: change both.
        let summary = request
            .note
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map_or_else(|| format!("The operator chose “{}”.", request.outcome), str::to_owned);
        let group = &mut state.group_mut(group_id).snapshot;
        for t in targets {
            group.assignment_mut(&t).attention.clear();
        }
        group.retain_writer_head(&id, &observed);
        let a = group.assignment_mut(&id);
        // An ended session settles here; the done ticket then integrates from the engine loop.
        a.settled = true;
        a.input = InputState::Accounted;
        a.result = Some(AssignmentResult {
            final_prose: a.result.take().and_then(|r| r.final_prose),
            observed_git: Some(observed),
            problems: vec![],
            missing_report: false,
            candidate_ready: true,
        });
        // Additional attempt reads the choice should this route exceed max runs.
        a.operator_choice = Some(super::super::OperatorChoice {
            input_revision: a.input_revision,
            report: AssignmentReport {
                outcome: request.outcome.clone(),
                summary: summary.clone(),
            },
            target_only,
        });
        if target_only {
            group.settle_target(&id);
        } else {
            group.route_step(&id, &request.outcome, summary);
        }
        group.attention_resolved();
        // A choice the workflow cannot follow asks again at once: a new question, so a new answer window.
        group.idle_since = None;
        Ok(state.changed_view(group_id))
    }
}
