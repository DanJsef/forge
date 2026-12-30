// Writes target/third-party-notices.txt: the licence texts of everything that ships in the app and the CLI.
// Run it from the repository root after `npm run build`; the Tauri build does both.
import { execFileSync } from 'node:child_process';
import { mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';

const OUTPUT = 'target/third-party-notices.txt';
const NPM_LICENCES = 'dist/.vite'; // Vite lists the npm packages it bundled in here (build.license).
const TARGET = 'aarch64-apple-darwin';
const LICENCE_FILE = /^(licen[cs]e|copying|unlicense)(?!.*\.spdx$)/i;
const NOTICE_FILE = /^(copyright|notice)/i;

const readJson = (file) => JSON.parse(readFileSync(file, 'utf8'));
const readText = (file) => readFileSync(file, 'utf8').trim();

function cargo(...args) {
  return execFileSync('cargo', args, { encoding: 'utf8', maxBuffer: 256 * 1024 * 1024 });
}

function crateTexts({ manifest_path, license_file }) {
  const dir = path.dirname(manifest_path);
  const files = readdirSync(dir, { withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => entry.name);
  const licences = new Set(files.filter((file) => LICENCE_FILE.test(file)));
  if (license_file) licences.add(license_file);
  const read = (names) => names.map((file) => readText(path.join(dir, file))).filter(Boolean);
  const texts = read([...licences]);
  // A copyright line or notice alone does not say what the licence allows.
  return texts.length ? [...texts, ...read(files.filter((file) => NOTICE_FILE.test(file)))] : [];
}

function shippedCrates() {
  const { packages, workspace_members } = JSON.parse(cargo('metadata', '--format-version', '1', '--locked'));
  const roots = ['-p', 'forge-desktop', '-p', 'forge-cli'];
  const edges = ['--target', TARGET, '--edges', 'normal,no-proc-macro'];
  const tree = cargo('tree', '--locked', ...roots, ...edges, '--prefix', 'none', '--format', '{p}');
  const shipped = new Set([...tree.matchAll(/^(\S+) v(\S+)/gm)].map(([, name, version]) => `${name}@${version}`));
  return packages
    .filter(({ id, name, version }) => shipped.has(`${name}@${version}`) && !workspace_members.includes(id))
    .map((crate) => ({ name: crate.name, version: crate.version, texts: crateTexts(crate) }));
}

function shippedNpmPackages() {
  return readJson(path.join(NPM_LICENCES, 'license.json')).map(({ name, version, text }) => ({
    name,
    version,
    texts: text ? [text] : [],
  }));
}

const supplied = readJson('licences/supplied.json');
const dependencies = [...shippedCrates(), ...shippedNpmPackages()].map((dependency) => {
  const file = supplied[`${dependency.name}@${dependency.version}`];
  return dependency.texts.length || !file
    ? dependency
    : { ...dependency, texts: [readText(path.join('licences', file))] };
});

const missing = dependencies.filter(({ texts }) => !texts.length);
if (missing.length) {
  console.error('These shipped dependencies have no licence text. Add one from upstream to licences/supplied.json:');
  for (const { name, version } of missing) console.error(`  ${name}@${version}`);
  process.exit(1);
}

// Most crates share a few texts word for word, so each text appears once under everything it covers.
const holders = new Map();
for (const { name, version, texts } of dependencies) {
  for (const text of new Set(texts)) holders.set(text, [...(holders.get(text) ?? []), `${name} ${version}`]);
}
const always = readdirSync('licences/always')
  .sort()
  .map((file) => readText(path.join('licences/always', file)));
const sections = [...holders].map(([text, names]) => `${names.join('\n')}\n\n${text}`);
const intro = 'Forge includes the open-source software below, under the licences that follow each name.';

mkdirSync(path.dirname(OUTPUT), { recursive: true });
writeFileSync(OUTPUT, `${[intro, ...always, ...sections].join(`\n\n${'='.repeat(80)}\n\n`)}\n`);
rmSync(NPM_LICENCES, { recursive: true });
console.log(`Wrote the notices of ${dependencies.length} shipped dependencies to ${OUTPUT}`);
