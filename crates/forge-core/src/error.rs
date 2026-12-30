use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidInput,
    NotFound,
    TicketTrashed,
    PrefixTaken,
    RevisionConflict,
    RequestConflict,
    DomainRestriction,
    Contention,
    StorageIncompatible,
    StorageOpen,
    StorageCorrupt,
    Storage,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoreError {
    pub code: ErrorCode,
    pub message: String,
    pub details: Value,
    pub retryable: bool,
}

impl CoreError {
    pub fn code(&self) -> ErrorCode {
        self.code
    }

    pub fn retryable(&self) -> bool {
        self.retryable
    }

    pub(crate) fn new(code: ErrorCode, message: impl Into<String>, details: Value) -> Self {
        Self {
            code,
            message: message.into(),
            details,
            retryable: code == ErrorCode::Contention,
        }
    }

    pub(crate) fn invalid(field: &str, message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidInput, message, json!({ "field": field }))
    }

    pub(crate) fn ticket_not_found(prefix: &str, number: i64) -> Self {
        Self::new(
            ErrorCode::NotFound,
            "Ticket not found.",
            json!({ "ref": format!("{prefix}-{number}") }),
        )
    }

    pub(crate) fn storage_incompatible(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::StorageIncompatible, message, json!({}))
    }

    pub(crate) fn storage_open(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::StorageOpen, message, json!({}))
    }

    pub(crate) fn storage_corrupt(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::StorageCorrupt, message, json!({}))
    }

    pub fn from_cli(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidInput, message, json!({}))
    }

    pub fn unsupported_schema(schema_version: u32) -> Self {
        Self::new(
            ErrorCode::InvalidInput,
            "The requested schema version is not supported.",
            json!({ "requested": schema_version, "supported": [crate::CLI_SCHEMA_VERSION] }),
        )
    }

    pub fn serialization(error: serde_json::Error) -> Self {
        Self::new(
            ErrorCode::Storage,
            "A response could not be encoded.",
            json!({ "cause": error.to_string() }),
        )
    }

    pub fn task_join(cause: impl Into<String>) -> Self {
        Self::new(
            ErrorCode::Storage,
            "The background data operation did not complete.",
            json!({ "cause": cause.into(), "background_task_join": true }),
        )
    }
}

impl std::fmt::Display for CoreError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for CoreError {}

pub type Result<T> = std::result::Result<T, CoreError>;
