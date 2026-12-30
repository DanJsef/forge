use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn main() {
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let metadata_path = manifest_dir.join("../../release.env");
    println!("cargo:rerun-if-changed={}", metadata_path.display());

    let metadata = fs::read_to_string(&metadata_path).expect("release.env must be readable");
    let build_id = metadata
        .lines()
        .find_map(|line| line.strip_prefix("BUILD_ID="))
        .filter(|value| !value.is_empty())
        .expect("release.env must define BUILD_ID");
    println!("cargo:rustc-env=FORGE_BUILD_ID={build_id}");

    println!("cargo:rustc-check-cfg=cfg(forge_release)");
    println!("cargo:rerun-if-env-changed=FORGE_BUILD_KIND");
    match env::var("FORGE_BUILD_KIND").as_deref() {
        Ok("release") => println!("cargo:rustc-cfg=forge_release"),
        Err(env::VarError::NotPresent) => describe_source(&manifest_dir),
        other => panic!("FORGE_BUILD_KIND must be \"release\" or unset, not {other:?}"),
    }
}

/// Records the commit a developer build is made from. A source copy without Git has none.
fn describe_source(manifest_dir: &Path) {
    let Some(commit) = git(manifest_dir, &["rev-parse", "--short=12", "HEAD"]) else {
        return;
    };
    println!("cargo:rustc-env=FORGE_BUILD_COMMIT={commit}");
    if let Some(changes) = git(manifest_dir, &["status", "--porcelain"]) {
        println!("cargo:rustc-env=FORGE_BUILD_UNCOMMITTED={}", !changes.is_empty());
    }

    if env::var("PROFILE").as_deref() == Ok("release") {
        // A path that never exists makes Cargo look again on every build.
        println!("cargo:rerun-if-changed=always-describe-the-source");
    } else {
        // shortcut: a debug build notices new commits and edits to this crate only, so tests
        // do not rebuild everything each time; use the release profile for an exact mark.
        println!("cargo:rerun-if-changed=src");
        if let Some(log) = git(manifest_dir, &["rev-parse", "--git-path", "logs/HEAD"]) {
            println!("cargo:rerun-if-changed={log}");
        }
    }
}

fn git(directory: &Path, arguments: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("--no-optional-locks")
        .args(arguments)
        .current_dir(directory)
        // Git hooks set these, and they would point the command elsewhere.
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    output.status.success().then(|| text.trim().to_owned())
}
