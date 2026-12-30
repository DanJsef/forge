//! Opt-in, test-build-only observations of production orchestration boundaries.
use super::Orchestration;
use serde::Serialize;
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

#[derive(Clone, Debug, Serialize)]
pub(super) struct Record {
    pub phase: &'static str,
    pub assignment_id: Option<String>,
    pub start_ms: f64,
    pub end_ms: f64,
    pub observation: &'static str,
}
pub(super) struct Trace {
    origin: Instant,
    records: Vec<Record>,
}
pub(super) struct Span {
    trace: Arc<Mutex<Option<Trace>>>,
    phase: &'static str,
    assignment_id: Option<String>,
    start: Instant,
}
impl Drop for Span {
    fn drop(&mut self) {
        let end = Instant::now();
        if let Some(trace) = self.trace.lock().unwrap().as_mut() {
            trace.records.push(Record {
                phase: self.phase,
                assignment_id: self.assignment_id.clone(),
                start_ms: self.start.duration_since(trace.origin).as_secs_f64() * 1000.0,
                end_ms: end.duration_since(trace.origin).as_secs_f64() * 1000.0,
                // Scope return is not proof of success; the runtime result must also be checked.
                observation: "scope_returned",
            });
        }
    }
}
impl Orchestration {
    pub(super) fn begin_measurement(&self) {
        *self.measurement.lock().unwrap() = Some(Trace {
            origin: Instant::now(),
            records: vec![],
        });
    }
    pub(super) fn measurement_records(&self) -> Vec<Record> {
        self.measurement.lock().unwrap().as_ref().unwrap().records.clone()
    }
    pub(super) fn measure(&self, phase: &'static str, assignment_id: Option<&str>) -> Span {
        Span {
            trace: self.measurement.clone(),
            phase,
            assignment_id: assignment_id.map(str::to_owned),
            start: Instant::now(),
        }
    }
    pub(super) fn measured_event(&self, phase: &'static str, assignment_id: Option<&str>) {
        let now = Instant::now();
        if let Some(trace) = self.measurement.lock().unwrap().as_mut() {
            let ms = now.duration_since(trace.origin).as_secs_f64() * 1000.0;
            trace.records.push(Record {
                phase,
                assignment_id: assignment_id.map(str::to_owned),
                start_ms: ms,
                end_ms: ms,
                observation: "event",
            });
        }
    }
}
