import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from . import measurements
from .measurements import generated_operations, stress_file_samples


class TimedCliTests(unittest.TestCase):
    def test_successful_sample_returns_elapsed_time_and_decoded_output(self):
        with patch.object(measurements.time, "monotonic_ns", side_effect=[100, 1_500_100]):
            sample = measurements.timed_cli(sys.executable, Path("fixture"), ["-c", "print('{\"ok\": true}')"])
        self.assertEqual(sample, (1.5, {"ok": True}))

    def test_failed_sample_reports_cli_stderr(self):
        with self.assertRaisesRegex(RuntimeError, "sample failed"):
            measurements.timed_cli(sys.executable, Path("fixture"), ["-c", "raise SystemExit('sample failed')"])


class CliBudgetTests(unittest.TestCase):
    def test_reads_include_listing_the_busiest_project(self):
        def timed(_cli, _data, arguments, _stdin=None):
            return (900 if arguments == ["ticket", "list", "--project", "PA"] else 1), {}

        with (
            TemporaryDirectory() as directory,
            patch.object(measurements, "prepare_fixture_copy", side_effect=lambda _database, data: data),
            patch.object(measurements, "timed_cli", side_effect=timed),
        ):
            reads, _ = measurements.measure_cli("cli", "fixture", Path(directory), {"cli_read_samples": 2, "cli_write_samples": 0})
        self.assertEqual(reads, [1, 900, 1, 900])


class ResourceSampleTests(unittest.TestCase):
    def test_overlapping_processes_are_sampled_once_in_pid_order(self):
        with (
            patch.object(measurements, "process_descendants", return_value=[9, 3]),
            patch.object(measurements, "forge_owned_processes", return_value=[9, 5]),
            patch.object(measurements, "run") as run,
        ):
            run.return_value.stdout = "1024 1.5\n512 0.5\n512 0\n"
            sample = measurements.resource_sample(5, Path("Forge.app"))
        run.assert_called_once_with(["ps", "-o", "rss=,%cpu=", "-p", "3,5,9"], capture_output=True)
        self.assertEqual(sample, {"memory_mib": 2, "cpu_one_core_percent": 2, "pids": [3, 5, 9]})


class StressSampleTests(unittest.TestCase):
    path = Path("desktop-open/client-0.jsonl")

    def record(self, errors):
        return {
            "fixture_version": "fg-81-v2",
            "seed": 84,
            "mode": "desktop-open",
            "operation": generated_operations(84, 1)[0],
            "accepted": False,
            "note": "synthetic",
            "total_duration_ns": 5_000_999_000,
            "invocations": [
                {"output": {"ok": False, "error": error}}
                for error in errors
            ],
        }

    def test_stress_samples_preserve_mode_client_and_operation_order(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            measurements.write_json(root / "run-manifest.json", {
                "acceptance_workload": True, "fixture_version": "fg-81-v2", "seed": 84,
                "operations_per_mode": 10_000, "clients": 4, "forge_sha256": "cli", "desktop_sha256": "app",
            })
            measurements.write_json(root / "run-status.json", {"passed": True})
            operations = generated_operations(84, 10_000)
            expected = []
            for offset, mode in enumerate(("desktop-closed", "desktop-open")):
                (root / mode).mkdir()
                for client in range(4):
                    with (root / mode / f"client-{client}.jsonl").open("w") as records:
                        for operation in operations[client::4]:
                            duration = offset * 10_000 + operation["index"]
                            record = dict(self.record([]), accepted=True, mode=mode, operation=operation,
                                          total_duration_ns=duration * 1_000_000)
                            print(json.dumps(record), file=records)
                            expected.append(duration)
            samples = measurements.stress_samples(root, "cli", "app", "fg-81-v2", 84)
            self.assertEqual([sample["duration_ms"] for sample in samples], expected)

    def test_every_unsuccessful_invocation_must_be_retryable_contention(self):
        record = self.record([
            {"code": "contention", "retryable": True},
            {"code": "revision_conflict", "retryable": False},
        ])
        with self.assertRaises(RuntimeError):
            stress_file_samples(self.path, [record], [record["operation"]], "fg-81-v2", 84)

    def test_record_mode_must_match_its_directory(self):
        record = self.record([])
        record.update(mode="desktop-closed", accepted=True)
        with self.assertRaisesRegex(RuntimeError, "stress record identity mismatch"):
            stress_file_samples(self.path, [record], [record["operation"]], "fg-81-v2", 84)

    def test_operation_schedule_must_match_the_seeded_generator(self):
        record = self.record([{"code": "contention", "retryable": True}])
        wrong = dict(record["operation"], random=0)
        with self.assertRaises(RuntimeError):
            stress_file_samples(self.path, [record], [wrong], "fg-81-v2", 84)

    def test_total_duration_retains_sub_millisecond_precision(self):
        record = self.record([{"code": "contention", "retryable": True}])
        [sample] = stress_file_samples(self.path, [record], [record["operation"]], "fg-81-v2", 84)
        self.assertEqual(sample["outcome"], "retryable_contention")
        self.assertEqual(sample["duration_ms"], 5_000.999)


if __name__ == "__main__":
    unittest.main()
