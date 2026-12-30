//! Guards the recorded Claude Code wire fixtures (FG-153) that the fake-`claude` replay consumes.
//! Each `claude-wire-fixtures/*.jsonl` line is `{"dir":"meta","args","cwd"}` first, then
//! `{"dir":"in"|"out","t":ms_since_first_line,"msg":<stream-json message>}`, then
//! `{"dir":"exit","t","code","signal"}`. "in" was written to stdin; "out" was read from stdout.
use serde_json::Value;
use std::fs;
use std::path::Path;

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
        for marker in ["/Users/", "/private/"] {
            assert!(!text.contains(marker), "{name} still contains {marker}");
        }
        for (field, scrubbed) in [
            ("\"email\":\"", "user@example.invalid"),
            ("\"organization\":\"", "Example Org"),
            ("\"name\":\"claude.ai ", "Example "),
            ("\"stored_login_organization_uuid\":\"", "00000000-"),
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
