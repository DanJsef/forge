use std::{fs, path::PathBuf, process::ExitCode};

use clap::{Parser, Subcommand};
use forge_performance::{AcceptancePlan, ReleaseSamples, evaluate_release, validate_release_plan};
use forge_stress::{create_release_fixture, verify_invariants};
use serde::Serialize;

#[derive(Parser)]
#[command(about = "Prepare and evaluate Forge release performance evidence")]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Fixture {
        #[arg(long)]
        directory: PathBuf,
        #[arg(long, default_value_t = 84)]
        seed: u64,
    },
    Evaluate {
        #[arg(long)]
        plan: PathBuf,
        #[arg(long)]
        samples: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
}

fn main() -> ExitCode {
    match run() {
        Ok(passed) => {
            if passed {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(error) => {
            eprintln!("forge-performance failed: {error}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<bool, String> {
    match Args::parse().command {
        Command::Fixture { directory, seed } => {
            let manifest = create_release_fixture(&directory, seed)?;
            let invariants = verify_invariants(&directory)?;
            write_json(directory.join("performance-fixture.json"), &(manifest, invariants))?;
            Ok(true)
        }
        Command::Evaluate { plan, samples, output } => {
            let plan: AcceptancePlan = read_json(&plan)?;
            validate_release_plan(&plan)?;
            let samples: ReleaseSamples = read_json(&samples)?;
            let report = evaluate_release(&plan, &samples);
            let passed = report.release_passed;
            write_json(output, &report)?;
            Ok(passed)
        }
    }
}

fn read_json<T: serde::de::DeserializeOwned>(path: &PathBuf) -> Result<T, String> {
    let data = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    serde_json::from_slice(&data).map_err(|error| format!("{}: {error}", path.display()))
}

fn write_json(path: PathBuf, value: &impl Serialize) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let data = serde_json::to_vec_pretty(value).map_err(|error| error.to_string())?;
    fs::write(&path, data).map_err(|error| format!("{}: {error}", path.display()))
}
