use std::{env, path::PathBuf, process::ExitCode};

use forge_core::{CreateProject, ForgeStore};

fn main() -> ExitCode {
    let Some(data_dir) = env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: seed_release_smoke DATA_DIR");
        return ExitCode::from(2);
    };

    let result = ForgeStore::initialize(data_dir.join("forge.sqlite3")).and_then(|store| {
        store.create_project(CreateProject {
            request_key: "release-smoke-project".into(),
            name: "Release smoke".into(),
            prefix: "SMOKE".into(),
        })?;
        Ok(())
    });

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("could not seed release smoke storage: {error}");
            ExitCode::FAILURE
        }
    }
}
