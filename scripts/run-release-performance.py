#!/usr/bin/env python3
"""FG-84 release performance coordinator. Uses only disposable storage and exact supplied artifacts."""
import argparse
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import time

from release_performance.common import ROOT, file_inventory, read_json, require, run, sha256, write_json
from release_performance.processes import stop_forge_owned_processes
from release_performance.measurements import measure_cli, measure_resources, stress_samples


def preflight(args, plan):
    canonical = read_json(ROOT / "performance-tests/acceptance-plan.json")
    require(plan == canonical, "the FG-96 non-GUI protocol, sample counts, budgets, and suitability thresholds are fixed")
    require(platform.system() == "Darwin" and platform.machine() == "arm64", "release performance acceptance requires arm64 macOS")
    require(os.environ.get("FORGE_RELEASE_TEST_ACCOUNT") == "1", "run from an isolated disposable macOS test account and set FORGE_RELEASE_TEST_ACCOUNT=1")
    app = args.app.resolve()
    require((app / "Contents/MacOS/forge").is_file() and (app / "Contents/MacOS/forge-desktop").is_file(), "supply the exact packaged Forge.app")
    stop_forge_owned_processes(app)
    return app


def build_harness(evidence, plan):
    run(["cargo", "build", "--locked", "--release", "-p", "forge-performance"])
    performance_binary = ROOT / "target/release/forge-performance"
    fixture = evidence / "fixture-template"
    run([str(performance_binary), "fixture", "--directory", str(fixture), "--seed", str(plan["fixture_seed"])])
    return performance_binary, fixture / "forge.sqlite3"


def write_manifest(evidence, app, plan, stress_evidence, cli_hash, desktop_hash, stamp):
    def command_stdout(command):
        return run(command, capture_output=True).stdout

    app_inventory_path = evidence / "app-inventory.json"
    stress_inventory_path = evidence / "stress-evidence-inventory.json"
    write_json(app_inventory_path, file_inventory(app))
    write_json(stress_inventory_path, file_inventory(stress_evidence))
    write_json(evidence / "run-manifest.json", {
        "timestamp_utc": stamp,
        "commit": command_stdout(["git", "rev-parse", "HEAD"]).strip(),
        "git_status": command_stdout(["git", "status", "--short"]).splitlines(),
        "hardware": command_stdout(["system_profiler", "SPHardwareDataType"]),
        "macos": command_stdout(["sw_vers"]),
        "app": str(app), "cli_sha256": cli_hash, "desktop_sha256": desktop_hash,
        "app_inventory_sha256": sha256(app_inventory_path),
        "stress_evidence_inventory_sha256": sha256(stress_inventory_path),
        "fixture_version": plan["fixture_version"], "fixture_seed": plan["fixture_seed"],
        "measurement_method": "CLI wall clock, exact stress records and process resources; native visible endpoints retired by FG-96", "stress_evidence": str(stress_evidence.resolve()),
    })


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("app", type=Path)
    parser.add_argument("stress_evidence", type=Path)
    parser.add_argument("--plan", type=Path, default=ROOT / "performance-tests/acceptance-plan.json")
    parser.add_argument("--evidence-root", type=Path, default=ROOT / "target/performance-evidence")
    args = parser.parse_args()
    plan = read_json(args.plan)
    app = preflight(args, plan)
    stamp = time.strftime("%Y%m%dT%H%M%SZ", time.gmtime())
    evidence = args.evidence_root / stamp
    evidence.mkdir(parents=True)
    shutil.copy2(args.plan, evidence / "measurement-plan.json")
    write_json(evidence / "acceptance-plan.json", plan["acceptance"])
    performance_binary, fixture_database = build_harness(evidence, plan)

    stop_forge_owned_processes(app)
    cli = app / "Contents/MacOS/forge"
    desktop = app / "Contents/MacOS/forge-desktop"
    reads, writes = measure_cli(cli, fixture_database, evidence / "cli-uncontended", plan)
    cli_hash, desktop_hash = sha256(cli), sha256(desktop)
    samples = {
        "cli_uncontended_read_ms": reads,
        "cli_uncontended_write_ms": writes,
        "contended": stress_samples(
            args.stress_evidence,
            cli_hash,
            desktop_hash,
            plan["fixture_version"],
            plan["fixture_seed"],
        ),
        "idle_resources": measure_resources(desktop, fixture_database, evidence / "idle-resources", plan),
    }
    write_json(evidence / "release-samples.json", samples)
    write_manifest(evidence, app, plan, args.stress_evidence, cli_hash, desktop_hash, stamp)
    result = subprocess.run([str(performance_binary), "evaluate", "--plan", str(evidence / "acceptance-plan.json"), "--samples", str(evidence / "release-samples.json"), "--output", str(evidence / "acceptance.json")])
    print(f"Performance evidence retained at {evidence}")
    return result.returncode


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except Exception as error:
        print(f"release performance failed: {error}", file=sys.stderr)
        raise SystemExit(2)
