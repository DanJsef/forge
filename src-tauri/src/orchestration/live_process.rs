//! Live use of the same guarded native root as preflight, never a second uninspected process.
use super::{
    EffectiveProfile, NativeTuple, native,
    native::NativeSession,
    native_process::{InstalledPi, Probe, ProbeOptions},
    pi_translation::{PiRpcSession, RuntimePi},
    runtime::LaunchFailure,
};
use serde_json::Value;
use std::sync::{Arc, atomic::AtomicBool, mpsc};

type Result<T> = std::result::Result<T, String>;
struct LiveProcess {
    probe: Probe,
    profile: EffectiveProfile,
    native_session_id: Option<String>,
    state_queries: std::collections::BTreeSet<String>,
    report_controls: std::collections::BTreeMap<String, std::time::Instant>,
    report_control_id: u64,
    deferred_prompts: Vec<Value>,
}
impl RuntimePi for InstalledPi {
    fn launch(
        &self,
        tuple: &NativeTuple,
        worktree: &str,
        group: &str,
        profile: &EffectiveProfile,
        session: Option<&str>,
        stop: Arc<AtomicBool>,
    ) -> std::result::Result<Box<dyn PiRpcSession>, LaunchFailure> {
        let mut frozen = profile.clone();
        let model = profile.model.as_ref().ok_or("Prepared model is missing.")?;
        frozen.configured.model = Some(model.clone());
        frozen.configured.reasoning = Some(profile.reasoning.clone().ok_or("Prepared reasoning is missing.")?);
        let mut probe = self
            .open_probe(
                tuple,
                worktree,
                &frozen.configured,
                ProbeOptions {
                    stop: Some(stop.clone()),
                    independent_assignment: true,
                    global_configuration: false,
                    group: Some(group.into()),
                    session: session.map(Into::into),
                },
            )
            .map_err(|error| LaunchFailure {
                message: error.message,
                root: if !error.spawned {
                    super::RootState::NoSpawn
                } else if error.startup_root.as_ref().is_some_and(|root| root.exited()) {
                    super::RootState::Exited
                } else {
                    super::RootState::Uncertain
                },
                startup_root: error.startup_root,
            })?;
        probe.stop = Some(stop);
        // From this point every failure remains associated with this owned root until observed exit.
        Ok(Box::new(LiveProcess {
            probe,
            profile: frozen,
            native_session_id: None,
            state_queries: Default::default(),
            report_controls: Default::default(),
            report_control_id: 0,
            deferred_prompts: vec![],
        }))
    }
}
impl PiRpcSession for LiveProcess {
    fn session_id(&self) -> Option<&str> {
        self.native_session_id.as_deref()
    }
    fn initialize(&mut self) -> Result<()> {
        native::resolve(&mut self.probe, &mut self.profile)?;
        if !self.profile.problems.is_empty() {
            return Err(self.profile.problems.join("; "));
        }
        let state = self.probe.rpc(serde_json::json!({"type":"get_state"}))?;
        self.native_session_id = Some(
            state["sessionId"]
                .as_str()
                .filter(|id| !id.is_empty())
                .ok_or("Installed Pi must supply a stable native session ID for report and settlement correlation.")?
                .to_owned(),
        );
        Ok(())
    }
    fn configure_report(&mut self, context: Value) -> Result<()> {
        self.report_control_id += 1;
        let id = format!("report-context-{}", self.report_control_id);
        self.probe.write_record(
            &serde_json::json!({"id":id,"type":"prompt", "message":format!("/forge-report-context {}", context)}),
        )?;
        self.report_controls
            .insert(id, std::time::Instant::now() + std::time::Duration::from_secs(20));
        Ok(())
    }
    fn send(&mut self, command: Value) -> Result<()> {
        // Input held behind report-context control is queued input too; clearing drops it unsent.
        if command["type"] == "clear_queue" {
            self.deferred_prompts.clear();
        }
        if matches!(command["type"].as_str(), Some("prompt" | "steer")) && !self.report_controls.is_empty() {
            self.deferred_prompts.push(command);
            return Ok(());
        }
        if command["type"] == "get_state" {
            self.state_queries.insert(
                command["id"]
                    .as_str()
                    .ok_or("State reconciliation requires a native command ID.")?
                    .to_owned(),
            );
        }
        self.probe.write_record(&command)
    }
    fn poll(&mut self) -> Result<Option<Value>> {
        self.probe.diagnostics()?;
        if self
            .report_controls
            .values()
            .any(|deadline| std::time::Instant::now() >= *deadline)
        {
            self.deferred_prompts.clear();
            self.report_controls.clear();
            return Err("Forge report context acknowledgement timed out; input was not replayed.".into());
        }
        match self.probe.output.try_recv() {
            Ok(line) => {
                let mut record: Value =
                    serde_json::from_str(&line?).map_err(|_| "Pi emitted malformed JSONL RPC output.")?;
                if let Some(object) = record.as_object_mut() {
                    object.remove("forge_report_verified");
                }
                // Control replies share the live dispatcher; ordinary events must never enter preflight RPC.
                if record["type"] == "response"
                    && record["id"]
                        .as_str()
                        .is_some_and(|id| self.report_controls.remove(id).is_some())
                {
                    if record["success"] != true || record["data"]["disposition"] != "handled" {
                        self.deferred_prompts.clear();
                        return Err(
                            "Forge report context was not handled without inference; input was not replayed.".into(),
                        );
                    }
                    if self.report_controls.is_empty() {
                        for prompt in std::mem::take(&mut self.deferred_prompts) {
                            if self
                                .probe
                                .stop
                                .as_ref()
                                .is_some_and(|stop| stop.load(std::sync::atomic::Ordering::SeqCst))
                            {
                                break;
                            }
                            self.probe.write_record(&prompt)?;
                        }
                    }
                    return Ok(None);
                }
                if record["type"] == "response"
                    && record["id"].as_str().is_some_and(|id| self.state_queries.remove(id))
                    && record["success"] == true
                {
                    if record["data"]["sessionId"].as_str() != self.native_session_id.as_deref() {
                        return Err("Native session identity changed or disappeared; prior report/input attribution cannot authorize handoff.".into());
                    }
                    if record["data"]["steeringMode"] != "all" {
                        return Err("Native all-pending steering mode changed; input reconciliation is unsafe.".into());
                    }
                }
                let proof = &record["result"]["details"]["forge_report_result"];
                if record["type"] == "tool_execution_end"
                    && record["toolName"] == "forge_report_result"
                    && record["isError"] == false
                    && proof["tool_call_id"] == record["toolCallId"]
                    && self
                        .probe
                        .extension
                        .as_ref()
                        .is_some_and(|path| proof["source"].as_str() == path.to_str())
                {
                    record["forge_report_verified"] = Value::Bool(true);
                }
                Ok(Some(record))
            }
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            // EOF is not root exit; independently observe the owned Child below.
            Err(mpsc::TryRecvError::Disconnected) => Err(super::session_protocol::OUTPUT_CLOSED.into()),
        }
    }
    fn close_input(&mut self) {
        self.deferred_prompts.clear();
        self.report_controls.clear();
        self.probe.input.take();
    }
    fn kill(&mut self) -> Result<()> {
        self.probe.kill()
    }
    fn process_id(&self) -> Option<u32> {
        Some(self.probe.process_id)
    }
    fn root_exited(&mut self) -> Result<bool> {
        self.probe.root_exited()
    }
}
