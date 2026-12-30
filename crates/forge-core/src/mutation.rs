use std::{fs, time::Duration};

use chrono::{SecondsFormat, Utc};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::storage::{begin_write, commit, map_sql_error, validate_operation_compatibility};
use crate::{CoreError, ErrorCode, Result};

pub(crate) fn normalize_key(key: String) -> Result<String> {
    let key = key.trim().to_owned();
    if key.is_empty() {
        return Err(CoreError::invalid("request_key", "A request key is required."));
    }
    Ok(key)
}

pub(crate) fn validate_expected_revision(revision: &str) -> Result<()> {
    if revision.trim().is_empty() {
        return Err(CoreError::invalid(
            "expected_revision",
            "An expected revision is required.",
        ));
    }
    Ok(())
}

pub(crate) fn fingerprint(value: &impl Serialize) -> Result<String> {
    let bytes =
        serde_json::to_vec(value).map_err(|error| CoreError::new(ErrorCode::Storage, error.to_string(), json!({})))?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

pub(crate) fn read_receipt<T: DeserializeOwned>(
    connection: &Connection,
    key: &str,
    fingerprint: &str,
) -> Result<Option<T>> {
    let receipt: Option<(String, String)> = connection
        .query_row(
            "SELECT fingerprint, result_json FROM receipts WHERE request_key = ?1",
            [key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(map_sql_error)?;
    match receipt {
        None => Ok(None),
        Some((stored, json)) if stored == fingerprint => serde_json::from_str(&json)
            .map(Some)
            .map_err(|_| CoreError::storage_incompatible("A stored request receipt cannot be read.")),
        Some(_) => Err(CoreError::new(
            ErrorCode::RequestConflict,
            "This request key was already used for different content.",
            json!({ "request_key": key }),
        )),
    }
}

pub(crate) enum MutationStart<'connection, T> {
    Replay(T),
    Execute(Transaction<'connection>),
}

pub(crate) fn begin_mutation<'connection, T: DeserializeOwned>(
    connection: &'connection mut Connection,
    key: &str,
    fingerprint: &str,
) -> Result<MutationStart<'connection, T>> {
    begin_optional_mutation(connection, Some(key), fingerprint)
}

pub(crate) fn begin_optional_mutation<'connection, T: DeserializeOwned>(
    connection: &'connection mut Connection,
    key: Option<&str>,
    fingerprint: &str,
) -> Result<MutationStart<'connection, T>> {
    let transaction = begin_write(connection)?;
    validate_operation_compatibility(&transaction)?;
    if let Some(key) = key
        && let Some(replay) = read_receipt(&transaction, key, fingerprint)?
    {
        commit(transaction)?;
        return Ok(MutationStart::Replay(replay));
    }
    test_fault_point("mutation-before-effects");
    Ok(MutationStart::Execute(transaction))
}

pub(crate) fn commit_mutation<T: Serialize>(
    transaction: Transaction<'_>,
    key: &str,
    fingerprint: &str,
    result: T,
) -> Result<T> {
    commit_optional_mutation(transaction, Some(key), fingerprint, result)
}

pub(crate) fn commit_optional_mutation<T: Serialize>(
    transaction: Transaction<'_>,
    key: Option<&str>,
    fingerprint: &str,
    result: T,
) -> Result<T> {
    if let Some(key) = key {
        write_receipt(&transaction, key, fingerprint, &result)?;
    }
    commit(transaction)?;
    test_fault_point("mutation-after-commit");
    Ok(result)
}

fn write_receipt(transaction: &Transaction<'_>, key: &str, fingerprint: &str, result: &impl Serialize) -> Result<()> {
    test_fault_point("mutation-before-receipt");
    let result_json = serde_json::to_string(result)
        .map_err(|error| CoreError::new(ErrorCode::Storage, error.to_string(), json!({})))?;
    transaction
        .execute(
            "INSERT INTO receipts (request_key, fingerprint, result_json, committed_at) VALUES (?1, ?2, ?3, ?4)",
            params![key, fingerprint, result_json, now()],
        )
        .map_err(map_sql_error)?;
    test_fault_point("mutation-after-receipt");
    Ok(())
}

pub(crate) fn test_fault_point(point: &str) {
    #[cfg(debug_assertions)]
    {
        if std::env::var("FORGE_ENV").as_deref() != Ok("test")
            || std::env::var("FORGE_TEST_FAULT_POINT").as_deref() != Ok(point)
        {
            return;
        }
        if let Ok(marker) = std::env::var("FORGE_TEST_FAULT_MARKER") {
            let _ = fs::write(marker, point);
        }
        match std::env::var("FORGE_TEST_FAULT_ACTION").as_deref() {
            Ok("abort") => std::process::abort(),
            Ok("pause") => loop {
                std::thread::sleep(Duration::from_millis(25));
            },
            _ => {}
        }
    }
}

pub(crate) fn now() -> String {
    #[cfg(debug_assertions)]
    if std::env::var("FORGE_ENV").as_deref() == Ok("test")
        && let Ok(timestamp) = std::env::var("FORGE_TEST_NOW")
        && let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(&timestamp)
    {
        return parsed.with_timezone(&Utc).to_rfc3339_opts(SecondsFormat::Millis, true);
    }
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expected_revision_requires_nonblank_text() {
        let error = validate_expected_revision(" \t\n").unwrap_err();
        assert_eq!(error.code(), ErrorCode::InvalidInput);
        assert_eq!(error.details, json!({ "field": "expected_revision" }));
        assert_eq!(error.message, "An expected revision is required.");
        assert!(validate_expected_revision(" revision ").is_ok());
    }
}
