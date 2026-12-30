//! Integration: Forge brings a done ticket into the feature branch, starting a Merger when the merge conflicts.
use super::*;

/// The Integration's Merger as a step: the configured target and selections, with the fixed outcome `merged`.
pub(super) fn merger_step(settings: &MergerSettings) -> WorkflowStep {
    WorkflowStep {
        name: "Merger".into(),
        role: StepRole::Implementer,
        targets: vec![StepTarget {
            name: String::new(),
            target: settings.target.clone(),
            agent: None,
        }],
        runtime: settings.runtime,
        model: settings.model.clone(),
        reasoning: settings.reasoning.clone(),
        max_runs: 1,
        outcomes: vec![StepOutcome {
            name: MERGED.into(),
            hint: "The conflicts are resolved and the merge is committed.".into(),
            next: None,
            session: Default::default(),
        }],
        command: None,
    }
}

/// What a ticket's integration does next.
#[derive(Debug, PartialEq, Eq)]
enum IntegrationStep {
    /// Forge fast-forwards or merges the done run's head.
    Publish,
    /// Forge publishes the Merger's accepted merge.
    PublishMerge,
    /// An Additional attempt on its Merger handed the done run the slot back.
    RestartMerger,
}

pub(super) struct ReadyIntegration {
    /// The ticket's done run.
    writer: String,
    head: String,
    step: IntegrationStep,
}

impl GroupSnapshot {
    /// The integration the run `id` can continue now, as its ticket's done run or as the Merger holding the slot.
    pub(super) fn ready_integration(&self, id: &str) -> Option<ReadyIntegration> {
        let a = self.assignment_by_id(id)?;
        let merger = a.integration.as_ref().map(|s| s.implementer_id.clone());
        let step = match (&merger, &self.integration_slot) {
            (_, Some(slot)) if slot.assignment_id != id || slot.publishing => return None,
            (Some(_), Some(_)) => IntegrationStep::PublishMerge,
            (None, Some(_)) => IntegrationStep::RestartMerger,
            // A done run whose Merger ended without publication never starts another.
            (None, None)
                if !self
                    .iter_assignments()
                    .any(|m| m.integration.as_ref().is_some_and(|s| s.implementer_id == id)) =>
            {
                IntegrationStep::Publish
            }
            _ => return None,
        };
        let writer = merger.unwrap_or_else(|| id.into());
        let done = self.workflow_instances.iter().any(|w| {
            w.part == Part::Ticket
                && w.ticket_ref == a.ticket_ref
                && w.step.is_none()
                && w.run_id.as_deref() == Some(&writer)
        });
        let accepted = |a: &AssignmentSnapshot| a.settled && a.input == InputState::Accounted && a.attention.is_empty();
        if !done
            || self.integrated.iter().any(|o| o.ticket_ref == a.ticket_ref)
            || !accepted(a)
            || !accepted(self.assignment_by_id(&writer)?)
        {
            return None;
        }
        let head = a
            .result
            .as_ref()
            .filter(|r| r.candidate_ready)?
            .observed_git
            .as_ref()?
            .head
            .clone();
        Some(ReadyIntegration { writer, head, step })
    }
}

impl Orchestration {
    /// Integration hook, polled by the done run's and its Merger's session loops: Forge fast-forwards or merges
    /// cleanly through the single integration slot, starts a Merger when its merge conflicts, and publishes the
    /// Merger's accepted merge.
    pub(in crate::orchestration) fn integrate_ticket<'scope>(
        &self,
        id: &str,
        repository: &'scope workspaces::Repository,
        workspace: &workspaces::Workspace,
        threads: &'scope thread::Scope<'scope, '_>,
    ) {
        let (ReadyIntegration { writer, head, step }, feature) = {
            let state = self.live.lock().unwrap();
            let live = &state.groups[self.worker_id()];
            let group = &live.snapshot;
            let Some(ready) = group.ready_integration(id) else {
                return;
            };
            if matches!(group.status, GroupStatus::Stopping | GroupStatus::Stopped)
                || group.status.is_paused()
                // An ended session's stop no longer guards anything; its settled result does.
                || (live.assignment_stops[id].load(Ordering::SeqCst)
                    && !group.assignment_by_id(id).unwrap().root.is_released())
            {
                return;
            }
            (ready, workspaces::Workspace::from(group.feature.as_ref().unwrap()))
        };
        if step == IntegrationStep::RestartMerger {
            self.start_step_merger(id, &head, repository, workspace, threads);
            return;
        }
        if step == IntegrationStep::PublishMerge {
            let mut workspace = workspace.clone();
            workspace.commit = feature.commit.clone();
            self.publish_integration(&writer, Publisher::Merger(id), &head, repository, &feature, &workspace);
            return;
        }
        if self.publish_integration(id, Publisher::Forge, &head, repository, &feature, workspace)
            == Publication::Conflicted
        {
            self.start_step_merger(id, &head, repository, workspace, threads);
        }
    }

    /// Starts the Merger in the done run's worktree, where Forge's conflicted merge is in progress, passing it
    /// the integration slot.
    fn start_step_merger<'scope>(
        &self,
        writer: &str,
        head: &str,
        repository: &'scope workspaces::Repository,
        workspace: &workspaces::Workspace,
        threads: &'scope thread::Scope<'scope, '_>,
    ) {
        let (id, stop, launch) = {
            let mut state = self.live.lock().unwrap();
            let stopping = state.groups[self.worker_id()].stop.load(Ordering::SeqCst);
            let group = &mut state.group_mut(self.worker_id()).snapshot;
            if stopping {
                group.integration_slot = None;
                state.changed(self.worker_id());
                return;
            }
            if group.status.is_paused() {
                // The done run keeps the slot, and starts the Merger once the group resumes.
                if let Some(slot) = &mut group.integration_slot {
                    slot.publishing = false;
                }
                state.changed(self.worker_id());
                return;
            }
            let ticket_ref = group.assignment_by_id(writer).unwrap().ticket_ref.clone();
            let mut step = merger_step(&group.workflow.merger);
            let mut start = WorkspaceSnapshot::from(workspace);
            start.commit = head.into();
            let feature = group.feature.as_ref().unwrap();
            let branch = |r: &str| r.strip_prefix("refs/heads/").unwrap_or(r).to_owned();
            step.targets[0].target = format!(
                "Forge is merging {} at {} into {} at {head}; the merge conflicted; if no merge is in progress here, merge the feature tip again and resolve it.\n\n{}",
                branch(&feature.reference),
                feature.commit,
                branch(&start.reference),
                step.targets[0].target
            );
            let id = identity();
            let context = briefing(group, Part::Ticket, &ticket_ref, &step, &step.targets[0], &start, None);
            let profile = step_profile(&group.native, None, &step, &step.targets[0]);
            let run = StepRun {
                part: Part::Ticket,
                step: step.name.clone(),
                role: step.role,
                target: None,
                run: 1,
                merger: true,
                replaced: false,
            };
            let mut merger = step_assignment(&id, &ticket_ref, run, &start, &profile, &context);
            merger.integration = Some(MergerSubject {
                implementer_id: writer.into(),
                head: head.into(),
            });
            group.integration_slot = Some(IntegrationSlot {
                assignment_id: id.clone(),
                ticket_ref,
                publishing: false,
            });
            group.assignment_mut(writer).activity = "integration conflicts; Merger resolving".into();
            group.add_assignment(merger);
            let stop = Arc::new(AtomicBool::new(false));
            state
                .group_mut(self.worker_id())
                .assignment_stops
                .insert(id.clone(), stop.clone());
            state.changed(self.worker_id());
            let launch = profile.map(|profile| (profile, context, workspaces::Workspace::from(&start)));
            (id, stop, launch)
        };
        let (profile, context, workspace) = match launch {
            Ok(launch) => launch,
            Err(e) => {
                self.update(|s| s.integration_slot = None);
                self.launch_failed(&id, e);
                return;
            }
        };
        let runtime = self.clone();
        let worker = id.clone();
        if let Err(e) = thread::Builder::new()
            .name("forge-merger".into())
            .spawn_scoped(threads, move || {
                runtime.run_assignment(&worker, stop, repository, workspace, profile, context);
            })
        {
            self.update(|s| s.integration_slot = None);
            self.launch_failed(&id, format!("Merger worker could not start: {e}"));
        }
    }
}
