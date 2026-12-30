#!/usr/bin/env python3
"""Ships a release: version, build, tag, DMG on GitHub, then the Homebrew cask.

The build runs in a temporary worktree, so this checkout changes only once the release is pushed.
What is left to do is read from GitHub, so running it again after a failure finishes the release.
"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
REPOSITORY = 'DanJsef/forge'
TAP = 'git@github.com:DanJsef/homebrew-tap.git'
CASK_SOURCE = 'homebrew/Casks/forge-app.rb'
CASK = 'Casks/forge-app.rb'
# Each place that records Forge's version, and how often. In Cargo.lock, only our own crates have no source.
VERSION_RECORDS = (
    ('Cargo.toml', r'^(version = ")[^"]+(")$', 1),
    ('Cargo.lock', r'(^\[\[package\]\]\nname = "[^"]+"\nversion = ")[^"]+("\n(?!source))', None),
    ('package.json', r'^(  "version": ")[^"]+(")', 1),
    ('package-lock.json', r'^(  "version": "|    "": \{\n      "name": "[^"]+",\n      "version": ")[^"]+(")', 2),
    ('src-tauri/tauri.conf.json', r'^(  "version": ")[^"]+(")', 1),
)


class Stop(Exception):
    """Ends the run with a message for the operator."""


def run(*command, cwd=ROOT):
    """Runs a command whose output the operator sees."""
    if subprocess.run(command, cwd=cwd).returncode != 0:
        raise Stop(f'This failed: {shlex.join(map(str, command))}')


def read(*command, cwd=ROOT):
    result = subprocess.run(command, cwd=cwd, capture_output=True, text=True)
    if result.returncode != 0:
        raise Stop(f'This failed: {shlex.join(map(str, command))}\n{result.stderr.strip()}')
    return result.stdout.strip()


def parse(version):
    if not re.fullmatch(r'(0|[1-9]\d*)(\.(0|[1-9]\d*)){2}', version):
        raise Stop(f'"{version}" is not a version like 1.2.3.')
    return tuple(map(int, version.split('.')))


def check_checkout():
    if read('git', 'status', '--porcelain'):
        raise Stop('There are uncommitted changes. Commit or remove them first.')
    if read('git', 'branch', '--show-current') != 'main':
        raise Stop('This checkout is not on main.')
    read('git', 'fetch', '--quiet', 'origin', 'main')
    if read('git', 'rev-parse', 'HEAD') != read('git', 'rev-parse', 'FETCH_HEAD'):
        raise Stop('This checkout is not the same as main on GitHub. Pull or push first.')


def check_version(version):
    """Returns whether an earlier run already pushed this version's tag."""
    wanted = parse(version)
    refs = read('git', 'ls-remote', '--tags', '--refs', 'origin', 'v*').splitlines()
    names = [ref.split('refs/tags/v')[1] for ref in refs]
    tags = [parse(name) for name in names if re.fullmatch(r'\d+\.\d+\.\d+', name)]
    if tags and wanted < max(tags):
        raise Stop(f'{version} is not newer than the last release, {".".join(map(str, max(tags)))}.')
    recorded = json.loads((ROOT / 'package.json').read_text())['version']
    if wanted < parse(recorded):
        raise Stop(f'{version} is older than {recorded}, the version the source records.')
    return wanted in tags


def github_release(tag):
    result = subprocess.run(['gh', 'release', 'view', tag, '--repo', REPOSITORY, '--json', 'isDraft,assets'],
                            capture_output=True, text=True)
    if result.returncode == 0:
        return json.loads(result.stdout)
    if 'release not found' in result.stderr:
        return None
    raise Stop(f'GitHub did not say whether {tag} is published.\n{result.stderr.strip()}')


def set_version(source, version):
    for name, pattern, expected in VERSION_RECORDS:
        path = source / name
        text, count = re.subn(pattern, rf'\g<1>{version}\g<2>', path.read_text(), flags=re.M)
        if count != expected and (expected or not count):
            raise Stop(f'{name} does not record the version the way this command expects.')
        path.write_text(text)
    if read('git', 'status', '--porcelain', cwd=source):
        read('git', 'commit', '--quiet', '--all', '-m', f'🔖(release): Forge {version}', cwd=source)
    return read('git', 'rev-parse', 'HEAD', cwd=source)


def build(source, dmg_name, output):
    """Builds and verifies the release, and keeps its DMG and logs after the worktree is gone."""
    run('npm', 'ci', cwd=source)
    run('npm', 'run', 'release:macos', cwd=source)
    shutil.rmtree(output, ignore_errors=True)
    output.mkdir(parents=True)
    dmg = output / dmg_name
    shutil.copy(source / 'target/aarch64-apple-darwin/release/bundle/dmg' / dmg_name, dmg)
    logs = source / 'target/release-evidence'
    if logs.exists():
        shutil.copytree(logs, output / 'logs')
    return dmg


def download(tag, dmg_name, directory):
    """The published DMG is the one users get, so an unfinished release takes its checksum from that."""
    read('gh', 'release', 'download', tag, '--repo', REPOSITORY, '--pattern', dmg_name, '--dir', str(directory))
    return directory / dmg_name


def change_cask(tap, commit, version, dmg):
    """Commits the new cask to the local copy of the tap and returns the change, empty if there is none."""
    checksum = hashlib.sha256(dmg.read_bytes()).hexdigest()
    text = read('git', 'show', f'{commit}:{CASK_SOURCE}') + '\n'
    text = re.sub(r'^  version ".*"$', f'  version "{version}"', text, flags=re.M)
    text = re.sub(r'^  sha256 ".*"$', f'  sha256 "{checksum}"', text, flags=re.M)
    cask = tap / CASK
    cask.parent.mkdir(exist_ok=True)
    cask.write_text(text)
    read('git', 'add', CASK, cwd=tap)
    change = read('git', 'diff', '--cached', cwd=tap)
    if change:
        run('brew', 'style', str(cask))
        read('git', 'commit', '--quiet', '-m', f'forge-app {version}', cwd=tap)
    return change


def confirm(steps):
    print('\nThis will become public:\n')
    for number, step in enumerate(steps, 1):
        print(f'  {number}. {step}')
    print('\nType yes to publish: ', end='', flush=True)
    if sys.stdin.readline().strip() != 'yes':
        raise Stop('Not confirmed.')


class Publisher:
    def __init__(self, version, dry_run):
        self.version, self.dry_run = version, dry_run
        self.tag, self.dmg_name = f'v{version}', f'Forge_{version}_aarch64.dmg'
        self.sending = False

    def publish(self, work):
        check_checkout()
        tagged = check_version(self.version)
        read('gh', 'auth', 'status')
        release = github_release(self.tag)
        published = release is not None and not release['isDraft']
        if published and self.dmg_name not in [asset['name'] for asset in release['assets']]:
            raise Stop(f'{self.tag} is published without {self.dmg_name}, and a published release cannot change. '
                       'Publish a newer version.')
        tap = work / 'tap'
        read('git', 'clone', '--quiet', '--depth', '1', TAP, str(tap))

        if tagged:
            print(f'{self.tag} is already on GitHub. Finishing that release.', flush=True)
            read('git', 'fetch', '--quiet', '--no-tags', 'origin', f'refs/tags/{self.tag}')
        commit = read('git', 'rev-parse', 'FETCH_HEAD^{commit}' if tagged else 'HEAD')
        if published:
            dmg = download(self.tag, self.dmg_name, work)
        else:
            commit, dmg = self.build_release(work / 'source', commit, tagged)

        change = change_cask(tap, commit, self.version, dmg)
        if published and not change:
            raise Stop(f'{self.version} is already released.')
        print(f'\nCask change:\n\n{change}\n\nDMG: {dmg}')
        if self.dry_run:
            print('\nDry run: nothing was pushed or uploaded, and no version or tag was kept.')
            return

        confirm(self.steps(commit, dmg, tagged, published))
        if not tagged:
            check_checkout()  # The build took minutes; main may have moved.
        self.sending = True
        if not tagged:
            # Both or neither, and no local tag that a failure would leave behind.
            run('git', 'push', '--atomic', 'origin', f'{commit}:refs/heads/main', f'{commit}:refs/tags/{self.tag}')
            run('git', 'merge', '--quiet', '--ff-only', commit)
        if not published:
            self.upload(dmg)
        run('git', 'push', 'origin', 'HEAD', cwd=tap)
        print(f'\nForge {self.version} is released.')

    def build_release(self, source, commit, tagged):
        read('git', 'worktree', 'add', '--quiet', '--detach', str(source), commit)
        try:
            if not tagged:
                commit = set_version(source, self.version)
            return commit, build(source, self.dmg_name, ROOT / 'target/publish')
        finally:
            subprocess.run(['git', 'worktree', 'remove', '--force', str(source)], cwd=ROOT)

    def upload(self, dmg):
        # A draft is what a failed upload leaves. Nobody could download it, so it can be replaced.
        release = github_release(self.tag)
        if release and not release['isDraft']:
            raise Stop(f'{self.tag} was published in the meantime.')
        if release:
            run('gh', 'release', 'delete', self.tag, '--repo', REPOSITORY, '--yes')
        # gh attaches the DMG to a draft and publishes it afterwards.
        run('gh', 'release', 'create', self.tag, str(dmg), '--repo', REPOSITORY, '--verify-tag',
            '--title', f'Forge {self.version}', '--notes', 'Install with `brew install --cask danjsef/tap/forge-app`.')

    def steps(self, commit, dmg, tagged, published):
        steps = []
        if not tagged:
            origin = read('git', 'config', 'remote.origin.url')
            steps.append(f'Push commit {commit[:12]} to main and as tag {self.tag} to {origin}')
        if not published:
            megabytes = dmg.stat().st_size / 1_000_000
            steps.append(f'Upload {self.dmg_name} ({megabytes:.1f} MB) to '
                         f'https://github.com/{REPOSITORY}/releases as {self.tag}. It can never be replaced.')
        return [*steps, f'Push the cask change above to {TAP}']


def main():
    parser = argparse.ArgumentParser(prog='npm run publish:release --', description='Ship a release of Forge.')
    parser.add_argument('version', help='the new version, such as 1.2.3')
    parser.add_argument('--dry-run', action='store_true', help='build and verify, and publish nothing')
    options = parser.parse_args()
    publisher = Publisher(options.version, options.dry_run)
    try:
        with tempfile.TemporaryDirectory(prefix='forge-publish.') as work:
            publisher.publish(Path(work).resolve())
    except (Stop, OSError, KeyboardInterrupt) as reason:
        print(f'\n{str(reason) or "Interrupted."}', file=sys.stderr)
        if publisher.sending:
            print('The release may be partly published. Users get the previous release until the cask is pushed.\n'
                  f'To finish it, run: npm run publish:release -- {options.version}', file=sys.stderr)
        else:
            print('Nothing was pushed or uploaded.', file=sys.stderr)
        sys.exit(1)


if __name__ == '__main__':
    main()
