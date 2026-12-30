import os
import plistlib
import re
from signal import SIGKILL, SIGTERM
import subprocess
import time

from .common import require, run


def forge_owned_processes(app):
    desktop = str(app / "Contents/MacOS/forge-desktop")
    with open(app / "Contents/Info.plist", "rb") as plist:
        identifier = plistlib.load(plist)["CFBundleIdentifier"]
    # A release's identifier is the start of Forge Dev's, whose processes must be left alone.
    helper = re.compile(rf"(?<![\w.-]){re.escape(identifier)}(?![\w.-])")
    result = run(["ps", "ax", "-o", "pid=,command="], capture_output=True)
    owned = []
    for line in result.stdout.splitlines():
        fields = line.strip().split(maxsplit=1)
        if len(fields) == 2 and (desktop in fields[1] or helper.search(fields[1])):
            owned.append(int(fields[0]))
    return owned


def process_descendants(parent):
    found, frontier = [], [parent]
    while frontier:
        result = subprocess.run(["pgrep", "-P", str(frontier.pop())], capture_output=True, text=True)
        children = [int(value) for value in result.stdout.split()]
        found.extend(children)
        frontier.extend(children)
    return found


def process_exists(pid):
    try:
        os.kill(pid, 0)
        return True
    except ProcessLookupError:
        return False


def stop_processes(process_ids):
    signal_processes(process_ids, SIGTERM)
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        if not any(process_exists(pid) for pid in process_ids):
            return
        time.sleep(0.05)
    signal_processes(process_ids, SIGKILL)
    time.sleep(0.05)
    require(not any(process_exists(pid) for pid in process_ids), "could not stop every tracked Forge helper process")


def stop_forge_owned_processes(app):
    signal_processes(forge_owned_processes(app), SIGTERM)
    deadline = time.monotonic() + 5
    while forge_owned_processes(app) and time.monotonic() < deadline:
        time.sleep(0.05)
    signal_processes(forge_owned_processes(app), SIGKILL)
    require(not forge_owned_processes(app), "could not stop every Forge-owned process for a process-cold sample")


def signal_processes(process_ids, signal):
    for pid in process_ids:
        try:
            os.kill(pid, signal)
        except ProcessLookupError:
            pass
