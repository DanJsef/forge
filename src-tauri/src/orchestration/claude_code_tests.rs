//! Claude Code installation discovery, selection and preflight against the fake `claude`
//! (`fake-claude.mjs`, which replays the FG-153 initialize transcript).
use super::{claude_code::ClaudeCode, installations::InstallationSearch};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// The `node` the fake `claude` fixtures run on, found on PATH; without one every fixture test fails with this message.
pub(super) fn fake_node() -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let bins: Vec<_> = std::env::split_paths(&path).collect();
    super::installations::find(&bins, "node").unwrap_or_else(|| {
        panic!(
            "The fake Claude Code fixtures need the `node` executable, which is missing from PATH: {}",
            path.to_string_lossy()
        )
    })
}

pub(super) struct Fixture {
    pub(super) root: tempfile::TempDir,
    node: PathBuf,
}
impl Fixture {
    pub(super) fn new() -> Self {
        Self {
            root: tempfile::tempdir().unwrap(),
            node: fake_node(),
        }
    }
    /// Installs a fake `claude` in `<root>/<relative>` and returns that bin directory.
    pub(super) fn claude(&self, relative: &str, scenario: Value) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let bin = self.root.path().join(relative);
        fs::create_dir_all(&bin).unwrap();
        let scenario_path = bin.join("scenario.json");
        fs::write(&scenario_path, scenario.to_string()).unwrap();
        let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/orchestration/fake-claude.mjs");
        let script = bin.join("claude");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\nexec '{}' '{}' '{}' \"$@\"\n",
                self.node.display(),
                fake.display(),
                scenario_path.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        bin
    }
    fn search(&self, path: &[&Path], common: Vec<PathBuf>) -> InstallationSearch {
        InstallationSearch {
            settings_path: Some(self.root.path().join("native-runtime.json")),
            desktop_path: std::env::join_paths(path).unwrap(),
            common_bins: common,
            nvm_root: Some(self.root.path().join(".nvm")),
        }
    }
    pub(super) fn claude_code(&self, path: &[&Path], common: Vec<PathBuf>) -> ClaudeCode {
        ClaudeCode {
            search: self.search(path, common),
            data_dir: None,
            agent_cli: Default::default(),
        }
    }
    fn args(&self, bin: &Path) -> Vec<Vec<String>> {
        fs::read_to_string(bin.join("args.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }
}

fn executable(bin: &Path) -> String {
    bin.join("claude").to_str().unwrap().into()
}

pub(super) fn ready(bin_args: &Path) -> Value {
    json!({
        "args_file": bin_args.join("args.jsonl"),
        "initialize": {
            "current_permission_mode": "bypassPermissions",
            "commands": [{"name": "tdd"}, {"name": "code-review"}, {"name": "ponytail-review"}, {"name": "grilling"}],
        },
        "mcp_status": [
            {"mcpServers": [], "connectorsPending": true},
            {"mcpServers": [{"name": "docs", "status": "pending", "scope": "user"}]},
            {"mcpServers": [{"name": "docs", "status": "connected", "scope": "user"}, {"name": "tracker", "status": "needs-auth", "scope": "claudeai"}]},
        ],
        "settings": {
            "effective": {
                "hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "./guard.sh"}]}]},
                "enabledPlugins": {"helper@market": true, "off@market": false},
                "permissions": {},
            },
        },
    })
}

#[test]
fn path_installation_wins_without_node_and_install_locations_need_a_choice() {
    let f = Fixture::new();
    let on_path = f.claude("path-bin", json!({}));
    let nvm = f.claude(".nvm/versions/node/v24.0.0/bin", json!({}));
    let local = f.claude("home/.local/bin", json!({}));
    let found = f.claude_code(&[&on_path], vec![local.clone()]).discover().unwrap();
    assert_eq!(found.executable, executable(&on_path));
    assert_eq!(found.version, "2.1.335");

    let claude_code = f.claude_code(&[], vec![local.clone()]);
    assert!(
        claude_code
            .discover()
            .unwrap_err()
            .contains("Multiple Claude Code installations")
    );
    let detected: Vec<_> = claude_code
        .settings()
        .detected
        .into_iter()
        .map(|i| i.executable)
        .collect();
    assert_eq!(detected, [executable(&local), executable(&nvm)]);

    fs::remove_file(nvm.join("claude")).unwrap();
    assert_eq!(
        f.claude_code(&[], vec![local.clone()]).discover().unwrap().executable,
        executable(&local)
    );
}

#[test]
fn selection_is_remembered_beside_pi_and_fails_closed_when_it_disappears() {
    let f = Fixture::new();
    let first = f.claude(".nvm/versions/node/v22.0.0/bin", json!({}));
    let explicit = f.claude("somewhere/else", json!({}));
    std::fs::write(
        f.root.path().join("native-runtime.json"),
        r#"{"executable":"/pi","runtime":"/node"}"#,
    )
    .unwrap();
    let claude_code = f.claude_code(&[], vec![]);
    assert!(claude_code.select(Some("relative/claude".into())).is_err());
    claude_code.select(Some(executable(&explicit))).unwrap();

    let reopened = f.claude_code(&[], vec![]);
    assert_eq!(reopened.settings().selected, Some(executable(&explicit)));
    assert_eq!(reopened.discover().unwrap().executable, executable(&explicit));
    let pi = f.search(&[], vec![]).selected().unwrap().unwrap();
    assert_eq!(pi.executable, "/pi");
    f.search(&[], vec![]).save(None).unwrap();
    assert_eq!(reopened.settings().selected, Some(executable(&explicit)));

    fs::remove_file(explicit.join("claude")).unwrap();
    let error = reopened.discover().unwrap_err();
    assert!(
        error.contains("saved Claude Code installation is unavailable"),
        "{error}"
    );
    reopened.select(None).unwrap();
    assert_eq!(reopened.discover().unwrap().executable, executable(&first));
}

#[test]
fn installations_older_than_the_minimum_are_incompatible() {
    let f = Fixture::new();
    let old = f.claude("old", json!({"version": "2.1.99"}));
    let error = f.claude_code(&[&old], vec![]).discover().unwrap_err();
    assert!(error.contains("older than the minimum 2.1.335"), "{error}");
}

#[test]
fn preflight_reports_inherited_configuration_without_a_model_turn() {
    let f = Fixture::new();
    let bin = f.root.path().join("bin");
    let bin = f.claude("bin", ready(&bin));
    let report = f
        .claude_code(&[&bin], vec![])
        .preflight(f.root.path().to_str().unwrap(), &mut []);
    assert_eq!(report.problems, Vec::<String>::new());
    assert_eq!(report.installation.unwrap().version, "2.1.335");
    assert_eq!(
        report.hooks,
        [
            "PreToolUse (Bash): ./guard.sh",
            "Plugin helper@market (hooks not listed)"
        ]
    );
    let servers: Vec<_> = report
        .mcp_servers
        .iter()
        .map(|s| format!("{}={}", s.name, s.status))
        .collect();
    assert_eq!(servers, ["docs=connected", "tracker=needs-auth"]);
    assert_eq!(report.skills, ["tdd", "code-review", "ponytail-review", "grilling"]);
    assert!(report.steps.is_empty(), "the settings-page check has no steps");
    let launch = f.args(&bin).pop().unwrap();
    assert!(
        launch
            .windows(2)
            .any(|w| w == ["--permission-mode", "bypassPermissions"]),
        "{launch:?}"
    );
    assert!(
        launch.windows(2).any(|w| w == ["--input-format", "stream-json"]),
        "{launch:?}"
    );
    assert!(
        !launch.iter().any(|arg| arg == "--bare" || arg == "--model"),
        "{launch:?}"
    );
}

#[test]
fn preflight_fails_closed_on_unusable_configuration() {
    let f = Fixture::new();
    let cases = [
        ("account", json!({"initialize": {"account": {}}}), "not signed in"),
        (
            "signed-out",
            json!({"initialize": {"account": {"tokenSource": "none", "apiProvider": "firstParty"}}}),
            "`env` block of `~/.claude/settings.json`",
        ),
        (
            "version",
            json!({"initialize": {"claude_code_version": "2.1.0"}}),
            "older than the minimum",
        ),
        (
            "capability",
            json!({"initialize": {"models": null}}),
            "control capabilities",
        ),
        ("settings", json!({"settings": null}), "control capabilities"),
    ];
    let scenario_with = |name: &str, change: Value| {
        let bin = f.root.path().join(name);
        let mut scenario = ready(&bin);
        for (key, value) in change.as_object().unwrap() {
            match (scenario.get_mut(key), value) {
                (Some(Value::Object(base)), Value::Object(fields)) if key == "initialize" => {
                    base.extend(fields.clone())
                }
                _ => {
                    scenario[key] = value.clone();
                }
            }
        }
        f.claude(name, scenario)
    };
    for (name, change, expected) in cases {
        let bin = scenario_with(name, change);
        let report = f
            .claude_code(&[&bin], vec![])
            .preflight(f.root.path().to_str().unwrap(), &mut []);
        assert!(
            report.problems.iter().any(|p| p.contains(expected)),
            "{name}: {:?}",
            report.problems
        );
    }

    // Bypass mode and MCP servers matter to every step, since Reviewers launch as writers: the settings-page check
    // reports them itself, and preparation against every Claude Code step.
    for (name, change, expected) in [
        (
            "bypass",
            json!({"initialize": {"current_permission_mode": "default"}}),
            "bypass",
        ),
        (
            "managed",
            json!({"settings": {"effective": {"permissions": {"disableBypassPermissionsMode": "disable"}}}}),
            "bypass",
        ),
        (
            "mcp",
            json!({"mcp_status": [{"mcpServers": [{"name": "broken", "status": "failed", "error": "spawn ENOENT", "source": "user"}]}]}),
            "MCP server broken failed to start (source: user). Fix or disable it in your user Claude Code settings",
        ),
    ] {
        let bin = scenario_with(name, change);
        let settings_page = f
            .claude_code(&[&bin], vec![])
            .preflight(f.root.path().to_str().unwrap(), &mut []);
        assert!(
            settings_page.problems.iter().any(|p| p.contains(expected)),
            "{name}: {:?}",
            settings_page.problems
        );
        let mut steps = [
            claude_profile("Ticket · Implement", None, None),
            claude_profile("Combined · Review", None, None),
        ];
        let report = f
            .claude_code(&[&bin], vec![])
            .preflight(f.root.path().to_str().unwrap(), &mut steps);
        assert!(!report.problems.iter().any(|p| p.contains(expected)), "{name}");
        let blocked: Vec<_> = report
            .steps
            .iter()
            .filter(|r| r.problems.iter().any(|p| p.contains(expected)))
            .map(|r| r.label.as_str())
            .collect();
        assert_eq!(blocked, ["Ticket · Implement", "Combined · Review"], "{name}");
    }

    // Targets name skills in free text; a checkout without them is no preflight problem.
    let bin = f.root.path().join("skills");
    let mut scenario = ready(&bin);
    scenario["initialize"]["commands"] = json!([]);
    let bin = f.claude("skills", scenario);
    let mut steps = [claude_profile("Ticket · Implement", None, None)];
    let report = f
        .claude_code(&[&bin], vec![])
        .preflight(f.root.path().to_str().unwrap(), &mut steps);
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    assert!(report.steps.iter().all(|r| r.problems.is_empty()), "{:?}", report.steps);
}

/// The `account` shapes `claude` 2.1.358 reported for each configured method (FG-393).
#[test]
fn preflight_accepts_every_configured_authentication_and_reports_the_active_one_without_values() {
    use super::ClaudeCodeAuthenticationKind::{ApiKey, ApiKeyOverSubscription, CloudProvider, Subscription, Token};
    let f = Fixture::new();
    let cases = [
        (
            json!({"email": "user@example.invalid", "organization": "Example Org", "subscriptionType": "Example Plan", "apiProvider": "firstParty"}),
            Subscription,
            None,
        ),
        (
            json!({"tokenSource": "none", "apiKeySource": "ANTHROPIC_API_KEY", "apiProvider": "firstParty"}),
            ApiKey,
            Some("ANTHROPIC_API_KEY"),
        ),
        (
            json!({"tokenSource": "apiKeyHelper", "apiKeySource": "apiKeyHelper"}),
            ApiKey,
            Some("apiKeyHelper"),
        ),
        (
            json!({"tokenSource": "ANTHROPIC_AUTH_TOKEN"}),
            Token,
            Some("ANTHROPIC_AUTH_TOKEN"),
        ),
        (
            json!({"tokenSource": "CLAUDE_CODE_OAUTH_TOKEN"}),
            Token,
            Some("CLAUDE_CODE_OAUTH_TOKEN"),
        ),
        (json!({"apiProvider": "bedrock"}), CloudProvider, Some("bedrock")),
        (json!({"apiProvider": "vertex"}), CloudProvider, Some("vertex")),
        (json!({"apiProvider": "foundry"}), CloudProvider, Some("foundry")),
        (
            json!({"tokenSource": "claude.ai", "apiKeySource": "ANTHROPIC_API_KEY", "organization": "Example Org"}),
            ApiKeyOverSubscription,
            Some("ANTHROPIC_API_KEY"),
        ),
        (
            json!({"tokenSource": "ANTHROPIC_AUTH_TOKEN", "apiKeySource": "ANTHROPIC_API_KEY"}),
            Token,
            Some("ANTHROPIC_AUTH_TOKEN"),
        ),
        (
            json!({"tokenSource": "CLAUDE_CODE_OAUTH_TOKEN", "apiKeySource": "ANTHROPIC_API_KEY"}),
            ApiKey,
            Some("ANTHROPIC_API_KEY"),
        ),
    ];
    for (index, (account, kind, source)) in cases.into_iter().enumerate() {
        let name = format!("account-{index}");
        let mut scenario = ready(&f.root.path().join(&name));
        scenario["initialize"]["account"] = account.clone();
        let bin = f.claude(&name, scenario);
        let report = f
            .claude_code(&[&bin], vec![])
            .preflight(f.root.path().to_str().unwrap(), &mut []);
        assert_eq!(report.problems, Vec::<String>::new(), "{account}");
        let saved = serde_json::to_string(&report).unwrap();
        let active = report.authentication.unwrap();
        assert_eq!((active.kind, active.source.as_deref()), (kind, source), "{account}");
        assert!(
            !saved.contains("user@example.invalid") && !saved.contains("Example Org"),
            "{saved}"
        );
    }
}

#[test]
fn a_preflight_saved_before_authentication_was_recorded_still_loads() {
    let saved = json!({
        "repository": "/repo", "installation": null, "hooks": [], "mcp_servers": [], "skills": [], "steps": [],
        "problems": [],
    });
    let report: super::ClaudeCodePreflight = serde_json::from_value(saved).unwrap();
    assert!(report.authentication.is_none());
}

/// Agents and command steps share this environment.
#[test]
fn the_agent_environment_sets_path_and_keeps_claude_authentication() {
    let mut command = std::process::Command::new("/bin/sh");
    command
        .args([
            "-c",
            "echo \"$PATH $ANTHROPIC_API_KEY $ANTHROPIC_AUTH_TOKEN $CLAUDE_CODE_OAUTH_TOKEN\"",
        ])
        .env("ANTHROPIC_API_KEY", "key")
        .env("ANTHROPIC_AUTH_TOKEN", "token")
        .env("CLAUDE_CODE_OAUTH_TOKEN", "oauth");
    super::claude_code::agent_environment(&mut command, "/resolved/bin".as_ref());
    let output = command.output().unwrap();
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "/resolved/bin key token oauth\n"
    );
}

fn claude_profile(role: &str, model: Option<&str>, reasoning: Option<&str>) -> super::EffectiveProfile {
    super::EffectiveProfile {
        label: role.into(),
        configured: forge_core::AgentSelection {
            runtime: forge_core::AgentRuntime::ClaudeCode,
            model: model.map(Into::into),
            reasoning: reasoning.map(Into::into),
        },
        model: None,
        reasoning: None,
        supported_reasoning: vec![],
        problems: vec![],
    }
}

#[test]
fn preflight_resolves_claude_code_models_and_effort_in_the_given_checkout() {
    let f = Fixture::new();
    let bin = f.root.path().join("bin");
    let mut scenario = ready(&bin);
    scenario["cwd_file"] = json!(bin.join("cwd.txt"));
    scenario["settings"]["applied"] = json!({"model": "claude-opus-5-5", "effort": "xhigh"});
    scenario["effort_by_model"] = json!({"claude-sonnet-5-5": "medium"});
    let bin = f.claude("bin", scenario);
    let checkout = f.root.path().join("checkout");
    fs::create_dir(&checkout).unwrap();
    let mut profiles = vec![
        claude_profile("implementer", None, None),
        claude_profile("explorer", Some("sonnet"), None),
        claude_profile("merger", Some("claude-opus-4-6"), Some("xhigh")),
        claude_profile("standards_spec_reviewer", Some("not-a-model"), None),
        claude_profile("general_reviewer", Some("claude-haiku-4-5-20251001"), Some("low")),
    ];
    let report = f
        .claude_code(&[&bin], vec![])
        .preflight(checkout.to_str().unwrap(), &mut profiles);
    assert_eq!(report.problems, Vec::<String>::new());
    let cwd = fs::read_to_string(bin.join("cwd.txt")).unwrap();
    assert_eq!(
        Path::new(cwd.trim()).canonicalize().unwrap(),
        checkout.canonicalize().unwrap()
    );

    let [inherited, alias, unsupported, unknown, effortless] = &profiles[..] else {
        unreachable!()
    };
    assert_eq!(
        (inherited.model.as_deref(), inherited.reasoning.as_deref()),
        (Some("claude-opus-5-5"), Some("xhigh"))
    );
    assert_eq!(inherited.supported_reasoning, ["low", "medium", "high", "xhigh", "max"]);
    assert!(
        inherited.problems.is_empty() && alias.problems.is_empty(),
        "{:?} {:?}",
        inherited.problems,
        alias.problems
    );
    assert_eq!(
        (alias.model.as_deref(), alias.reasoning.as_deref()),
        (Some("claude-sonnet-5-5"), Some("medium"))
    );
    assert!(
        unsupported.problems[0].contains("'xhigh' is unsupported by claude-opus-4-6"),
        "{:?}",
        unsupported.problems
    );
    assert!(
        unsupported.problems[0].contains("low, medium, high, max"),
        "{:?}",
        unsupported.problems
    );
    assert!(unknown.problems[0].contains("'not-a-model'"), "{:?}", unknown.problems);
    assert!(
        effortless.problems[0].contains("'low' is unsupported"),
        "{:?}",
        effortless.problems
    );
    assert!(unsupported.model.is_none() && unknown.model.is_none() && effortless.model.is_none());
}

#[test]
fn models_list_what_claude_code_offers_with_their_effort_levels() {
    let f = Fixture::new();
    let bin = f.root.path().join("bin");
    let bin = f.claude("bin", ready(&bin));
    let models = f.claude_code(&[&bin], vec![]).models().unwrap();
    let values: Vec<_> = models.iter().map(|m| m.value.as_str()).collect();
    assert_eq!(values[..5], ["default", "opus", "fable", "sonnet", "haiku"]);
    assert_eq!(models[3].display_name, "Sonnet 5.5");
    let effortless = models.iter().find(|m| m.value == "claude-haiku-4-5-20251001").unwrap();
    assert!(effortless.supported_effort_levels.is_empty());
    let older = models.iter().find(|m| m.value == "claude-sonnet-4-6").unwrap();
    assert_eq!(older.supported_effort_levels, ["low", "medium", "high", "max"]);

    let broken = f.claude("broken", json!({"initialize": {"models": null}}));
    assert!(
        f.claude_code(&[&broken], vec![])
            .models()
            .unwrap_err()
            .contains("control capabilities")
    );
    assert!(
        f.claude_code(&[], vec![])
            .models()
            .unwrap_err()
            .contains("No Claude Code installation")
    );
}

#[test]
fn preflight_without_an_installation_reports_the_discovery_problem() {
    let f = Fixture::new();
    let report = f
        .claude_code(&[], vec![])
        .preflight(f.root.path().to_str().unwrap(), &mut []);
    assert!(report.installation.is_none());
    assert!(
        report.problems[0].contains("No Claude Code installation"),
        "{:?}",
        report.problems
    );
}

#[test]
fn changing_the_selection_waits_for_preparation() {
    let f = Fixture::new();
    let store = forge_core::ForgeStore::initialize(f.root.path().join("store.sqlite")).unwrap();
    let runtime = super::Orchestration::with_native_settings(
        store,
        f.root.path().join("native-runtime.json"),
        std::env::var_os("PATH").unwrap_or_default(),
    );
    let admission = runtime.admit_preparation().unwrap();
    assert!(
        runtime
            .select_claude_code(None)
            .unwrap_err()
            .to_string()
            .contains("preparation")
    );
    drop(admission);
    runtime.select_claude_code(None).unwrap();
    runtime.begin_shutdown();
    assert!(runtime.select_claude_code(None).is_err());
}

/// Opt-in: `cargo test -p forge-desktop installed_claude_code -- --ignored --nocapture`.
/// Runs the operator's real `claude` in a scratch directory: no model turn, no credentials read, no settings changed.
#[test]
#[ignore = "opt-in installed Claude Code smoke check"]
fn installed_claude_code_preflight_smoke() {
    let claude = ClaudeCode::default();
    let installation = match claude.discover() {
        Ok(installation) => installation,
        Err(error) => return eprintln!("skipped: no usable installed Claude Code ({error})"),
    };
    let scratch = tempfile::tempdir().unwrap();
    let report = claude.preflight(scratch.path().to_str().unwrap(), &mut []);
    eprintln!(
        "installed Claude Code {} at {}",
        installation.version, installation.executable
    );
    eprintln!("problems: {:?}", report.problems);
    eprintln!(
        "roles: {:?}",
        report.steps.iter().map(|r| (&r.label, &r.problems)).collect::<Vec<_>>()
    );
    eprintln!(
        "hooks: {}, MCP servers: {}, skills/commands: {}",
        report.hooks.len(),
        report.mcp_servers.len(),
        report.skills.len()
    );
    assert!(report.installation.is_some());
    assert!(
        !report.problems.iter().any(|p| p.contains("control capabilities")),
        "{:?}",
        report.problems
    );
}

#[test]
fn a_fake_claude_fixture_without_node_names_the_missing_executable_and_the_path() {
    let empty = tempfile::tempdir().unwrap();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "orchestration::claude_code_tests::path_installation_wins_without_node_and_install_locations_need_a_choice",
            "--nocapture",
        ])
        .env("PATH", empty.path())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned() + &String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{text}");
    let expected = format!(
        "The fake Claude Code fixtures need the `node` executable, which is missing from PATH: {}",
        empty.path().display()
    );
    assert!(text.contains(&expected), "{text}");
}
