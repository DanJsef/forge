#!/usr/bin/env python3
"""Runs the publish command against local repositories, with stand-ins for the build, GitHub and brew."""
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
VERSION_FILES = ('Cargo.toml', 'Cargo.lock', 'package.json', 'package-lock.json', 'src-tauri/tauri.conf.json')
CASK = 'homebrew/Casks/forge-app.rb'
ORIGIN_URL = 'git@github.com:DanJsef/forge.git'
TAP_URL = 'git@github.com:DanJsef/homebrew-tap.git'

NPM = r'''#!/usr/bin/env python3
import json, os, pathlib, sys, uuid
if sys.argv[1:] == ['run', 'release:macos']:
    if os.environ.get('FAIL') == 'build':
        sys.exit('stand-in: verification failed')
    version = json.load(open('package.json'))['version']
    dmg = pathlib.Path(f'target/aarch64-apple-darwin/release/bundle/dmg/Forge_{version}_aarch64.dmg')
    dmg.parent.mkdir(parents=True)
    dmg.write_text(f'{version} {uuid.uuid4()}')  # Every build differs, like a real one.
    with open(os.environ['STATE'] + '/builds', 'a') as builds:
        builds.write(version + '\n')
elif sys.argv[1:] != ['ci']:
    sys.exit(f'stand-in npm: unexpected {sys.argv[1:]}')
'''

# Keeps one folder per release, with a `draft` file while it is not published.
GH = r'''#!/usr/bin/env python3
import json, os, pathlib, shutil, subprocess, sys
state, fail = pathlib.Path(os.environ['STATE']), os.environ.get('FAIL')
args = sys.argv[1:]
if args[:2] == ['auth', 'status']:
    sys.exit(1 if fail == 'auth' else 0)
assert args[args.index('--repo') + 1] == 'DanJsef/forge', args
command, tag = args[1], args[2]
release = state / 'releases' / tag
if command == 'view':
    if fail == 'view':
        sys.exit('stand-in: no network')
    if not release.exists():
        sys.exit('release not found')
    print(json.dumps({'isDraft': (release / 'draft').exists(),
                      'assets': [{'name': p.name} for p in release.glob('*.dmg')]}))
elif command == 'create':
    assert '--verify-tag' in args
    subprocess.run(['git', '--git-dir', os.environ['ORIGIN'], 'rev-parse', '--verify', tag], check=True, stdout=2)
    release.mkdir(parents=True)
    (release / 'draft').touch()
    if fail == 'upload':
        sys.exit('stand-in: upload failed')
    shutil.copy(args[3], release)
    (release / 'draft').unlink()
elif command == 'delete':
    assert (release / 'draft').exists(), 'a published release was deleted'
    shutil.rmtree(release)
elif command == 'download':
    for dmg in release.glob('*.dmg'):
        shutil.copy(dmg, args[args.index('--dir') + 1])
else:
    sys.exit(f'stand-in gh: unexpected {args}')
'''

BREW = '#!/bin/sh\n[ "$FAIL" != style ]\n'


class PublishTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix='forge-publish-test.')
        self.addCleanup(directory.cleanup)
        self.work = Path(directory.name).resolve()
        self.repo, self.origin, self.tap, self.state = (
            self.work / name for name in ('repo', 'origin.git', 'tap.git', 'state'))
        binaries = self.work / 'bin'
        binaries.mkdir()
        self.state.mkdir()
        for name, text in (('npm', NPM), ('gh', GH), ('brew', BREW)):
            (binaries / name).write_text(text)
            (binaries / name).chmod(0o755)
        config = self.work / 'gitconfig'
        config.write_text('[user]\nname = Test\nemail = test@example.invalid\n[init]\ndefaultBranch = main\n'
                          f'[url "{self.origin}"]\ninsteadOf = {ORIGIN_URL}\n'
                          f'[url "{self.tap}"]\ninsteadOf = {TAP_URL}\n')
        self.environment = {key: value for key, value in os.environ.items() if not key.startswith('GIT_')}
        self.environment.update(PATH=f'{binaries}:{os.environ["PATH"]}', STATE=str(self.state),
                                ORIGIN=str(self.origin), GIT_CONFIG_GLOBAL=str(config), GIT_CONFIG_NOSYSTEM='1')
        for bare in (self.origin, self.tap):
            self.git('init', '--quiet', '--bare', str(bare), cwd=self.work)
        for name in (*VERSION_FILES, CASK, 'scripts/publish-release.py'):
            (self.repo / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(ROOT / name, self.repo / name)
        (self.repo / '.gitignore').write_text('/target/\n')
        self.git('init', '--quiet')
        self.git('remote', 'add', 'origin', ORIGIN_URL)
        self.commit('start')
        self.git('push', '--quiet', 'origin', 'main')
        self.recorded = json.loads((ROOT / 'package.json').read_text())['version']
        major, minor, _ = map(int, self.recorded.split('.'))
        self.next, self.after = f'{major}.{minor + 1}.0', f'{major}.{minor + 2}.0'

    def git(self, *arguments, cwd=None):
        return subprocess.run(['git', *arguments], cwd=cwd or self.repo, env=self.environment, check=True,
                              capture_output=True, text=True).stdout.strip()

    def commit(self, message):
        self.git('add', '-A')
        self.git('commit', '--quiet', '-m', message)

    def publish(self, *arguments, answer='yes\n', fail=''):
        result = subprocess.run([str(self.repo / 'scripts/publish-release.py'), *arguments], cwd=self.work,
                                env={**self.environment, 'FAIL': fail}, input=answer, capture_output=True, text=True)
        self.output = result.stdout + result.stderr
        return result.returncode

    def published(self):
        """Everything that left the Mac."""
        return (self.git('for-each-ref', cwd=self.origin), self.git('for-each-ref', cwd=self.tap),
                sorted(str(path) for path in self.state.glob('releases/*/*')))

    def assert_refused(self, reason, *arguments, **options):
        before = self.published()
        self.assertNotEqual(self.publish(*arguments, **options), 0, self.output)
        self.assertIn(reason, self.output)
        self.assertEqual(self.published(), before)
        self.assertEqual(self.git('status', '--porcelain'), '')
        self.assertEqual(self.git('worktree', 'list').count('\n'), 0)

    def builds(self):
        path = self.state / 'builds'
        return path.read_text().split() if path.exists() else []

    def assert_released(self, version):
        self.assertIn(f'v{version}', self.git('tag', cwd=self.origin).split())
        release = self.state / 'releases' / f'v{version}'
        self.assertFalse((release / 'draft').exists())
        dmg = release / f'Forge_{version}_aarch64.dmg'
        cask = self.git('show', 'main:Casks/forge-app.rb', cwd=self.tap)
        self.assertIn(f'version "{version}"', cask)
        self.assertIn(f'sha256 "{hashlib.sha256(dmg.read_bytes()).hexdigest()}"', cask)

    def test_release_sets_every_version_and_ships_the_same_commit_dmg_and_checksum(self):
        self.assertEqual(self.publish(self.next), 0, self.output)
        self.assert_released(self.next)
        self.assertEqual(self.git('rev-parse', f'v{self.next}', cwd=self.origin), self.git('rev-parse', 'HEAD'))
        self.assertEqual(self.git('rev-parse', 'main', cwd=self.origin), self.git('rev-parse', 'HEAD'))
        self.assertEqual(self.git('status', '--porcelain'), '')
        members = json.loads(subprocess.run(
            ['cargo', 'metadata', '--no-deps', '--format-version', '1', '--manifest-path', str(ROOT / 'Cargo.toml')],
            check=True, capture_output=True, text=True).stdout)['packages']
        changes = self.git('diff', '--numstat', 'HEAD~1', 'HEAD').splitlines()
        lines = {name: int(added) for added, _, name in (line.split('\t') for line in changes)}
        self.assertEqual(lines, {'Cargo.toml': 1, 'Cargo.lock': len(members), 'package.json': 1,
                                 'package-lock.json': 2, 'src-tauri/tauri.conf.json': 1})
        lock = (self.repo / 'Cargo.lock').read_text()
        for member in members:
            self.assertIn(f'name = "{member["name"]}"\nversion = "{self.next}"', lock)
        for name in ('package.json', 'package-lock.json', 'src-tauri/tauri.conf.json'):
            self.assertEqual(json.loads((self.repo / name).read_text())['version'], self.next)

    def test_first_release_can_use_the_recorded_version(self):
        self.assertEqual(self.publish(self.recorded), 0, self.output)
        self.assert_released(self.recorded)

    def test_refuses_uncommitted_changes(self):
        (self.repo / 'new-file').touch()
        self.assertNotEqual(self.publish(self.next), 0)
        self.assertIn('uncommitted changes', self.output)
        self.assertEqual(self.builds(), [])

    def test_refuses_away_from_an_up_to_date_main(self):
        self.git('switch', '--quiet', '-c', 'feature')
        self.assert_refused('not on main', self.next)
        self.git('switch', '--quiet', 'main')
        (self.repo / 'unpushed').touch()
        self.commit('unpushed')
        self.assert_refused('not the same as main on GitHub', self.next)
        self.git('push', '--quiet', 'origin', 'main')
        self.git('reset', '--quiet', '--hard', 'HEAD~1')
        self.assert_refused('not the same as main on GitHub', self.next)
        self.assertEqual(self.builds(), [])

    def test_refuses_versions_that_are_not_newer(self):
        self.assert_refused('not a version', 'v1.2')
        self.assert_refused('older than', '0.1.0')
        self.assertEqual(self.publish(self.after), 0, self.output)
        self.assert_refused('already released', self.after)
        self.assert_refused('not newer', self.next)
        self.assertEqual(self.builds(), [self.after])

    def test_nothing_leaves_the_mac_without_a_yes(self):
        for answer in ('no\n', '\n', ''):
            self.assert_refused('Nothing was pushed or uploaded', self.next, answer=answer)
        for named in (f'v{self.next}', f'Forge_{self.next}_aarch64.dmg', ORIGIN_URL, TAP_URL,
                      'https://github.com/DanJsef/forge/releases', f'+  version "{self.next}"'):
            self.assertIn(named, self.output)

    def test_dry_run_builds_and_shows_the_cask_change_and_leaves_nothing(self):
        before, head = self.published(), self.git('rev-parse', 'HEAD')
        self.assertEqual(self.publish(self.next, '--dry-run'), 0, self.output)
        self.assertEqual(self.builds(), [self.next])
        self.assertIn(f'+  version "{self.next}"', self.output)
        self.assertEqual((self.published(), self.git('rev-parse', 'HEAD')), (before, head))
        self.assertEqual((self.git('status', '--porcelain'), self.git('tag')), ('', ''))
        self.assertTrue((self.repo / f'target/publish/Forge_{self.next}_aarch64.dmg').exists())

    def test_failure_before_the_push_publishes_nothing(self):
        for fail in ('auth', 'view', 'build', 'style'):
            with self.subTest(fail=fail):
                self.assert_refused('Nothing was pushed or uploaded', self.next, fail=fail)

    def test_failed_upload_is_finished_by_running_again(self):
        self.assertNotEqual(self.publish(self.next, fail='upload'), 0)
        self.assertIn(f'publish:release -- {self.next}', self.output)
        self.assertEqual(self.git('for-each-ref', cwd=self.tap), '')
        tagged = self.git('rev-parse', f'v{self.next}', cwd=self.origin)
        # Later work on main does not end up in the release.
        (self.repo / 'later').touch()
        self.commit('later')
        self.git('push', '--quiet', 'origin', 'main')
        self.assertEqual(self.publish(self.next), 0, self.output)
        self.assert_released(self.next)
        self.assertEqual(self.git('rev-parse', f'v{self.next}', cwd=self.origin), tagged)

    def test_failed_cask_push_is_finished_without_replacing_the_dmg(self):
        hook = self.tap / 'hooks/pre-receive'
        hook.write_text('#!/bin/sh\nexit 1\n')
        hook.chmod(0o755)
        self.assertNotEqual(self.publish(self.next), 0)
        self.assertIn(f'publish:release -- {self.next}', self.output)
        dmg = self.state / f'releases/v{self.next}/Forge_{self.next}_aarch64.dmg'
        shipped = dmg.read_bytes()
        hook.unlink()
        self.assertEqual(self.publish(self.next), 0, self.output)
        self.assert_released(self.next)
        self.assertEqual(dmg.read_bytes(), shipped)
        self.assertEqual(self.builds(), [self.next])

    def test_published_release_without_its_dmg_needs_a_new_version(self):
        self.assertNotEqual(self.publish(self.next, fail='upload'), 0)
        (self.state / f'releases/v{self.next}/draft').unlink()
        self.assert_refused('Publish a newer version', self.next)


class CaskTests(unittest.TestCase):
    def test_passes_homebrews_style_check(self):
        subprocess.run(['brew', 'style', str(ROOT / CASK)], check=True,
                       env={**os.environ, 'HOMEBREW_NO_AUTO_UPDATE': '1'})

    def test_upgrade_is_cancelled_only_while_a_release_is_open(self):
        script = re.search(r'<<~SH\],\n(.*?)\n\s+SH\n', (ROOT / CASK).read_text(), re.S)[1]
        with tempfile.TemporaryDirectory(prefix='forge-cask-test.') as directory:
            # Only looks at stand-in apps, never at a Forge that is really open here.
            work = Path(directory).resolve()
            script = script.replace('"/Forge.app', f'"{work}/Forge.app')
            self.assertIn(str(work), script)
            source = work / 'app.c'
            # With an argument it runs the check as its own child, like an agent running brew.
            source.write_text('#include <stdlib.h>\n#include <unistd.h>\n#include <stdio.h>\n'
                              'int main(int c, char **v) { if (c > 1) return system(v[1]) != 0;'
                              ' puts("open"); fflush(stdout); sleep(60); }\n')
            for app in ('Forge.app', 'Forge Dev.app'):
                desktop = work / app / 'Contents/MacOS/forge-desktop'
                desktop.parent.mkdir(parents=True)
                subprocess.run(['cc', '-o', str(desktop), str(source)], check=True)

            def check():
                return subprocess.run(['/bin/sh', '-c', script], capture_output=True, text=True)

            self.assertEqual(check().returncode, 0, 'cancelled with nothing open')
            for app, cancelled in (('Forge Dev.app', False), ('Forge.app', True)):
                desktop = work / app / 'Contents/MacOS/forge-desktop'
                with subprocess.Popen([str(desktop)], stdout=subprocess.PIPE) as process:
                    process.stdout.readline()
                    result = check()
                    process.kill()
                self.assertEqual(result.returncode != 0, cancelled, app)
                self.assertEqual('still open' in result.stderr, cancelled, app)
            (work / 'check.sh').write_text(script)
            nested = subprocess.run([str(work / 'Forge.app/Contents/MacOS/forge-desktop'), f'/bin/sh "{work}/check.sh"'],
                                    capture_output=True)
            self.assertNotEqual(nested.returncode, 0, 'missed a release that runs brew itself')


if __name__ == '__main__':
    unittest.main()
