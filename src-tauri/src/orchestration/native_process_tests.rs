use super::{
    NativeTuple,
    native::{self, NativePi},
    native_process::InstalledPi,
};
use forge_core::ProjectExecutionSettings;
use std::{collections::BTreeMap, fs, path::Path};

fn snapshot(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn visit(root: &Path, dir: &Path, files: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files.insert(
                    format!("{}/", path.strip_prefix(root).unwrap().to_string_lossy()),
                    Vec::new(),
                );
                visit(root, &path, files);
            } else {
                files.insert(
                    path.strip_prefix(root).unwrap().to_string_lossy().into(),
                    fs::read(path).unwrap(),
                );
            }
        }
    }
    let mut files = BTreeMap::new();
    visit(root, root, &mut files);
    files
}

struct GuardFixture(NativeTuple, InstalledPi);
impl NativePi for GuardFixture {
    fn pending_cleanup(&self) -> bool {
        self.1.pending_cleanup()
    }
    fn discover(&self) -> Result<NativeTuple, String> {
        Ok(self.0.clone())
    }
    fn open(
        &self,
        tuple: &NativeTuple,
        cwd: &str,
        profile: &forge_core::AgentSelection,
    ) -> Result<Box<dyn native::NativeSession>, String> {
        self.1.open(tuple, cwd, profile)
    }
}

#[test]
fn native_preflight_blocks_concrete_migrations_before_cli_launch_and_preserves_every_fixture() {
    for trigger in [
        "uninitialized_auth",
        "oauth",
        "apiKeys",
        "sessions",
        "binaries",
        "user_commands",
        "project_commands",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let package = root.join("package");
        let agent = root.join("agent");
        let repo = root.join("repo");
        fs::create_dir_all(package.join("dist")).unwrap();
        fs::create_dir(&agent).unwrap();
        fs::create_dir(&repo).unwrap();
        fs::write(package.join("package.json"), r#"{"name":"@earendil-works/pi-coding-agent","version":"1.4.0","type":"module","engines":{"node":">=22.19.0"}}"#).unwrap();
        fs::write(
            package.join("dist/config.js"),
            format!(
                "export const CONFIG_DIR_NAME='.pi'; export const getAgentDir=()=>{};",
                serde_json::to_string(agent.to_str().unwrap()).unwrap()
            ),
        )
        .unwrap();
        let marker = root.join("cli-was-launched");
        let cli = package.join("dist/cli.js");
        fs::write(
            &cli,
            format!(
                "import fs from 'node:fs'; fs.writeFileSync({}, 'unsafe');",
                serde_json::to_string(marker.to_str().unwrap()).unwrap()
            ),
        )
        .unwrap();
        fs::write(agent.join("auth.json"), "{}").unwrap();
        if matches!(trigger, "uninitialized_auth" | "oauth" | "apiKeys") {
            fs::remove_file(agent.join("auth.json")).unwrap();
        }
        match trigger {
            "uninitialized_auth" => (),
            "oauth" => fs::write(agent.join("oauth.json"), "{}").unwrap(),
            "apiKeys" => fs::write(agent.join("settings.json"), r#"{"apiKeys":{}}"#).unwrap(),
            "sessions" => fs::write(agent.join("legacy.jsonl"), r#"{"type":"session","cwd":"/fixture"}"#).unwrap(),
            "binaries" => {
                fs::create_dir(agent.join("tools")).unwrap();
                fs::write(agent.join("tools/fd"), "fixture-binary").unwrap();
            }
            "user_commands" => fs::create_dir(agent.join("commands")).unwrap(),
            "project_commands" => fs::create_dir_all(repo.join(".pi/commands")).unwrap(),
            _ => unreachable!(),
        }
        let before = snapshot(root);
        let settings = ProjectExecutionSettings {
            revision: "r1".into(),
            workflow: Default::default(),
        };
        let adapter = GuardFixture(
            NativeTuple {
                executable: cli.to_str().unwrap().into(),
                runtime: "node".into(),
                pi_version: "1.4.0".into(),
                runtime_version: "fixture".into(),
                path_entries: super::native_tests::desktop_path(),
            },
            InstalledPi::default(),
        );
        let result = native::prepare(repo.to_str().unwrap(), &settings, &adapter);
        assert!(!adapter.pending_cleanup());
        assert!(
            result.profiles.iter().all(|p| p
                .problems
                .iter()
                .any(|problem| problem.contains("did not launch the Pi CLI"))),
            "{trigger}: {result:?}"
        );
        let reason = match trigger {
            "uninitialized_auth" => "uninitialized",
            "oauth" => "oauth.json",
            "apiKeys" => "apiKeys",
            "sessions" => "Legacy session migration",
            "binaries" => "binaries",
            _ => "commands directory",
        };
        assert!(result.profiles[0].problems[0].contains(reason), "{trigger}: {result:?}");
        assert!(!marker.exists(), "{trigger} launched the CLI before gating");
        assert_eq!(snapshot(root), before, "{trigger} mutated native fixture files");
        assert!(match trigger {
            "user_commands" => agent.join("commands").is_dir(),
            "project_commands" => repo.join(".pi/commands").is_dir(),
            _ => true,
        });
    }
}

#[test]
fn native_preflight_matches_session_migration_preconditions_without_mutating_native_files() {
    // Literal destinations follow installed Pi 1.4.0 migrations.js, not a test-side encoder.
    for (content, destination, blocked) in [
        (r#"{"type":"log","cwd":"/fixture"}"#, None, false),
        ("", None, false),
        (" \n{\"type\":\"session\",\"cwd\":\"/fixture\"}", None, false),
        ("malformed", None, false),
        ("\u{FEFF}{\"type\":\"session\",\"cwd\":\"/fixture\"}", None, false),
        (
            "{\"type\":\"session\",\"cwd\":\"/fixture\"}\r\nmalformed body",
            None,
            true,
        ),
        ("null", None, false),
        (r#"{"type":"session"}"#, None, false),
        (r#"{"type":"session","cwd":""}"#, None, false),
        (r#"{"type":"session","cwd":null}"#, None, false),
        (r#"{"type":"session","cwd":0}"#, None, false),
        (r#"{"type":"session","cwd":42}"#, None, false),
        (r#"{"type":"session","cwd":true}"#, None, false),
        (r#"{"type":"session","cwd":{}}"#, None, false),
        (r#"{"type":"session","cwd":[]}"#, None, false),
        (r#"{"type":"session","cwd":"/fixture"}"#, None, true),
        (r#"{"type":"session","cwd":"/fixture"}"#, Some("--fixture--"), true),
        (r#"{"type":"session","cwd":"/fixture"}"#, Some("--fixture--"), false),
        (
            r#"{"type":"session","cwd":"C:\\fixture\\nested:repo"}"#,
            Some("--C--fixture-nested-repo--"),
            false,
        ),
        (
            r#"{"type":"session","cwd":"//fixture/nested:repo"}"#,
            Some("---fixture-nested-repo--"),
            false,
        ),
        (r#"{"type":"session","cwd":"/fixture"}"#, Some("--wrong--"), true),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let package = dir.path().join("package");
        let agent = dir.path().join("agent");
        fs::create_dir_all(package.join("dist")).unwrap();
        fs::create_dir(&agent).unwrap();
        fs::write(agent.join("auth.json"), "{}").unwrap();
        fs::write(agent.join("legacy.jsonl"), content).unwrap();
        // Native readFileSync fails on a directory and skips it before effects.
        fs::create_dir(agent.join("directory.jsonl")).unwrap();
        if let Some(destination) = destination {
            let destination = agent.join("sessions").join(destination);
            fs::create_dir_all(&destination).unwrap();
            if !blocked {
                fs::write(destination.join("legacy.jsonl"), "existing destination").unwrap();
            }
        }
        fs::write(package.join("package.json"), r#"{"name":"@earendil-works/pi-coding-agent","version":"1.4.0","type":"module","engines":{"node":">=22.19.0"}}"#).unwrap();
        fs::write(
            package.join("dist/config.js"),
            format!(
                "export const CONFIG_DIR_NAME='.pi'; export const getAgentDir=()=>{};",
                serde_json::to_string(agent.to_str().unwrap()).unwrap()
            ),
        )
        .unwrap();
        let cli = package.join("dist/cli.js");
        fs::write(&cli, "").unwrap();
        let tuple = NativeTuple {
            executable: cli.to_str().unwrap().into(),
            runtime: "node".into(),
            pi_version: "1.4.0".into(),
            runtime_version: "fixture".into(),
            path_entries: super::native_tests::desktop_path(),
        };
        let before = snapshot(dir.path());
        let installed = InstalledPi::default();
        let session = installed.open(
            &tuple,
            dir.path().to_str().unwrap(),
            &forge_core::AgentSelection::default(),
        );
        assert_eq!(
            session.is_err(),
            blocked,
            "content={content:?}, destination={destination:?}"
        );
        if let Err(error) = &session {
            assert!(error.contains("Legacy session migration"), "{error}");
            assert!(!error.contains("/fixture"), "{error}");
        }
        drop(session);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while installed.pending_cleanup() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(snapshot(dir.path()), before);
    }
}

// Use disposable HOME too: native skill discovery also reads ~/.agents/skills.
#[test]
#[ignore = "installed Pi qualification requires disposable HOME, FG55_NATIVE_FIXTURE and PI_CODING_AGENT_DIR"]
#[expect(clippy::too_many_lines)]
fn installed_native_preflight_qualification() {
    let agent = std::env::var("FG55_NATIVE_FIXTURE").expect("explicit disposable directory required");
    assert_eq!(std::env::var("PI_CODING_AGENT_DIR").unwrap(), agent);
    let agent = Path::new(&agent);
    assert!(agent.is_dir());
    let repo = tempfile::tempdir().unwrap();
    fs::create_dir_all(agent.join("skills/tdd")).unwrap();
    fs::create_dir_all(agent.join("skills/code-review")).unwrap();
    fs::create_dir_all(agent.join("skills/ponytail-review")).unwrap();
    for name in ["tdd", "code-review", "ponytail-review"] {
        fs::write(
            agent.join(format!("skills/{name}/SKILL.md")),
            format!(
                "---\nname: {name}\ndescription: Disposable native discovery fixture\n---\nDo not run inference.\n"
            ),
        )
        .unwrap();
    }
    let settings_path = agent.join("settings.json");
    let native_settings = r#"{"defaultProvider":"forge-fixture","defaultModel":"inherited","defaultThinkingLevel":"low","modelThinkingLevels":{"forge-fixture/explicit":"high"}}"#;
    fs::write(agent.join("auth.json"), "{}").unwrap();
    fs::write(&settings_path, native_settings).unwrap();
    fs::write(agent.join("models.json"), r#"{"providers":{"forge-fixture":{"baseUrl":"http://127.0.0.1:9/v1","api":"openai-completions","apiKey":"nonsecret-fixture-placeholder","models":[{"id":"inherited","reasoning":true},{"id":"explicit","reasoning":true}]}}}"#).unwrap();
    // Verify keeps its own inherited selections.
    let mut settings = ProjectExecutionSettings {
        revision: "qualification".into(),
        workflow: forge_core::Workflow::default(),
    };
    settings.workflow.ticket[0].model = Some("forge-fixture/explicit".into());
    let installed = InstalledPi::default();
    let run =
        |settings: &ProjectExecutionSettings| native::prepare(repo.path().to_str().unwrap(), settings, &installed);
    let protected_paths = [
        settings_path.clone(),
        agent.join("models.json"),
        agent.join("auth.json"),
    ];
    let protected_before: Vec<_> = protected_paths.iter().map(|path| fs::read(path).unwrap()).collect();
    let success = run(&settings);
    assert_eq!(
        protected_paths
            .iter()
            .map(|path| fs::read(path).unwrap())
            .collect::<Vec<_>>(),
        protected_before,
        "successful native discovery changed configuration/credentials"
    );
    println!("Installed tuple: {:?}", success.tuple);
    assert!(success.problems.is_empty(), "{success:?}");
    assert!(
        success.profiles.iter().all(|profile| profile.problems.is_empty()),
        "{success:?}"
    );
    assert_eq!(success.profiles[0].model.as_deref(), Some("forge-fixture/explicit"));
    assert_eq!(success.profiles[0].reasoning.as_deref(), Some("high"));
    assert_eq!(success.profiles[1].model.as_deref(), Some("forge-fixture/inherited"));
    assert_eq!(success.profiles[1].reasoning.as_deref(), Some("low"));

    fs::create_dir(agent.join("extensions")).unwrap();
    fs::write(
        agent.join("extensions/p.ts"),
        "export default function(pi) { pi.registerCommand('forge-pattern-fixture', {handler:async()=>{}}); }",
    )
    .unwrap();
    let mut patterned: serde_json::Value = serde_json::from_str(native_settings).unwrap();
    patterned["extensions"] = serde_json::json!(["*.ts", "?.ts", "+builtin:mcp"]);
    fs::write(&settings_path, patterned.to_string()).unwrap();
    let patterned_result = run(&settings);
    assert!(
        patterned_result
            .profiles
            .iter()
            .all(|profile| profile.problems.is_empty()),
        "{patterned_result:?}"
    );
    let tuple = installed.discover().unwrap();
    let mut session = installed
        .open(
            &tuple,
            repo.path().to_str().unwrap(),
            &forge_core::AgentSelection::default(),
        )
        .unwrap();
    assert!(session.inspect().unwrap().problems.is_empty());
    let commands = session.rpc(serde_json::json!({"type":"get_commands"})).unwrap();
    let commands = commands["commands"].as_array().unwrap();
    assert!(
        commands
            .iter()
            .any(|command| command["name"] == "forge-pattern-fixture"),
        "native wildcard extension was not loaded"
    );
    assert!(
        commands
            .iter()
            .any(|command| command["name"] == "mcp" && command["sourceInfo"]["path"] == "builtin:mcp"),
        "native force-included builtin was not loaded"
    );
    session.close().unwrap();
    patterned["extensions"] = serde_json::json!(["*.ts", "+builtin:mcp", "missing.ts", "+also-missing.ts"]);
    fs::write(&settings_path, patterned.to_string()).unwrap();
    let missing_literals = run(&settings);
    assert!(
        missing_literals.profiles.iter().all(|profile| profile
            .problems
            .iter()
            .filter(|problem| problem.contains("resource entry") && problem.contains("missing"))
            .count()
            == 2),
        "{missing_literals:?}"
    );
    fs::write(&settings_path, native_settings).unwrap();
    fs::remove_file(agent.join("extensions/p.ts")).unwrap();

    fs::create_dir(repo.path().join(".pi")).unwrap();
    fs::write(repo.path().join(".pi/settings.json"), "{}").unwrap();
    let denied = run(&settings);
    assert!(
        denied
            .profiles
            .iter()
            .all(|p| p.problems.iter().any(|problem| problem.contains("did not trust"))),
        "{denied:?}"
    );
    let hook = agent.join("extensions/trust.js");
    fs::write(
        &hook,
        "export default function(pi) { pi.on('project_trust', () => ({trusted:'yes',remember:false})); }",
    )
    .unwrap();
    let trusted = run(&settings);
    assert!(
        trusted.profiles.iter().all(|profile| profile.problems.is_empty()),
        "{trusted:?}"
    );
    assert!(!agent.join("trust.json").exists());
    fs::write(
        &hook,
        "export default function(pi) { pi.on('project_trust', () => ({trusted:'yes',remember:true})); }",
    )
    .unwrap();
    let before = snapshot(agent);
    let remembering = run(&settings);
    assert!(
        remembering.profiles.iter().all(|p| !p.problems.is_empty()),
        "{remembering:?}"
    );
    assert_eq!(snapshot(agent), before);
    assert!(!agent.join("trust.json").exists());
    fs::remove_file(hook).unwrap();
    fs::remove_dir_all(repo.path().join(".pi")).unwrap();

    fs::write(&settings_path, r#"{"defaultProvider":"forge-fixture","defaultModel":"inherited","packages":["npm:@forge-fixture/definitely-missing@0.0.0"]}"#).unwrap();
    let missing = run(&settings);
    assert!(
        missing.profiles.iter().all(|p| p
            .problems
            .iter()
            .any(|problem| problem.contains("package") && problem.contains("missing"))),
        "{missing:?}"
    );
    assert!(!agent.join("npm").exists());
    fs::write(&settings_path, native_settings).unwrap();
    fs::write(agent.join("extensions/interaction.js"), "export default function(pi) { pi.on('session_start', async (_, ctx) => { await ctx.ui.confirm('Fixture', 'No automatic confirmation'); }); }").unwrap();
    let interaction = run(&settings);
    assert!(
        interaction
            .profiles
            .iter()
            .all(|p| p.problems.iter().any(|problem| problem.contains("interaction/UI"))),
        "{interaction:?}"
    );
    fs::remove_file(agent.join("extensions/interaction.js")).unwrap();
    fs::write(agent.join("extensions/custom.js"), "export default function(pi) { pi.on('session_start', async (_, ctx) => { await ctx.ui.custom(() => undefined); }); }").unwrap();
    let custom = run(&settings);
    assert!(custom.profiles.iter().all(|p| !p.problems.is_empty()), "{custom:?}");
    fs::remove_file(agent.join("extensions/custom.js")).unwrap();
    let mut invalid = settings.clone();
    invalid.workflow.ticket[0].model = Some("forge-fixture/not-installed".into());
    invalid.workflow.merger.reasoning = Some("max".into());
    let unavailable = run(&invalid);
    assert!(!unavailable.profiles[0].problems.is_empty(), "{unavailable:?}");
    assert!(
        unavailable.profiles[4]
            .problems
            .iter()
            .any(|problem| problem.contains("unsupported")),
        "{unavailable:?}"
    );
    fs::write(agent.join("keybindings.json"), r#"{"cursorUp":"up"}"#).unwrap();
    let before = snapshot(agent);
    let migration = run(&settings);
    assert!(
        migration.profiles.iter().all(|p| p
            .problems
            .iter()
            .any(|problem| problem.contains("keybinding") && problem.contains("did not launch"))),
        "{migration:?}"
    );
    assert_eq!(snapshot(agent), before);
    println!(
        "Qualified native discovery, per-model reasoning, exact explicit selection, wildcard/+builtin resources and true missing literals, trust denied/nonremembering/remembering, offline missing package, interactive/custom UI and read-only keybinding migration gate. No inference or packaged-app qualification."
    );
}

#[cfg(unix)]
#[test]
fn native_preflight_discovery_skips_nonexecutable_path_candidates() {
    use std::os::unix::fs::PermissionsExt;
    if let Some(valid) = std::env::var_os("FG55_PATH_FIXTURE") {
        let installed = InstalledPi::default();
        let tuple = installed.discover().unwrap();
        assert_eq!(
            Path::new(&tuple.executable),
            fs::canonicalize(Path::new(&valid).join("pi")).unwrap()
        );
        assert_eq!(
            Path::new(&tuple.runtime),
            fs::canonicalize(Path::new(&valid).join("node")).unwrap()
        );
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let invalid = dir.path().join("invalid");
    let valid = dir.path().join("valid");
    fs::create_dir(&invalid).unwrap();
    fs::create_dir(&valid).unwrap();
    for name in ["pi", "node"] {
        fs::write(invalid.join(name), "not executable").unwrap();
        fs::set_permissions(invalid.join(name), fs::Permissions::from_mode(0o644)).unwrap();
        fs::write(
            valid.join(name),
            "#!/bin/sh\nif [ \"$1\" = --version ]; then echo v22.22.0; else echo '{\"problems\":[],\"pi_version\":\"1.4.0\"}'; fi\n",
        )
        .unwrap();
        fs::set_permissions(valid.join(name), fs::Permissions::from_mode(0o755)).unwrap();
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "orchestration::native_process_tests::native_preflight_discovery_skips_nonexecutable_path_candidates",
            "--nocapture",
        ])
        .env("PATH", std::env::join_paths([invalid, valid.clone()]).unwrap())
        .env("FG55_PATH_FIXTURE", valid)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(unix)]
#[test]
fn native_inspection_keeps_one_extension_identity_through_symlinked_temp_directory() {
    let root = tempfile::tempdir().unwrap();
    let actual = root.path().join("actual");
    let alias = root.path().join("alias");
    fs::create_dir(&actual).unwrap();
    std::os::unix::fs::symlink(&actual, &alias).unwrap();
    // Isolate TMPDIR from parallel tests; macOS also aliases /var to /private/var.
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "orchestration::native_process_tests::native_process_adapter_rejects_malformed_jsonl_and_cleans_up_its_child_and_extension", "--nocapture"])
        .env("TMPDIR", &alias)
        .output().unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(unix)]
#[test]
fn native_process_adapter_rejects_malformed_jsonl_and_cleans_up_its_child_and_extension() {
    let dir = tempfile::tempdir().unwrap();
    let package = dir.path().join("package");
    let agent = dir.path().join("agent");
    fs::create_dir_all(package.join("dist")).unwrap();
    fs::create_dir(&agent).unwrap();
    fs::write(agent.join("auth.json"), "{}").unwrap();
    fs::write(package.join("package.json"), r#"{"name":"@earendil-works/pi-coding-agent","version":"1.4.0","type":"module","engines":{"node":">=22.19.0"}}"#).unwrap();
    fs::write(
        package.join("dist/config.js"),
        format!(
            "export const CONFIG_DIR_NAME='.pi'; export const getAgentDir=()=>{};",
            serde_json::to_string(agent.to_str().unwrap()).unwrap()
        ),
    )
    .unwrap();
    let marker = dir.path().join("child.json");
    let cli = package.join("dist/cli.js");
    fs::write(&cli, format!("import fs from 'node:fs'; fs.writeFileSync({}, JSON.stringify({{pid:process.pid,extension:process.argv[process.argv.indexOf('--extension')+1]}})); process.stdout.write('not-json\\n'); setInterval(()=>{{}}, 1000);", serde_json::to_string(marker.to_str().unwrap()).unwrap())).unwrap();
    let tuple = NativeTuple {
        executable: cli.to_str().unwrap().into(),
        runtime: "node".into(),
        pi_version: "1.4.0".into(),
        runtime_version: "fixture".into(),
        path_entries: super::native_tests::desktop_path(),
    };
    let start = std::time::Instant::now();
    let installed = InstalledPi::default();
    let mut session = installed
        .open(
            &tuple,
            dir.path().to_str().unwrap(),
            &forge_core::AgentSelection::default(),
        )
        .unwrap();
    let error = session.inspect().unwrap_err();
    assert!(error.contains("malformed JSONL"), "{error}");
    let child: serde_json::Value = serde_json::from_slice(&fs::read(marker).unwrap()).unwrap();
    let extension = Path::new(child["extension"].as_str().unwrap());
    assert!(extension.is_file());
    let canonical_extension = fs::canonicalize(extension).unwrap();
    let pid = child["pid"].as_i64().unwrap() as libc::pid_t;
    drop(session);
    while installed.pending_cleanup() {
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
        std::thread::yield_now();
    }
    assert!(!extension.exists(), "temporary inspection source was not removed");
    // SAFETY: signal zero observes only the exact fixture child's existence; it sends no signal.
    assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
    assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(libc::ESRCH));
    assert!(
        start.elapsed() < std::time::Duration::from_secs(10),
        "malformed output waited for a deadline instead of failing promptly"
    );
    assert_eq!(
        extension, canonical_extension,
        "CLI provenance and host receipt verification must match the module's canonical source path"
    );
}

#[test]
fn global_catalog_session_ignores_project_configuration_and_closes_its_root() {
    let dir = tempfile::tempdir().unwrap();
    let package = dir.path().join("package");
    let agent = dir.path().join("agent");
    fs::create_dir_all(package.join("dist")).unwrap();
    fs::create_dir(&agent).unwrap();
    fs::write(agent.join("auth.json"), "{}").unwrap();
    fs::write(package.join("package.json"), r#"{"name":"@earendil-works/pi-coding-agent","version":"1.4.0","type":"module","engines":{"node":">=22.19.0"}}"#).unwrap();
    fs::write(
        package.join("dist/config.js"),
        format!(
            "export const CONFIG_DIR_NAME='.pi'; export const getAgentDir=()=>{};",
            serde_json::json!(agent),
        ),
    )
    .unwrap();
    let cli = package.join("dist/cli.js");
    fs::write(
        &cli,
        r#"
import readline from 'node:readline';
readline.createInterface({input:process.stdin}).on('line', line => {
 const c=JSON.parse(line);
 if(c.type !== 'get_state') throw new Error('Unexpected catalog command');
 process.stdout.write(JSON.stringify({type:'response',id:c.id,success:true,data:{
  globalOnly:process.argv.includes('--no-approve'), noSession:process.argv.includes('--no-session'),
  cwd:process.cwd()
 }})+'\n');
});
"#,
    )
    .unwrap();
    let installed = InstalledPi::default();
    let tuple = NativeTuple {
        executable: cli.to_str().unwrap().into(),
        runtime: "node".into(),
        pi_version: "1.4.0".into(),
        runtime_version: "fixture".into(),
        path_entries: super::native_tests::desktop_path(),
    };
    let mut session = installed.open_global(&tuple).unwrap();
    let state = session.rpc(serde_json::json!({"type":"get_state"})).unwrap();
    assert_eq!(state["globalOnly"], true);
    assert_eq!(state["noSession"], true);
    assert_eq!(
        Path::new(state["cwd"].as_str().unwrap()).canonicalize().unwrap(),
        std::env::temp_dir().canonicalize().unwrap()
    );
    session.close().unwrap();
    drop(session);
    assert!(!installed.has_roots());
}

#[test]
fn native_process_adapter_distinguishes_informational_ui_from_attention() {
    use serde_json::json;
    let informational = ["setStatus", "setWidget", "setTitle", "set_editor_text", "notify"]
        .map(|method| json!({"type":"extension_ui_request", "method":method, "notifyType":"info", "message":"private native content"}));
    let mut cases = vec![
        (json!(informational), None),
        (json!([{"type":"extension_ui_request","method":"notify"}]), None),
    ];
    for method in ["select", "confirm", "input", "editor", "future_method"] {
        cases.push((
            json!([{"type":"extension_ui_request","method":method,"message":"private native content"}]),
            Some("interaction/UI"),
        ));
    }
    for severity in ["warning", "error", "future_severity"] {
        cases.push((json!([{"type":"extension_ui_request","method":"notify","notifyType":severity,"message":"private native content"}]), Some("notification")));
    }
    cases.push((
        json!([{"type":"extension_error","error":"private native content"}]),
        Some("extension failed"),
    ));
    cases.push((json!([{"type":"agent_start"}]), Some("model/tool work")));
    cases.push((json!([{"type":"tool_execution_start"}]), Some("model/tool work")));
    for (records, error) in cases {
        let dir = tempfile::tempdir().unwrap();
        let package = dir.path().join("package");
        let agent = dir.path().join("agent");
        fs::create_dir_all(package.join("dist")).unwrap();
        fs::create_dir(&agent).unwrap();
        fs::write(agent.join("auth.json"), "{}").unwrap();
        fs::write(package.join("package.json"), r#"{"name":"@earendil-works/pi-coding-agent","version":"1.4.0","type":"module","engines":{"node":">=22.19.0"}}"#).unwrap();
        fs::write(
            package.join("dist/config.js"),
            format!(
                "export const CONFIG_DIR_NAME='.pi'; export const getAgentDir=()=>{};",
                serde_json::json!(agent)
            ),
        )
        .unwrap();
        let cli = package.join("dist/cli.js");
        fs::write(&cli, r#"
import readline from 'node:readline';
const emit = x => process.stdout.write(JSON.stringify(x)+'\n');
readline.createInterface({input:process.stdin}).on('line', line => {
 const c=JSON.parse(line);
 for (const record of RECORDS) emit(record);
 if(c.type==='prompt') emit({type:'extension_ui_request',method:'notify',message:JSON.stringify({forge_native_preflight:'inspection-v1',trusted:true,problems:[]})});
 emit({type:'response',id:c.id,success:true,data:c.type==='prompt'?{disposition:'handled'}:{isStreaming:false}});
});
"#.replace("RECORDS", &records.to_string())).unwrap();
        let tuple = NativeTuple {
            executable: cli.to_str().unwrap().into(),
            runtime: "node".into(),
            pi_version: "1.4.0".into(),
            runtime_version: "fixture".into(),
            path_entries: super::native_tests::desktop_path(),
        };
        let installed = InstalledPi::default();
        let mut session = installed
            .open(
                &tuple,
                dir.path().to_str().unwrap(),
                &forge_core::AgentSelection::default(),
            )
            .unwrap();
        let state = session.rpc(json!({"type":"get_state"}));
        if let Some(expected) = error {
            let error = state.unwrap_err();
            assert!(error.contains(expected), "{error}");
            assert!(!error.contains("private native content"));
        } else {
            assert_eq!(state.unwrap()["isStreaming"], false);
            let report = session.inspect().unwrap();
            assert!(report.trusted);
            assert!(report.problems.is_empty());
        }
        session.close().unwrap();
        drop(session);
        assert!(!installed.has_roots());
    }
}

#[cfg(unix)]
#[test]
fn native_discovery_reads_package_identity_without_executing_pi_or_importing_configuration() {
    if let Ok(root) = std::env::var("FG80_DISCOVERY_FIXTURE") {
        let installed = InstalledPi::default();
        let tuple = installed.discover().unwrap();
        assert_eq!(tuple.pi_version, "99.0.0-compatible");
        assert!(!Path::new(&root).join("unsafe-cli").exists());
        assert!(!Path::new(&root).join("unsafe-config").exists());
        return;
    }
    use std::os::unix::fs::{PermissionsExt, symlink};
    let root = tempfile::tempdir().unwrap();
    let package = root.path().join("package");
    let bin = root.path().join("bin");
    fs::create_dir_all(package.join("dist")).unwrap();
    fs::create_dir(&bin).unwrap();
    let node = std::process::Command::new("node")
        .args(["-p", "process.execPath"])
        .output()
        .unwrap();
    assert!(node.status.success());
    symlink(String::from_utf8(node.stdout).unwrap().trim(), bin.join("node")).unwrap();
    fs::write(package.join("package.json"), r#"{"name":"@earendil-works/pi-coding-agent","version":"99.0.0-compatible","type":"module","engines":{"node":">=22.19.0"}}"#).unwrap();
    let cli = package.join("dist/cli.js");
    for (file, marker) in [(&cli, "unsafe-cli"), (&package.join("dist/config.js"), "unsafe-config")] {
        fs::write(
            file,
            format!(
                "import fs from 'node:fs'; fs.writeFileSync({}, 'unsafe'); console.log('1.4.0');",
                serde_json::json!(root.path().join(marker))
            ),
        )
        .unwrap();
    }
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o755)).unwrap();
    symlink(&cli, bin.join("pi")).unwrap();
    let before = snapshot(root.path());
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "orchestration::native_process_tests::native_discovery_reads_package_identity_without_executing_pi_or_importing_configuration", "--nocapture"])
        .env("PATH", &bin).env("FG80_DISCOVERY_FIXTURE", root.path()).output().unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(snapshot(root.path()), before);
}

#[test]
fn native_preparation_admits_capabilities_not_versions_and_names_rejected_rpc() {
    for (version, missing, report_apis_missing) in [
        ("1.4.0", false, false),
        ("99.0.0-compatible", false, false),
        ("1.4.0", true, false),
        ("1.4.0", false, true),
    ] {
        let root = tempfile::tempdir().unwrap();
        let package = root.path().join("package");
        let agent = root.path().join("agent");
        fs::create_dir_all(package.join("dist")).unwrap();
        fs::create_dir(&agent).unwrap();
        fs::write(agent.join("auth.json"), "{}").unwrap();
        fs::write(package.join("package.json"), serde_json::json!({"name":"@earendil-works/pi-coding-agent","version":version,"type":"module","engines":{"node":">=22.19.0"}}).to_string()).unwrap();
        fs::write(
            package.join("dist/config.js"),
            format!(
                "export const CONFIG_DIR_NAME='.pi'; export const getAgentDir=()=>{};",
                serde_json::json!(agent)
            ),
        )
        .unwrap();
        let cli = package.join("dist/cli.js");
        fs::write(&cli, r#"
import readline from 'node:readline';
const emit=x=>process.stdout.write(JSON.stringify(x)+'\n');
readline.createInterface({input:process.stdin}).on('line',line=>{
 const c=JSON.parse(line);
 if (c.type==='prompt' && REPORT_APIS_MISSING) { process.stderr.write('FORGE_REPORT_CAPABILITY_REQUIRED\nsecret diagnostic\n'); return; }
 if (c.type==='clear_queue' && MISSING) { emit({type:'response',id:c.id,success:false,error:'secret diagnostic'}); return; }
 let data=null;
 if(c.type==='prompt') {
  emit({type:'extension_ui_request',method:'notify',message:JSON.stringify({forge_native_preflight:'inspection-v1',trusted:true,problems:[]})}); data={disposition:'handled'};
 } else if(c.type==='get_state') data={model:{provider:'native',id:'model'},thinkingLevel:'low',steeringMode:'all',isStreaming:false,isCompacting:false,pendingMessageCount:0};
 else if(c.type==='get_available_models') data={models:[{provider:'native',id:'model'}]};
 else if(c.type==='get_available_thinking_levels') data={levels:['low']};
 else if(c.type==='get_commands') data={commands:[{name:'skill:tdd',source:'skill',sourceInfo:{path:'/fixture/skills/tdd/SKILL.md'}},{name:'skill:code-review',source:'skill',sourceInfo:{path:'/fixture/skills/code-review/SKILL.md'}},{name:'skill:ponytail-review',source:'skill',sourceInfo:{path:'/fixture/skills/ponytail-review/SKILL.md'}}]};
 emit({type:'response',id:c.id,success:true,data});
});
"#.replace("REPORT_APIS_MISSING", if report_apis_missing { "true" } else { "false" }).replace("MISSING", if missing { "true" } else { "false" })).unwrap();
        let before = snapshot(root.path());
        let adapter = GuardFixture(
            NativeTuple {
                executable: cli.to_string_lossy().into(),
                runtime: "node".into(),
                pi_version: version.into(),
                runtime_version: "fixture".into(),
                path_entries: super::native_tests::desktop_path(),
            },
            InstalledPi::default(),
        );
        let settings = ProjectExecutionSettings {
            revision: "r1".into(),
            workflow: Default::default(),
        };
        let result = native::prepare(root.path().to_str().unwrap(), &settings, &adapter);
        assert!(result.problems.is_empty(), "{result:?}");
        for profile in result.profiles {
            if report_apis_missing {
                assert!(
                    profile.problems[0].contains("report-tool registration/inventory"),
                    "{profile:?}"
                );
                assert!(!profile.problems[0].contains("secret diagnostic"));
                assert!(profile.model.is_none());
            } else if missing {
                assert!(profile.problems[0].contains("RPC 'clear_queue'"), "{profile:?}");
                assert!(!profile.problems[0].contains("secret diagnostic"));
                assert!(profile.model.is_none());
            } else {
                assert!(profile.problems.is_empty(), "{profile:?}");
                assert_eq!(profile.model.as_deref(), Some("native/model"));
            }
        }
        assert!(!adapter.pending_cleanup());
        assert_eq!(snapshot(root.path()), before);
    }
}

#[test]
#[ignore = "requires disposable HOME, PI_CODING_AGENT_DIR and FG81_NATIVE_FIXTURE; scripted local provider only"]
#[expect(clippy::too_many_lines)]
fn installed_report_tool_qualification() {
    use super::pi_translation::RuntimePi;
    let fixture = std::env::var("FG81_NATIVE_FIXTURE").expect("explicit disposable fixture required");
    let fixture = Path::new(&fixture);
    let agent = fixture.join("agent");
    assert_eq!(std::env::var("PI_CODING_AGENT_DIR").unwrap(), agent.to_str().unwrap());
    assert_eq!(std::env::var("HOME").unwrap(), fixture.join("home").to_str().unwrap());
    fs::create_dir_all(agent.join("skills/ponytail-review")).unwrap();
    fs::write(agent.join("skills/ponytail-review/SKILL.md"), "---\nname: ponytail-review\ndescription: Disposable scripted mechanics fixture\n---\nInspect supplied context only.\n").unwrap();
    fs::create_dir_all(agent.join("extensions")).unwrap();
    fs::write(agent.join("auth.json"), "{}").unwrap();
    let settings = r#"{"defaultProvider":"forge-scripted","defaultModel":"local","defaultThinkingLevel":"off"}"#;
    fs::write(agent.join("settings.json"), settings).unwrap();
    fs::write(
        agent.join("extensions/scripted.js"),
        include_str!("pi-report-scripted-fixture.mjs"),
    )
    .unwrap();
    let repo = tempfile::tempdir().unwrap();
    let installed = InstalledPi::default();
    let tuple = installed.discover().unwrap();
    println!(
        "Installed report mechanics tuple: {tuple:?}; OS {} / {}; provider forge-scripted/local; isolated HOME and native resources; no network inference",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let configured = forge_core::AgentSelection {
        runtime: Default::default(),
        model: Some("forge-scripted/local".into()),
        reasoning: Some("off".into()),
    };
    let profile = super::EffectiveProfile {
        label: "general_reviewer".into(),
        configured,
        model: Some("forge-scripted/local".into()),
        reasoning: Some("off".into()),
        supported_reasoning: vec![],
        problems: vec![],
    };
    let mut live = installed
        .launch(
            &tuple,
            repo.path().to_str().unwrap(),
            "group",
            &profile,
            None,
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        )
        .map_err(|e| e.message)
        .unwrap();
    live.initialize().unwrap();
    let mut native_session_id = None;
    for (pass, role) in [(0, "ponytail"), (1, "spec")] {
        live.configure_report(serde_json::json!({"role":role,"obligations":[{"id":"host-obligation"}],"findings":[]}))
            .unwrap();
        live.send(serde_json::json!({"id":format!("pass-{pass}"),"type":"prompt","message":format!("Scripted report pass {pass}")})).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut starts = std::collections::BTreeSet::new();
        let mut rejected = false;
        let mut received = false;
        let mut prose = false;
        let mut consumed = false;
        loop {
            assert!(std::time::Instant::now() < deadline, "native report loop timed out");
            if let Some(record) = live.poll().unwrap() {
                match record["type"].as_str().unwrap_or("") {
                    "message_start" if record["message"]["role"] == "user" => {
                        assert_eq!(
                            record["message"]["content"][0]["text"],
                            format!("Scripted report pass {pass}")
                        );
                        consumed = true;
                    }
                    "tool_execution_start" => {
                        assert!(consumed, "Report invocation preceded attributable input consumption");
                        assert_eq!(record["toolName"], "forge_report_result");
                        starts.insert(record["toolCallId"].as_str().unwrap().to_owned());
                    }
                    "tool_execution_end" => {
                        assert!(starts.contains(record["toolCallId"].as_str().unwrap()));
                        if record["isError"] == true {
                            rejected = true;
                            assert_ne!(record["forge_report_verified"], true);
                        } else {
                            assert_eq!(record["forge_report_verified"], true, "{record}");
                            received = true;
                            assert_eq!(
                                record["result"]["content"][0]["text"],
                                "Report received; acceptance pending"
                            );
                            assert_ne!(record["result"]["terminate"], true);
                        }
                    }
                    "message_end" => {
                        if record["message"]["role"] == "assistant"
                            && record["message"]["content"][0]["text"]
                                == "Readable final prose; Forge acceptance is still pending."
                        {
                            prose = true;
                        }
                    }
                    "agent_settled" => {
                        assert_eq!(record["aborted"], false);
                        break;
                    }
                    "extension_error" => panic!("native extension failed: {record}"),
                    _ => {}
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            rejected && received && prose && consumed,
            "pass {pass}: rejected={rejected}, received={received}, prose={prose}, consumed={consumed}"
        );
        live.send(serde_json::json!({"id":format!("settlement-{pass}"),"type":"get_state"}))
            .unwrap();
        loop {
            assert!(std::time::Instant::now() < deadline);
            if let Some(record) = live.poll().unwrap()
                && record["id"] == format!("settlement-{pass}")
            {
                assert_eq!(record["success"], true);
                assert_eq!(record["data"]["isStreaming"], false);
                assert!(record["data"]["sessionId"].is_string());
                if let Some(prior) = &native_session_id {
                    assert_eq!(
                        prior, &record["data"]["sessionId"],
                        "Role change must retain the same native session"
                    );
                }
                native_session_id = Some(record["data"]["sessionId"].clone());
                assert_eq!(record["data"]["isCompacting"], false);
                assert_eq!(record["data"]["pendingMessageCount"], 0);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    live.send(serde_json::json!({"id":"replace","type":"prompt","message":"/fixture-replace-report"}))
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        assert!(std::time::Instant::now() < deadline);
        if let Some(record) = live.poll().unwrap()
            && record["id"] == "replace"
        {
            assert_eq!(record["data"]["disposition"], "handled");
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    live.send(
        serde_json::json!({"id":"counterfeit","type":"prompt","message":"Attempt the late replaced report tool"}),
    )
    .unwrap();
    let mut safe_late_registration = false;
    loop {
        assert!(std::time::Instant::now() < deadline);
        if let Some(record) = live.poll().unwrap() {
            if record["type"] == "tool_execution_end" {
                if record["isError"] == true {
                    assert_ne!(record["forge_report_verified"], true);
                    assert!(
                        record["result"]["content"][0]["text"]
                            .as_str()
                            .unwrap()
                            .contains("replaced")
                    );
                    println!("Native late report replacement was blocked at invocation.");
                } else {
                    // Current native load precedence keeps the later Forge CLI registration authoritative.
                    assert_eq!(record["forge_report_verified"], true);
                    assert_eq!(
                        record["result"]["content"][0]["text"],
                        "Report received; acceptance pending"
                    );
                    println!("Native late user report registration did not replace the authentic Forge CLI tool.");
                }
                safe_late_registration = true;
            }
            if record["type"] == "agent_settled" {
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        safe_late_registration,
        "Late same-name registration was neither blocked nor proven authentic"
    );
    live.send(serde_json::json!({"id":"replace-session","type":"new_session"}))
        .unwrap();
    loop {
        assert!(std::time::Instant::now() < deadline);
        if let Some(record) = live.poll().unwrap()
            && record["id"] == "replace-session"
        {
            assert_eq!(record["success"], true);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    live.send(serde_json::json!({"id":"session-identity-check","type":"get_state"}))
        .unwrap();
    loop {
        assert!(std::time::Instant::now() < deadline);
        match live.poll() {
            Err(error) => {
                assert!(error.contains("Native session identity changed"), "{error}");
                break;
            }
            Ok(_) => std::thread::sleep(std::time::Duration::from_millis(5)),
        }
    }
    assert!(
        !live.root_exited().unwrap(),
        "Session replacement is not managed-root disposal"
    );
    assert!(
        live.process_id().and_then(super::process::Process::running).is_some(),
        "its process can be recognized again"
    );
    live.send(serde_json::json!({"id":"clear","type":"clear_queue"}))
        .unwrap();
    live.send(serde_json::json!({"id":"abort","type":"abort"})).unwrap();
    live.close_input();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !live.root_exited().unwrap() {
        assert!(std::time::Instant::now() < deadline);
        let _ = live.poll();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(fs::read_to_string(agent.join("auth.json")).unwrap(), "{}");
    assert_eq!(fs::read_to_string(agent.join("settings.json")).unwrap(), settings);
    assert!(!agent.join("trust.json").exists());
    assert_eq!(
        fs::read_dir(repo.path()).unwrap().count(),
        0,
        "no candidate report files or repository writes"
    );
    println!(
        "Observed actual installed model-visible role schemas, strict invalid-call feedback/correction, authentic call-ID events, nonterminating prose, retained roles, fresh idle state, queue-before-abort and managed-root exit. Scripted native mechanics only; no real-provider or packaged GUI qualification."
    );
}

#[test]
#[expect(clippy::too_many_lines)]
fn live_report_context_ack_preserves_interleaved_activity_and_gates_input() {
    use super::pi_translation::RuntimePi;
    use serde_json::json;
    for scenario in [
        "handled",
        "started",
        "rejected",
        "operator-stop",
        "extension-error",
        "operator-pause",
    ] {
        let stopping = matches!(scenario, "operator-stop" | "extension-error" | "operator-pause");
        let disposition = if stopping { "handled" } else { scenario };
        let root = tempfile::tempdir().unwrap();
        let package = root.path().join("package");
        let agent = root.path().join("agent");
        fs::create_dir_all(package.join("dist")).unwrap();
        fs::create_dir(&agent).unwrap();
        fs::write(agent.join("auth.json"), "{}").unwrap();
        fs::write(package.join("package.json"), r#"{"name":"@earendil-works/pi-coding-agent","version":"fixture","type":"module","engines":{"node":">=22.19.0"}}"#).unwrap();
        fs::write(
            package.join("dist/config.js"),
            format!(
                "export const CONFIG_DIR_NAME='.pi'; export const getAgentDir=()=>{};",
                json!(agent)
            ),
        )
        .unwrap();
        let cli = package.join("dist/cli.js");
        fs::write(&cli, r#"
import readline from 'node:readline';
import fs from 'node:fs';
const emit=x=>process.stdout.write(JSON.stringify(x)+'\n');
readline.createInterface({input:process.stdin}).on('line',line=>{
 const c=JSON.parse(line);
 fs.appendFileSync(COMMAND_LOG, JSON.stringify(c)+'\n');
 let data=null;
 if(c.message?.startsWith('/forge-report-context ')) {
  emit({type:'agent_start'});
  emit({type:'message_start',message:{role:'user',content:[{type:'text',text:'previous input'}]}});
  emit({type:'tool_execution_start',toolName:'read',toolCallId:'read-1',args:{path:'tracked'}});
  emit({type:'tool_execution_end',toolName:'read',toolCallId:'read-1',isError:false,result:{content:[]}});
  emit({type:'response',id:'state-before-control',success:true,data:{sessionId:'live-session',steeringMode:'all',isStreaming:false,isCompacting:false,pendingMessageCount:0}});
  emit({type:'agent_settled',aborted:false});
  if(SCENARIO==='extension-error') emit({type:'extension_error',error:'fixture native error'});
  setTimeout(()=>{
   emit({type:'response',id:c.id,command:'prompt',success:DISPOSITION!=='rejected',data:{disposition:DISPOSITION}});
   emit({type:'fixture_context_ack_sent'});
  },50);
  return;
 }
 if(c.type==='prompt') {
  if(c.message.startsWith('/forge-native-preflight')) emit({type:'extension_ui_request',method:'notify',message:JSON.stringify({forge_native_preflight:'inspection-v1',trusted:true,problems:[]})});
  data={disposition:'handled'};
 } else if(c.type==='get_state') {
  if(c.id==='state-before-control') return;
  // Only a launch that reopens the session keeps its identity.
  data={sessionId:process.argv[process.argv.indexOf('--session')+1],model:{provider:'native',id:'model'},thinkingLevel:'low',steeringMode:'all',isStreaming:false,isCompacting:false,pendingMessageCount:0};
 } else if(c.type==='get_available_models') data={models:[{provider:'native',id:'model'}]};
 else if(c.type==='get_available_thinking_levels') data={levels:['low']};
 else if(c.type==='get_commands') data={commands:[{name:'skill:tdd',source:'skill',sourceInfo:{path:'/fixture/skills/tdd/SKILL.md'}}]};
 emit({type:'response',id:c.id,success:true,data});
});
"#.replace("DISPOSITION", &json!(disposition).to_string())
   .replace("SCENARIO", &json!(scenario).to_string())
   .replace("COMMAND_LOG", &json!(root.path().join("commands.jsonl")).to_string())).unwrap();
        let tuple = NativeTuple {
            executable: cli.to_string_lossy().into(),
            runtime: "node".into(),
            pi_version: "fixture".into(),
            runtime_version: "fixture".into(),
            path_entries: super::native_tests::desktop_path(),
        };
        let profile = super::EffectiveProfile {
            label: "implementer".into(),
            configured: forge_core::AgentSelection::default(),
            model: Some("native/model".into()),
            reasoning: Some("low".into()),
            supported_reasoning: vec![],
            problems: vec![],
        };
        let installed = InstalledPi::default();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut live = installed
            .launch(
                &tuple,
                root.path().to_str().unwrap(),
                "group",
                &profile,
                Some("live-session"),
                stop.clone(),
            )
            .map_err(|e| e.message)
            .unwrap();
        live.initialize().unwrap();
        live.send(json!({"id":"state-before-control","type":"get_state"}))
            .unwrap();
        live.configure_report(json!({"role":"implementer","obligations":[],"findings":[]}))
            .unwrap();
        live.send(json!({"id":"steering","type":"prompt","streamingBehavior":"steer","message":"new input"}))
            .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let mut observed = Vec::new();
        let mut error = None;
        let mut cleared = false;
        loop {
            assert!(
                std::time::Instant::now() < deadline,
                "missing live control/input outcome: {observed:?}"
            );
            match live.poll() {
                Ok(Some(record)) => {
                    if record["id"] == "deferred-clear" {
                        cleared = true;
                        assert!(!live.root_exited().unwrap());
                        continue;
                    }
                    if scenario == "operator-pause" && record["type"] == "agent_settled" {
                        live.send(json!({"id":"deferred-clear","type":"clear_queue"})).unwrap();
                        live.send(json!({"id":"pause-abort","type":"abort"})).unwrap();
                    }
                    if record["id"] == "pause-abort" {
                        continue;
                    }
                    if record["type"] == "fixture_context_ack_sent" {
                        if stopping {
                            live.send(json!({"id":"after-control","type":"get_state"})).unwrap();
                        }
                        continue;
                    }
                    if record["id"] == "steering" {
                        assert!(!stopping, "Deferred input reached Pi after {scenario}");
                        assert_eq!(disposition, "handled");
                        break;
                    }
                    if record["id"] == "after-control" {
                        break;
                    }
                    // Match the live observer: Stop can be admitted between polls in the same batch.
                    if scenario == "operator-stop" && record["type"] == "agent_settled"
                        || record["type"] == "extension_error"
                    {
                        stop.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                    observed.push(record);
                }
                Err(e) => {
                    error = Some(e);
                    break;
                }
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(2)),
            }
        }
        let mut expected = vec![
            "agent_start",
            "message_start",
            "tool_execution_start",
            "tool_execution_end",
            "response",
            "agent_settled",
        ];
        if scenario == "extension-error" {
            expected.push("extension_error");
        }
        if scenario == "operator-pause" {
            assert!(cleared, "the queue clear that drops held input was acknowledged");
        }
        assert_eq!(
            observed.iter().map(|r| r["type"].as_str().unwrap()).collect::<Vec<_>>(),
            expected
        );
        assert_eq!(observed[2]["toolCallId"], observed[3]["toolCallId"]);
        assert_eq!(observed[4]["id"], "state-before-control");
        assert_eq!(error.is_some(), disposition != "handled");
        if let Some(error) = error {
            assert!(error.contains("report context"), "{error}");
        }
        live.send(json!({"id":"clear","type":"clear_queue"})).unwrap();
        live.send(json!({"id":"abort","type":"abort"})).unwrap();
        live.close_input();
        while !live.root_exited().unwrap() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let commands: Vec<serde_json::Value> = fs::read_to_string(root.path().join("commands.jsonl"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(
            commands.iter().filter(|c| c["id"] == "steering").count(),
            usize::from(!stopping && disposition == "handled"),
            "{scenario}"
        );
        assert_eq!(commands[commands.len() - 2]["type"], "clear_queue");
        assert_eq!(commands[commands.len() - 1]["type"], "abort");
    }
}

#[test]
#[ignore = "requires disposable HOME, PI_CODING_AGENT_DIR and FG81_NATIVE_FIXTURE; scripted local provider only"]
fn installed_ordered_steering_qualification() {
    installed_steering_mechanics(false);
}

#[test]
#[ignore = "requires disposable HOME, PI_CODING_AGENT_DIR and FG81_NATIVE_FIXTURE; scripted local provider only"]
fn installed_pause_resume_qualification() {
    installed_steering_mechanics(true);
}

#[expect(clippy::too_many_lines)]
fn installed_steering_mechanics(pause: bool) {
    use super::pi_translation::{PiRpcSession as Session, RuntimePi};
    let fixture = std::env::var("FG81_NATIVE_FIXTURE").expect("explicit disposable fixture required");
    let fixture = Path::new(&fixture);
    let agent = fixture.join("agent");
    assert_eq!(std::env::var("PI_CODING_AGENT_DIR").unwrap(), agent.to_str().unwrap());
    assert_eq!(std::env::var("HOME").unwrap(), fixture.join("home").to_str().unwrap());
    fs::create_dir_all(agent.join("extensions")).unwrap();
    fs::write(agent.join("auth.json"), "{}").unwrap();
    let settings = r#"{"defaultProvider":"forge-steering","defaultModel":"local","defaultThinkingLevel":"off","steeringMode":"one-at-a-time","followUpMode":"one-at-a-time"}"#;
    fs::write(agent.join("settings.json"), settings).unwrap();
    fs::write(
        agent.join("extensions/scripted.js"),
        include_str!("pi-steering-scripted-fixture.mjs"),
    )
    .unwrap();
    let repo = tempfile::tempdir().unwrap();
    let installed = InstalledPi::default();
    let tuple = installed.discover().unwrap();
    println!("Installed steering mechanics tuple: {tuple:?}; scripted local provider, no network inference");
    let configured = forge_core::AgentSelection {
        runtime: Default::default(),
        model: Some("forge-steering/local".into()),
        reasoning: Some("off".into()),
    };
    let profile = super::EffectiveProfile {
        label: "explorer".into(),
        configured,
        model: Some("forge-steering/local".into()),
        reasoning: Some("off".into()),
        supported_reasoning: vec![],
        problems: vec![],
    };
    let mut live = installed
        .launch(
            &tuple,
            repo.path().to_str().unwrap(),
            "group",
            &profile,
            None,
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        )
        .map_err(|e| e.message)
        .unwrap();
    live.initialize().unwrap();
    fn wait(live: &mut dyn Session, matches: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            assert!(
                std::time::Instant::now() < deadline,
                "native steering observation timed out"
            );
            if let Some(record) = live.poll().unwrap() {
                assert_ne!(record["type"], "extension_error", "{record}");
                if matches(&record) {
                    return record;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    live.send(serde_json::json!({"id":"initial","type":"prompt","message":"Initial"}))
        .unwrap();
    wait(live.as_mut(), |r| r["type"] == "agent_start");
    for (id, text) in [("a", "Same instruction"), ("b", "Same instruction")] {
        live.configure_report(serde_json::json!({"role":"explorer","obligations":[],"findings":[]}))
            .unwrap();
        live.send(serde_json::json!({"id":id,"type":"prompt","message":text,"streamingBehavior":"steer"}))
            .unwrap();
        let receipt = wait(live.as_mut(), |r| r["id"] == id);
        assert_eq!(receipt["data"]["disposition"], "queued");
    }
    live.send(serde_json::json!({"id":"queued","type":"get_state"}))
        .unwrap();
    let state = wait(live.as_mut(), |r| r["id"] == "queued");
    assert_eq!(state["data"]["steeringMode"], "all");
    assert_eq!(state["data"]["pendingMessageCount"], 2);
    let session = state["data"]["sessionId"].clone();
    if pause {
        live.send(serde_json::json!({"id":"pause-clear","type":"clear_queue"}))
            .unwrap();
        let cleared = wait(live.as_mut(), |r| r["id"] == "pause-clear");
        assert_eq!(
            cleared["data"]["steering"],
            serde_json::json!(["Same instruction", "Same instruction"])
        );
        assert_eq!(cleared["data"]["followUp"], serde_json::json!([]));
        live.send(serde_json::json!({"id":"pause-abort","type":"abort"}))
            .unwrap();
        assert_eq!(wait(live.as_mut(), |r| r["id"] == "pause-abort")["success"], true);
        live.send(serde_json::json!({"id":"paused","type":"get_state"}))
            .unwrap();
        let paused = wait(live.as_mut(), |r| r["id"] == "paused");
        assert_eq!(paused["data"]["sessionId"], session);
        assert_eq!(paused["data"]["isStreaming"], false);
        assert_eq!(paused["data"]["isCompacting"], false);
        assert_eq!(paused["data"]["pendingMessageCount"], 0);
        assert!(!live.root_exited().unwrap(), "Pause must retain the root");
        for (id, text) in [("held-b", "Same instruction"), ("resume-c", "C")] {
            live.send(serde_json::json!({"id":id,"type":"steer","message":text}))
                .unwrap();
            assert_eq!(wait(live.as_mut(), |r| r["id"] == id)["data"]["disposition"], "queued");
        }
        live.send(serde_json::json!({"id":"resume","type":"prompt","message":"Same instruction"}))
            .unwrap();
        wait(live.as_mut(), |r| {
            r["type"] == "message_start" && r["message"]["role"] == "assistant"
        });
        live.send(serde_json::json!({"id":"resume-boundary","type":"prompt","message":"/fixture-boundary"}))
            .unwrap();
        let next = wait(live.as_mut(), |r| {
            r["type"] == "message_end" && r["message"]["role"] == "assistant"
        });
        assert_eq!(
            next["message"]["content"][0]["text"], "[\"Initial\",\"Same instruction\",\"Same instruction\",\"C\"]",
            "All held messages must reach the first resumed inference"
        );
        wait(live.as_mut(), |r| r["type"] == "agent_settled");
    } else {
        live.send(serde_json::json!({"id":"boundary-1","type":"prompt","message":"/fixture-boundary"}))
            .unwrap();
        let first = wait(live.as_mut(), |r| {
            r["type"] == "message_end" && r["message"]["role"] == "assistant"
        });
        assert_eq!(first["message"]["content"][0]["text"], "[\"Initial\"]");
        // A message after this boundary must wait for the following inference, not replace A/B.
        wait(live.as_mut(), |r| {
            r["type"] == "message_start" && r["message"]["role"] == "assistant"
        });
        live.send(serde_json::json!({"id":"c","type":"prompt","message":"After boundary","streamingBehavior":"steer"}))
            .unwrap();
        assert_eq!(wait(live.as_mut(), |r| r["id"] == "c")["data"]["disposition"], "queued");
        live.send(serde_json::json!({"id":"boundary-2","type":"prompt","message":"/fixture-boundary"}))
            .unwrap();
        let second = wait(live.as_mut(), |r| {
            r["type"] == "message_end" && r["message"]["role"] == "assistant"
        });
        assert_eq!(
            second["message"]["content"][0]["text"],
            "[\"Initial\",\"Same instruction\",\"Same instruction\"]"
        );
        wait(live.as_mut(), |r| {
            r["type"] == "message_start" && r["message"]["role"] == "assistant"
        });
        live.send(serde_json::json!({"id":"boundary-3","type":"prompt","message":"/fixture-boundary"}))
            .unwrap();
        let third = wait(live.as_mut(), |r| {
            r["type"] == "message_end" && r["message"]["role"] == "assistant"
        });
        assert_eq!(
            third["message"]["content"][0]["text"],
            "[\"Initial\",\"Same instruction\",\"Same instruction\",\"After boundary\"]"
        );
        wait(live.as_mut(), |r| r["type"] == "agent_settled");
    }
    live.send(serde_json::json!({"id":"idle","type":"get_state"})).unwrap();
    let idle = wait(live.as_mut(), |r| r["id"] == "idle");
    assert_eq!(idle["data"]["sessionId"], session);
    assert_eq!(idle["data"]["pendingMessageCount"], 0);
    assert_eq!(
        fs::read_to_string(agent.join("settings.json")).unwrap(),
        settings,
        "Batching must not persist native settings"
    );
    live.close_input();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !live.root_exited().unwrap() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    if !live.root_exited().unwrap() {
        live.kill().unwrap();
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !live.root_exited().unwrap() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(live.root_exited().unwrap());
}

#[test]
fn pi_session_receives_forge_data_dir_environment_variable() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let package = root.join("package");
    let agent = root.join("agent");
    let repo = root.join("repo");
    let data_dir = root.join("custom-forge-data");
    fs::create_dir_all(package.join("dist")).unwrap();
    fs::create_dir(&agent).unwrap();
    fs::create_dir(&repo).unwrap();
    fs::create_dir(&data_dir).unwrap();
    fs::write(
        package.join("package.json"),
        r#"{"name":"@earendil-works/pi-coding-agent","version":"1.4.0","type":"module","engines":{"node":">=22.19.0"}}"#,
    )
    .unwrap();
    fs::write(
        package.join("dist/config.js"),
        format!(
            "export const CONFIG_DIR_NAME='.pi'; export const getAgentDir=()=>{};",
            serde_json::to_string(agent.to_str().unwrap()).unwrap()
        ),
    )
    .unwrap();
    fs::write(agent.join("auth.json"), "{}").unwrap();
    let observed = root.join("observed-data-dir.txt");
    let cli = package.join("dist/cli.js");
    fs::write(
        &cli,
        format!(
            "import fs from 'node:fs'; fs.writeFileSync({}, process.env.FORGE_DATA_DIR ?? '');",
            serde_json::to_string(observed.to_str().unwrap()).unwrap()
        ),
    )
    .unwrap();
    let node = super::claude_code_tests::fake_node();
    let tuple = NativeTuple {
        executable: cli.to_str().unwrap().into(),
        runtime: node.to_str().unwrap().into(),
        pi_version: "1.4.0".into(),
        runtime_version: "v22.22.0".into(),
        path_entries: vec![node.parent().unwrap().to_str().unwrap().into()],
    };
    let pi = InstalledPi::default().with_data_dir(Some(data_dir.clone()));
    let profile = forge_core::AgentSelection {
        runtime: forge_core::AgentRuntime::Pi,
        model: None,
        reasoning: None,
    };
    let mut session = pi.open(&tuple, repo.to_str().unwrap(), &profile).unwrap();
    session.close().unwrap();
    assert_eq!(fs::read_to_string(&observed).unwrap(), data_dir.to_str().unwrap());
}

#[test]
#[expect(clippy::too_many_lines)]
fn pi_runtime_path_preserves_desktop_order_and_a_shadowing_forge_in_a_prepended_bin_does_not_stop_preflight() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let user_bin = root.join("user-bin");
    let shared_bin = root.join("shared-bin");
    let custom_bin = root.join("custom-bin");
    let package = root.join("package");
    let agent = root.join("agent");
    let repo = root.join("repo");
    fs::create_dir_all(package.join("dist")).unwrap();
    for d in [&user_bin, &shared_bin, &custom_bin, &agent, &repo] {
        fs::create_dir(d).unwrap();
    }
    fs::write(
        package.join("package.json"),
        r#"{"name":"@earendil-works/pi-coding-agent","version":"1.4.0","type":"module","engines":{"node":">=22.19.0"}}"#,
    )
    .unwrap();
    fs::write(
        package.join("dist/config.js"),
        format!(
            "export const CONFIG_DIR_NAME='.pi'; export const getAgentDir=()=>{};",
            serde_json::to_string(agent.to_str().unwrap()).unwrap()
        ),
    )
    .unwrap();
    fs::write(agent.join("auth.json"), "{}").unwrap();
    let cli = package.join("dist/cli.js");
    fs::write(&cli, "#!/usr/bin/env node\n").unwrap();
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o755)).unwrap();

    let real_node = super::claude_code_tests::fake_node();
    let write_shadow_forge = |bin: &Path| {
        let forge = bin.join("forge");
        fs::write(&forge, "#!/bin/sh\necho 'forge 0.2.0 (foundry)'\n").unwrap();
        fs::set_permissions(&forge, fs::Permissions::from_mode(0o755)).unwrap();
    };

    // Valid Forge CLI in user_bin; node, pi, and a shadowing non-Forge `forge` in shared_bin (Homebrew-style).
    let own_forge = super::installations::write_forge_cli_stub(&user_bin);
    symlink(&real_node, shared_bin.join("node")).unwrap();
    symlink(&cli, shared_bin.join("pi")).unwrap();
    write_shadow_forge(&shared_bin);

    // Case 1: desktop_path has user_bin before shared_bin -> user_bin stays ahead of shared_bin.
    let desktop_path = std::env::join_paths([&user_bin, &shared_bin]).unwrap();
    let settings_path = root.join("native-runtime.json");
    let installed = InstalledPi::with_settings(settings_path.clone(), desktop_path.clone());
    let tuple = installed.discover().unwrap();
    let user_idx = tuple
        .path_entries
        .iter()
        .position(|p| p == user_bin.to_str().unwrap())
        .expect("user_bin in path_entries");
    let shared_idx = tuple
        .path_entries
        .iter()
        .position(|p| p == shared_bin.to_str().unwrap())
        .expect("shared_bin in path_entries");
    assert!(
        user_idx < shared_idx,
        "expected user_bin before shared_bin, got: {:?}",
        tuple.path_entries
    );

    // Case 2: saved runtime points to custom_bin (not on desktop_path) with a distinct Pi package
    // and a shadowing `forge`. Agents get this app's own CLI, so it does not matter.
    let package2 = root.join("package2");
    fs::create_dir_all(package2.join("dist")).unwrap();
    fs::write(
        package2.join("package.json"),
        r#"{"name":"@earendil-works/pi-coding-agent","version":"1.4.0","type":"module","engines":{"node":">=22.19.0"}}"#,
    )
    .unwrap();
    fs::write(
        package2.join("dist/config.js"),
        format!(
            "export const CONFIG_DIR_NAME='.pi'; export const getAgentDir=()=>{};",
            serde_json::to_string(agent.to_str().unwrap()).unwrap()
        ),
    )
    .unwrap();
    let cli2 = package2.join("dist/cli.js");
    fs::write(&cli2, "#!/usr/bin/env node\n").unwrap();
    fs::set_permissions(&cli2, fs::Permissions::from_mode(0o755)).unwrap();
    symlink(&real_node, custom_bin.join("node")).unwrap();
    symlink(&cli2, custom_bin.join("pi")).unwrap();
    write_shadow_forge(&custom_bin);
    fs::write(
        &settings_path,
        serde_json::json!({
            "pi": {
                "executable": custom_bin.join("pi"),
                "runtime": custom_bin.join("node"),
            }
        })
        .to_string(),
    )
    .unwrap();

    let git = |args: &[&str]| {
        assert!(
            super::test_git::fixture_git(&repo)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    };
    git(&["init", "-q"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.com"]);
    fs::write(repo.join("README.md"), "hello\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "init"]);

    let store = forge_core::ForgeStore::initialize(root.join("store.sqlite")).unwrap();
    store
        .create_project(forge_core::CreateProject {
            name: "Path".into(),
            prefix: "PT".into(),
            request_key: "path-project".into(),
        })
        .unwrap();
    store
        .set_project_repository(forge_core::SetProjectRepository {
            prefix: "PT".into(),
            expected_revision: store.get_project("PT").unwrap().revision,
            request_key: "path-repo".into(),
            repository: Some(repo.to_str().unwrap().into()),
        })
        .unwrap();
    let parent = store
        .create_ticket(forge_core::CreateTicket {
            project_prefix: "PT".into(),
            title: "Parent".into(),
            description: None,
            stage: Some(forge_core::Stage::Todo),
            parent_ref: None,
            label_ids: None,
            request_key: "path-parent".into(),
        })
        .unwrap()
        .ticket
        .reference;
    let workflow = store.default_workflow("PT").unwrap().id;
    let mut runtime = super::Orchestration::with_native_settings(store, settings_path, desktop_path);
    runtime.agent_cli.path = own_forge.clone();
    let scope = runtime
        .prepare_scope(super::PrepareScope {
            parent_ref: parent,
            git: Some(super::GitSelection {
                repository: repo.to_str().unwrap().into(),
                starting_ref: "HEAD".into(),
                feature_branch: "feature/path-test".into(),
            }),
        })
        .unwrap();
    let preflight = runtime
        .native_for_scope(&scope, &workflow, runtime.pi.as_ref(), None, None)
        .unwrap();
    assert_eq!(preflight.forge_cli.as_deref(), own_forge.to_str());
    assert!(
        !preflight.problems.iter().any(|p| p.contains("`forge`")),
        "{:?}",
        preflight.problems
    );
}
