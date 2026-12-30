import { readFileSync } from 'node:fs';

const process = (globalThis as typeof globalThis & { process: { cwd(): string } }).process;
const tokens = readFileSync(`${process.cwd()}/src/design/tokens.css`, 'utf8');

function hex(name: string): string {
  const match = tokens.match(new RegExp(`--${name}:\\s*(#[0-9a-fA-F]{6});`));
  if (!match) throw new Error(`Missing six-digit colour token --${name}`);
  return match[1];
}

const channels = (colour: string) => [1, 3, 5].map((offset) => Number.parseInt(colour.slice(offset, offset + 2), 16));

// A tint is its tone at the token's percentage over transparent, composited onto the surface beneath it.
function tint(tone: string, surface: string): string {
  const match = tokens.match(new RegExp(`--tint-${tone}:\\s*color-mix\\(in srgb, var\\(--${tone}\\) (\\d+)%`));
  if (!match) throw new Error(`Missing tint token --tint-${tone}`);
  const share = Number(match[1]) / 100;
  const [top, bottom] = [channels(hex(tone)), channels(surface)];
  return `#${bottom
    .map((value, index) =>
      Math.round(value + (top[index] - value) * share)
        .toString(16)
        .padStart(2, '0'),
    )
    .join('')}`;
}

function luminance(colour: string): number {
  const [red, green, blue] = channels(colour)
    .map((channel) => channel / 255)
    .map((channel) => (channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4));
  return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
}

function contrast(foreground: string, background: string): number {
  const [lighter, darker] = [luminance(foreground), luminance(background)].sort((left, right) => right - left);
  return (lighter + 0.05) / (darker + 0.05);
}

const surfaces = ['surface-sunken', 'surface-base', 'surface-panel', 'surface-raised', 'surface-hover'];

test.each(surfaces.flatMap((surface) => ['text', 'text-muted'].map((text) => [text, surface])))(
  '--%s on --%s meets WCAG AA for normal text',
  (text, surface) => {
    expect(contrast(hex(text), hex(surface))).toBeGreaterThanOrEqual(4.5);
  },
);

test.each(['success', 'warning', 'danger'])('--%s text meets AA on base, raised and its own tint', (tone) => {
  for (const background of [hex('surface-base'), hex('surface-raised'), tint(tone, hex('surface-base'))]) {
    expect(contrast(hex(tone), background)).toBeGreaterThanOrEqual(4.5);
  }
});

test('a hovered or dragged scrollbar thumb stands out 3:1 from the surfaces it scrolls over', () => {
  for (const surface of ['surface-sunken', 'surface-base', 'surface-panel', 'surface-raised'])
    expect(contrast(hex('scrollbar-thumb-active'), hex(surface))).toBeGreaterThanOrEqual(3);
});

test('link and primary button text meet AA', () => {
  expect(contrast(hex('accent-text'), hex('surface-base'))).toBeGreaterThanOrEqual(4.5);
  expect(contrast(hex('surface-sunken'), hex('accent'))).toBeGreaterThanOrEqual(4.5);
  expect(contrast(hex('surface-sunken'), hex('accent-text'))).toBeGreaterThanOrEqual(4.5);
});

test.each(surfaces)('focus and selection accent is visible against --%s', (surface) => {
  expect(contrast(hex('accent'), hex(surface))).toBeGreaterThanOrEqual(3);
});
