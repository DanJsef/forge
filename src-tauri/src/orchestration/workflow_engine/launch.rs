//! Launching step runs: each step's checked profile, its assignments, and their agents.
use super::*;

type Launch = Result<(EffectiveProfile, String, workspaces::Workspace), String>;

/// The part's step waiting to launch, once its workflow has no run in flight and the ticket's previous sessions
/// are released (kept Implementer sessions aside), with the kept session its route continues, if still open.
fn pending_step(state: &runtime::Group, part: Part, ticket_ref: &str) -> Option<(WorkflowStep, Option<String>)> {
    if state.stop.load(Ordering::SeqCst) || state.snapshot.status.is_paused() {
        return None;
    }
    let group = &state.snapshot;
    let instance = group.instance(part, ticket_ref).filter(|w| w.run_id.is_none())?;
    let step = part_step(group, part, instance.step.as_deref()?)?;
    if group
        .iter_assignments()
        .any(|a| a.ticket_ref == ticket_ref && !a.root.is_released() && !instance.sessions.values().any(|k| k == &a.id))
    {
        return None;
    }
    let sessions = instance.sessions.get(&step.name);
    // A resumed group is still opening the kept session again.
    if sessions.is_some_and(|k| group.assignment_by_id(k).unwrap().root == RootState::Pending) {
        return None;
    }
    // A closed kept session falls back to a fresh run.
    let kept = sessions
        .filter(|k| {
            group.assignment_by_id(k).unwrap().root == RootState::Owned
                && !state.assignment_stops[*k].load(Ordering::SeqCst)
        })
        .filter(|_| step.role == StepRole::Implementer && instance.session == StepSession::Continue)
        .cloned();
    Some((step.clone(), kept))
}

/// The targets of the part's current step run that Run again replaced, once their replaced sessions are released.
fn pending_targets(state: &runtime::Group, part: Part, ticket_ref: &str) -> Option<(WorkflowStep, Vec<StepTarget>)> {
    if state.stop.load(Ordering::SeqCst) || state.snapshot.status.is_paused() {
        return None;
    }
    let group = &state.snapshot;
    let instance = group.instance(part, ticket_ref)?;
    let targets: Vec<_> = group
        .targets_to_rerun(instance)
        .into_iter()
        .filter(|target| {
            !group.iter_assignments().any(|a| {
                a.ticket_ref == ticket_ref
                    && !a.root.is_released()
                    && a.step
                        .as_ref()
                        .is_some_and(|run| run.replaced && run.target.as_ref() == Some(&target.name))
            })
        })
        .cloned()
        .collect();
    let step = part_step(group, part, instance.step.as_deref()?)?;
    (!targets.is_empty()).then(|| (step.clone(), targets))
}

/// Continues the step in its kept Implementer session with the previous step's summary.
fn continue_kept_session(state: &mut runtime::Group, part: Part, ticket_ref: &str, step: &str, kept: String) {
    let group = &mut state.snapshot;
    let instance = group.instance_mut(part, ticket_ref);
    instance.run_id = Some(kept.clone());
    let message = format!(
        "Summary from the previous step:\n{}\n\n{REPORT_INSTRUCTION}",
        instance.summary.as_deref().unwrap_or_default()
    );
    let workspace = instance.workspace.clone();
    let a = group.assignment_mut(&kept);
    a.workspace = Some(workspace);
    a.activity = format!("continuing {step}");
    // Routing closed its input; the continued run takes steering again.
    a.input_open = true;
    let request = group.admit_input(&kept, MessageOrigin::Forge, message);
    // A continued step conversation gets a fresh automatic continuation budget per run.
    let a = group.assignment_mut(&kept);
    a.run_messages_start = a.steering_messages.len();
    state.messages.entry(kept).or_default().push_back(request);
}

/// Adds one target's assignment of a fresh step run, returning what its agent launches with.
fn add_target_run(
    state: &mut runtime::Group,
    part: Part,
    ticket_ref: &str,
    step: &WorkflowStep,
    target: &StepTarget,
) -> (String, Arc<AtomicBool>, Launch) {
    let id = identity();
    let stop = Arc::new(AtomicBool::new(false));
    let group = &mut state.snapshot;
    let instance = group.instance(part, ticket_ref).unwrap();
    let workspace = instance.workspace.clone();
    let context = briefing(
        group,
        part,
        ticket_ref,
        step,
        target,
        &workspace,
        instance.summary.as_deref(),
    );
    let name = (step.targets.len() > 1).then(|| target.name.clone());
    let profile = step_profile(&group.native, Some(part), step, target).map(|mut profile| {
        if let Some(name) = &name {
            profile.label = format!("{} · {name}", step.name);
        }
        profile
    });
    let run = StepRun {
        part,
        step: step.name.clone(),
        role: step.role,
        target: name,
        run: instance.runs.get(&step.name).copied().unwrap_or(1),
        merger: false,
        replaced: false,
    };
    let instance = group.instance_mut(part, ticket_ref);
    instance.run_id.get_or_insert_with(|| id.clone());
    // A fresh run replaces the step's kept session, which `step_session_ended` then releases.
    instance.sessions.remove(&step.name);
    group.add_assignment(step_assignment(&id, ticket_ref, run, &workspace, &profile, &context));
    state.assignment_stops.insert(id.clone(), stop.clone());
    let launch = profile.map(|profile| (profile, context, workspaces::Workspace::from(&workspace)));
    (id, stop, launch)
}

/// What preparation checks for a workflow: the agent of each step and of each target with its own, then the
/// Merger's. Targets using the step's agent share its check.
pub(in crate::orchestration) fn step_preflights(workflow: &Workflow) -> Vec<(String, AgentSelection)> {
    let merger = merger_step(&workflow.merger);
    let steps = Part::ALL
        .into_iter()
        .flat_map(|part| workflow.steps(part).iter().map(move |step| (Some(part), step)))
        .chain([(None, &merger)]);
    let mut checks = vec![];
    for (part, step) in steps {
        // A command step has no targets.
        for target in &step.targets {
            let check = preflight(part, step, target);
            if !checks.contains(&check) {
                checks.push(check);
            }
        }
    }
    checks
}

/// A target's preflight entry: `<Part> · <Step>`, then its name if it has its own agent, and the agent it runs on.
/// A `None` part is the Integration's Merger.
fn preflight(part: Option<Part>, step: &WorkflowStep, target: &StepTarget) -> (String, AgentSelection) {
    let key = format!("{} · {}", part.map_or("Integration", Part::title), step.name);
    match &target.agent {
        Some(agent) => (format!("{key} · {}", target.name), agent.clone()),
        None => (key, step.selection()),
    }
}

/// The launch profile of a step's target: preparation's resolution of its agent, labelled with the step name and
/// with no system-prompt text.
pub(super) fn step_profile(
    native: &NativePreflight,
    part: Option<Part>,
    step: &WorkflowStep,
    target: &StepTarget,
) -> Result<EffectiveProfile, String> {
    let (key, agent) = preflight(part, step, target);
    native
        .profiles
        .iter()
        // A step may be named like another step's target, so the label alone could find the wrong agent.
        .find(|p| p.label == key && p.configured == agent)
        .map(|p| EffectiveProfile {
            label: step.name.clone(),
            ..p.clone()
        })
        .ok_or_else(|| format!("Preparation did not check {key}. Prepare again."))
}

impl GroupSnapshot {
    /// The targets of `instance`'s launched parallel step without a current run, since Run again replaced it.
    pub(super) fn targets_to_rerun(&self, instance: &WorkflowInstance) -> Vec<&StepTarget> {
        let Some(step) = instance
            .step
            .as_deref()
            .filter(|_| instance.run_id.is_some())
            .and_then(|name| part_step(self, instance.part, name))
            .filter(|step| step.targets.len() > 1)
        else {
            return vec![];
        };
        let started: Vec<_> = self
            .iter_assignments()
            .filter(|a| a.ticket_ref == instance.ticket_ref && self.unrouted_parallel_target(&a.id))
            .filter_map(|a| a.step.as_ref())
            .filter(|run| run.part == instance.part)
            .filter_map(|run| run.target.as_ref())
            .collect();
        step.targets.iter().filter(|t| !started.contains(&&t.name)).collect()
    }
}

impl Orchestration {
    /// Launches the part's pending step run, or the targets it runs again, once the previous session is released.
    pub(super) fn launch_step<'scope>(
        &'scope self,
        repository: &'scope workspaces::Repository,
        part: Part,
        ticket_ref: &str,
        threads: &'scope thread::Scope<'scope, '_>,
    ) {
        let launches = {
            let mut state = self.live.lock().unwrap();
            let group = state.group_mut(self.worker_id());
            let (step, kept, targets) = if let Some((step, kept)) = pending_step(group, part, ticket_ref) {
                let targets = step.targets.clone();
                (step, kept, targets)
            } else if let Some((step, targets)) = pending_targets(group, part, ticket_ref) {
                (step, None, targets)
            } else {
                return;
            };
            if let Some(kept) = kept {
                continue_kept_session(group, part, ticket_ref, &step.name, kept);
                state.changed(self.worker_id());
                return;
            }
            if step.role == StepRole::Command {
                let (id, stop, workspace) = command::add_command_run(group, part, ticket_ref, &step);
                state.changed(self.worker_id());
                drop(state);
                let worker = id.clone();
                if let Err(e) = thread::Builder::new()
                    .name(format!("forge-{ticket_ref}-command"))
                    .spawn_scoped(threads, move || self.run_command(&worker, stop, repository, workspace))
                {
                    self.launch_failed(&id, format!("Command worker could not start: {e}"));
                }
                return;
            }
            let launches: Vec<_> = targets
                .iter()
                .map(|target| add_target_run(group, part, ticket_ref, &step, target))
                .collect();
            state.changed(self.worker_id());
            launches
        };
        for (id, stop, launch) in launches {
            let (profile, context, workspace) = match launch {
                Ok(launch) => launch,
                Err(e) => {
                    self.launch_failed(&id, e);
                    continue;
                }
            };
            let worker = id.clone();
            if let Err(e) =
                thread::Builder::new()
                    .name(format!("forge-{ticket_ref}"))
                    .spawn_scoped(threads, move || {
                        self.run_assignment(&worker, stop, repository, workspace, profile, context);
                    })
            {
                self.launch_failed(&id, format!("Assignment worker could not start: {e}"));
            }
        }
    }

    /// An assignment whose agent never started needs attention.
    pub(in crate::orchestration) fn launch_failed(&self, id: &str, message: String) {
        self.attention_for(id, message);
        self.end_for_pause(id, RootState::NoSpawn);
    }
}

pub(super) fn step_assignment(
    id: &str,
    ticket_ref: &str,
    run: StepRun,
    workspace: &WorkspaceSnapshot,
    profile: &Result<EffectiveProfile, String>,
    context: &str,
) -> AssignmentSnapshot {
    let profile = profile.clone().unwrap_or_else(|_| EffectiveProfile {
        label: run.step.clone(),
        configured: AgentSelection {
            runtime: Default::default(),
            model: None,
            reasoning: None,
        },
        model: None,
        reasoning: None,
        supported_reasoning: vec![],
        problems: vec![],
    });
    AssignmentSnapshot {
        step: Some(run),
        session_id: None,
        process: None,
        suspended: false,
        resume_command: None,
        pause: None,
        pause_unavailable: None,
        command: None,
        command_end: None,
        id: id.into(),
        ticket_ref: ticket_ref.into(),
        workspace: Some(workspace.clone()),
        profile,
        context: context.into(),
        result: None,
        report_history: vec![],
        operator_choice: None,
        integration: None,
        activity: "starting".into(),
        input: InputState::NotSubmitted,
        input_revision: 0,
        steering_messages: vec![],
        run_messages_start: 0,
        settled: false,
        root: RootState::Pending,
        input_open: false,
        clear_queue_acknowledged: false,
        abort_acknowledged: false,
        conversation: vec![],
        attention: vec![],
        warnings: vec![],
    }
}
