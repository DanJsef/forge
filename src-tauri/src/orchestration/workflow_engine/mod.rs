//! Workflow engine: runs the frozen preparation workflow in the feature worktree, then each included ticket's
//! ticket workflow one step at a time in the ticket's worktree, integrates tickets that reach done, and runs the
//! combined workflow on the feature tip after the last integration. Every run routes on its reported outcome.
//! Live state only (ADR 0005); sessions, receipts and settlement are the shared `observe` loop's.
use super::{
    AssignmentReport, AssignmentResult, EffectiveProfile, NativePreflight, ObservedCandidate, Orchestration,
    publication::{Publication, Publisher},
    results,
    retained_work::{CandidateStageWrite, RetainedCandidate},
    runtime::{self, identity},
    runtime_contracts::*,
    workspaces,
};
pub(super) use forge_core::NEEDS_ATTENTION;
use forge_core::{
    AgentSelection, MergerSettings, StepOutcome, StepRole, StepSession, StepTarget, TicketDetails, Workflow,
    WorkflowStep,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const MERGED: &str = "merged";
const FEATURE_DIFFERS: &str = "Feature worktree differs from the recorded integration; the group cannot complete:";

pub(super) use super::runtime_contracts::WorkflowPart as Part;
pub(super) use briefing::{parse_report, report_context};
pub(super) use launch::step_preflights;

mod actions;
mod briefing;
mod command;
mod idle;
pub(super) use command::OUTPUT_KIND as COMMAND_OUTPUT_KIND;
mod integration;
mod launch;
mod settlement;

use briefing::{REPORT_INSTRUCTION, briefing, declared_outcomes};
use integration::merger_step;
use launch::{step_assignment, step_profile};
use settlement::{Route, current_report, route};

/// What a workflow assignment runs: one run of one step, one target of a parallel Reviewer step, or the
/// Integration's Merger.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct StepRun {
    pub part: Part,
    pub step: String,
    pub role: StepRole,
    /// The target's name when the step runs several targets in parallel.
    pub target: Option<String>,
    /// The step's run number in its workflow instance; a parallel step's targets share it.
    pub run: u32,
    /// The Merger resolving a conflicted integration; its step is not in the ticket workflow.
    pub merger: bool,
    /// Run again gave a parallel step's target a fresh run in place of this one, which only has to end.
    pub replaced: bool,
}

/// One part in flight: a ticket's ticket workflow, or the group's preparation or combined workflow, which run in
/// the feature worktree under the parent ticket.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct WorkflowInstance {
    pub part: Part,
    pub ticket_ref: String,
    /// The step to run or running; None once the workflow reached done.
    pub step: Option<String>,
    /// Runs per step, counted when a run is routed to.
    pub runs: BTreeMap<String, u32>,
    /// The summary forwarded to the next run.
    pub summary: Option<String>,
    /// The current step's assignment (a parallel step's first target); None until it launches.
    pub run_id: Option<String>,
    /// The ticket or feature worktree; `commit` is the HEAD the next run starts from.
    pub workspace: WorkspaceSnapshot,
    /// The session choice of the route into the pending step.
    pub session: StepSession,
    /// Implementer sessions kept open and idle for continue routes, by step.
    pub sessions: BTreeMap<String, String>,
}

fn part_step<'a>(group: &'a GroupSnapshot, part: Part, name: &str) -> Option<&'a WorkflowStep> {
    group.workflow.steps(part).iter().find(|s| s.name == name)
}

fn all_integrated(group: &GroupSnapshot) -> bool {
    group.integration_slot.is_none()
        && group
            .scope
            .included
            .iter()
            .all(|t| group.integrated.iter().any(|o| o.ticket_ref == t.ticket.reference))
}

/// Done ticket runs whose session already ended, as after Choose outcome on one: no session loop integrates them.
fn ended_done_runs(group: &GroupSnapshot) -> Vec<(String, workspaces::Workspace)> {
    group
        .workflow_instances
        .iter()
        .filter(|w| w.part == Part::Ticket && w.step.is_none())
        .filter_map(|w| group.assignment_by_id(w.run_id.as_deref()?))
        .filter(|a| a.root.is_released() && !group.integrated.iter().any(|o| o.ticket_ref == a.ticket_ref))
        .map(|a| (a.id.clone(), a.workspace.as_ref().unwrap().into()))
        .collect()
}

/// Whether a group-level part has reached done; an empty part has nothing to run.
fn part_done(group: &GroupSnapshot, part: Part) -> bool {
    group.workflow.steps(part).is_empty()
        || group
            .workflow_instances
            .iter()
            .any(|w| w.part == part && w.step.is_none())
}

impl GroupSnapshot {
    /// The workflow instance of `part` for `ticket_ref` (the parent's for a group-level part).
    pub(super) fn instance(&self, part: Part, ticket_ref: &str) -> Option<&WorkflowInstance> {
        self.workflow_instances
            .iter()
            .find(|w| w.part == part && w.ticket_ref == ticket_ref)
    }

    pub(super) fn instance_mut(&mut self, part: Part, ticket_ref: &str) -> &mut WorkflowInstance {
        self.workflow_instances
            .iter_mut()
            .find(|w| w.part == part && w.ticket_ref == ticket_ref)
            .unwrap()
    }

    /// Group-level steps commit on the feature branch; the recorded tip follows so ticket branches and completion
    /// start from it.
    pub(super) fn advance_feature_tip(&mut self, part: Part, head: &str) {
        if part != Part::Ticket {
            self.feature.as_mut().unwrap().commit = head.into();
        }
    }

    /// Whether a step run's session should be released: it is neither the current run (any target of it) nor a
    /// kept Implementer session, or it is only kept and the workflow instance ended, or its group-level part ended.
    /// A Merger's session ends once it no longer holds the integration slot.
    pub(super) fn step_session_ended(&self, id: &str) -> bool {
        let Some(a) = self.assignment_by_id(id) else {
            return false;
        };
        let Some(run) = a.step.as_ref() else {
            return false;
        };
        if run.merger {
            return self.integration_slot.as_ref().is_none_or(|s| s.assignment_id != id);
        }
        if run.replaced {
            return true;
        }
        self.instance(run.part, &a.ticket_ref).is_some_and(|w| {
            let current = w.run_id.as_deref() == Some(id) || self.unrouted_parallel_target(id);
            // A ticket's current run stays for integration; a group-level part has none.
            (w.step.is_none() && w.part != Part::Ticket)
                || !current && (w.step.is_none() || !w.sessions.values().any(|k| k == id))
        })
    }

    /// Whether Run again replaced this run of a parallel step's target.
    pub(super) fn replaced_target(&self, id: &str) -> bool {
        self.assignment_by_id(id)
            .and_then(|a| a.step.as_ref())
            .is_some_and(|run| run.replaced)
    }

    /// Whether `id` is a target of its parallel step's current run, which has not routed yet.
    pub(super) fn unrouted_parallel_target(&self, id: &str) -> bool {
        self.assignment_by_id(id).is_some_and(|a| {
            a.step.as_ref().is_some_and(|run| {
                run.target.is_some()
                    && !run.replaced
                    && self
                        .instance(run.part, &a.ticket_ref)
                        .is_some_and(|w| w.step.as_ref() == Some(&run.step) && w.runs.get(&run.step) == Some(&run.run))
            })
        })
    }

    /// The accepted candidate head the idle drift check compares `id`'s worktree against, when the check applies.
    pub(super) fn drift_expected_head(&self, id: &str) -> Option<String> {
        let a = self.assignment_by_id(id)?;
        let merger_owns = self.integration_slot.as_ref().is_some_and(|slot| {
            let merger = self.assignment_by_id(&slot.assignment_id).unwrap();
            // A step ticket's integration (Forge's merge, then its Merger) owns the whole ticket
            // worktree, which idle parallel Reviewer targets share.
            (a.step.is_some() && slot.ticket_ref == a.ticket_ref)
                || merger.integration.as_ref().is_some_and(|s| s.implementer_id == id)
        });
        // A Merger's publication on its own thread moves this worktree's HEAD once integrated. A waiting
        // parallel target shares its worktree with siblings still working; the last target's own Git
        // observation at the join checks it. At Needs attention the operator may commit; every exit from it
        // (next report, rerun, Choose outcome) observes Git again.
        if a.integration.is_some()
            || !a.attention.is_empty()
            || merger_owns
            || self.replaced_target(id)
            || self.unrouted_parallel_target(id)
            || self.kept_idle_session(id)
            || self.ticket_work_integrated(a)
        {
            return None;
        }
        let result = a.result.as_ref().filter(|r| r.candidate_ready)?;
        result.observed_git.as_ref().map(|g| g.head.clone())
    }

    /// Whether `id` is a session waiting idle with its result already consumed: a kept Implementer session waiting
    /// for a continue route, whose continued run starts from the then-current head, or a ticket's done run whose
    /// result its ticket's integration holds.
    pub(super) fn kept_idle_session(&self, id: &str) -> bool {
        self.workflow_instances.iter().any(|w| {
            if w.run_id.as_deref() == Some(id) {
                w.part == Part::Ticket
                    && w.step.is_none()
                    && self
                        .integration_slot
                        .as_ref()
                        .is_some_and(|s| s.ticket_ref == w.ticket_ref)
            } else {
                w.sessions.values().any(|k| k == id)
            }
        })
    }
}

/// Retries after an effect-free start failure, matching the automatic continuation bound.
const START_RETRIES: u32 = 2;
const START_RETRY_DELAY: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 3000 });

/// Why a ticket did not start; `retry` only when the failed start provably left nothing behind.
pub(super) struct StartFailure {
    message: String,
    retry: bool,
}

impl StartFailure {
    fn no_retry(message: String) -> Self {
        Self { message, retry: false }
    }
}

impl Orchestration {
    /// Engine entry point, after the feature worktree exists and the parent is staged.
    pub(super) fn run_workflow(
        &self,
        repository: &workspaces::Repository,
        prepared: &PreparedLaunch,
        feature: &workspaces::Workspace,
        stop: Arc<AtomicBool>,
    ) {
        let mut tickets: Vec<_> = prepared.scope.included.iter().collect();
        tickets.sort_by(|a, b| {
            (&a.ticket.created_at, &a.ticket.reference).cmp(&(&b.ticket.created_at, &b.ticket.reference))
        });
        let parent = &prepared.scope.parent.ticket.reference;
        let mut feature_check = None;
        let mut retries: BTreeMap<String, (u32, Instant)> = BTreeMap::new();
        let ended = AtomicBool::new(false);
        thread::scope(|threads| {
            if let Err(e) = thread::Builder::new()
                .name("forge-save".into())
                .spawn_scoped(threads, || self.keep_saved(&ended))
            {
                self.update(|s| {
                    s.warnings
                        .push(format!("The group is saved only once it pauses or stops: {e}"))
                });
            }
            while !stop.load(Ordering::SeqCst) && !self.complete_workflow(repository, feature, &mut feature_check) {
                thread::sleep(std::time::Duration::from_millis(10));
                self.reopen_sessions(repository, threads);
                if self.held_by_pause() {
                    continue;
                }
                if !self.start_group_part(Part::Preparation) {
                    self.launch_step(repository, Part::Preparation, parent, threads);
                    continue;
                }
                for ticket in &tickets {
                    let reference = &ticket.ticket.reference;
                    if retries.get(reference).is_some_and(|(_, at)| Instant::now() < *at) {
                        continue;
                    }
                    if let Err(e) = self.start_ticket_workflow(repository, prepared, feature, ticket) {
                        let attempts = retries.get(reference).map_or(1, |(n, _)| n + 1);
                        if e.retry && attempts <= START_RETRIES {
                            retries.insert(reference.clone(), (attempts, Instant::now() + START_RETRY_DELAY));
                            continue;
                        }
                        let message = if attempts > 1 {
                            format!("{} ({attempts} attempts)", e.message)
                        } else {
                            e.message
                        };
                        {
                            let mut state = self.live.lock().unwrap();
                            let group = state.group_mut(self.worker_id());
                            group.blocked_tickets.insert(reference.clone());
                            group.snapshot.start_failures.insert(reference.clone(), message.clone());
                        }
                        self.attention(message);
                    }
                }
                for ticket in &tickets {
                    self.launch_step(repository, Part::Ticket, &ticket.ticket.reference, threads);
                }
                for (id, workspace) in self.read_group(ended_done_runs) {
                    self.integrate_ticket(&id, repository, &workspace, threads);
                }
                if self.read_group(all_integrated) && !self.start_group_part(Part::Combined) {
                    self.launch_step(repository, Part::Combined, parent, threads);
                }
            }
            ended.store(true, Ordering::SeqCst);
        });
        self.update(|s| s.integration_slot = None);
    }

    /// Starts a group-level part once, at its first step in the feature worktree on the recorded feature tip.
    /// Returns whether the part has reached done (or is empty).
    fn start_group_part(&self, part: Part) -> bool {
        let mut state = self.live.lock().unwrap();
        let group = &mut state.group_mut(self.worker_id()).snapshot;
        if part_done(group, part) {
            return true;
        }
        if !group.workflow_instances.iter().any(|w| w.part == part) {
            let first = group.workflow.steps(part)[0].name.clone();
            let instance = WorkflowInstance {
                part,
                ticket_ref: group.scope.parent.ticket.reference.clone(),
                step: Some(first.clone()),
                runs: BTreeMap::from([(first, 1)]),
                summary: None,
                run_id: None,
                workspace: group.feature.clone().unwrap(),
                session: StepSession::Fresh,
                sessions: BTreeMap::new(),
            };
            group.workflow_instances.push(instance);
            state.changed(self.worker_id());
        }
        false
    }

    /// Cuts the ticket's branch from the feature tip, or takes its retained branch on restart, and starts its
    /// workflow at the first step, once every included prerequisite has integrated. Integrated tickets are skipped.
    fn start_ticket_workflow(
        &self,
        repository: &workspaces::Repository,
        prepared: &PreparedLaunch,
        feature: &workspaces::Workspace,
        ticket: &TicketDetails,
    ) -> Result<(), StartFailure> {
        let reference = &ticket.ticket.reference;
        // Workspace dispatch and publication share the short Git-effects order.
        let _effects = repository.effects.lock().unwrap();
        let state = self.live.lock().unwrap();
        let live = &state.groups[self.worker_id()];
        if live.stop.load(Ordering::SeqCst) || live.snapshot.status.is_paused() || !live.can_start_ticket(reference) {
            return Ok(());
        }
        let group = &live.snapshot;
        let mut expected = feature.clone();
        expected.commit = group.feature.as_ref().unwrap().commit.clone();
        let first = group.workflow.ticket[0].name.clone();
        let preparation = group
            .workflow_instances
            .iter()
            .find(|w| w.part == Part::Preparation)
            .and_then(|w| w.summary.clone());
        let group_id = group.id.clone();
        let successor = group.source_group_id.is_some();
        let retained = group.retained_candidates.get(reference).cloned();
        drop(state);
        let ownership = if successor {
            repository.retained_ownership(&expected)
        } else {
            Ok(())
        };
        let feature = ownership
            .and_then(|_| repository.current_feature(&expected))
            .map_err(|e| {
                StartFailure::no_retry(format!(
                    "Feature state differs from the recorded integration; {reference} not started: {e}"
                ))
            })?;
        let workspace = if let Some(retained) = retained {
            let (mut workspace, head) = retained
                .verify(repository)
                .map_err(|e| StartFailure::no_retry(format!("Retained work for {reference} not restarted: {e}")))?;
            // The restart's first run starts from, and keeps, the current retained head.
            workspace.commit = head;
            workspace
        } else {
            let path = Path::new(&prepared.workspace_parent).join(format!("forge-{group_id}-{reference}"));
            repository
                .create_child(
                    &feature,
                    &feature.commit,
                    &format!("forge/{group_id}/{reference}"),
                    &path,
                )
                .map_err(|e| {
                    if !e.effect_free {
                        self.update(|g| {
                            g.retained_candidates.entry(reference.clone()).or_default();
                        });
                    }
                    StartFailure {
                        retry: e.effect_free,
                        message: format!(
                            "Workspace creation for {reference} failed at {}: {}",
                            e.path.display(),
                            e.message
                        ),
                    }
                })?
        };
        let parent = reference == &prepared.scope.parent.ticket.reference;
        self.update(|s| {
            s.retained_candidates
                .entry(reference.clone())
                .or_insert_with(|| RetainedCandidate {
                    workspace: Some((&workspace).into()),
                    head: String::new(),
                    stage_write: if parent {
                        Default::default()
                    } else {
                        CandidateStageWrite::Pending(ticket.ticket.revision.clone())
                    },
                })
                .head = workspace.commit.clone();
            s.workflow_instances.push(WorkflowInstance {
                part: Part::Ticket,
                ticket_ref: reference.clone(),
                step: Some(first.clone()),
                runs: BTreeMap::from([(first, 1)]),
                summary: preparation,
                run_id: None,
                workspace: (&workspace).into(),
                session: StepSession::Fresh,
                sessions: BTreeMap::new(),
            })
        });
        if !parent && ticket.ticket.stage != forge_core::Stage::InProgress {
            self.stage(ticket);
        }
        Ok(())
    }

    /// Completes the group once every included ticket has integrated, the combined workflow reached done (or is
    /// empty) and every session is released. A feature worktree that fails its check asks the operator once and
    /// is rechecked at most once a second (`retry_at`).
    fn complete_workflow(
        &self,
        repository: &workspaces::Repository,
        feature: &workspaces::Workspace,
        retry_at: &mut Option<Instant>,
    ) -> bool {
        let _effects = repository.effects.lock().unwrap();
        let mut control = self.live.lock().unwrap();
        let group = &control.groups[self.worker_id()].snapshot;
        if group.status == GroupStatus::Completed {
            return true;
        }
        let mut feature = feature.clone();
        feature.commit = group.feature.as_ref().unwrap().commit.clone();
        // A restart with every ticket integrated and an empty combined workflow launches nothing.
        if !matches!(
            group.status,
            GroupStatus::Starting | GroupStatus::Running | GroupStatus::Attention
        ) || !all_integrated(group)
            || !part_done(group, Part::Combined)
            || group.has_unreleased_current_root()
            || retry_at.is_some_and(|at| Instant::now() < at)
        {
            return false;
        }
        if let Err(e) = repository.current_feature(&feature) {
            drop(control);
            if retry_at.is_none() {
                self.attention(format!("{FEATURE_DIFFERS} {e}"));
            }
            *retry_at = Some(Instant::now() + Duration::from_secs(1));
            return false;
        }
        if retry_at.is_some() {
            let group = &mut control.group_mut(self.worker_id()).snapshot;
            group.attention.retain(|m| !m.starts_with(FEATURE_DIFFERS));
        }
        self.complete_group(control, repository, &feature);
        self.read_group(|g| g.status == GroupStatus::Completed)
    }
}
