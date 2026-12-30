#!/usr/bin/env python3
"""Check non-GUI performance manifest generation without release campaigns."""
import importlib.util
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location('performance', Path(__file__).with_name('run-release-performance.py'))
performance = importlib.util.module_from_spec(spec)
spec.loader.exec_module(performance)


class PerformanceManifestTests(unittest.TestCase):
    def write_manifest(self, root):
        app, stress, evidence = root / 'Forge.app', root / 'stress', root / 'evidence'
        app.mkdir()
        stress.mkdir()
        (app / 'executable').write_bytes(b'app')
        (stress / 'records.json').write_text('[]')
        performance.write_manifest(evidence, app, {'fixture_version': 'fg-81-v2', 'fixture_seed': 84},
                                   stress, 'cli-hash', 'desktop-hash', 'timestamp')
        return evidence

    def test_manifest_does_not_require_xcode(self):
        def metadata(command, **kwargs):
            if command[0] == 'xcodebuild':
                raise subprocess.CalledProcessError(1, command)
            return subprocess.CompletedProcess(command, 0, stdout='metadata\n')

        with tempfile.TemporaryDirectory() as directory, patch.object(performance, 'run', side_effect=metadata):
            evidence = self.write_manifest(Path(directory))
            manifest = json.loads((evidence / 'run-manifest.json').read_text())
            self.assertNotIn('xcode', manifest)
            self.assertEqual(manifest['commit'], 'metadata')
            self.assertEqual(manifest['git_status'], ['metadata'])
            self.assertEqual(manifest['hardware'], 'metadata\n')
            self.assertEqual(manifest['macos'], 'metadata\n')
            self.assertEqual(manifest['cli_sha256'], 'cli-hash')
            self.assertEqual(manifest['fixture_seed'], 84)
            self.assertEqual(manifest['app_inventory_sha256'], performance.sha256(evidence / 'app-inventory.json'))
            self.assertEqual(manifest['stress_evidence_inventory_sha256'], performance.sha256(evidence / 'stress-evidence-inventory.json'))

    def test_required_metadata_failure_still_aborts_manifest(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            error = subprocess.CalledProcessError(1, ['git', 'rev-parse', 'HEAD'])
            with patch.object(performance, 'run', side_effect=error), self.assertRaises(subprocess.CalledProcessError):
                self.write_manifest(root)
            self.assertFalse((root / 'evidence/run-manifest.json').exists())


if __name__ == '__main__':
    unittest.main()
