//! Continuous session observation, reconciliation, candidate validation and cancellation.
use super::{Orchestration, conversation::ConversationProjection, runtime_contracts::*, session_protocol::*};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// How long a session may take to acknowledge input, report its state or pause.
const SESSION_TIMEOUT: Duration = Duration::from_secs(20);

// Evidence and deadlines for one prompt; receipts and query IDs span prompts.
struct PromptObservation {
    id: String,
    ack_deadline: Instant,
    accepted: bool,
    handled: bool,
    activity_seen: bool,
    input_observed: bool,
    settled: bool,
    final_prose: Option<String>,
    query: Option<(String, u64, Instant)>,
    reconciliation_deadline: Option<Instant>,
}

impl PromptObservation {
    fn new(id: String, timeout: Duration) -> Self {
        Self {
            id,
            ack_deadline: Instant::now() + timeout,
            accepted: false,
            handled: false,
            activity_seen: false,
            input_observed: false,
            settled: false,
            final_prose: None,
            query: None,
            reconciliation_deadline: None,
        }
    }
}

impl GroupSnapshot {
    fn mark_activity_unsettled(&mut self, id: &str, stop: &AtomicBool, receipt_problem: Option<&str>) {
        let transferred = self
            .integration_slot
            .as_ref()
            .and_then(|slot| self.assignment_by_id(&slot.assignment_id))
            .and_then(|a| a.integration.as_ref())
            .is_some_and(|subject| subject.implementer_id == id);
        let a = self.assignment_mut(id);
        a.settled = false;
        if let Some(reason) = receipt_problem {
            super::reporting::invalidate(a, reason);
        }
        if a.result.is_none() && !transferred || a.step.as_ref().is_some_and(|run| run.replaced) {
            return;
        }
        if transferred {
            stop.store(true, Ordering::SeqCst);
        }
        let problem = "Activity arrived after result validation; the previous candidate evidence is invalid. Inspect the session before any further handoff.";
        a.invalidate_candidate(problem);
        a.input_open = false;
        if !a.attention.iter().any(|p| p == problem) {
            a.attention.push(problem.into());
        }
        self.raise_attention();
    }
}

impl Orchestration {
    #[expect(clippy::too_many_lines)]
    pub(super) fn observe(
        &self,
        assignment_id: &str,
        mut session: Box<dyn AgentSession>,
        stop: Arc<AtomicBool>,
        repository: &super::workspaces::Repository,
        workspace: &super::workspaces::Workspace,
        reopened: bool,
    ) {
        let timeout = SESSION_TIMEOUT;
        #[cfg(test)]
        let timeout = self.live.lock().unwrap().session_timeout.unwrap_or(timeout);
        let current_id = assignment_id.to_owned();
        let mut conversation = self.read_assignment(assignment_id, |a| {
            if reopened {
                ConversationProjection::reopened(a)
            } else {
                Default::default()
            }
        });
        let mut stopping = None;
        let mut pausing: Option<Instant> = None;
        let mut pause_query: Option<String> = None;
        let mut pause_revision = 0;
        let mut resume_activity = false;
        let mut resume_prepared = false;
        let mut resume_ready = false;
        let mut resume_query: Option<String> = None;
        let mut resume_started = false;
        let mut killed = false;
        let mut epoch = 0u64;
        let mut query_id = 0;
        let mut prompt = PromptObservation::new("initial".into(), timeout);
        if reopened {
            // Nothing is outstanding: the session waits as it did, or its next input is already queued.
            prompt.accepted = true;
            prompt.input_observed = true;
        }
        let mut input_revision = self.read_assignment(assignment_id, |a| a.input_revision);
        let opening_revision = input_revision;
        let mut receipts = InputReceipts::new();
        let mut submitted_message = self.read_assignment(assignment_id, |a| a.context.clone());
        let mut initial_message = submitted_message.clone();
        let mut initial_input_pending = !reopened;
        let mut work_generation = 0u64;
        let mut calls = std::collections::BTreeMap::<String, ReportCall>::new();
        let mut completed = std::collections::BTreeSet::<String>::new();
        let mut running_tools = std::collections::BTreeSet::<String>::new();
        // A usage-limit refusal replaces the generic failure attention for the turn it ends.
        let mut usage_limited = false;
        let mut disposing_review = false;
        let mut git_checked = Instant::now();
        thread::scope(|threads| {
            loop {
                let assignment_id = current_id.as_str();
                let pause_state = || self.read_assignment(assignment_id, |a| a.pause.clone());
                let current_input_revision = || self.read_assignment(assignment_id, |a| a.input_revision);
                let steering_accounted = || self.read_assignment(assignment_id, AssignmentSnapshot::steering_accounted);
                let ticket_integrated =
                    || self.read_group(|g| g.ticket_work_integrated(g.assignment_by_id(assignment_id).unwrap()));
                let replaced = || self.read_group(|g| g.replaced_target(assignment_id));
                let kept_idle = || self.read_group(|g| g.kept_idle_session(assignment_id));
                let mut workspace = workspace.clone();
                workspace.commit =
                    self.read_assignment(assignment_id, |a| a.workspace.as_ref().unwrap().commit.clone());
                let workspace = &workspace;
                if stopping.is_none() && !stop.load(Ordering::SeqCst) && pause_state().is_none() {
                    self.integrate_ticket(assignment_id, repository, workspace, threads);
                    if ticket_integrated() || self.read_group(|g| g.step_session_ended(assignment_id)) {
                        // Responsibility ended; retain the outcome while disposing the idle session.
                        disposing_review = true;
                        stop.store(true, Ordering::SeqCst);
                    }
                }
                if stopping.is_none() && self.pause_closes(assignment_id, &stop) {
                    self.close_for_pause(assignment_id, session, conversation, &submitted_message, prompt.settled);
                    return;
                }
                let pause = pause_state();
                if pause == Some(PauseState::Pausing) && pausing.is_none() && !stop.load(Ordering::SeqCst) {
                    pausing = Some(Instant::now());
                    pause_revision = current_input_revision();
                    epoch += 1;
                    prompt.query = None;
                    prompt.reconciliation_deadline = None;
                    prompt.settled = false;
                    if let Err(e) = session.send(SessionCommand::InterruptCancellingQueue {
                        request: format!("pause-abort-{pause_revision}"),
                    }) {
                        self.attention_for(
                            assignment_id,
                            format!("Pause interruption uncertain: {e}. Input will not be replayed."),
                        );
                        self.update(|s| s.assignment_mut(assignment_id).pause = Some(PauseState::Uncertain));
                    }
                }
                if pause == Some(PauseState::Resuming)
                    && !resume_ready
                    && resume_query.is_none()
                    && !stop.load(Ordering::SeqCst)
                {
                    pausing = Some(Instant::now());
                    let id = format!("resume-state-{}", current_input_revision());
                    match session.send(SessionCommand::QueryState { request: id.clone() }) {
                        Ok(()) => resume_query = Some(id),
                        Err(e) => {
                            self.attention_for(assignment_id, e);
                            self.update(|s| s.assignment_mut(assignment_id).pause = Some(PauseState::Uncertain));
                        }
                    }
                }
                if pause == Some(PauseState::Resuming)
                    && resume_ready
                    && !resume_prepared
                    && !stop.load(Ordering::SeqCst)
                {
                    resume_prepared = true;
                    prompt.ack_deadline = Instant::now() + timeout;
                    prompt.accepted = true;
                    if let Err(e) = session.send(SessionCommand::ConfigureReport(self.report_context(assignment_id))) {
                        self.attention_for(assignment_id, e);
                        self.update(|s| s.assignment_mut(assignment_id).pause = Some(PauseState::Uncertain));
                        continue;
                    }
                }
                if pause_state() == Some(PauseState::Resuming)
                    && resume_prepared
                    && !resume_started
                    && receipts.is_empty()
                    && !stop.load(Ordering::SeqCst)
                {
                    input_revision = current_input_revision();
                    epoch += 1;
                    prompt = PromptObservation::new(format!("resume-{input_revision}"), timeout);
                    let first = self.read_assignment(assignment_id, |a| {
                        a.steering_messages
                            .iter()
                            .find(|m| m.state == SteeringState::Held)
                            .cloned()
                    });
                    initial_input_pending = first.is_none();
                    submitted_message = if let Some(message) = first {
                        receipts.insert(prompt.id.clone(), (message.revision, prompt.ack_deadline));
                        self.update(|s| {
                            s.assignment_mut(assignment_id)
                                .steering_messages
                                .iter_mut()
                                .find(|m| m.id == message.id)
                                .unwrap()
                                .state = SteeringState::Submitted
                        });
                        message.text
                    } else {
                        "Continue the interrupted work. Inspect current state first; do not automatically replay uncertain tool effects. Supply fresh checks and a new report.".into()
                    };
                    initial_message = submitted_message.clone();
                    // Dispatch once; authoritative admission already advanced the input generation.
                    resume_started = true;
                    if let Err(e) = session.send(SessionCommand::StartTurn {
                        input: prompt.id.clone(),
                        text: submitted_message.clone(),
                    }) {
                        self.attention_for(
                            assignment_id,
                            format!("Resume delivery uncertain; no automatic resend: {e}"),
                        );
                        self.update(|s| {
                            let a = s.assignment_mut(assignment_id);
                            a.pause = Some(PauseState::Uncertain);
                            a.input = InputState::Uncertain;
                            mark_unacknowledged_uncertain(a, &receipts);
                        });
                    }
                }
                // Admission invalidates old state responses immediately, even before native delivery.
                let message = if pause_state().is_none() {
                    self.take_message(assignment_id)
                } else {
                    None
                };
                if let Some(message) = message
                    && !stop.load(Ordering::SeqCst)
                {
                    input_revision = message.expected_input_revision + 1;
                    epoch += 1;
                    prompt = PromptObservation::new(format!("input-{input_revision}"), timeout);
                    submitted_message = message.message;
                    receipts.insert(prompt.id.clone(), (input_revision, prompt.ack_deadline));
                    self.update(|s| {
                        s.assignment_mut(assignment_id)
                            .steering_messages
                            .iter_mut()
                            .find(|m| m.revision == input_revision)
                            .unwrap()
                            .state = SteeringState::Submitted
                    });
                    // Native prompt chooses start versus boundary steering atomically with its own activity.
                    if let Err(e) = session
                        .send(SessionCommand::ConfigureReport(self.report_context(assignment_id)))
                        .and_then(|()| {
                            session.send(SessionCommand::Steer {
                                input: prompt.id.clone(),
                                text: submitted_message.clone(),
                            })
                        })
                    {
                        self.update(|s| {
                            let a = s.assignment_mut(assignment_id);
                            a.input = InputState::Uncertain;
                            a.steering_messages
                                .iter_mut()
                                .find(|m| m.revision == input_revision)
                                .unwrap()
                                .state = SteeringState::Uncertain;
                        });
                        self.attention_for(assignment_id, format!("Message delivery uncertain; not resent: {e}"));
                        stop.store(true, Ordering::SeqCst);
                    }
                }
                if stop.load(Ordering::SeqCst) && stopping.is_none() {
                    #[cfg(test)]
                    self.measured_event("disposal_requested", Some(assignment_id));
                    for command in [
                        SessionCommand::CancelQueued {
                            request: "clear".into(),
                        },
                        SessionCommand::Interrupt {
                            request: "abort".into(),
                        },
                    ] {
                        if let Err(e) = session.send(command) {
                            self.attention_for(assignment_id, e);
                        }
                    }
                    let _ = session.send(SessionCommand::CloseInput);
                    stopping = Some(Instant::now());
                    let retain_outcome = disposing_review || kept_idle();
                    self.update(|s| {
                        let a = s.assignment_mut(assignment_id);
                        a.input_open = false;
                        if !retain_outcome {
                            a.settled = false;
                            a.activity = "stopping".into();
                            a.invalidate_candidate("Assignment stopping; retained evidence cannot authorize handoff.");
                        }
                    });
                }
                // Bound each batch so an event flood cannot starve cancellation or root observation.
                for _ in 0..64 {
                    match session.poll() {
                        Ok(Some(event)) => {
                            let Some(event) = self.record_session_detail(assignment_id, event) else {
                                continue;
                            };
                            if let SessionEvent::Acknowledged(ack) = &event {
                                let id = ack.request.as_str();
                                let succeeded = ack.success == Some(true);
                                self.update(|s| {
                                    s.assignment_mut(assignment_id)
                                        .push_conversation("acknowledgement", ack.log.clone());
                                });
                                if id == format!("pause-abort-{pause_revision}")
                                    && pause_state() == Some(PauseState::Pausing)
                                    && !stop.load(Ordering::SeqCst)
                                {
                                    if succeeded {
                                        self.update(|s| {
                                            let a = s.assignment_mut(assignment_id);
                                            a.clear_queue_acknowledged = true;
                                            a.abort_acknowledged = true;
                                        });
                                        let id = format!("pause-state-{}", current_input_revision());
                                        if session.send(SessionCommand::QueryState { request: id.clone() }).is_ok() {
                                            pause_query = Some(id);
                                        }
                                    } else {
                                        self.attention_for(
                                            assignment_id,
                                            "Pause interruption was rejected; ownership is retained.".into(),
                                        );
                                        self.update(|s| {
                                            s.assignment_mut(assignment_id).pause = Some(PauseState::Uncertain)
                                        });
                                    }
                                    continue;
                                }
                                if resume_query.as_deref() == Some(id) {
                                    resume_query = None;
                                    if stop.load(Ordering::SeqCst) {
                                        continue;
                                    }
                                    if !stop.load(Ordering::SeqCst)
                                        && pause_state() == Some(PauseState::Resuming)
                                        && succeeded
                                        && ack.idle
                                        && running_tools.is_empty()
                                    {
                                        resume_ready = true;
                                    } else {
                                        self.attention_for(assignment_id, "Resume idle/session reconciliation failed; no input was replayed. Stop group remains available.".into());
                                        self.update(|s| {
                                            s.assignment_mut(assignment_id).pause = Some(PauseState::Uncertain)
                                        });
                                    }
                                    continue;
                                }
                                if pause_query.as_deref() == Some(id) {
                                    pause_query = None;
                                    if stop.load(Ordering::SeqCst) {
                                        continue;
                                    }
                                    if !stop.load(Ordering::SeqCst)
                                        && pause_state() == Some(PauseState::Pausing)
                                        && succeeded
                                        && ack.idle
                                        && running_tools.is_empty()
                                        && calls.keys().all(|id| completed.contains(id))
                                    {
                                        // Idle: anything not yet observed as received was cancelled and is never replayed.
                                        self.live
                                            .lock()
                                            .unwrap()
                                            .group_mut(self.worker_id())
                                            .messages
                                            .remove(assignment_id);
                                        receipts.clear();
                                        prompt.accepted = true;
                                        self.update(|s| {
                                            s.raise_attention();
                                            let a = s.assignment_mut(assignment_id);
                                            a.pause = Some(PauseState::Paused);
                                            a.activity = "paused".into();
                                            a.settled = false;
                                            a.attention.push(PAUSED_ATTENTION.into());
                                            for m in &mut a.steering_messages {
                                                if !m.consumed && m.state != SteeringState::Handled {
                                                    m.state = SteeringState::Cleared;
                                                }
                                            }
                                        });
                                    } else {
                                        self.attention_for(assignment_id, "Pause idle state or tool reconciliation is unconfirmed; ownership is retained. Stop group remains available.".into());
                                        self.update(|s| {
                                            s.assignment_mut(assignment_id).pause = Some(PauseState::Uncertain)
                                        });
                                    }
                                    continue;
                                }
                                if let Some((revision, _)) = receipts.remove(id) {
                                    let disposition = ack.disposition;
                                    let valid = succeeded && disposition != Disposition::Unsupported;
                                    self.update(|s| {
                                        let a = s.assignment_mut(assignment_id);
                                        let message =
                                            a.steering_messages.iter_mut().find(|m| m.revision == revision).unwrap();
                                        message.state = if ack.success == Some(false) {
                                            SteeringState::Rejected
                                        } else if !valid {
                                            SteeringState::Uncertain
                                        } else if disposition == Disposition::Handled {
                                            SteeringState::Handled
                                        } else {
                                            SteeringState::Accepted
                                        };
                                        if !valid {
                                            a.input = InputState::Uncertain;
                                            a.input_open = false;
                                        }
                                    });
                                    if !valid {
                                        self.attention_for(assignment_id, "The agent runtime rejected input or returned an unsupported disposition; no automatic resend.".into());
                                        stop.store(true, Ordering::SeqCst);
                                    }
                                    if id != prompt.id {
                                        continue;
                                    }
                                }
                                if id == prompt.id && !prompt.accepted {
                                    if !succeeded {
                                        self.attention_for(
                                            assignment_id,
                                            "The agent runtime rejected input; no automatic resend.".into(),
                                        );
                                        stop.store(true, Ordering::SeqCst);
                                    } else {
                                        prompt.handled = ack.disposition == Disposition::Handled;
                                        if prompt.handled && input_revision == opening_revision {
                                            initial_input_pending = false;
                                        }
                                        prompt.accepted = ack.disposition != Disposition::Unsupported;
                                        if !prompt.accepted {
                                            self.attention_for(assignment_id, "The agent runtime returned an unsupported input disposition; delivery is uncertain.".into());
                                            stop.store(true, Ordering::SeqCst);
                                        }
                                        if prompt.handled && !prompt.activity_seen {
                                            prompt.settled = true;
                                        }
                                        #[cfg(test)]
                                        if prompt.accepted {
                                            self.measured_event("prompt_accepted", Some(assignment_id));
                                        }
                                        self.update(|s| {
                                            s.assignment_mut(assignment_id).input = if prompt.handled {
                                                InputState::Handled
                                            } else if prompt.accepted {
                                                InputState::Accepted
                                            } else {
                                                InputState::Uncertain
                                            }
                                        });
                                    }
                                } else if id == "clear" && succeeded {
                                    self.update(|s| {
                                        let a = s.assignment_mut(assignment_id);
                                        a.clear_queue_acknowledged = true;
                                        a.input = InputState::Cleared;
                                    });
                                } else if id == "abort" && succeeded {
                                    self.update(|s| s.assignment_mut(assignment_id).abort_acknowledged = true);
                                } else if prompt.query.as_ref().is_some_and(|(qid, _, _)| qid == id) {
                                    let (_, subject, _) = prompt.query.take().unwrap();
                                    if subject == epoch
                                        && current_input_revision() == input_revision
                                        && prompt.accepted
                                        && receipts.is_empty()
                                        && steering_accounted()
                                        && prompt.settled
                                        && !stop.load(Ordering::SeqCst)
                                        && succeeded
                                        && ack.idle
                                    {
                                        if calls.iter().any(|(id, call)| {
                                            call.assignment_id == assignment_id && !completed.contains(id)
                                        }) {
                                            self.attention_for(assignment_id, "Native idle state contradicts in-flight tool calls; settlement and ownership are unconfirmed.".into());
                                            stop.store(true, Ordering::SeqCst);
                                            prompt.settled = false;
                                            continue;
                                        }
                                        #[cfg(test)]
                                        self.measured_event("settlement_reconciled", Some(assignment_id));
                                        #[cfg(test)]
                                        let validation_measurement =
                                            self.measure("candidate_git_validation", Some(assignment_id));
                                        let assignment = self.assignment(assignment_id);
                                        let run = assignment.step.as_ref().unwrap();
                                        let observed = repository
                                            .observe_step(workspace, run.role == forge_core::StepRole::Reviewer)
                                            .and_then(|git| match &assignment.integration {
                                                Some(subject) => repository
                                                    .observe_merge(
                                                        workspace,
                                                        &subject.head,
                                                        &self
                                                            .read_group(|g| g.feature.as_ref().unwrap().commit.clone()),
                                                        &git.head,
                                                    )
                                                    .map(|()| git),
                                                None => Ok(git),
                                            });
                                        #[cfg(test)]
                                        drop(validation_measurement);
                                        if !prompt.input_observed
                                            || prompt.handled
                                            || !running_tools.is_empty()
                                            || calls.iter().any(|(id, call)| {
                                                call.assignment_id == assignment_id && !completed.contains(id)
                                            })
                                        {
                                            self.update(|s| { let a = s.assignment_mut(assignment_id); a.settled = false; super::reporting::invalidate(a, "Input consumption or completed tool activity is not attributable; no report can authorize handoff."); });
                                        }
                                        if self.finish_step(
                                            assignment_id,
                                            prompt.final_prose.clone(),
                                            observed,
                                            &stop,
                                            input_revision,
                                        ) {
                                            disposing_review = true;
                                            stop.store(true, Ordering::SeqCst);
                                        }
                                        prompt.settled = false;
                                        prompt.reconciliation_deadline = None;
                                    } else if subject == epoch {
                                        // A handled prompt can drain without starting a run or emitting another settled event.
                                        // Keep reconciling busy state, bounded by the original settlement deadline.
                                        if !succeeded {
                                            prompt.settled = false;
                                            self.attention_for(
                                                assignment_id,
                                                "The agent runtime rejected session-state reconciliation.".into(),
                                            );
                                            stop.store(true, Ordering::SeqCst);
                                        }
                                    }
                                }
                            } else {
                                // Clearing the queue on disposal reports an empty queue before its acknowledgement.
                                let disposal_queue_clear =
                                    matches!(event, SessionEvent::QueueChanged { empty: true, .. })
                                        && disposing_review
                                        && stopping.is_some();
                                if disposal_queue_clear || event == SessionEvent::Informational {
                                    // Native UI diagnostics are not conversation text and may contain secrets.
                                    self.update(|s| {
                                    s.assignment_mut(assignment_id).push_conversation("native_notification",
                                        "The agent runtime emitted an informational update (diagnostic content withheld).".into());
                                });
                                    continue;
                                }
                                if pause_state() == Some(PauseState::Paused) {
                                    self.attention_for(assignment_id, "Late native activity invalidated the confirmed pause; ownership retained. Stop group remains available.".into());
                                    self.update(|s| {
                                        s.assignment_mut(assignment_id).pause = Some(PauseState::Uncertain)
                                    });
                                }
                                if event == SessionEvent::TurnStarted && pause_state() == Some(PauseState::Resuming) {
                                    if resume_started {
                                        resume_activity = true;
                                    } else {
                                        self.attention_for(assignment_id, "Unexpected native inference before Resume batching completed; no further input will be replayed.".into());
                                        self.update(|s| {
                                            s.assignment_mut(assignment_id).pause = Some(PauseState::Uncertain)
                                        });
                                    }
                                }
                                let tool = match &event {
                                    SessionEvent::ToolStarted(tool)
                                    | SessionEvent::ToolUpdated(tool)
                                    | SessionEvent::ToolEnded(tool)
                                    | SessionEvent::ReportSubmitted { tool, .. } => Some(tool),
                                    _ => None,
                                };
                                let call_id = tool.map(|t| t.call.clone()).unwrap_or_default();
                                let report_tool = tool.is_some_and(|t| t.name.as_deref() == Some(REPORT_TOOL));
                                if matches!(
                                    event,
                                    SessionEvent::TurnStarted
                                        | SessionEvent::Compaction { ended: false }
                                        | SessionEvent::Retry { ended: false, .. }
                                        | SessionEvent::QueueChanged { pending: true, .. }
                                ) {
                                    work_generation += 1;
                                    self.update(|s| {
                                        s.mark_activity_unsettled(
                                            assignment_id,
                                            &stop,
                                            Some("New automatic activity or queued input requires a fresh report."),
                                        )
                                    });
                                }
                                if let SessionEvent::ToolStarted(_) = &event {
                                    if calls.contains_key(&call_id) {
                                        continue;
                                    }
                                    if call_id.is_empty() {
                                        self.attention_for(
                                            assignment_id,
                                            "Native tool start omitted its call ID; activity is unattributable.".into(),
                                        );
                                        stop.store(true, Ordering::SeqCst);
                                        continue;
                                    }
                                    if !report_tool {
                                        work_generation += 1;
                                        running_tools.insert(call_id.clone());
                                        self.update(|s| s.mark_activity_unsettled(assignment_id, &stop, Some("Substantive tool work followed the report; submit a fresh report after work ends.")));
                                    }
                                    let call = self.read_group(|group| {
                                        let a = group.assignment_by_id(assignment_id).unwrap();
                                        ReportCall {
                                            assignment_id: assignment_id.into(),
                                            input_revision,
                                            work_generation,
                                            report_tool,
                                            attributable: prompt.input_observed
                                                && !prompt.handled
                                                && a.steering_accounted()
                                                && running_tools.is_empty()
                                                && !stop.load(Ordering::SeqCst),
                                        }
                                    });
                                    calls.insert(call_id, call);
                                } else if matches!(
                                    event,
                                    SessionEvent::ToolEnded(_) | SessionEvent::ReportSubmitted { .. }
                                ) {
                                    if !completed.insert(call_id.clone()) {
                                        continue;
                                    }
                                    let Some(call) = calls.get(&call_id) else {
                                        self.attention_for(assignment_id, "Native tool completion has no matching invocation start; no report authority.".into());
                                        stop.store(true, Ordering::SeqCst);
                                        continue;
                                    };
                                    if call.report_tool != report_tool {
                                        self.attention_for(
                                            assignment_id,
                                            "Native tool completion changed the invocation identity.".into(),
                                        );
                                        stop.store(true, Ordering::SeqCst);
                                        continue;
                                    }
                                    if !report_tool {
                                        running_tools.remove(&call_id);
                                        work_generation += 1;
                                        self.update(|s| {
                                            s.mark_activity_unsettled(
                                                assignment_id,
                                                &stop,
                                                Some("Tool completion requires a subsequent fresh report."),
                                            )
                                        });
                                    } else if let SessionEvent::ReportSubmitted { payload, .. } = &event {
                                        let bound = self.assignment(&call.assignment_id);
                                        match self.read_group(|g| super::reporting::parse(payload.clone(), &bound, g)) {
                                            Ok(report) => {
                                                let invalid = if call.assignment_id != assignment_id {
                                                    Some("Late completion belongs to an older assignment pass.")
                                                } else if !call.attributable
                                                    || call.input_revision != input_revision
                                                    || current_input_revision() != input_revision
                                                {
                                                    Some(
                                                        "Report did not follow attributable consumption of current input, or overlapped tool work/Stop.",
                                                    )
                                                } else if call.work_generation != work_generation
                                                    || !running_tools.is_empty()
                                                {
                                                    Some(
                                                        "Substantive tool activity overlapped the report; submit a fresh report after work ends.",
                                                    )
                                                } else if stop.load(Ordering::SeqCst) {
                                                    Some("Post-Stop reports cannot authorize progress.")
                                                } else {
                                                    None
                                                };
                                                self.update(|group| call.record(group, call_id, report, invalid));
                                            }
                                            Err(error) => self.attention_for(
                                                &call.assignment_id,
                                                format!("Native tool returned an unusable successful report: {error}"),
                                            ),
                                        }
                                    }
                                }
                                epoch += 1;
                                let turn_aborted = matches!(event, SessionEvent::TurnEnded { aborted: true, .. });
                                let retry_failed = event
                                    == SessionEvent::Retry {
                                        ended: true,
                                        failed: true,
                                    };
                                let message_failed = matches!(&event, SessionEvent::Message(m) if m.stop.is_some());
                                usage_limited |= self.stop_at_usage_limit(assignment_id, &event, &stop);
                                if pause_state().is_none()
                                    && !usage_limited
                                    && (retry_failed || turn_aborted || message_failed)
                                {
                                    self.attention_for(assignment_id, "Native activity failed or was aborted; no result was accepted and no automatic relaunch will occur.".into());
                                    stop.store(true, Ordering::SeqCst);
                                }
                                if matches!(
                                    event,
                                    SessionEvent::TurnStarted
                                        | SessionEvent::Compaction { ended: false }
                                        | SessionEvent::Retry { ended: false, .. }
                                        | SessionEvent::ToolStarted(_)
                                        | SessionEvent::Message(Message {
                                            phase: MessagePhase::Start,
                                            ..
                                        })
                                ) {
                                    prompt.activity_seen = true;
                                    prompt.settled = false;
                                    prompt.reconciliation_deadline = None;
                                    prompt.final_prose = None;
                                } else if matches!(event, SessionEvent::TurnEnded { .. }) {
                                    #[cfg(test)]
                                    self.measured_event("turn_ended_observed", Some(assignment_id));
                                    prompt.settled = true;
                                }
                                if matches!(event, SessionEvent::Failure { .. }) {
                                    self.attention_for(
                                        assignment_id,
                                        "Native extension error or unsupported interaction; inspect native setup."
                                            .into(),
                                    );
                                    stop.store(true, Ordering::SeqCst);
                                }
                                if let SessionEvent::Message(
                                    message @ Message {
                                        phase: MessagePhase::Start,
                                        role: MessageRole::User,
                                        ..
                                    },
                                ) = &event
                                {
                                    let matches = |text: &str| {
                                        message
                                            .content
                                            .iter()
                                            .any(|b| matches!(b, ConversationBlock::Text { text: t } if t == text))
                                    };
                                    let mut observed_revision = None;
                                    if initial_input_pending && matches(&initial_message) {
                                        initial_input_pending = false;
                                        observed_revision = Some(if prompt.id.starts_with("resume-") {
                                            input_revision
                                        } else {
                                            opening_revision
                                        });
                                    } else {
                                        self.update(|s| {
                                            let a = s.assignment_mut(assignment_id);
                                            // Match only the next delivered instruction: equal text never merges identities.
                                            if let Some(message) = a.steering_messages.iter_mut().find(|m| {
                                                !m.consumed
                                                    && matches!(
                                                        m.state,
                                                        SteeringState::Submitted | SteeringState::Accepted
                                                    )
                                            }) && matches(&message.text)
                                            {
                                                message.consumed = true;
                                                observed_revision = Some(message.revision);
                                            }
                                        });
                                    }
                                    if observed_revision == Some(input_revision)
                                        || prompt.id.starts_with("resume-")
                                            && observed_revision.is_some()
                                            && steering_accounted()
                                    {
                                        prompt.input_observed = true;
                                    }
                                }
                                if let SessionEvent::Message(Message {
                                    phase: MessagePhase::End,
                                    prose,
                                    ..
                                }) = &event
                                {
                                    prompt.final_prose = prose.clone();
                                }
                                let operator_stopped = self.live.lock().unwrap().groups[self.worker_id()]
                                    .operator_stops
                                    .contains(assignment_id);
                                self.update(|s| {
                                    s.mark_activity_unsettled(assignment_id, &stop, None);
                                    let a = s.assignment_mut(assignment_id);
                                    if a.pause.is_none() {
                                        a.activity = event.label().into();
                                    }
                                    conversation.observe(
                                        a,
                                        &event,
                                        &submitted_message,
                                        input_revision,
                                        operator_stopped,
                                    );
                                    if turn_aborted {
                                        conversation.interrupt(
                                            a,
                                            if operator_stopped {
                                                ConversationOutcome::Stopped
                                            } else {
                                                ConversationOutcome::Interrupted
                                            },
                                        );
                                    } else if retry_failed {
                                        conversation.interrupt(a, ConversationOutcome::Interrupted);
                                    }
                                });
                            }
                        }
                        Ok(None) => break,
                        Err(e) => {
                            self.update(|s| {
                                let a = s.assignment_mut(assignment_id);
                                if a.pause.is_some() {
                                    a.pause = Some(PauseState::Uncertain);
                                }
                                mark_unacknowledged_uncertain(a, &receipts);
                            });
                            if !self.live.lock().unwrap().groups[self.worker_id()]
                                .operator_stops
                                .contains(assignment_id)
                            {
                                self.update(|s| {
                                    conversation
                                        .interrupt(s.assignment_mut(assignment_id), ConversationOutcome::Interrupted)
                                });
                            }
                            if !disposing_review {
                                self.attention_for(assignment_id, e);
                            }
                            stop.store(true, Ordering::SeqCst);
                            break;
                        }
                    }
                }
                if pause_state() == Some(PauseState::Resuming)
                    && resume_started
                    && resume_activity
                    && prompt.accepted
                    && !stop.load(Ordering::SeqCst)
                {
                    self.update(|s| {
                        let a = s.assignment_mut(assignment_id);
                        a.input_open = true;
                        a.pause = None;
                        a.activity = "running".into();
                    });
                    pausing = None;
                    resume_ready = false;
                    resume_started = false;
                    resume_prepared = false;
                    resume_activity = false;
                }
                if pause_state().is_none()
                    && prompt.accepted
                    && receipts.is_empty()
                    && prompt.settled
                    && prompt.query.is_none()
                    && !stop.load(Ordering::SeqCst)
                {
                    prompt
                        .reconciliation_deadline
                        .get_or_insert_with(|| Instant::now() + timeout);
                    query_id += 1;
                    let id = format!("state-{query_id}");
                    match session.send(SessionCommand::QueryState { request: id.clone() }) {
                        Ok(()) => prompt.query = Some((id, epoch, Instant::now())),
                        Err(e) => {
                            self.attention_for(assignment_id, e);
                            stop.store(true, Ordering::SeqCst);
                        }
                    }
                }
                if prompt
                    .reconciliation_deadline
                    .is_some_and(|deadline| Instant::now() >= deadline)
                    && stopping.is_none()
                {
                    self.attention_for(assignment_id, "Session queues/activity did not reconcile before the deadline; pending input prevents candidate handoff. Inspect native state before an explicit further attempt.".into());
                    stop.store(true, Ordering::SeqCst);
                }
                if prompt
                    .query
                    .as_ref()
                    .is_some_and(|(_, _, sent)| sent.elapsed() >= timeout)
                    && stopping.is_none()
                {
                    self.attention_for(
                        assignment_id,
                        "Session-state reconciliation timed out; settlement is unconfirmed.".into(),
                    );
                    stop.store(true, Ordering::SeqCst);
                }
                if matches!(pause_state(), None | Some(PauseState::Resuming))
                    && (!prompt.accepted && Instant::now() >= prompt.ack_deadline
                        || receipts.values().any(|(_, deadline)| Instant::now() >= *deadline))
                    && stopping.is_none()
                {
                    self.update(|s| mark_unacknowledged_uncertain(s.assignment_mut(assignment_id), &receipts));
                    self.update(|s| {
                        let a = s.assignment_mut(assignment_id);
                        a.input = InputState::Uncertain;
                        if a.pause.is_some() {
                            a.pause = Some(PauseState::Uncertain);
                        }
                    });
                    self.attention_for(
                        assignment_id,
                        "Input acknowledgement timed out; delivery is uncertain and will not be replayed.".into(),
                    );
                    stop.store(true, Ordering::SeqCst);
                }
                if pausing.is_some_and(|at| at.elapsed() >= timeout)
                    && matches!(pause_state(), Some(PauseState::Pausing | PauseState::Resuming))
                {
                    self.attention_for(assignment_id, "Pause reconciliation timed out; original session ownership is retained. Do not resend uncertain input. Stop group remains available.".into());
                    self.update(|s| s.assignment_mut(assignment_id).pause = Some(PauseState::Uncertain));
                }
                if git_checked.elapsed() >= Duration::from_secs(1) && !stop.load(Ordering::SeqCst) {
                    git_checked = Instant::now();
                    if let Some(expected) = self.read_group(|g| g.drift_expected_head(assignment_id)) {
                        let observed = repository.candidate_at_base(workspace);
                        if !observed.is_ok_and(|git| git.head == expected) {
                            #[cfg(test)]
                            {
                                let probe = self.live.lock().unwrap().drift_check_probe.take();
                                if let Some(probe) = probe {
                                    probe();
                                }
                            }
                            // Re-checked under the write lock: a Choose outcome or integration may have landed
                            // while Git was read.
                            self.drift_attention(
                                assignment_id,
                                &expected,
                                "Candidate/comparison changed; its evidence is invalidated.".into(),
                            );
                        }
                    }
                }
                match session.root_exited() {
                    Ok(true) => {
                        #[cfg(test)]
                        self.measured_event("root_exit_observed", Some(assignment_id));
                        // A kept idle session's result is already routed; a later step falls back to a fresh run.
                        if ticket_integrated() || kept_idle() || replaced() {
                            disposing_review = true;
                        }
                        let operator_stopped = self.live.lock().unwrap().groups[self.worker_id()]
                            .operator_stops
                            .contains(assignment_id);
                        self.update(|s| {
                        let group_stopping = s.status == GroupStatus::Stopping;
                        if !disposing_review { s.raise_attention(); }
                        let assignment = s.assignment_mut(assignment_id);
                        conversation.interrupt(assignment, if operator_stopped { ConversationOutcome::Stopped } else { ConversationOutcome::Interrupted });
                        assignment.root = RootState::Exited;
                        assignment.pause = None;
                        if !disposing_review {
                            assignment.invalidate_candidate("Managed agent root exited; no candidate handoff is authorized by process exit.");
                        }
                        for attention in &mut assignment.attention {
                            if attention == OUTPUT_CLOSED {
                                *attention = "Agent output closed before managed root exit was confirmed; root exit was subsequently observed.".into();
                            }
                        }
                        assignment.input_open = false;
                        if !disposing_review { assignment.activity = "root exited".into(); }
                        assignment.warnings.push("Managed agent root exited; descendant cleanup is not verified. Background writers may survive.".into());
                        if !group_stopping && !disposing_review && stopping.is_none() {
                            assignment.attention.push("Agent root exited unexpectedly; no result was accepted.".into());
                        }
                    });
                        return;
                    }
                    Err(e) => {
                        self.attention_for(assignment_id, e);
                        if self.read_assignment(assignment_id, |a| a.root != RootState::Uncertain) {
                            self.update(|s| s.assignment_mut(assignment_id).root = RootState::Uncertain);
                        }
                        stop.store(true, Ordering::SeqCst);
                    }
                    Ok(false) => {}
                }
                if stopping.is_some_and(|at| at.elapsed() >= Duration::from_secs(2)) && !killed {
                    killed = true;
                    if let Err(e) = session.send(SessionCommand::Kill) {
                        self.attention_for(assignment_id, e);
                    }
                    let replaced = replaced();
                    self.update(|s| {
                    let assignment = s.assignment_mut(assignment_id);
                    assignment.root = RootState::Uncertain;
                    if replaced { return; }
                    assignment.attention.push("Orderly shutdown deadline elapsed; managed-root cleanup requested. Ownership retained until exit is observed.".into());
                });
                }
                thread::sleep(Duration::from_millis(10));
            }
        });
    }

    /// Session details are not agent activity and never unsettle; returns any other event.
    pub(super) fn record_session_detail(&self, assignment_id: &str, event: SessionEvent) -> Option<SessionEvent> {
        match event {
            SessionEvent::SessionIdentity { session_id } => {
                self.update(|s| s.assignment_mut(assignment_id).session_id = Some(session_id))
            }
            SessionEvent::PauseUnavailable { reason } => {
                self.update(|s| s.assignment_mut(assignment_id).pause_unavailable = Some(reason))
            }
            event => return Some(event),
        }
        None
    }

    /// A reached usage limit needs the operator; Forge stops the assignment rather than wait or retry.
    fn stop_at_usage_limit(&self, assignment_id: &str, event: &SessionEvent, stop: &AtomicBool) -> bool {
        let SessionEvent::UsageLimit { resets_at, message } = event else {
            return false;
        };
        self.attention_for(assignment_id, usage_limit_attention(*resets_at, message));
        stop.store(true, Ordering::SeqCst);
        true
    }
}
type InputReceipts = std::collections::BTreeMap<String, (u32, Instant)>;

fn mark_unacknowledged_uncertain(assignment: &mut AssignmentSnapshot, receipts: &InputReceipts) {
    for message in &mut assignment.steering_messages {
        if receipts.values().any(|(revision, _)| *revision == message.revision) {
            message.state = SteeringState::Uncertain;
        }
    }
}

struct ReportCall {
    assignment_id: String,
    input_revision: u32,
    work_generation: u64,
    report_tool: bool,
    attributable: bool,
}

impl ReportCall {
    fn record(
        &self,
        group: &mut GroupSnapshot,
        call_id: String,
        report: super::AssignmentReport,
        invalid: Option<&str>,
    ) {
        const CONFLICT: &str =
            "Conflicting successful reports in the same unchanged work/input generation; operator attention required.";
        let assignment = group.assignment_by_id(&self.assignment_id).unwrap();
        let same_generation = |r: &super::ReportReceipt| {
            r.input_revision == self.input_revision && r.work_generation == self.work_generation
        };
        let mut conflict = false;
        for receipt in assignment.report_history.iter().filter(|r| same_generation(r)) {
            if receipt.report == report {
                return;
            }
            conflict = true;
        }
        let invalid = if conflict {
            let assignment = group.assignment_mut(&self.assignment_id);
            super::reporting::invalidate(assignment, CONFLICT);
            for receipt in &mut assignment.report_history {
                if same_generation(receipt) {
                    receipt.received_valid = false;
                }
            }
            if !assignment.attention.iter().any(|p| p == CONFLICT) {
                assignment.attention.push(CONFLICT.into());
            }
            Some(CONFLICT)
        } else {
            invalid
        };
        super::reporting::record_receipt(
            group,
            super::ReportReceipt {
                received_valid: invalid.is_none(),
                invalidated: invalid.map(str::to_owned),
                report,
                tool_call_id: call_id,
                assignment_id: self.assignment_id.clone(),
                input_revision: self.input_revision,
                work_generation: self.work_generation,
            },
        );
    }
}

/// Operator attention for a reached usage limit; Forge never waits for the reset or retries.
fn usage_limit_attention(resets_at: Option<i64>, message: &str) -> String {
    let message = message.trim().trim_end_matches('.');
    let reason = if message.is_empty() {
        String::new()
    } else {
        format!(": {message}")
    };
    let reset = resets_at
        .and_then(|at| chrono::DateTime::from_timestamp(at, 0))
        .map_or("The reset time was not reported.".into(), |at| {
            format!("It resets at {}.", at.format("%Y-%m-%d %H:%M UTC"))
        });
    format!(
        "Subscription usage limit reached{reason}. {reset} Forge will not wait or retry automatically; no result was accepted."
    )
}
