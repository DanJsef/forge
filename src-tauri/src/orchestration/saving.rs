//! When a live work group is saved (ADR 0020): as its work moves on, when it pauses and when it stops. Writing happens
//! outside the runtime lock and on no agent's thread, so it never holds up a running agent.
use super::{
    Orchestration,
    retained_work::CandidateStageWrite,
    runtime::Group,
    runtime_contracts::*,
    saved_groups::{Copy, SAVE_FAILED},
};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

const SAVE_RETRY: Duration = Duration::from_secs(1);
const POLL: Duration = Duration::from_millis(20);

impl Group {
    /// Changes whenever a step starts or ends, a ticket integrates or Forge records a stage change.
    fn milestone(&self) -> u64 {
        let s = &self.snapshot;
        let hasher = &mut DefaultHasher::new();
        (
            s.status == GroupStatus::Completed,
            s.parent_stage_attempted,
            s.integrated.len(),
        )
            .hash(hasher);
        s.feature.as_ref().map(|f| &f.commit).hash(hasher);
        s.integration_slot
            .as_ref()
            .map(|slot| (&slot.assignment_id, slot.publishing))
            .hash(hasher);
        (&self.stage_revisions, &self.blocked_tickets).hash(hasher);
        for (ticket, candidate) in &s.retained_candidates {
            let staged = matches!(candidate.stage_write, CandidateStageWrite::Staged);
            (ticket, &candidate.head, staged).hash(hasher);
        }
        for w in &s.workflow_instances {
            (&w.ticket_ref, &w.step, &w.run_id, &w.runs).hash(hasher);
        }
        for a in s.iter_assignments() {
            (&a.id, a.settled, a.root.is_released(), &a.session_id).hash(hasher);
            (a.process.as_ref().map(|p| p.id), a.attention.len()).hash(hasher);
        }
        hasher.finish()
    }

    /// Whether its pause or its stop saves it, so that no milestone does.
    fn is_resting(&self) -> bool {
        let status = &self.snapshot.status;
        status.is_paused() || *status == GroupStatus::Stopping
    }

    /// Whether a failed save is not to be tried again yet.
    pub(super) fn save_waits(&self) -> bool {
        self.save_again.is_some_and(|at| Instant::now() < at)
    }
}

impl Orchestration {
    /// Saves the worker's group at every milestone until its engine ended. A pause saves it by itself.
    pub(super) fn keep_saved(&self, engine_ended: &AtomicBool) {
        let mut last = None;
        while !engine_ended.load(Ordering::SeqCst) {
            let due = {
                let state = self.live.lock().unwrap();
                let group = &state.groups[self.worker_id()];
                let skipped = group.is_resting() || group.save_waits();
                let milestone = group.milestone();
                (!skipped && last != Some(milestone)).then_some(milestone)
            };
            #[cfg(test)]
            if due.is_some() {
                let probe = self.live.lock().unwrap().before_milestone_save.take();
                if let Some(probe) = probe {
                    probe();
                }
            }
            if let Some(milestone) = due
                && self.save_group(None)
            {
                last = Some(milestone);
            }
            thread::sleep(POLL);
        }
    }

    /// Saves the worker's group as `status`, or for a milestone as it is unless it began to pause or stop meanwhile.
    /// Says on the group when that fails. Returns whether it is saved.
    pub(super) fn save_group(&self, status: Option<GroupStatus>) -> bool {
        let consequence = match status {
            Some(GroupStatus::Paused) => "so it is not paused yet. Forge keeps trying",
            Some(GroupStatus::Stopped) => "so it may be missing or out of date when Forge opens again",
            _ => "so it may be missing or out of date if Forge does not close normally. Forge keeps trying",
        };
        let saved = {
            // Taken before the copy, so an older copy never replaces a newer one.
            let _saving = self.saved.begin();
            let copy = {
                let state = self.live.lock().unwrap();
                // A group without its worker may be stopped and dismissed meanwhile.
                let Some(group) = state.groups.get(self.worker_id()) else {
                    return false;
                };
                if status.is_none() && group.is_resting() {
                    return false;
                }
                Copy::of(group, status.unwrap_or_else(|| group.snapshot.status.clone()))
            };
            copy.and_then(|copy| self.saved.save(copy))
        };
        let mut state = self.live.lock().unwrap();
        let Some(group) = state.groups.get_mut(self.worker_id()) else {
            // Dismissed while it was being saved.
            let _ = self.saved.delete(self.worker_id());
            return false;
        };
        let warnings = &mut group.snapshot.warnings;
        let warned = warnings.len();
        warnings.retain(|w| !w.starts_with(SAVE_FAILED));
        let changed = warnings.len() != warned || saved.is_err();
        let is_saved = saved.is_ok();
        match saved {
            Ok(runs) => {
                group.saved_runs.extend(runs);
                group.save_again = None;
            }
            Err(e) => {
                warnings.push(format!("{SAVE_FAILED}, {consequence}. {e}"));
                group.save_again = Some(Instant::now() + SAVE_RETRY);
            }
        }
        if changed {
            state.changed(self.worker_id());
        } else {
            // Quitting waits for the save.
            state.notify();
        }
        is_saved
    }

    /// Records at once that the group stopped, so that it does not come back as paused.
    pub(super) fn save_stop(&self, group: &mut Group) {
        if let Err(e) = self.saved.update_status(group) {
            group.snapshot.warnings.push(format!(
                "The group's saved copy could not be updated; it may be listed as paused when Forge opens again: {e}"
            ));
        }
    }
}
