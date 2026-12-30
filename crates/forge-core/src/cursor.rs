//! Shared pagination limits and cursor wire codec; query payload validation remains in each capability.
use std::fmt::Write;

use serde::{Serialize, de::DeserializeOwned};

pub(crate) const MAX_PAGE_LIMIT: u16 = 200;

pub(crate) fn validate_page_limit(limit: u16) -> crate::Result<u16> {
    if !(1..=MAX_PAGE_LIMIT).contains(&limit) {
        return Err(crate::CoreError::invalid(
            "limit",
            format!("Limit must be between 1 and {MAX_PAGE_LIMIT}."),
        ));
    }
    Ok(limit)
}

pub(crate) fn truncate_page<T>(items: &mut Vec<T>, limit: u16) -> Option<&T> {
    let limit = usize::from(limit);
    if items.len() <= limit {
        return None;
    }
    items.truncate(limit);
    items.last()
}

pub(crate) fn encode(value: &impl Serialize) -> String {
    let bytes = serde_json::to_vec(value).expect("cursor payload serializes");
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(encoded, "{byte:02x}").expect("writing to a String cannot fail");
    }
    encoded
}

pub(crate) fn decode<T: DeserializeOwned>(value: &str) -> Option<T> {
    if value.is_empty() || !value.is_ascii() || !value.len().is_multiple_of(2) {
        return None;
    }
    let bytes = (0..value.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&value[i..i + 2], 16))
        .collect::<std::result::Result<Vec<_>, _>>()
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_page_returns_last_retained_item_only_when_more_exist() {
        for (mut items, expected) in [(vec![], None), (vec![1], None), (vec![1, 2, 3], Some(1))] {
            assert_eq!(truncate_page(&mut items, 1).copied(), expected);
            assert!(items.len() <= 1);
        }
    }

    #[test]
    fn page_limit_accepts_inclusive_bounds() {
        for limit in [1, 200] {
            assert_eq!(validate_page_limit(limit).unwrap(), limit);
        }
        for limit in [0, 201] {
            let error = validate_page_limit(limit).unwrap_err();
            assert_eq!(error.code(), crate::ErrorCode::InvalidInput);
            assert_eq!(error.message, "Limit must be between 1 and 200.");
            assert_eq!(error.details["field"], "limit");
        }
    }

    #[test]
    fn cursor_wire_format_is_lowercase_hex_of_json_bytes() {
        assert_eq!(encode(&"Å\n"), "22c3855c6e22");
    }
}
