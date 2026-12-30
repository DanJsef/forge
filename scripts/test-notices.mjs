import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, test } from 'node:test';

const script = path.join(import.meta.dirname, 'generate-notices.mjs');
let home;
let repo;

function write(file, text) {
  mkdirSync(path.dirname(path.join(home, file)), { recursive: true });
  writeFileSync(path.join(home, file), text);
}

function crate(dir, name, extra = '') {
  write(`${dir}/Cargo.toml`, `[package]\nname = "${name}"\nversion = "1.2.3"\nedition = "2024"\n${extra}`);
  write(`${dir}/src/lib.rs`, '');
}

function npmPackages(packages) {
  write('repo/dist/.vite/license.json', JSON.stringify(packages));
}

function generate() {
  const result = spawnSync(process.execPath, [script], { cwd: repo, encoding: 'utf8' });
  const output = path.join(repo, 'target/third-party-notices.txt');
  return { ...result, notices: existsSync(output) ? readFileSync(output, 'utf8') : null };
}

beforeEach(() => {
  home = mkdtempSync(path.join(tmpdir(), 'forge-notices.'));
  repo = path.join(home, 'repo');
  write('repo/Cargo.toml', '[workspace]\nmembers = ["desktop", "cli"]\nresolver = "2"\n');
  crate(
    'repo/desktop',
    'forge-desktop',
    `[dependencies]
shipped = { path = "../../deps/shipped" }
macros = { path = "../../deps/macros" }
[build-dependencies]
builder = { path = "../../deps/builder" }
[dev-dependencies]
tester = { path = "../../deps/tester" }
`,
  );
  crate('repo/cli', 'forge-cli', '[dependencies]\ncli-only = { path = "../../deps/cli-only" }\n');
  crate('deps/shipped', 'shipped');
  write('deps/shipped/LICENSE-MIT', 'Shipped MIT text');
  write('deps/shipped/LICENSE-APACHE', 'Shipped Apache text');
  crate('deps/cli-only', 'cli-only');
  write('deps/cli-only/COPYING', 'CLI-only text');
  crate('deps/macros', 'macros', '[lib]\nproc-macro = true\n');
  crate('deps/builder', 'builder');
  crate('deps/tester', 'tester');
  write('repo/licences/supplied.json', '{}');
  write('repo/licences/always/icons.txt', 'Icon set text');
  npmPackages([{ name: '@scope/ui', version: '4.5.6', identifier: 'MIT', text: 'UI text' }]);
  const lock = spawnSync('cargo', ['generate-lockfile', '--offline'], { cwd: repo, encoding: 'utf8' });
  assert.equal(lock.status, 0, lock.stderr);
});

afterEach(() => rmSync(home, { recursive: true, force: true }));

test('the notices hold every shipped crate and package, and no build or test tool', () => {
  const { status, stderr, notices } = generate();
  assert.equal(status, 0, stderr);
  for (const expected of [
    'shipped 1.2.3',
    'Shipped MIT text',
    'Shipped Apache text',
    'cli-only 1.2.3',
    'CLI-only text',
    '@scope/ui 4.5.6',
    'UI text',
    'Icon set text',
  ]) {
    assert(notices.includes(expected), `missing: ${expected}`);
  }
  assert.doesNotMatch(notices, /macros|builder|tester|forge-desktop|forge-cli/);
  assert(!existsSync(path.join(repo, 'dist/.vite')), 'the npm licence list must not ship as a second notices file');
});

test('shipped dependencies without a licence text fail the build and are named', () => {
  rmSync(path.join(home, 'deps/cli-only/COPYING'));
  write('deps/cli-only/COPYRIGHT', 'Copyright line only');
  npmPackages([{ name: 'bare-ui', version: '7.8.9', identifier: 'MIT' }]);
  const { status, stderr, notices } = generate();
  assert.equal(status, 1);
  assert.match(stderr, /cli-only@1\.2\.3/);
  assert.match(stderr, /bare-ui@7\.8\.9/);
  assert.doesNotMatch(stderr, /shipped@/);
  assert.equal(notices, null);
});

test('a supplied licence text counts only for the version it was checked for', () => {
  rmSync(path.join(home, 'deps/cli-only/COPYING'));
  write('repo/licences/cli-only.txt', 'Text from upstream');
  write('repo/licences/supplied.json', '{"cli-only@1.2.3": "cli-only.txt"}');
  assert.match(generate().notices, /cli-only 1\.2\.3[^]*Text from upstream/);

  rmSync(path.join(repo, 'target'), { recursive: true });
  npmPackages([]);
  write('repo/licences/supplied.json', '{"cli-only@1.2.2": "cli-only.txt"}');
  const outdated = generate();
  assert.equal(outdated.status, 1);
  assert.match(outdated.stderr, /cli-only@1\.2\.3/);
});
