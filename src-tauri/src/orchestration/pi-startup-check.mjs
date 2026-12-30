// Concrete native startup preconditions, before the CLI can initialize or migrate files.
let failure = 'Cannot read installed Pi package metadata. Check the discovered executable and installation.';
/* eslint-disable @typescript-eslint/no-require-imports -- Forge runs this file with `node -e`, which evaluates it as CommonJS. */
const { existsSync, readFileSync, readdirSync, realpathSync } = require('node:fs');
const { dirname, join } = require('node:path');
const { pathToFileURL } = require('node:url');
/* eslint-enable @typescript-eslint/no-require-imports */
(async () => {
  let root = dirname(realpathSync(process.argv[1]));
  while (!existsSync(join(root, 'package.json'))) {
    const parent = dirname(root);
    if (root === parent) throw new Error('Cannot identify installed Pi package');
    root = parent;
  }
  const metadata = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8'));
  if (
    metadata.name !== '@earendil-works/pi-coding-agent' ||
    typeof metadata.version !== 'string' ||
    !metadata.version.trim()
  ) {
    failure = 'The discovered executable has no supported Pi package identity. Check the native installation.';
    throw new Error(failure);
  }
  failure = 'Unsupported native Node runtime requirement. Forge cannot establish safe startup for this installation.';
  const minimum = /^>=(\d+)\.(\d+)\.(\d+)$/.exec(metadata.engines?.node ?? '');
  if (!minimum) throw new Error('Unsupported native Node version requirement');
  const actual = process.versions.node.split('.').map(Number);
  const wanted = minimum.slice(1).map(Number);
  for (let i = 0; i < 3; i++) {
    if (actual[i] > wanted[i]) break;
    if (actual[i] < wanted[i]) {
      failure =
        'The discovered Node is older than the installed Pi runtime requirement. Select a compatible Node in Agent runtimes → Native runtime.';
      throw new Error(failure);
    }
  }
  // Metadata discovery executes no installed package code, including the CLI's --version path.
  if (process.argv[2] === '--metadata') {
    console.log(JSON.stringify({ problems: [], pi_version: metadata.version }));
    return;
  }
  failure =
    'Native read-only configuration discovery is unavailable (getAgentDir/CONFIG_DIR_NAME). Check installed Pi API compatibility.';
  const { getAgentDir, CONFIG_DIR_NAME } = await import(pathToFileURL(join(root, 'dist/config.js')));
  if (typeof getAgentDir !== 'function' || typeof CONFIG_DIR_NAME !== 'string' || !CONFIG_DIR_NAME)
    throw new Error(failure);
  const agent = getAgentDir();
  if (typeof agent !== 'string' || !agent) throw new Error(failure);
  failure =
    'Native configuration could not be inspected read-only. Repair unreadable or malformed native setup in Pi before retrying.';
  const problems = [];
  const readJson = (path) => JSON.parse(readFileSync(path, 'utf8').replace(/^\uFEFF/, ''));
  if (!existsSync(join(agent, 'auth.json'))) {
    problems.push('Native authentication storage is uninitialized; startup would create auth.json');
    if (existsSync(join(agent, 'oauth.json')))
      problems.push('Legacy oauth.json would be migrated into native credentials');
    if (existsSync(join(agent, 'settings.json')) && Object.hasOwn(readJson(join(agent, 'settings.json')), 'apiKeys'))
      problems.push('Legacy settings apiKeys would rewrite native settings/credentials');
  }
  if (
    existsSync(agent) &&
    readdirSync(agent).some((name) => {
      if (!name.endsWith('.jsonl')) return false;
      try {
        // Native migrateSessionsFromAgentRoot skips read/parse/path failures before any effects.
        const firstLine = readFileSync(join(agent, name), 'utf8').split('\n', 1)[0];
        if (!firstLine?.trim()) return false;
        const header = JSON.parse(firstLine);
        if (header.type !== 'session' || !header.cwd) return false;
        const safePath = `--${header.cwd.replace(/^[/\\]/, '').replace(/[/\\:]/g, '-')}--`;
        const destination = join(agent, 'sessions', safePath);
        // Directory creation precedes the native existing-target check; either effect must block.
        return !existsSync(destination) || !existsSync(join(destination, name));
      } catch {
        return false;
      }
    })
  )
    problems.push('Legacy session migration would attempt directory creation or a file move');
  if (['fd', 'rg', 'fd.exe', 'rg.exe'].some((name) => existsSync(join(agent, 'tools', name))))
    problems.push('Legacy managed tool binaries would be moved or removed');
  if (existsSync(join(agent, 'keybindings.json'))) {
    failure =
      'Native read-only keybinding migration inspection is unavailable. Check installed Pi API compatibility before retrying.';
    const { migrateKeybindingsConfig } = await import(pathToFileURL(join(root, 'dist/core/keybindings.js')));
    if (typeof migrateKeybindingsConfig !== 'function') throw new Error(failure);
    const migration = migrateKeybindingsConfig(readJson(join(agent, 'keybindings.json')));
    if (typeof migration?.migrated !== 'boolean') throw new Error(failure);
    if (migration.migrated) problems.push('Legacy keybinding names would rewrite native keybindings');
  }
  for (const base of [agent, join(process.cwd(), CONFIG_DIR_NAME)]) {
    if (existsSync(join(base, 'commands')) && !existsSync(join(base, 'prompts')))
      problems.push('A native commands directory would be renamed to prompts');
  }
  console.log(JSON.stringify({ problems }));
})().catch(() => {
  // Never expose arbitrary native exception text: it may contain credentials or file contents.
  console.log(JSON.stringify({ problems: [failure] }));
});
