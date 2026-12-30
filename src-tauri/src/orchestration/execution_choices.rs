use forge_core::{CoreError, Result};
use serde::Serialize;
use serde_json::json;
use ts_rs::TS;

use super::{
    NativeModel, Orchestration,
    native::{NativePi, state_is_idle},
};

#[derive(Debug, Clone, Serialize, TS)]
pub struct ExecutionChoices {
    pub models: Vec<NativeModel>,
    pub model: Option<NativeModel>,
    pub supported_reasoning: Vec<String>,
    pub problems: Vec<String>,
}

impl Orchestration {
    pub fn execution_choices(&self, model: Option<String>) -> Result<ExecutionChoices> {
        let _admission = self.admit_preparation()?;
        self.pi.execution_choices(model).map_err(CoreError::from_cli)
    }
}

// Pi model discovery for Execution settings.
pub(super) fn pi_choices<P: NativePi + ?Sized>(
    pi: &P,
    model: Option<String>,
) -> std::result::Result<ExecutionChoices, String> {
    let discover = || -> std::result::Result<ExecutionChoices, String> {
        let tuple = pi.discover()?;
        let mut session = pi.open_global(&tuple)?;
        let result = (|| {
            session.rpc(json!({"type":"clear_queue"}))?;
            session.rpc(json!({"type":"abort"}))?;
            let inventory = session.rpc(json!({"type":"get_available_models"}))?;
            let models: Vec<NativeModel> = serde_json::from_value(inventory["models"].clone())
                .map_err(|_| "Pi did not return its available model inventory.")?;
            if let Some(requested) = &model {
                let selected = models
                    .iter()
                    .find(|m| m.qualified_id() == *requested)
                    .ok_or("The saved model is unavailable in Pi. Choose an available model or inherit.")?;
                session.rpc(json!({"type":"set_model", "provider":selected.provider, "modelId":selected.id}))?;
            }
            let state = session.rpc(json!({"type":"get_state"}))?;
            if !state_is_idle(&state) {
                return Err("A native extension started activity during model discovery. Configure it for noninteractive inspection.".into());
            }
            let selected: Option<NativeModel> =
                serde_json::from_value(state["model"].clone()).map_err(|_| "Pi returned an invalid selected model.")?;
            if model
                .as_ref()
                .is_some_and(|requested| selected.as_ref().is_none_or(|m| m.qualified_id() != *requested))
            {
                return Err("Pi substituted the selected model; no fallback was accepted.".into());
            }
            let inspection = session.inspect()?;
            // An unlaunchable default must not hide models that could replace it.
            let supported_reasoning =
                if inspection.problems.is_empty() && selected.as_ref().is_some_and(|m| models.contains(m)) {
                    let levels = session.rpc(json!({"type":"get_available_thinking_levels"}))?;
                    serde_json::from_value(levels["levels"].clone())
                        .map_err(|_| "Pi did not return supported thinking levels.")?
                } else {
                    vec![]
                };
            Ok(ExecutionChoices {
                models,
                model: selected,
                supported_reasoning,
                problems: inspection.problems,
            })
        })();
        let closed = session.close();
        // Cleanup uncertainty must remain visible even when discovery also failed.
        closed?;
        result
    };
    discover()
}
