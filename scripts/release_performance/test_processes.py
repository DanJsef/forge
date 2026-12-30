from pathlib import Path
import plistlib
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from . import processes


class ForgeOwnedProcessesTests(unittest.TestCase):
    def test_a_release_does_not_own_forge_dev_processes(self):
        with TemporaryDirectory() as directory, patch.object(processes, "run") as run:
            app = Path(directory) / "Forge.app"
            (app / "Contents").mkdir(parents=True)
            (app / "Contents/Info.plist").write_bytes(plistlib.dumps({"CFBundleIdentifier": "dev.danieljosef.forge"}))
            run.return_value.stdout = (
                f"  1 {app}/Contents/MacOS/forge-desktop\n"
                "  2 WebContent dev.danieljosef.forge\n"
                "  3 WebContent dev.danieljosef.forge.dev\n"
                "  4 /usr/bin/other\n"
            )
            self.assertEqual(processes.forge_owned_processes(app), [1, 2])
