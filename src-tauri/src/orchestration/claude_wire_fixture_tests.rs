//! Guards the recorded Claude Code wire fixtures (FG-153) that the fake-`claude` replay consumes.
//! Each `claude-wire-fixtures/*.jsonl` line is `{"dir":"meta","args","cwd"}` first, then
//! `{"dir":"in"|"out","t":ms_since_first_line,"msg":<stream-json message>}`, then
//! `{"dir":"exit","t","code","signal"}`. "in" was written to stdin; "out" was read from stdout.
use serde_json::Value;
use std::fs;
use std::path::Path;

fn contains_unscrubbed_uuid(text: &str) -> Option<&str> {
    let bytes = text.as_bytes();
    if bytes.len() < 36 {
        return None;
    }
    for i in 0..=bytes.len() - 36 {
        let candidate = &bytes[i..i + 36];
        if candidate[8] != b'-' || candidate[13] != b'-' || candidate[18] != b'-' || candidate[23] != b'-' {
            continue;
        }
        let is_hex = candidate
            .iter()
            .enumerate()
            .all(|(idx, b)| matches!(idx, 8 | 13 | 18 | 23) || b.is_ascii_hexdigit());
        if !is_hex {
            continue;
        }
        let uuid = std::str::from_utf8(candidate).ok()?;
        if !uuid.starts_with("00000000-0000-4000-8000-") {
            return Some(uuid);
        }
    }
    None
}

#[test]
fn claude_wire_fixtures_are_replayable_and_scrubbed() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/orchestration/claude-wire-fixtures");
    let mut count = 0;
    for entry in fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            continue;
        }
        count += 1;
        let name = path.display().to_string();
        let text = fs::read_to_string(&path).unwrap();
        for marker in ["/Users/", "/private/", "req_01", "msg_01", "toolu_01"] {
            assert!(!text.contains(marker), "{name} still contains {marker}");
        }
        assert_eq!(
            contains_unscrubbed_uuid(&text),
            None,
            "{name} still contains an unscrubbed UUID"
        );
        for (field, scrubbed) in [
            ("\"email\":\"", "user@example.invalid"),
            ("\"organization\":\"", "Example Org"),
            ("\"subscriptionType\":\"", "Example Plan"),
            ("\"name\":\"claude.ai ", "Example "),
            ("\"stored_login_organization_uuid\":\"", "00000000-"),
            ("\"plugins\":", "[]"),
            ("\"pid\":", "10000"),
            ("\"credential_expires_at\":\"", "2026-01-02T00:00:00.000Z"),
            ("\"written_at\":\"", "2026-01-01T00:00:"),
            ("\"timestamp\":\"", "2026-01-01T00:00:"),
            ("\"overageDisabledReason\":\"", "not_enabled"),
        ] {
            assert_eq!(
                text.matches(field).count(),
                text.matches(&format!("{field}{scrubbed}")).count(),
                "{name} still contains an unscrubbed {field}"
            );
        }
        let lines: Vec<Value> = text
            .lines()
            .map(|line| serde_json::from_str(line).unwrap_or_else(|e| panic!("{name}: {e}")))
            .collect();
        assert_eq!(lines.first().unwrap()["dir"], "meta", "{name}");
        assert_eq!(lines.last().unwrap()["dir"], "exit", "{name}");
        for line in &lines[1..lines.len() - 1] {
            assert!(matches!(line["dir"].as_str(), Some("in" | "out")), "{name}: {line}");
            assert!(line["msg"]["type"].is_string(), "{name}: {line}");
        }
    }
    assert!(count >= 10, "expected the recorded scenarios, found {count}");
}
