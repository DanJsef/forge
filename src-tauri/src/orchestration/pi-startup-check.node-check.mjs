import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync, rmSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import test from 'node:test';

const guard = readFileSync(new URL('./pi-startup-check.mjs', import.meta.url), 'utf8');
function fixture(run) {
  const root = mkdtempSync(join(tmpdir(), 'forge-startup-'));
  try {
    const agent = join(root, 'agent');
    mkdirSync(agent);
    mkdirSync(join(root, 'dist'));
    writeFileSync(join(agent, 'auth.json'), '{}');
    const metadata = {
      name: '@earendil-works/pi-coding-agent',
      version: '1.4.0',
      type: 'module',
      engines: { node: '>=22.19.0' },
    };
    const check = (mode) => {
      writeFileSync(join(root, 'package.json'), JSON.stringify(metadata));
      const output = spawnSync(process.execPath, ['-e', guard, join(root, 'dist/cli.js'), ...(mode ? [mode] : [])], {
        cwd: root,
        encoding: 'utf8',
        timeout: 5000,
      });
      assert.equal(output.status, 0, output.stderr);
      return JSON.parse(output.stdout);
    };
    writeFileSync(join(root, 'dist/cli.js'), 'throw new Error("CLI must not run");');
    writeFileSync(
      join(root, 'dist/config.js'),
      `export const CONFIG_DIR_NAME='.pi'; export const getAgentDir=()=>${JSON.stringify(agent)};`,
    );
    run({ root, agent, metadata, check });
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

test('startup admits the same capabilities under different package version identities', () =>
  fixture(({ metadata, check }) => {
    for (const version of ['1.4.0', '1.5.0', '99.0.0-custom']) {
      metadata.version = version;
      assert.deepEqual(check().problems, []);
    }
  }));

test('metadata discovery checks runtime without importing config or executing the CLI', () =>
  fixture(({ root, metadata, check }) => {
    const marker = join(root, 'unsafe-import');
    writeFileSync(
      join(root, 'dist/config.js'),
      `import fs from 'node:fs'; fs.writeFileSync(${JSON.stringify(marker)}, 'unsafe');`,
    );
    assert.deepEqual(check('--metadata'), { problems: [], pi_version: '1.4.0' });
    assert.equal(existsSync(marker), false);
    metadata.engines.node = '>=999.0.0';
    assert.match(check('--metadata').problems[0], /older than.*runtime requirement/);
    assert.equal(existsSync(marker), false);
  }));

test('familiar package identity cannot bypass missing config and keybinding inspection capabilities', () =>
  fixture(({ root, agent, check }) => {
    const auth = readFileSync(join(agent, 'auth.json'));
    writeFileSync(join(root, 'dist/config.js'), 'export const getAgentDir=42;');
    assert.match(check().problems[0], /getAgentDir\/CONFIG_DIR_NAME/);
    writeFileSync(
      join(root, 'dist/config.js'),
      `export const CONFIG_DIR_NAME='.pi'; export const getAgentDir=()=>${JSON.stringify(agent)};`,
    );
    writeFileSync(join(agent, 'keybindings.json'), '{}');
    mkdirSync(join(root, 'dist/core'));
    for (const source of [
      'export const migrateKeybindingsConfig=42;',
      'export const migrateKeybindingsConfig=()=>({});',
    ]) {
      writeFileSync(join(root, 'dist/core/keybindings.js'), source);
      assert.match(check().problems[0], /keybinding migration inspection is unavailable/);
      assert.equal(readFileSync(join(agent, 'keybindings.json'), 'utf8'), '{}');
      assert.deepEqual(readFileSync(join(agent, 'auth.json')), auth);
    }
  }));
