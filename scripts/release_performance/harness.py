import os
import shutil
import subprocess


def fixture_environment(data):
    environment = os.environ.copy()
    environment.update({"FORGE_ENV": "production", "FORGE_DATA_DIR": str(data)})
    return environment


def invoke_cli(cli, data, args, stdin=None, timeout=10):
    return subprocess.run([str(cli), *args], input=stdin, capture_output=True, text=True, env=fixture_environment(data), timeout=timeout)


def prepare_fixture_copy(fixture_database, directory):
    directory.mkdir(parents=True)
    shutil.copy2(fixture_database, directory / "forge.sqlite3")
    return directory
