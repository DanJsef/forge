use std::{env, fs, path::PathBuf};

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
}
