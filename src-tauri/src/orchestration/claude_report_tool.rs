//! Forge's report tool as Forge serves it to Claude Code over the control channel.
//! The schema and validation mirror `pi-inspection.mjs` so both runtimes reject the same reports in the turn;
//! `claude_session_tests::claude_codes_report_tool_matches_pis` guards the schema and description.
use super::session_protocol::REPORT_TOOL;
use serde_json::{Value, json};

const DESCRIPTION: &str = "Report this step's result: one of its outcomes and a summary for the next step or the operator. Report needs_attention only when you need the operator, with your question in the summary. Reporting is the last substantive action. Host-bound context:\n";

/// MCP `tools/list` entries: the report tool alone.
pub(super) fn tools(context: &Value) -> Value {
    json!([{"name": REPORT_TOOL, "description": format!("{DESCRIPTION}{context}"), "inputSchema": schema(context)}])
}

/// `{ outcome, summary }`, the outcome one of the context's.
pub(super) fn schema(context: &Value) -> Value {
    json!({
        "type": "object",
        "properties": {
            "outcome": {"enum": context["outcomes"]},
            "summary": {"type": "string", "minLength": 1, "pattern": "\\S"},
        },
        "required": ["outcome", "summary"],
        "additionalProperties": false,
    })
}

/// Validates a report against the assignment's report context, as the Pi report tool does.
pub(super) fn validate(payload: &Value, context: &Value) -> Result<(), String> {
    let fields = payload.as_object().ok_or("report: expected object")?;
    if let Some(key) = fields.keys().find(|key| !matches!(key.as_str(), "outcome" | "summary")) {
        return Err(format!("report.{key}: unknown field"));
    }
    let choices = context["outcomes"].as_array().cloned().unwrap_or_default();
    match fields.get("outcome") {
        None => return Err("report.outcome: required".into()),
        Some(outcome) if !choices.contains(outcome) => {
            let names: Vec<_> = choices.iter().filter_map(Value::as_str).collect();
            return Err(format!("report.outcome: expected {}", names.join("|")));
        }
        Some(_) => {}
    }
    match fields.get("summary") {
        None => Err("report.summary: required".into()),
        Some(summary) if summary.as_str().is_none_or(|s| s.trim().is_empty()) => {
            Err("report.summary: expected nonblank string".into())
        }
        Some(_) => Ok(()),
    }
}
