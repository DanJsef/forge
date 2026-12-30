use super::{NativeInstallation, native::NativePi, native_process::InstalledPi};
use std::{
    fs,
    path::{Path, PathBuf},
};

struct Fixture {
    root: tempfile::TempDir,
    node: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let node = std::process::Command::new("node")
            .args(["-p", "process.execPath"])
            .output()
            .unwrap();
        assert!(node.status.success());
        Self {
            root: tempfile::tempdir().unwrap(),
            node: String::from_utf8(node.stdout).unwrap().trim().into(),
        }
    }
    fn installation(&self, relative: &str) -> PathBuf {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let prefix = self.root.path().join(relative);
        let bin = prefix.join("bin");
        let package = prefix.join("lib/node_modules/@earendil-works/pi-coding-agent");
        fs::create_dir_all(&bin).unwrap();
        fs::create_dir_all(package.join("dist")).unwrap();
        fs::write(
            package.join("package.json"),
            r#"{"name":"@earendil-works/pi-coding-agent","version":"99.0.0-fixture","engines":{"node":">=22.19.0"}}"#,
        )
        .unwrap();
        let cli = package.join("dist/cli.js");
        fs::write(&cli, "throw new Error('Discovery must not execute Pi');").unwrap();
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o755)).unwrap();
        symlink(cli, bin.join("pi")).unwrap();
        symlink(&self.node, bin.join("node")).unwrap();
        bin
    }
    fn adapter(&self, path: &[&Path], common: Vec<PathBuf>) -> InstalledPi {
        InstalledPi::with_environment(
            Some(self.root.path().join("native-runtime.json")),
            std::env::join_paths(path).unwrap(),
            common,
            Some(self.root.path().join(".nvm")),
        )
    }
}

#[test]
fn ambiguity_requires_selection_and_remembers_it_without_fallback() {
    let fixture = Fixture::new();
    let first = fixture.installation(".nvm/versions/node/v22.23.4");
    fixture.installation(".nvm/versions/node/v24.0.0");
    let adapter = fixture.adapter(&[], vec![]);
    assert!(adapter.discover().unwrap_err().contains("Multiple compatible"));
    assert_eq!(adapter.runtime_settings().unwrap().detected.len(), 2);
    let selected = NativeInstallation {
        executable: first.join("pi").to_str().unwrap().into(),
        runtime: first.join("node").to_str().unwrap().into(),
    };
    adapter.select_runtime(Some(selected.clone())).unwrap();
    let reopened = fixture.adapter(&[], vec![]);
    assert_eq!(reopened.runtime_settings().unwrap().selected, Some(selected));
    assert_eq!(
        Path::new(&reopened.discover().unwrap().executable),
        fs::canonicalize(first.join("pi")).unwrap()
    );
    fs::remove_file(first.join("pi")).unwrap();
    assert!(reopened.discover().unwrap_err().contains("saved"));
    reopened.select_runtime(None).unwrap();
    assert!(reopened.discover().is_ok());
}

#[test]
fn native_sessions_inherit_the_detected_bin_directories() {
    let fixture = Fixture::new();
    let bin = fixture.installation(".nvm/versions/node/v22.23.4");
    let cli = fs::canonicalize(bin.join("pi")).unwrap();
    let agent = fixture.root.path().join("agent");
    fs::create_dir(&agent).unwrap();
    fs::write(agent.join("auth.json"), "{}").unwrap();
    fs::write(
        cli.parent().unwrap().join("config.js"),
        format!(
            "export const CONFIG_DIR_NAME='.pi'; export const getAgentDir=()=>{};",
            serde_json::json!(agent)
        ),
    )
    .unwrap();
    fs::write(
        &cli,
        r#"
import readline from 'node:readline';
import { spawnSync } from 'node:child_process';
readline.createInterface({input:process.stdin}).on('line',line=>{
 const c=JSON.parse(line);
 const node=spawnSync('node',['--version'],{encoding:'utf8'});
 console.log(JSON.stringify({type:'response',id:c.id,success:true,data:{path:process.env.PATH,node:node.status}}));
});
"#,
    )
    .unwrap();
    let adapter = fixture.adapter(&[Path::new("/usr/bin"), Path::new("/bin")], vec![]);
    let tuple = adapter.discover().unwrap();
    let mut session = adapter
        .open(
            &tuple,
            fixture.root.path().to_str().unwrap(),
            &forge_core::AgentSelection::default(),
        )
        .unwrap();
    let data = session.rpc(serde_json::json!({"type":"get_state"})).unwrap();
    session.close().unwrap();
    assert_eq!(data["node"], 0, "Pi tools must be able to run Node with a desktop PATH");
    let entries: Vec<_> = std::env::split_paths(data["path"].as_str().unwrap()).collect();
    // Only the directory of this app's own `forge` CLI comes earlier.
    assert_eq!(entries[1], bin);
}

#[test]
fn desktop_path_precedes_common_installs_and_invalid_explicit_choices_do_not_fall_back() {
    let fixture = Fixture::new();
    let preferred = fixture.installation("path-prefix");
    let common = fixture.installation("homebrew");
    let adapter = fixture.adapter(&[&preferred], vec![common]);
    assert_eq!(
        Path::new(&adapter.discover().unwrap().executable),
        fs::canonicalize(preferred.join("pi")).unwrap()
    );
    let saved = NativeInstallation {
        executable: preferred.join("pi").to_str().unwrap().into(),
        runtime: preferred.join("node").to_str().unwrap().into(),
    };
    adapter.select_runtime(Some(saved.clone())).unwrap();
    let bad = NativeInstallation {
        executable: "relative/pi".into(),
        runtime: saved.runtime.clone(),
    };
    assert!(adapter.select_runtime(Some(bad)).unwrap_err().contains("absolute"));
    assert_eq!(adapter.runtime_settings().unwrap().selected, Some(saved));
    fs::write(fixture.root.path().join("native-runtime.json"), "{broken").unwrap();
    assert!(adapter.discover().unwrap_err().contains("malformed"));
    assert!(
        adapter
            .runtime_settings()
            .unwrap()
            .selection_error
            .unwrap()
            .contains("malformed")
    );
    adapter.select_runtime(None).unwrap();
    assert!(adapter.discover().is_ok());
}

#[test]
fn common_locations_skip_incompatible_and_nonexecutable_installs_and_deduplicate_symlinks() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let fixture = Fixture::new();
    let valid = fixture.installation("homebrew");
    let alias = fixture.root.path().join("alias-bin");
    symlink(&valid, &alias).unwrap();
    let invalid = fixture.installation("old-node-requirement");
    let package = fs::canonicalize(invalid.join("pi"))
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("package.json");
    fs::write(
        package,
        r#"{"name":"@earendil-works/pi-coding-agent","version":"1.0.0","engines":{"node":">=999.0.0"}}"#,
    )
    .unwrap();
    let nonexecutable = fixture.installation("nonexecutable");
    fs::set_permissions(
        fs::canonicalize(nonexecutable.join("pi")).unwrap(),
        fs::Permissions::from_mode(0o644),
    )
    .unwrap();
    let adapter = fixture.adapter(&[], vec![invalid, nonexecutable, valid.clone(), alias]);
    assert_eq!(
        Path::new(&adapter.discover().unwrap().executable),
        fs::canonicalize(valid.join("pi")).unwrap()
    );
    assert_eq!(adapter.runtime_settings().unwrap().detected.len(), 1);
}

#[test]
fn user_local_pi_can_pair_with_a_separate_node_and_custom_paths_are_remembered() {
    let fixture = Fixture::new();
    let pi_bin = fixture.installation("user-local");
    fs::remove_file(pi_bin.join("node")).unwrap();
    let node_bin = fixture.root.path().join("separate node/bin");
    fs::create_dir_all(&node_bin).unwrap();
    std::os::unix::fs::symlink(&fixture.node, node_bin.join("node")).unwrap();
    let adapter = fixture.adapter(&[], vec![pi_bin.clone(), node_bin.clone()]);
    assert!(adapter.discover().is_ok());
    let custom = NativeInstallation {
        executable: pi_bin.join("pi").to_str().unwrap().into(),
        runtime: node_bin.join("node").to_str().unwrap().into(),
    };
    adapter.select_runtime(Some(custom)).unwrap();
    assert!(
        fixture.adapter(&[], vec![]).discover().is_ok(),
        "Explicit paths work outside all search roots"
    );
}

#[test]
fn an_incompatible_preferred_node_does_not_hide_compatible_fallback_pairs() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new();
    let pi_bin = fixture.installation("user-local");
    fs::remove_file(pi_bin.join("node")).unwrap();
    let compatible = fixture.installation(".nvm/versions/node/v22.23.4");
    fs::remove_file(compatible.join("pi")).unwrap();
    let old = fixture.root.path().join("old-node/bin");
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("node"), "#!/bin/sh\nif [ \"$1\" = --version ]; then echo v20.0.0; else echo '{\"problems\":[\"Node is too old\"]}'; fi\n").unwrap();
    fs::set_permissions(old.join("node"), fs::Permissions::from_mode(0o755)).unwrap();
    let adapter = fixture.adapter(&[&old], vec![pi_bin]);
    assert_eq!(
        Path::new(&adapter.discover().unwrap().runtime),
        fs::canonicalize(compatible.join("node")).unwrap()
    );
    assert_eq!(adapter.runtime_settings().unwrap().detected.len(), 1);

    let second = fixture.root.path().join(".nvm/versions/node/v24.0.0/bin");
    fs::create_dir_all(&second).unwrap();
    fs::write(
        second.join("node"),
        format!("#!/bin/sh\nexec '{}' \"$@\"\n", fixture.node.display()),
    )
    .unwrap();
    fs::set_permissions(second.join("node"), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(adapter.discover().unwrap_err().contains("Multiple compatible"));
    assert_eq!(adapter.runtime_settings().unwrap().detected.len(), 2);
}

#[test]
fn shared_pi_symlinks_with_distinct_compatible_nodes_remain_ambiguous() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let fixture = Fixture::new();
    let first = fixture.installation("first");
    let second = fixture.root.path().join("second/bin");
    fs::create_dir_all(&second).unwrap();
    symlink(first.join("pi"), second.join("pi")).unwrap();
    fs::write(
        second.join("node"),
        format!("#!/bin/sh\nexec '{}' \"$@\"\n", fixture.node.display()),
    )
    .unwrap();
    fs::set_permissions(second.join("node"), fs::Permissions::from_mode(0o755)).unwrap();
    let adapter = fixture.adapter(&[], vec![first, second]);
    assert!(adapter.discover().unwrap_err().contains("Multiple compatible"));
    assert_eq!(adapter.runtime_settings().unwrap().detected.len(), 2);
}

#[test]
fn an_unreadable_selection_is_not_reported_as_automatic_detection() {
    let fixture = Fixture::new();
    fs::create_dir(fixture.root.path().join("native-runtime.json")).unwrap();
    let adapter = fixture.adapter(&[], vec![]);
    let settings = adapter.runtime_settings().unwrap();
    assert!(settings.selection_error.is_some());
    assert!(adapter.discover().is_err());
}

#[test]
fn settings_do_not_offer_the_same_installation_twice_through_path_aliases() {
    let fixture = Fixture::new();
    let bin = fixture.installation("homebrew");
    let alias = fixture.root.path().join("alias-bin");
    std::os::unix::fs::symlink(&bin, &alias).unwrap();
    let adapter = fixture.adapter(&[&alias], vec![bin.clone()]);
    adapter
        .select_runtime(Some(NativeInstallation {
            executable: bin.join("pi").to_str().unwrap().into(),
            runtime: bin.join("node").to_str().unwrap().into(),
        }))
        .unwrap();
    assert_eq!(adapter.runtime_settings().unwrap().detected.len(), 1);
}

#[test]
#[ignore = "read-only metadata smoke requires a locally installed Pi and compatible Node"]
fn installed_pi_is_discovered_without_shell_initialization() {
    let installed = InstalledPi::default();
    match installed.discover() {
        Ok(tuple) => {
            assert!(Path::new(&tuple.executable).is_absolute());
            assert!(Path::new(&tuple.runtime).is_absolute());
            println!(
                "Pi {}: {}\nNode {}: {}",
                tuple.pi_version, tuple.executable, tuple.runtime_version, tuple.runtime
            );
        }
        Err(error) => {
            assert!(error.contains("Multiple compatible"), "{error}");
            let settings = installed.runtime_settings().unwrap();
            assert!(settings.detected.len() > 1);
            println!("{error}");
            for pair in settings.detected {
                println!("Pi: {}\nNode: {}", pair.executable, pair.runtime);
            }
        }
    }
    assert!(!installed.has_roots());
}

#[test]
fn discovers_nvm_with_a_desktop_path_and_does_not_execute_pi() {
    let fixture = Fixture::new();
    let bin = fixture.installation(".nvm/versions/node/v22.23.4");
    let adapter = fixture.adapter(&[Path::new("/usr/bin"), Path::new("/bin")], vec![]);
    let tuple = adapter.discover().unwrap();
    assert_eq!(Path::new(&tuple.executable), fs::canonicalize(bin.join("pi")).unwrap());
    assert_eq!(Path::new(&tuple.runtime), fs::canonicalize(bin.join("node")).unwrap());
    assert_eq!(tuple.pi_version, "99.0.0-fixture");
    assert!(!adapter.has_roots());
}
