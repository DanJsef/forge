use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The agent runtime hosting a step's assignments; selections stored before runtimes existed read as Pi.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AgentRuntime {
    #[default]
    Pi,
    ClaudeCode,
}

/// A step's runtime, model and reasoning, as preparation checks and launches it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AgentSelection {
    pub runtime: AgentRuntime,
    // Interpreted by `runtime`: Pi provider/id and thinking level, or a Claude Code model name or
    // alias and effort level. None inherits that runtime's own configuration; explicit selections
    // are resolved at launch.
    pub model: Option<String>,
    pub reasoning: Option<String>,
}
