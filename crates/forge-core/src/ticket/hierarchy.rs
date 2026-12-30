use rusqlite::Connection;
use serde_json::json;

use super::details::query_ticket;
use super::normalize_ticket_reference;
use crate::project::Project;
use crate::{CoreError, ErrorCode, Result};

pub(super) fn validate_parent(
    connection: &Connection,
    project: &Project,
    parent_ref: Option<&str>,
    moved_number: Option<i64>,
) -> Result<Option<(i64, String)>> {
    let Some(parent_ref) = parent_ref else {
        return Ok(None);
    };
    let (parent_prefix, parent_number) = normalize_ticket_reference(parent_ref)?;
    if parent_prefix.as_str() != project.prefix {
        return Err(CoreError::new(
            ErrorCode::InvalidInput,
            "A parent must belong to the same project.",
            json!({ "field": "parent_ref", "parent_ref": parent_ref, "project_prefix": project.prefix }),
        ));
    }
    if moved_number == Some(parent_number) {
        return Err(CoreError::new(
            ErrorCode::InvalidInput,
            "A ticket cannot be its own parent.",
            json!({ "field": "parent_ref", "cycle_path": [parent_ref, parent_ref] }),
        ));
    }
    let parent = query_ticket(connection, project, parent_number)?.ok_or_else(|| {
        CoreError::new(
            ErrorCode::NotFound,
            "Parent ticket not found.",
            json!({ "parent_ref": parent_ref }),
        )
    })?;
    if parent.ticket.trashed_at.is_some() {
        return Err(CoreError::new(
            ErrorCode::InvalidInput,
            "Restore the parent ticket before adding or moving a subticket beneath it.",
            json!({ "field": "parent_ref", "parent_ref": parent_ref }),
        ));
    }

    if let Some(moved_number) = moved_number {
        let mut path = vec![parent.ticket.reference];
        let mut cursor = parent.ticket.parent_ref;
        while let Some(reference) = cursor {
            let (_, number) = normalize_ticket_reference(&reference)?;
            path.push(reference);
            if number == moved_number {
                path.insert(0, format!("{}-{moved_number}", project.prefix));
                return Err(CoreError::new(
                    ErrorCode::InvalidInput,
                    "That parent would create a circular ancestry.",
                    json!({ "field": "parent_ref", "cycle_path": path }),
                ));
            }
            cursor = query_ticket(connection, project, number)?.and_then(|ticket| ticket.ticket.parent_ref);
        }
    }
    Ok(Some((parent_number, parent.ticket.title)))
}

pub(super) fn query_ancestor_refs(
    connection: &Connection,
    project: &Project,
    parent_ref: Option<&str>,
) -> Result<Vec<String>> {
    let mut ancestors = Vec::new();
    let mut cursor = parent_ref.map(str::to_owned);
    while let Some(reference) = cursor {
        let (_, number) = normalize_ticket_reference(&reference)?;
        let parent = query_ticket(connection, project, number)?
            .ok_or_else(|| CoreError::storage_incompatible("A ticket refers to a missing parent."))?;
        ancestors.push(reference);
        cursor = parent.ticket.parent_ref;
    }
    ancestors.reverse();
    Ok(ancestors)
}
