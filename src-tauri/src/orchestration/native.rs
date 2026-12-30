use forge_core::{AgentRuntime, AgentSelection, ProjectExecutionSettings};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use ts_rs::TS;

type NativeResult<T> = std::result::Result<T, String>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct NativeTuple {
    pub executable: String,
    pub runtime: String,
    pub pi_version: String,
    pub runtime_version: String,
    pub path_entries: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct NativeModel {
    pub provider: String,
    pub id: String,
}

impl NativeModel {
    pub(super) fn qualified_id(&self) -> String {
        format!("{}/{}", self.provider, self.id)
    }
}

pub(super) fn state_is_idle(state: &Value) -> bool {
    state["isStreaming"] == false && state["isCompacting"] == false && state["pendingMessageCount"] == 0
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct EffectiveProfile {
    pub label: String,
    pub configured: AgentSelection,
    // In the runtime's own notation: Pi provider/id, or the Claude Code model id.
    pub model: Option<String>,
    pub reasoning: Option<String>,
    pub supported_reasoning: Vec<String>,
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct NativePreflight {
    pub repository: String,
    pub settings_revision: String,
    pub tuple: Option<NativeTuple>,
    /// Present when a role uses Claude Code: what its agents would load in this checkout.
    pub claude_code: Option<super::ClaudeCodePreflight>,
    /// This app's own CLI, which its agents run as `forge`; absent when it is unusable.
    #[serde(default)]
    pub forge_cli: Option<String>,
    pub profiles: Vec<EffectiveProfile>,
    pub problems: Vec<String>,
    pub worktree_recheck: String,
}

impl NativePreflight {
    /// Everything that keeps a group from starting or resuming, with each step's problems under its label.
    pub(super) fn all_problems(&self) -> Vec<String> {
        let steps = self
            .profiles
            .iter()
            .flat_map(|profile| profile.problems.iter().map(|p| format!("{}: {p}", profile.label)));
        self.problems.iter().cloned().chain(steps).collect()
    }
}

pub(super) trait NativePi {
    fn pending_cleanup(&self) -> bool {
        false
    }
    fn has_roots(&self) -> bool {
        self.pending_cleanup()
    }
    /// Whether this work group's managed roots are active or awaiting cleanup; `has_roots` covers every group.
    /// Adapters without attribution count every root against every group.
    fn group_has_roots(&self, _group: &str) -> bool {
        self.has_roots()
    }
    fn discover(&self) -> NativeResult<NativeTuple>;
    fn runtime_settings(&self) -> NativeResult<super::NativeRuntimeSettings> {
        Err("Native runtime selection is unavailable for this adapter.".into())
    }
    fn select_runtime(&self, _selected: Option<super::NativeInstallation>) -> NativeResult<()> {
        Err("Native runtime selection is unavailable for this adapter.".into())
    }
    fn open_global(&self, tuple: &NativeTuple) -> NativeResult<Box<dyn NativeSession>> {
        let directory = std::env::temp_dir();
        self.open(
            tuple,
            directory.to_str().ok_or("The native catalog directory is not UTF-8.")?,
            &AgentSelection {
                runtime: Default::default(),
                model: None,
                reasoning: None,
            },
        )
    }
    fn open(
        &self,
        tuple: &NativeTuple,
        repository: &str,
        profile: &AgentSelection,
    ) -> NativeResult<Box<dyn NativeSession>>;
}

pub(super) trait NativeSession {
    fn rpc(&mut self, command: Value) -> NativeResult<Value>;
    fn inspect(&mut self) -> NativeResult<Inspection>;
    fn close(&mut self) -> NativeResult<()>;
    fn set_stop(&mut self, _stop: std::sync::Arc<std::sync::atomic::AtomicBool>) {}
}

#[derive(Debug, Deserialize)]
pub(super) struct Inspection {
    pub trusted: bool,
    pub problems: Vec<String>,
}

#[cfg(test)]
pub(super) fn prepare<P: NativePi + ?Sized>(
    repository: &str,
    settings: &ProjectExecutionSettings,
    pi: &P,
) -> NativePreflight {
    prepare_with_stop(repository, settings, pi, None, None)
}

pub(super) fn prepare_with_stop<P: super::pi_translation::PiPreflight + ?Sized>(
    repository: &str,
    settings: &ProjectExecutionSettings,
    pi: &P,
    stop: Option<&std::sync::Arc<std::sync::atomic::AtomicBool>>,
    frozen_tuple: Option<&NativeTuple>,
) -> NativePreflight {
    let mut result = NativePreflight {
        repository: repository.into(), settings_revision: settings.revision.clone(), tuple: None, claude_code: None, forge_cli: None,
        profiles: vec![], problems: vec![],
        worktree_recheck: "Preparation checks this checkout only. Start must repeat native trust, resources, controls and frozen settings checks in every actual managed worktree; Git repository identity does not transfer trust.".into(),
    };
    let steps = super::workflow_engine::step_preflights(&settings.workflow);
    // A group never depends on a runtime none of its steps use.
    if steps.iter().any(|(_, profile)| profile.runtime == AgentRuntime::Pi) {
        match pi.discover() {
            Ok(tuple) if frozen_tuple.is_some_and(|frozen| *frozen != tuple) => {
                result.problems.push(
                    "Native runtime changed since preparation. Prepare again; no replacement Pi was opened.".into(),
                );
            }
            Ok(tuple) => result.tuple = Some(tuple),
            Err(error) => result.problems.push(error),
        }
    }
    for (label, profile) in steps {
        let mut effective = EffectiveProfile {
            label,
            configured: profile.clone(),
            model: None,
            reasoning: None,
            supported_reasoning: vec![],
            problems: vec![],
        };
        if let Some(tuple) = result.tuple.as_ref().filter(|_| profile.runtime == AgentRuntime::Pi) {
            let resolution = if stop.is_some_and(|s| s.load(std::sync::atomic::Ordering::SeqCst)) {
                Err("Native preflight canceled by Stop.".into())
            } else {
                pi.resolve_profile(tuple, repository, &mut effective, stop)
            };
            if let Err(error) = resolution {
                effective.problems.push(error);
            }
        }
        result.profiles.push(effective);
    }
    if pi.pending_cleanup() {
        result.problems.push("Managed native startup root exit is unconfirmed. Cleanup was attempted; keep Forge open until observation confirms exit. New native launches are blocked.".into());
    }
    result
}

pub(super) fn resolve(session: &mut dyn NativeSession, effective: &mut EffectiveProfile) -> NativeResult<()> {
    let profile = &effective.configured;
    let inspection = session.inspect()?;
    if !inspection.trusted {
        effective.problems.push("Native Pi did not trust this directory. Review the folder and configure trust in native Pi, then retry; Forge never grants trust.".into());
    }
    effective.problems.extend(inspection.problems);
    session.rpc(json!({"type":"clear_queue"}))?;
    session.rpc(json!({"type":"abort"}))?;
    session
        .rpc(json!({"type":"set_steering_mode", "mode":"all"}))
        .map_err(|e| format!("Native all-pending steering is unavailable: {e}"))?;
    let state = session.rpc(json!({"type":"get_state"}))?;
    if state["steeringMode"] != "all" {
        return Err("Native Pi did not confirm all-pending steering mode; ordered batching is unavailable.".into());
    }
    let model = NativeModel::deserialize(&state["model"])
        .map_err(|_| "Pi has no usable native model. Authenticate/configure a model in native Pi and retry.")?;
    if let Some(explicit) = &profile.model
        && model.qualified_id() != *explicit
    {
        return Err("The explicit provider/model was not selected exactly. Check Execution settings and native Pi availability; no fallback was accepted.".into());
    }
    let available = session.rpc(json!({"type":"get_available_models"}))?;
    let models: Vec<NativeModel> = Vec::deserialize(&available["models"]).map_err(|_| {
        "Pi did not return its authenticated model inventory. Check native authentication and RPC compatibility."
            .to_owned()
    })?;
    if !models.contains(&model) {
        return Err("The selected model is not authenticated/available in this native Pi session. Sign in through native Pi and retry.".into());
    }
    let levels = session.rpc(json!({"type":"get_available_thinking_levels"}))?;
    effective.supported_reasoning = Vec::deserialize(&levels["levels"]).map_err(|_| {
        "Pi cannot report supported reasoning levels. Update native setup explicitly to a compatible Pi version."
            .to_owned()
    })?;
    if let Some(reasoning) = &profile.reasoning {
        if !effective.supported_reasoning.contains(reasoning) {
            return Err(format!(
                "Explicit reasoning '{reasoning}' is unsupported by {}/{}. Choose one of: {}. No clamping was accepted.",
                model.provider,
                model.id,
                effective.supported_reasoning.join(", ")
            ));
        }
        session.rpc(json!({"type":"set_thinking_level", "level":reasoning}))?;
    }
    let final_state = session.rpc(json!({"type":"get_state"}))?;
    let final_model = NativeModel::deserialize(&final_state["model"])
        .map_err(|_| "Pi lost the selected model during preflight.".to_owned())?;
    let reasoning = final_state["thinkingLevel"]
        .as_str()
        .ok_or("Pi did not report effective reasoning.")?;
    if final_model != model
        || !effective.supported_reasoning.iter().any(|level| level == reasoning)
        || profile.reasoning.as_ref().is_some_and(|explicit| explicit != reasoning)
    {
        return Err("Native Pi changed or clamped the requested settings. Resolve the incompatible native customization and retry; no fallback was accepted.".into());
    }
    if final_state["steeringMode"] != "all" {
        return Err("Native Pi changed all-pending steering mode during preparation.".into());
    }
    if !state_is_idle(&final_state) {
        return Err("A native extension started activity or queued input during preflight. Configure that extension for noninteractive inspection before retrying.".into());
    }
    effective.model = Some(model.qualified_id());
    effective.reasoning = Some(reasoning.into());
    Ok(())
}
