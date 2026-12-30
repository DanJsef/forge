import json
import os
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

from .harness import invoke_cli


class HarnessTests(unittest.TestCase):
    def test_cli_inherits_environment_but_uses_fixture_storage(self):
        inherited = {"FORGE_ENV": "development", "FORGE_DATA_DIR": "original", "OTHER": "keep"}
        with patch.dict(os.environ, inherited):
            result = invoke_cli(sys.executable, Path("fixture data"), [
                "-c", "import json, os; print(json.dumps([os.environ[k] for k in ('FORGE_ENV', 'FORGE_DATA_DIR', 'OTHER')]))",
            ])
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(json.loads(result.stdout), ["production", "fixture data", "keep"])
            self.assertEqual(os.environ["FORGE_DATA_DIR"], "original")
