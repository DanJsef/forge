import assert from 'node:assert/strict';
import { readdir, readFile } from 'node:fs/promises';

const files = await readdir(new URL('../dist/', import.meta.url), { recursive: true });
assert(files.includes('index.html'), 'Build production output before checking preview exclusion');
assert(!files.some((file) => /preview/i.test(file)), 'Preview entry must not ship');
assert(!files.some((file) => /landing|og\.png/i.test(file)), 'Landing entry must not ship');
const assets = await Promise.all(
  files
    .filter((file) => /\.(html|js|css)$/.test(file))
    .map((file) => readFile(new URL(`../dist/${file}`, import.meta.url), 'utf8')),
);
const output = assets.join('\n');
for (const marker of ['preview-project', 'Reset preview', 'Unknown preview scenario:', '/src/preview/']) {
  assert(!output.includes(marker), `Preview marker shipped: ${marker}`);
}
for (const marker of ['/src/landing/', 'landing-hero', 'The project manager your coding agents work from.']) {
  assert(!output.includes(marker), `Landing marker shipped: ${marker}`);
}
for (const command of ['set_draft_state', 'acknowledge_quit_drafts', 'current_work_groups']) {
  assert(output.includes(command), `Production native boundary missing: ${command}`);
}
console.log(
  'Production build excludes preview entry, fixture payloads and controls; landing page excluded; native boundaries retained.',
);
