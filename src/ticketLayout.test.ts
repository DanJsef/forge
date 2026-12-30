import { readFileSync } from 'node:fs';

const root = (globalThis as typeof globalThis & { process: { cwd(): string } }).process.cwd();
const css = readFileSync(`${root}/src/styles.css`, 'utf8');

// jsdom has no layout, so these pin the two numbers WebKit measurements depend on.
it('caps the sticky sidebar at the zoomed viewport, since WebKit multiplies 100vh by body zoom', () => {
  expect(css).toMatch(/\.ticket-sidebar \{[^}]*max-height: calc\(100vh \/ var\(--interface-scale, 1\) /);
});

it('stacks the ticket page to one column at a 900px window: 900 - 204px rail - 2 x 24px padding', () => {
  expect(css).toContain('@container (max-width: 648px)');
});

it('also stacks below the 700px breakpoint, where the rail drops and the container widens past 648px', () => {
  const narrow = css.slice(css.indexOf('@media (max-width: 700px)'), css.indexOf('@media (max-width: 480px)'));
  expect(narrow).toContain('.ticket-editor { grid-template-columns: minmax(0, 1fr); grid-template-rows: none; }');
  expect(narrow).toMatch(/\.ticket-editor > \.ticket-sidebar \{[^}]*position: static;/);
});
