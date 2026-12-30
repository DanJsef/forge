#!/usr/bin/env python3
"""FG-96 removal/caller audit and retained install-seed regression checks."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
RETIRED = (
    'native-tests', 'scripts/run-native-tests.sh', 'scripts/native-test-result.sh',
    'scripts/test-run-native-tests.sh', 'scripts/test-native-test-result.sh',
    'scripts/test-native-live-fixture.sh', 'scripts/build-quiet-parity-report.py',
    'scripts/test-build-quiet-parity-report.py', 'scripts/normalize-quiet-capture.swift',
    'scripts/release_performance/native.py', 'performance-tests/FrameRecorder.swift',
    'performance-tests/ReadFrames.swift', 'crates/forge-core/examples/native_live_fixture.rs',
    'crates/forge-core/examples/native_loop_scenarios',
    'crates/forge-core/examples/native_mixed_scenario',
    'crates/forge-core/examples/native_warning_scenario',
)


class RetiredGuiTests(unittest.TestCase):
    def test_gui_assets_and_public_command_are_absent(self):
        for path in RETIRED:
            with self.subTest(path=path):
                self.assertFalse((ROOT / path).exists())
        self.assertNotIn('test:native', json.loads((ROOT / 'package.json').read_text())['scripts'])

    def test_active_scripts_have_no_retired_callers_or_gui_reservation(self):
        files = [ROOT / 'package.json', *sorted((ROOT / 'scripts').rglob('*'))]
        forbidden = [Path(path).name for path in RETIRED if '.' in Path(path).name]
        forbidden += ['xctestrun', 'FORGE_NATIVE_TEST_', 'FORGE_INSTALL_GUI_EXCLUSIVE',
                      'FORGE_PERFORMANCE_GUI_EXCLUSIVE', 'FORGE_STRESS_GUI_EXCLUSIVE',
                      'release_performance.native']
        for path in files:
            if not path.is_file() or path == Path(__file__).resolve() or '__pycache__' in path.parts:
                continue
            text = path.read_text()
            for token in forbidden:
                with self.subTest(path=path.relative_to(ROOT), token=token):
                    self.assertNotIn(token, text)

    def test_active_release_guides_have_no_retired_gui_requirements(self):
        forbidden = ('FORGE_INSTALL_GUI_EXCLUSIVE', 'FORGE_STRESS_GUI_EXCLUSIVE',
                     'absent GUI confirmation', 'native WebKit checks',
                     'unlocked, exclusively reserved GUI session', 'test:native')
        for name in ('README.md', 'docs/installation.md', 'docs/stress-workload.md'):
            text = ' '.join((ROOT / name).read_text().split())
            for token in forbidden:
                with self.subTest(path=name, token=token):
                    self.assertNotIn(token, text)

    def test_install_project_seed_and_packaged_cli_recipe_use_real_storage(self):
        # Exercise the install verifier's replacement for the removed UI seed.
        with tempfile.TemporaryDirectory(prefix='forge-install-seed.') as directory:
            subprocess.run(['bash', '-c', 'source scripts/release-runtime.sh; forge_seed_release_smoke "$PWD" "$1"',
                            'seed-check', directory], cwd=ROOT, check=True)
            environment = dict(os.environ, FORGE_ENV='test', FORGE_DATA_DIR=directory)
            def cli(*args):
                result = subprocess.run(['cargo', 'run', '--quiet', '--locked', '-p', 'forge-cli', '--', *args],
                                        cwd=ROOT, env=environment, check=True, text=True, capture_output=True)
                value = json.loads(result.stdout)
                self.assertTrue(value['ok'])
                return value['data']
            self.assertEqual(cli('project', 'get', 'SMOKE')['prefix'], 'SMOKE')
            payload = Path(directory) / 'ticket.json'
            payload.write_text('{"title":"Retained ticket","stage":"to-do"}')
            args = ('ticket', 'create', '--project', 'SMOKE', '--input', str(payload), '--request-key', 'fg96-seed')
            first = cli(*args)
            self.assertEqual(first['ticket']['ref'], 'SMOKE-1')
            self.assertTrue(cli(*args)['replayed'])
            self.assertEqual(cli('ticket', 'get', 'SMOKE-1')['title'], 'Retained ticket')


if __name__ == '__main__':
    unittest.main()
