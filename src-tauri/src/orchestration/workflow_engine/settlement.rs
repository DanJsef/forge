//! Settling a step run: accepting its report, joining parallel targets, and routing on the outcome.
use super::*;

pub(super) const NO_REPORT: &str = "The turn ended without a valid forge_report_result report for the current input.";

/// Where a reported outcome leads.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Route {
    Done,
    Next(String),
    /// The next step already used its max runs.
    Exceeded(String, u32),
}

pub(super) fn route(steps: &[WorkflowStep], from: &str, outcome: &str, runs: &BTreeMap<String, u32>) -> Option<Route> {
    let declared = steps
        .iter()
        .find(|s| s.name == from)?
        .outcomes
        .iter()
        .find(|o| o.name == outcome)?;
    let Some(next) = &declared.next else {
        return Some(Route::Done);
    };
    let max = steps.iter().find(|s| &s.name == next)?.max_runs;
    Some(if runs.get(next).copied().unwrap_or(0) >= max {
        Route::Exceeded(next.clone(), max)
    } else {
        Route::Next(next.clone())
    })
}

/// The assignment's valid report for its current input.
pub(super) fn current_report(a: &AssignmentSnapshot) -> Option<&AssignmentReport> {
    a.report_history
        .iter()
        .rev()
        .find(|r| r.invalidated.is_none() && r.input_revision == a.input_revision)
        .map(|r| &r.report)
}

/// The outcome a target of a parallel step has: the operator's for its current input, else its accepted report's.
/// None while it works or needs the operator.
fn target_outcome(a: &AssignmentSnapshot) -> Option<&AssignmentReport> {
    if !a.settled || !a.result.as_ref().is_some_and(|r| r.candidate_ready) {
        return None;
    }
    a.operator_choice
        .as_ref()
        .filter(|c| c.input_revision == a.input_revision)
        .map(|c| &c.report)
        .or_else(|| current_report(a))
        .filter(|r| r.outcome != NEEDS_ATTENTION)
}

impl GroupSnapshot {
    /// Whether `a` is a target that has its outcome while its parallel step has not routed.
    pub(in crate::orchestration) fn waits_for_targets(&self, a: &AssignmentSnapshot) -> bool {
        self.unrouted_parallel_target(&a.id) && target_outcome(a).is_some()
    }

    /// The outcome and summary the parallel step run of target `id` settles on: the highest-priority outcome in the
    /// declared order, with every target's summary under its name. None until every target has an outcome.
    pub(super) fn join_step(&self, id: &str) -> Option<(String, String)> {
        let a = self.assignment_by_id(id).unwrap();
        let run = a.step.as_ref().unwrap();
        let step = part_step(self, run.part, &run.step).unwrap();
        let targets = self.run_targets(a);
        let joined = step
            .targets
            .iter()
            .map(|target| {
                targets
                    .iter()
                    .map(|t| self.assignment_by_id(t).unwrap())
                    .find(|t| t.step.as_ref().unwrap().target.as_ref() == Some(&target.name))
                    .and_then(target_outcome)
                    .map(|report| (&target.name, report))
            })
            .collect::<Option<Vec<_>>>()?;
        let outcome = joined.iter().map(|(_, report)| &report.outcome).min_by_key(|outcome| {
            step.outcomes
                .iter()
                .position(|o| &o.name == *outcome)
                .unwrap_or(usize::MAX)
        })?;
        let summary = joined
            .iter()
            .map(|(name, report)| format!("{name}:\n{}", report.summary))
            .collect::<Vec<_>>()
            .join("\n\n");
        Some((outcome.clone(), summary))
    }

    /// Routes the parallel step run of target `id`, which just got its outcome, once every target has one.
    /// Returns whether its session is released now.
    pub(super) fn settle_target(&mut self, id: &str) -> bool {
        let Some((outcome, summary)) = self.join_step(id) else {
            self.assignment_mut(id).activity = "target settled; waiting for the other targets".into();
            return false;
        };
        // What the step asked before, on another target, is asked again or answered by this route.
        for t in self.run_targets(self.assignment_by_id(id).unwrap()) {
            self.assignment_mut(&t).attention.clear();
        }
        let release = self.route_step(id, &outcome, summary);
        self.attention_resolved();
        release
    }

    /// Routes a settled, accepted step run on its outcome, or asks the operator on `id`. Returns whether its
    /// session is released now.
    pub(super) fn route_step(&mut self, id: &str, outcome: &str, summary: String) -> bool {
        let a = self.assignment_by_id(id).unwrap();
        let ticket = a.ticket_ref.clone();
        let run = a.step.as_ref().unwrap();
        let part = run.part;
        let from = run.step.clone();
        let merger = run.merger;
        let implementer = run.role == StepRole::Implementer;
        // Absent only for a Merger's needs_attention, which never routes.
        let head = a.result.as_ref().unwrap().observed_git.as_ref().map(|g| g.head.clone());
        if merger && outcome == MERGED {
            // Published by `integrate_ticket` from the slot it holds; released once integrated.
            self.assignment_mut(id).activity = "merged; awaiting publication".into();
            return false;
        }
        let instance = self.instance(part, &ticket).unwrap();
        let route = (outcome != NEEDS_ATTENTION)
            .then(|| route(self.workflow.steps(part), &from, outcome, &instance.runs))
            .flatten();
        let attention = match &route {
            None if outcome == NEEDS_ATTENTION => Some(format!("{ticket} · {from} needs attention: {summary}")),
            None => Some(format!(
                "{ticket} · {from} reported “{outcome}”, which this step does not declare."
            )),
            Some(Route::Exceeded(next, max)) => Some(format!(
                "{ticket} · {from} routes to {next}, which already used its max runs ({max})."
            )),
            Some(_) => None,
        };
        if let Some(message) = attention {
            self.raise_attention();
            let a = self.assignment_mut(id);
            a.activity = "step needs attention".into();
            a.attention.push(message);
            return false;
        }
        let session = part_step(self, part, &from)
            .and_then(|s| s.outcomes.iter().find(|o| o.name == outcome))
            .map(|o| o.session)
            .unwrap_or_default();
        let head = head.unwrap();
        self.advance_feature_tip(part, &head);
        // A routed run's input is closed: its outcome already decided what happens next.
        self.assignment_mut(id).input_open = false;
        let instance = self.instance_mut(part, &ticket);
        match route.unwrap() {
            Route::Next(next) => {
                if implementer {
                    instance.sessions.insert(from, id.into());
                }
                instance.session = session;
                *instance.runs.entry(next.clone()).or_default() += 1;
                instance.step = Some(next.clone());
                instance.summary = Some(summary);
                instance.run_id = None;
                instance.workspace.commit = head;
                self.assignment_mut(id).activity = format!("routed to {next}");
                !implementer
            }
            _ => {
                instance.step = None;
                instance.workspace.commit = head;
                if part != Part::Ticket {
                    // The preparation summary reaches every ticket's first step.
                    instance.summary = Some(summary);
                    self.assignment_mut(id).activity = "workflow done".into();
                    return true;
                }
                // The routing run integrates: it has an accepted head, unlike a parallel step's first target.
                instance.run_id = Some(id.into());
                // Released once integrated, like any finished ticket session.
                self.assignment_mut(id).activity = "ticket workflow done; awaiting integration".into();
                false
            }
        }
    }
}

impl Orchestration {
    /// Settles a step run after its turn is confirmed idle: accepts it, sends an automatic continuation naming
    /// the problem, or asks the operator. Returns whether its session is released now.
    pub(in crate::orchestration) fn finish_step(
        &self,
        id: &str,
        final_prose: Option<String>,
        observed: Result<ObservedCandidate, String>,
        stop: &AtomicBool,
        input_revision: u32,
    ) -> bool {
        let mut guard = self.live.lock().unwrap();
        let state = &mut *guard;
        let limit = results::AUTOMATIC_CONTINUATION_LIMIT;
        #[cfg(test)]
        let limit = state.automatic_continuation_limit.unwrap_or(limit);
        let live = state.group_mut(self.worker_id());
        let group = &mut live.snapshot;
        let a = group.assignment_by_id(id).unwrap();
        if stop.load(Ordering::SeqCst)
            || matches!(
                group.status,
                GroupStatus::Stopping | GroupStatus::Stopped | GroupStatus::Rejected
            )
            || a.input_revision != input_revision
            || group.replaced_target(id)
        {
            state.changed(self.worker_id());
            return false;
        }
        let mut problems = vec![];
        let report = current_report(a).cloned();
        let parallel = a.step.as_ref().is_some_and(|r| r.target.is_some());
        // A Merger asking the operator may leave its merge unresolved.
        let merger_attention =
            a.step.as_ref().is_some_and(|r| r.merger) && report.as_ref().is_some_and(|r| r.outcome == NEEDS_ATTENTION);
        let observed_git = observed
            .map_err(|e| {
                if !merger_attention {
                    problems.push(format!("Git observation rejected this run: {e}"))
                }
            })
            .ok();
        if report.is_none() {
            problems.push(NO_REPORT.into());
        }
        let ready = problems.is_empty();
        let continuation = (!ready)
            .then(|| results::automatic_continuation(a, &problems, limit))
            .flatten();
        if let Some(observed) = &observed_git {
            group.retain_writer_head(id, observed);
        }
        let assignment = group.assignment_mut(id);
        assignment.settled = true;
        assignment.input = InputState::Accounted;
        assignment.input_open = true;
        assignment.result = Some(AssignmentResult {
            final_prose,
            observed_git,
            problems: problems.clone(),
            missing_report: report.is_none(),
            candidate_ready: ready,
        });
        let mut release = false;
        if let Some(message) = continuation {
            assignment.activity = "automatic continuation".into();
            let request = group.admit_input(id, MessageOrigin::Forge, message);
            live.messages.entry(id.into()).or_default().push_back(request);
        } else if let Some(report) = report.filter(|_| ready) {
            // A target that needs attention asks at once, whatever the other targets do.
            release = if parallel && report.outcome != NEEDS_ATTENTION {
                group.settle_target(id)
            } else {
                group.route_step(id, &report.outcome, report.summary)
            };
        } else {
            assignment.activity = "settled; result needs attention".into();
            assignment.attention.extend(problems);
            group.raise_attention();
        }
        state.changed(self.worker_id());
        release
    }
}
