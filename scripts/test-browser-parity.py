import hashlib
import importlib.util
import json
import os
import struct
import subprocess
import sys
import tempfile
import unittest
import zlib
from pathlib import Path

spec = importlib.util.spec_from_file_location('browser_parity', Path(__file__).with_name('browser-parity.py'))
workflow = importlib.util.module_from_spec(spec)
spec.loader.exec_module(workflow)


def write_png(path, shade):
    """Write a plain grey PNG at the viewport size the metadata declares."""
    def chunk(kind, data):
        return struct.pack('>I', len(data)) + kind + data + struct.pack('>I', zlib.crc32(kind + data))

    width, height = 1440, 1000
    rows = (b'\0' + bytes([shade]) * width) * height
    path.write_bytes(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', width, height, 8, 0, 0, 0, 0))
                     + chunk(b'IDAT', zlib.compress(rows)) + chunk(b'IEND', b''))


def comparison_metadata(image):
    state = {'viewport': [1440, 1000], 'device_scale': 1, 'text_scale': 1}
    return {'reference': {**state, 'identity': 'prototype/desktop-workflow@fe28634',
                          'state': 'initial list', 'renderer': 'unknown: historical browser version not retained'},
            'candidate': {**state, 'revision': 'b' * 40, 'scenario': 'ticket-details',
                          'url': 'http://127.0.0.1:1435/preview.html?scenario=ticket-details',
                          'renderer': 'Chromium test fixture', 'focus': {'tag': 'BODY'},
                          'scroll': [], 'page_scroll': [0, 0], 'fonts': 'loaded', 'assets': [],
                          'readiness_marker': 'All tickets', 'source_manifest_sha256': 'c' * 64,
                          'image_sha256': hashlib.sha256(image.read_bytes()).hexdigest()},
            'inspection': 'Not inspected', 'differences': 'Pending inspection', 'approval': 'not requested'}


class BrowserParityTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.image = Path(directory.name) / 'list.png'
        self.other_image = Path(directory.name) / 'task.png'
        write_png(self.image, 255)
        write_png(self.other_image, 0)

    def test_equal_dimension_wrong_candidate_is_rejected_before_output_creation(self):
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / 'must-not-exist'
            with self.assertRaisesRegex(ValueError, 'image_sha256'):
                workflow.compare(self.image, self.other_image,
                                 comparison_metadata(self.image), output)
            self.assertFalse(output.exists())

    def test_incomplete_capture_is_rejected_before_output_creation(self):
        image = self.image
        for field in ('url', 'renderer', 'focus', 'scroll', 'page_scroll', 'fonts', 'assets',
                      'readiness_marker', 'source_manifest_sha256'):
            with self.subTest(field=field), tempfile.TemporaryDirectory() as directory:
                metadata = comparison_metadata(image)
                del metadata['candidate'][field]
                output = Path(directory) / 'must-not-exist'
                with self.assertRaisesRegex(ValueError, field):
                    workflow.compare(image, image, metadata, output)
                self.assertFalse(output.exists())

    def test_invalid_capture_state_is_rejected_before_output_creation(self):
        image = self.image
        for field, value in (('renderer', ''), ('readiness_marker', ''), ('fonts', 'loading'),
                             ('focus', None), ('scroll', None), ('page_scroll', []),
                             ('assets', None), ('source_manifest_sha256', 'unknown')):
            with self.subTest(field=field), tempfile.TemporaryDirectory() as directory:
                metadata = comparison_metadata(image)
                metadata['candidate'][field] = value
                output = Path(directory) / 'must-not-exist'
                with self.assertRaisesRegex(ValueError, field):
                    workflow.compare(image, image, metadata, output)
                self.assertFalse(output.exists())

    def test_report_preserves_images_and_never_implies_approval(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            image = self.image
            metadata = comparison_metadata(image)
            workflow.compare(image, image, metadata, root / 'report')
            self.assertEqual((root / 'report/reference.png').read_bytes(), image.read_bytes())
            self.assertIn('mix-blend-mode:difference', (root / 'report/index.html').read_text())
            self.assertEqual(json.loads((root / 'report/manifest.json').read_text())['metadata'], metadata)
            metadata['reference']['viewport'] = [390, 844]
            with self.assertRaisesRegex(ValueError, 'dimensions'):
                workflow.compare(image, image, metadata, root / 'bad')
            self.assertFalse((root / 'bad').exists())

    def test_capture_cli_retains_browser_state_and_source_identity(self):
        # Exercise the CLI/tool boundary; real production rendering is checked separately.
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            image = self.image
            tool = root / 'agent-browser'
            tool.write_text(f'''#!{sys.executable}
import json, shutil, sys
args = sys.argv[4:]
state = {{'url': 'http://127.0.0.1:1435/preview.html?scenario=ticket-details',
'viewport': [1440,1000], 'device_scale': 1, 'text_scale': 1,
'surface': {{'x':0,'y':0,'width':1440,'height':1000}}, 'focus': {{'tag':'BODY'}},
'renderer': 'Chromium test fixture', 'scroll': [], 'page_scroll': [0,0], 'fonts': 'loaded', 'assets': []}}
if args[0] == 'screenshot': shutil.copyfile({str(image)!r}, args[1])
data = {{'result': state}} if args[0] == 'eval' else {{}}
print(json.dumps({{'success': True, 'data': data}}))
''')
            tool.chmod(0o755)
            output = root / 'capture'
            result = subprocess.run([sys.executable, str(Path(__file__).with_name('browser-parity.py')),
                'capture', '--session', 'isolated-test', '--scenario', 'ticket-details',
                '--ready', 'All tickets', '--output', str(output)],
                env={**os.environ, 'PATH': directory + os.pathsep + os.environ['PATH']}, capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            capture = json.loads((output / 'capture.json').read_text())
            self.assertEqual(capture['focus'], {'tag': 'BODY'})
            self.assertEqual(capture['inspection'], 'not inspected')
            self.assertEqual(capture['approval'], 'not requested')
            self.assertEqual(len(capture['source_manifest_sha256']), 64)
            self.assertEqual((output / 'candidate.png').read_bytes(), image.read_bytes())
            metadata = comparison_metadata(image)
            metadata['candidate'] = capture
            workflow.compare(image, output / 'candidate.png', metadata, root / 'report')

    def test_missing_browser_tooling_fails_visibly_without_output(self):
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / 'capture'
            result = subprocess.run([sys.executable, str(Path(__file__).with_name('browser-parity.py')),
                'capture', '--session', 'isolated-test', '--scenario', 'ticket-details',
                '--ready', 'All tickets', '--output', str(output)],
                env={**os.environ, 'PATH': directory}, capture_output=True, text=True)
            self.assertEqual(result.returncode, 1)
            self.assertIn('Missing agent-browser', result.stderr)
            self.assertFalse(output.exists())

    def test_capture_requires_matching_preview_scenario_and_scale(self):
        state = {'url': 'http://127.0.0.1:1435/preview.html?scenario=ticket-details',
                 'viewport': [1440, 1000], 'device_scale': 1, 'text_scale': 1}
        workflow.validate_capture(state, 'ticket-details')
        with self.assertRaisesRegex(ValueError, 'scenario'):
            workflow.validate_capture(state, 'invalid')
        state['device_scale'] = 2
        with self.assertRaisesRegex(ValueError, 'scale'):
            workflow.validate_capture(state, 'ticket-details')


if __name__ == '__main__':
    unittest.main()
