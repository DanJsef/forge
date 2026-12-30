use super::*;
pub(super) fn desktop_path() -> Vec<String> {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .map(|p| p.to_string_lossy().into_owned())
        .collect()
}

impl pi_translation::RuntimePi for FixturePi {
    fn launch(
        &self,
        _: &NativeTuple,
        _: &str,
        _: &str,
        _: &EffectiveProfile,
        _: Option<&str>,
        _: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> std::result::Result<Box<dyn pi_translation::PiRpcSession>, runtime::LaunchFailure> {
        panic!("catalog discovery must never launch an assignment")
    }
}

#[test]
fn execution_choices_are_forge_wide_and_do_not_change_saved_profiles() {
    let dir = tempfile::tempdir().unwrap();
    let store = ForgeStore::initialize(dir.path().join("forge.sqlite3")).unwrap();
    store
        .create_project(forge_core::CreateProject {
            request_key: "project".into(),
            prefix: "NP".into(),
            name: "NP".into(),
        })
        .unwrap();
    let saved = store.project_execution_settings("NP").unwrap();
    let runtime = Orchestration::with_pi(store.clone(), std::sync::Arc::new(FixturePi { failure: "" }));
    let choices = runtime.execution_choices(None).unwrap();
    assert_eq!(
        choices.models,
        vec![NativeModel {
            provider: "native".into(),
            id: "configured-model".into()
        }]
    );
    assert_eq!(choices.supported_reasoning, ["off", "low", "high"]);
    assert_eq!(store.project_execution_settings("NP").unwrap(), saved);
    assert!(runtime.execution_choices(Some("native/missing".into())).is_err());
    runtime.begin_shutdown();
    assert!(runtime.execution_choices(None).is_err());
}

#[test]
fn execution_choices_follow_the_selected_models_thinking_support() {
    let dir = tempfile::tempdir().unwrap();
    let store = ForgeStore::initialize(dir.path().join("forge.sqlite3")).unwrap();
    let runtime = Orchestration::with_pi(store, std::sync::Arc::new(FixturePi { failure: "catalog" }));
    let choices = runtime.execution_choices(Some("native/fast".into())).unwrap();
    assert_eq!(choices.model.unwrap().id, "fast");
    assert_eq!(choices.supported_reasoning, ["off"]);
    assert_eq!(
        runtime.execution_choices(None).unwrap().supported_reasoning,
        ["off", "low", "high"]
    );
}

#[test]
fn execution_choices_keep_physical_models_when_inherited_model_is_virtual() {
    let dir = tempfile::tempdir().unwrap();
    let store = ForgeStore::initialize(dir.path().join("forge.sqlite3")).unwrap();
    let runtime = Orchestration::with_pi(store, std::sync::Arc::new(FixturePi { failure: "virtual" }));
    let inherited = runtime.execution_choices(None).unwrap();
    assert!(inherited.models.iter().any(|model| model.id == "fast"));
    assert!(inherited.supported_reasoning.is_empty());
    assert!(inherited.problems[0].contains("virtual router"));
    let explicit = runtime.execution_choices(Some("native/fast".into())).unwrap();
    assert_eq!(explicit.model.unwrap().id, "fast");
    assert_eq!(explicit.supported_reasoning, ["off"]);
    assert!(explicit.problems.is_empty());
}

#[test]
fn execution_choices_surface_native_and_cleanup_errors() {
    for failure in ["startup", "interaction", "control", "shutdown"] {
        let dir = tempfile::tempdir().unwrap();
        let store = ForgeStore::initialize(dir.path().join("forge.sqlite3")).unwrap();
        let runtime = Orchestration::with_pi(store, std::sync::Arc::new(FixturePi { failure }));
        assert!(
            runtime.execution_choices(None).is_err(),
            "{failure} must remain visible"
        );
    }
}

#[test]
fn idle_requires_explicit_native_activity_and_queue_fields() {
    use serde_json::json;
    let idle = json!({"isStreaming": false, "isCompacting": false, "pendingMessageCount": 0});
    assert!(native::state_is_idle(&idle));
    for (field, busy) in [
        ("isStreaming", json!(true)),
        ("isCompacting", json!(true)),
        ("pendingMessageCount", json!(1)),
    ] {
        let mut state = idle.clone();
        state.as_object_mut().unwrap().remove(field);
        assert!(!native::state_is_idle(&state), "missing {field}");
        state[field] = busy;
        assert!(!native::state_is_idle(&state), "busy {field}");
    }
}

struct Unavailable;
impl native::NativePi for Unavailable {
    fn discover(&self) -> std::result::Result<NativeTuple, String> {
        Err("Pi was not found on the desktop PATH. Install Pi natively and relaunch Forge.".into())
    }
    fn open(
        &self,
        _: &NativeTuple,
        _: &str,
        _: &forge_core::AgentSelection,
    ) -> std::result::Result<Box<dyn native::NativeSession>, String> {
        unreachable!()
    }
}

#[test]
fn native_preflight_keeps_every_step_profile_when_pi_is_missing() {
    let result = native::prepare("/repository", &settings(), &Unavailable);
    assert_eq!(result.profiles.len(), 7);
    assert!(result.profiles.iter().all(|profile| profile.model.is_none()));
    assert!(result.problems[0].contains("desktop PATH"));
    assert_eq!(result.settings_revision, "settings-1");
}

pub(super) struct FixturePi {
    pub(super) failure: &'static str,
}
struct FixtureSession {
    failure: &'static str,
    reasoning: String,
    model: String,
}
impl native::NativePi for FixturePi {
    fn discover(&self) -> std::result::Result<NativeTuple, String> {
        Ok(NativeTuple {
            executable: "/fixture/pi".into(),
            runtime: "/fixture/node".into(),
            pi_version: "fixture".into(),
            runtime_version: "fixture".into(),
            path_entries: desktop_path(),
        })
    }
    fn open(
        &self,
        _: &NativeTuple,
        _: &str,
        _: &forge_core::AgentSelection,
    ) -> std::result::Result<Box<dyn native::NativeSession>, String> {
        if self.failure == "startup" {
            return Err("Native authentication/startup failed; run Pi /login.".into());
        }
        Ok(Box::new(FixtureSession {
            failure: self.failure,
            reasoning: "low".into(),
            model: if self.failure == "virtual" {
                "virtual-model"
            } else {
                "configured-model"
            }
            .into(),
        }))
    }
}
impl native::NativeSession for FixtureSession {
    fn rpc(&mut self, command: serde_json::Value) -> std::result::Result<serde_json::Value, String> {
        use serde_json::json;
        Ok(match command["type"].as_str().unwrap() {
            "get_state" => {
                json!({"model":{"provider":"native","id":self.model}, "thinkingLevel":self.reasoning,"isStreaming":false,"isCompacting":false,"pendingMessageCount":0,"steeringMode":if self.failure == "batching" { "one-at-a-time" } else { "all" }})
            }
            "get_available_models" => {
                if self.failure == "auth" {
                    json!({"models":[]})
                } else if matches!(self.failure, "catalog" | "virtual") {
                    json!({"models":[{"provider":"native","id":"configured-model"},{"provider":"native","id":"fast"},{"provider":"native","id":"virtual-model"}]})
                } else {
                    json!({"models":[{"provider":"native","id":"configured-model"}]})
                }
            }
            "get_available_thinking_levels" => {
                if self.model == "fast" {
                    json!({"levels":["off"]})
                } else {
                    json!({"levels":["off","low","high"]})
                }
            }
            "set_model" => {
                self.model = command["modelId"].as_str().unwrap().into();
                json!({"provider":"native", "id":self.model})
            }
            "set_thinking_level" => {
                if self.failure != "clamp" {
                    self.reasoning = command["level"].as_str().unwrap().into();
                }
                json!(null)
            }
            "set_steering_mode" => json!(null),
            "clear_queue" | "abort" => {
                if self.failure == "control" {
                    return Err("Native required control unavailable".into());
                }
                json!(null)
            }
            other => panic!("unexpected RPC {other}"),
        })
    }
    fn inspect(&mut self) -> std::result::Result<native::Inspection, String> {
        if self.failure == "interaction" {
            return Err("Native extension requested unsupported interactive UI".into());
        }
        Ok(native::Inspection {
            trusted: self.failure != "trust",
            problems: if self.model == "virtual-model" {
                vec!["The selected model is a virtual router, not a fixed physical model.".into()]
            } else if self.failure == "resource" {
                vec!["Native configured package is missing; install it explicitly in Pi".into()]
            } else if self.failure == "tools" {
                vec!["Reviewer read tool was replaced by a native extension".into()]
            } else {
                vec![]
            },
        })
    }
    fn close(&mut self) -> std::result::Result<(), String> {
        if self.failure == "shutdown" {
            Err("Pi shutdown timed out".into())
        } else {
            Ok(())
        }
    }
}
fn settings() -> forge_core::ProjectExecutionSettings {
    settings_with(|_| {})
}

/// Settings holding the default workflow as `edit` changes it.
fn settings_with(edit: impl FnOnce(&mut forge_core::Workflow)) -> forge_core::ProjectExecutionSettings {
    let mut workflow = forge_core::Workflow::default();
    edit(&mut workflow);
    forge_core::ProjectExecutionSettings {
        revision: "settings-1".into(),
        workflow,
    }
}

/// Every step's and the Merger's selections, in preflight order.
fn every_selection(
    workflow: &mut forge_core::Workflow,
    set: impl Fn(&mut forge_core::AgentRuntime, &mut Option<String>, &mut Option<String>),
) {
    for step in workflow
        .preparation
        .iter_mut()
        .chain(&mut workflow.ticket)
        .chain(&mut workflow.combined)
    {
        set(&mut step.runtime, &mut step.model, &mut step.reasoning);
    }
    let merger = &mut workflow.merger;
    set(&mut merger.runtime, &mut merger.model, &mut merger.reasoning);
}

#[test]
fn native_preflight_rejects_unconfirmed_all_pending_steering_mode() {
    let result = native::prepare("/repository", &settings(), &FixturePi { failure: "batching" });
    assert!(
        result
            .profiles
            .iter()
            .all(|p| p.problems.iter().any(|p| p.contains("steering")))
    );
}

#[test]
fn native_preflight_resolves_native_inheritance_and_exact_explicit_choices_for_every_step() {
    let settings = settings_with(|w| {
        w.ticket[0].model = Some("native/configured-model".into());
        w.ticket[0].reasoning = Some("high".into());
    });
    let result = native::prepare("/repository", &settings, &FixturePi { failure: "" });
    assert_eq!(
        result.profiles.iter().map(|p| p.label.as_str()).collect::<Vec<_>>(),
        [
            "Ticket · Implement",
            "Combined · Verify",
            "Combined · Review",
            "Combined · Ponytail",
            "Combined · Fix",
            "Combined · Repair",
            "Integration · Merger"
        ]
    );
    assert!(result.problems.is_empty());
    assert!(result.profiles.iter().all(|p| p.problems.is_empty()));
    assert_eq!(result.profiles[0].reasoning.as_deref(), Some("high"));
    assert_eq!(result.profiles[1].reasoning.as_deref(), Some("low"));
    assert_eq!(result.profiles[6].model.as_deref(), Some("native/configured-model"));
    assert!(result.worktree_recheck.contains("every actual managed worktree"));
}

#[test]
fn native_preflight_rejects_unavailable_explicit_model_and_unsupported_or_clamped_reasoning() {
    let settings = settings_with(|w| {
        w.ticket[0].model = Some("native/not-installed".into());
        w.merger.reasoning = Some("max".into());
        w.combined[0].reasoning = Some("high".into());
    });
    let result = native::prepare("/repository", &settings, &FixturePi { failure: "clamp" });
    assert!(result.profiles[0].problems[0].contains("not selected exactly"));
    assert!(result.profiles[6].problems[0].contains("unsupported"));
    assert!(result.profiles[1].problems[0].contains("clamped"));
    assert!(result.profiles[0].model.is_none());
}

#[test]
fn native_preflight_exposes_auth_trust_resource_interaction_control_and_shutdown_failures() {
    for failure in [
        "startup",
        "auth",
        "trust",
        "resource",
        "interaction",
        "tools",
        "control",
        "shutdown",
    ] {
        let result = native::prepare("/repository", &settings(), &FixturePi { failure });
        assert!(
            result.profiles.iter().any(|profile| !profile.problems.is_empty()),
            "{failure} must not pass"
        );
    }
}

/// A project "NP" with a parent and one child ticket, and a committed Git checkout at `<dir>/repo`.
fn checkout_scope(dir: &std::path::Path) -> (ForgeStore, std::path::PathBuf, PrepareScope, String, String) {
    use forge_core::{CreateProject, CreateTicket, Stage};
    let repo = dir.join("repo");
    std::fs::create_dir(&repo).unwrap();
    let git = |args: &[&str]| {
        assert!(
            super::test_git::fixture_git(&repo)
                .args(args)
                .output()
                .unwrap()
                .status
                .success()
        )
    };
    git(&["init", "-q"]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "--allow-empty",
        "-qm",
        "baseline",
    ]);
    let store = ForgeStore::initialize(dir.join("forge.sqlite3")).unwrap();
    store
        .create_project(CreateProject {
            request_key: "project".into(),
            name: "Native".into(),
            prefix: "NP".into(),
        })
        .unwrap();
    let create = |title: &str, parent_ref| {
        store
            .create_ticket(CreateTicket {
                request_key: title.into(),
                project_prefix: "NP".into(),
                title: title.into(),
                stage: Some(Stage::Todo),
                description: None,
                parent_ref,
                label_ids: None,
            })
            .unwrap()
            .ticket
            .reference
    };
    let parent = create("parent", None);
    let child = create("child", Some(parent.clone()));
    let request = PrepareScope {
        parent_ref: parent.clone(),
        git: Some(GitSelection {
            repository: repo.to_str().unwrap().into(),
            starting_ref: "HEAD".into(),
            feature_branch: "feature/native".into(),
        }),
    };
    (store, repo, request, parent, child)
}

#[test]
fn desktop_runtime_preflight_uses_real_scope_git_and_saved_profiles_without_ticket_mutations() {
    use forge_core::Stage;
    let dir = tempfile::tempdir().unwrap();
    let (store, _, request, parent, child) = checkout_scope(dir.path());
    let runtime = Orchestration::new(store.clone());
    let scope = runtime.prepare_scope(request).unwrap();
    let result = runtime
        .native_for_scope(
            &scope,
            &store.default_workflow("NP").unwrap().id,
            &FixturePi { failure: "" },
            None,
            None,
        )
        .unwrap();
    assert_eq!(
        result.settings_revision,
        store.project_execution_settings("NP").unwrap().revision
    );
    assert_eq!(result.profiles.len(), 7);
    assert!(
        result.profiles.iter().all(|p| p.problems.is_empty()),
        "no step requires a skill"
    );
    assert_eq!(store.get_ticket(&parent).unwrap().ticket.stage, Stage::Todo);
    assert_eq!(store.get_ticket(&child).unwrap().ticket.stage, Stage::Todo);
    let failed = runtime
        .native_for_scope(
            &scope,
            &store.default_workflow("NP").unwrap().id,
            &Unavailable,
            None,
            None,
        )
        .unwrap();
    assert!(failed.problems[0].contains("desktop PATH"));
}

#[test]
#[expect(clippy::too_many_lines)]
fn mixed_runtime_preparation_checks_claude_code_in_the_checkout() {
    use super::claude_code_tests::{Fixture, ready};
    use forge_core::AgentRuntime::ClaudeCode;
    let claude = Fixture::new();
    let bin = claude.root.path().join("bin");
    let mut scenario = ready(&bin);
    scenario["cwd_file"] = serde_json::json!(bin.join("cwd.txt"));
    scenario["settings"]["applied"] = serde_json::json!({"model": "claude-opus-5-5", "effort": "xhigh"});
    scenario["initialize"]["commands"] = serde_json::json!([{"name": "code-review"}]);
    let bin = claude.claude("bin", scenario);
    let (store, repo, request, _, _) = checkout_scope(claude.root.path());
    let runtime = Orchestration {
        claude_code: std::sync::Arc::new(claude.claude_code(&[&bin], vec![])),
        ..Orchestration::with_pi(store.clone(), std::sync::Arc::new(FixturePi { failure: "" }))
    };
    let scope = runtime.prepare_scope(request).unwrap();
    let pi_only = runtime
        .native_for_scope(
            &scope,
            &store.default_workflow("NP").unwrap().id,
            &FixturePi { failure: "" },
            None,
            None,
        )
        .unwrap();
    assert!(
        pi_only.claude_code.is_none() && !pi_only.problems.iter().any(|p| p.contains("Claude Code")),
        "{:?}",
        pi_only.problems
    );
    assert!(
        !bin.join("cwd.txt").exists(),
        "a Pi-only group never starts Claude Code"
    );

    let saved = store.project_execution_settings("NP").unwrap();
    let mut workflow = saved.workflow.clone();
    workflow.ticket[0].runtime = ClaudeCode;
    workflow.combined[2].runtime = ClaudeCode;
    workflow.combined[2].model = Some("sonnet".into());
    store
        .update_project_execution_settings(forge_core::UpdateProjectExecutionSettings {
            project_prefix: "NP".into(),
            workflow_id: store.default_workflow("NP").unwrap().id,
            request_key: "mixed".into(),
            expected_revision: saved.revision,
            workflow,
        })
        .unwrap();
    let mixed = runtime
        .native_for_scope(
            &scope,
            &store.default_workflow("NP").unwrap().id,
            &FixturePi { failure: "" },
            None,
            None,
        )
        .unwrap();
    let cwd = std::fs::read_to_string(bin.join("cwd.txt")).unwrap();
    assert_eq!(
        std::path::Path::new(cwd.trim()).canonicalize().unwrap(),
        repo.canonicalize().unwrap()
    );
    assert_eq!(
        mixed
            .claude_code
            .as_ref()
            .unwrap()
            .installation
            .as_ref()
            .unwrap()
            .version,
        "2.1.335"
    );
    assert!(mixed.tuple.is_some());
    let model = |role: &str| mixed.profiles.iter().find(|p| p.label == role).unwrap();
    assert_eq!(model("Ticket · Implement").model.as_deref(), Some("claude-opus-5-5"));
    assert_eq!(model("Combined · Ponytail").model.as_deref(), Some("claude-sonnet-5-5"));
    assert_eq!(
        model("Integration · Merger").model.as_deref(),
        Some("native/configured-model")
    );
    // Free-text targets name skills; preflight never checks for them.
    assert!(
        mixed.profiles.iter().all(|p| p.problems.is_empty()),
        "{:?}",
        mixed.profiles
    );
    assert!(
        !mixed.problems.iter().any(|p| p.contains("Claude Code")),
        "Claude Code roles launch; only their own problems block: {:?}",
        mixed.problems
    );

    // Start reuses the prepared installations; a replaced Claude Code is never silently adopted.
    assert_eq!(runtime.check_frozen_runtimes(&mixed), Ok(()));
    let mut updated = ready(&claude.root.path().join("bin"));
    updated["version"] = serde_json::json!("2.1.400");
    claude.claude("bin", updated);
    assert!(
        runtime
            .check_frozen_runtimes(&mixed)
            .unwrap_err()
            .contains("Claude Code installation changed")
    );
    assert_eq!(runtime.check_frozen_runtimes(&pi_only), Ok(()));
}

#[test]
fn every_step_resolves_explicit_selections_without_changing_saved_inheritance() {
    let settings = settings_with(|w| {
        every_selection(w, |_, model, reasoning| {
            *model = Some("native/configured-model".into());
            *reasoning = Some("high".into());
        })
    });
    let result = native::prepare("/repository", &settings, &FixturePi { failure: "" });
    assert!(result.profiles.iter().all(|p| p.problems.is_empty()
        && p.reasoning.as_deref() == Some("high")
        && p.model.as_deref() == Some("native/configured-model")));
    let inherited = native::prepare("/repository", &self::settings(), &FixturePi { failure: "" });
    assert!(inherited.profiles.iter().all(|p| p.configured.model.is_none()
        && p.configured.reasoning.is_none()
        && p.reasoning.as_deref() == Some("low")));
    let clamped = native::prepare("/repository", &settings, &FixturePi { failure: "clamp" });
    assert!(
        clamped
            .profiles
            .iter()
            .all(|p| p.problems.iter().any(|e| e.contains("clamped")))
    );
}

#[test]
fn pi_is_discovered_and_resolved_only_for_steps_that_use_it() {
    use forge_core::AgentRuntime::{ClaudeCode, Pi};
    let mut settings = settings_with(|w| every_selection(w, |runtime, _, _| *runtime = ClaudeCode));
    let without_pi = native::prepare("/repository", &settings, &Unavailable);
    assert_eq!(without_pi.problems, Vec::<String>::new());
    assert!(without_pi.tuple.is_none());
    assert!(
        without_pi
            .profiles
            .iter()
            .all(|p| p.problems.is_empty() && p.model.is_none())
    );

    settings.workflow.merger.runtime = Pi;
    let mixed = native::prepare("/repository", &settings, &FixturePi { failure: "" });
    let resolved: Vec<_> = mixed
        .profiles
        .iter()
        .filter(|p| p.model.is_some())
        .map(|p| p.label.as_str())
        .collect();
    assert_eq!(resolved, ["Integration · Merger"]);
    assert!(mixed.profiles.iter().all(|p| p.problems.is_empty()));
    assert!(native::prepare("/repository", &settings, &Unavailable).problems[0].contains("desktop PATH"));
}
