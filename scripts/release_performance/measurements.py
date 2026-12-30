from collections import defaultdict
import json
from pathlib import Path
import subprocess
import time

from .common import json_lines, read_json, require, run, write_json
from .harness import fixture_environment, invoke_cli, prepare_fixture_copy
from .processes import forge_owned_processes, process_descendants, stop_processes


def measure_cli(cli, fixture_database, output_dir, plan):
    data = prepare_fixture_copy(fixture_database, output_dir / "data")
    reads, writes, raw = [], [], []
    for index in range(plan["cli_read_samples"]):
        for kind, arguments in (("read", ["ticket", "get", "PA-1"]), ("list", ["ticket", "list", "--project", "PA"])):
            elapsed, output = timed_cli(cli, data, arguments)
            reads.append(elapsed)
            raw.append({"kind": kind, "index": index, "duration_ms": elapsed, "stdout": output})
    for index in range(plan["cli_write_samples"]):
        current = invoke_cli(cli, data, ["ticket", "get", "PA-1"])
        require(current.returncode == 0, current.stderr)
        revision = json.loads(current.stdout)["data"]["revision"]
        elapsed, output = timed_cli(cli, data, [
            "ticket", "update", "PA-1", "--input", "-", "--if-revision", revision,
            "--request-key", f"fg-84-cli-{index}",
        ], json.dumps({"description": f"# Uncontended latency sample {index}"}))
        writes.append(elapsed)
        raw.append({"kind": "write", "index": index, "duration_ms": elapsed, "stdout": output})
    write_json(output_dir / "raw.json", raw)
    return reads, writes


def timed_cli(cli, data, arguments, stdin=None):
    started = time.monotonic_ns()
    result = invoke_cli(cli, data, arguments, stdin=stdin)
    elapsed = (time.monotonic_ns() - started) / 1e6
    require(result.returncode == 0, result.stderr)
    return elapsed, json.loads(result.stdout)


def stress_samples(stress_dir, cli_hash, desktop_hash, fixture_version, seed):
    stress_dir = Path(stress_dir)
    manifest = read_json(stress_dir / "run-manifest.json")
    require(manifest["acceptance_workload"], "stress evidence is marked non-acceptance")
    require(
        manifest["fixture_version"] == fixture_version
        and manifest["seed"] == seed
        and manifest["operations_per_mode"] == 10_000
        and manifest["clients"] == 4,
        "stress evidence is not the exact release workload",
    )
    require(
        manifest["forge_sha256"] == cli_hash and manifest["desktop_sha256"] == desktop_hash,
        "stress evidence does not identify the same release executables",
    )
    require(read_json(stress_dir / "run-status.json")["passed"] is True, "stress evidence did not pass")
    client_by_path = {
        stress_dir / mode / f"client-{client}.jsonl": client
        for mode in ("desktop-closed", "desktop-open")
        for client in range(4)
    }
    actual_paths = set(stress_dir.glob("desktop-*/client-*.jsonl"))
    require(actual_paths == client_by_path.keys(), "stress evidence must contain exactly clients 0-3 in desktop-closed and desktop-open")
    operations_by_client = defaultdict(list)
    for operation in generated_operations(seed, 10_000):
        operations_by_client[operation["client"]].append(operation)
    samples = []
    for path, client in sorted(client_by_path.items()):
        records = json_lines(path)
        require(len(records) == 2_500, f"expected 2,500 records in {path}, found {len(records)}")
        samples.extend(stress_file_samples(path, records, operations_by_client[client], fixture_version, seed))
    require(len(samples) == 20_000, f"expected 20,000 stress operation records, found {len(samples)}")
    return samples


def generated_operations(seed, count):
    value = max(seed, 1)
    operations = []
    kinds = [
        (24, "read_ticket"), (39, "list_snapshot"), (59, "update_ticket"),
        (67, "stale_update"), (77, "reparent"), (87, "change_dependency"),
        (92, "trash_or_restore"), (96, "identical_keyed_retry"), (99, "archived_restriction"),
    ]
    for index in range(count):
        value ^= (value << 13) & 0xFFFFFFFFFFFFFFFF
        value ^= value >> 7
        value ^= (value << 17) & 0xFFFFFFFFFFFFFFFF
        value &= 0xFFFFFFFFFFFFFFFF
        bucket = value % 100
        kind = next(name for maximum, name in kinds if bucket <= maximum)
        operations.append({"index": index, "client": index % 4, "kind": kind, "random": value})
    return operations


def stress_file_samples(path, records, expected_operations, fixture_version, seed):
    expected_mode = path.parent.name
    samples = []
    for record, expected_operation in zip(records, expected_operations, strict=True):
        require(
            record["fixture_version"] == fixture_version
            and record["seed"] == seed
            and record["mode"] == expected_mode
            and record["operation"] == expected_operation,
            f"stress record identity mismatch in {path}",
        )
        unsuccessful = [
            invocation.get("output", {}).get("error", {})
            for invocation in record["invocations"]
            if invocation.get("output", {}).get("ok") is not True
        ]
        retryable = bool(unsuccessful) and all(
            error.get("code") == "contention" and error.get("retryable") is True
            for error in unsuccessful
        )
        require(record["accepted"] or retryable, f"unaccepted stress outcome in {path}: {record.get('note')}")
        samples.append({
            "duration_ms": record["total_duration_ns"] / 1_000_000,
            "outcome": "retryable_contention" if retryable else "success",
        })
    return samples


def measure_resources(desktop, fixture_database, output_dir, plan):
    data = prepare_fixture_copy(fixture_database, output_dir / "data")
    environment = fixture_environment(data)
    stdout = (output_dir / "desktop.stdout").open("w")
    stderr = (output_dir / "desktop.stderr").open("w")
    process = subprocess.Popen([str(desktop)], env=environment, stdout=stdout, stderr=stderr)
    tracked_processes = {process.pid}
    try:
        time.sleep(plan["idle_warmup_seconds"])
        samples = []
        for _ in range(plan["idle_resource_samples"]):
            sample = resource_sample(process.pid, desktop.parents[2])
            tracked_processes.update(sample["pids"])
            samples.append(sample)
            time.sleep(plan["idle_resource_interval_seconds"])
        write_json(output_dir / "raw.json", samples)
        return [{"memory_mib": sample["memory_mib"], "cpu_one_core_percent": sample["cpu_one_core_percent"]} for sample in samples]
    finally:
        try:
            if process.poll() is None:
                process.terminate()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=5)
        finally:
            try:
                stop_processes(tracked_processes)
            finally:
                stdout.close()
                stderr.close()


def resource_sample(root_pid, app):
    pids = sorted({root_pid, *process_descendants(root_pid), *forge_owned_processes(app)})
    result = run(["ps", "-o", "rss=,%cpu=", "-p", ",".join(map(str, pids))], capture_output=True)
    rows = [line.split() for line in result.stdout.splitlines() if line.strip()]
    return {
        "memory_mib": sum(float(row[0]) for row in rows) / 1024,
        "cpu_one_core_percent": sum(float(row[1]) for row in rows),
        "pids": pids,
    }
