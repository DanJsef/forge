import { readFileSync } from 'node:fs';
import { render, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, expect, test } from 'vitest';
import { StyleGuide } from './StyleGuide';

const process = (globalThis as typeof globalThis & { process: { cwd(): string } }).process;
const css = readFileSync(`${process.cwd()}/src/design/components.css`, 'utf8');
const sheet = document.createElement('style');
sheet.textContent = css;
beforeEach(() => document.head.append(sheet));
afterEach(() => sheet.remove());

test('the specimen shows every queue entry state the stylesheet draws', () => {
  const { container } = render(<StyleGuide />);
  const states = [...new Set(css.match(/\.queue-entry(\[[^\]]+\])+/g))];
  expect(states).toContain(".queue-entry[data-drop='before']");
  expect(states.filter((state) => !container.querySelector(state))).toEqual([]);
});

test('queue entry buttons are the shared control height', () => {
  const { container } = render(<StyleGuide />);
  for (const button of container.querySelectorAll('.queue-entry > button')) {
    const { width, height } = getComputedStyle(button);
    expect([width, height]).toEqual(['var(--control-height)', 'var(--control-height)']);
  }
});

test('an entry that cannot start keeps its amber bar while it is the drop target', () => {
  const { container } = render(<StyleGuide />);
  const entry = container.querySelector('.queue-entry[data-attention]')!;
  for (const [drop, line] of [
    ['before', 'inset 0 2px var(--accent)'],
    ['after', 'inset 0 -2px var(--accent)'],
  ]) {
    entry.setAttribute('data-drop', drop);
    const shadow = getComputedStyle(entry).boxShadow;
    expect(shadow).toContain(line);
    expect(shadow).toContain('inset -2px 0 var(--warning)');
  }
});

test('the specimen shows every run state mark the stylesheet draws', () => {
  const { container } = render(<StyleGuide />);
  const states = [...new Set(css.match(/\.state-mark\[[^\]]+\]/g))];
  expect(states).toHaveLength(5);
  expect([...states, ".state-mark[data-state='done']"].filter((state) => !container.querySelector(state))).toEqual([]);
});

test('the specimen shows every conversation look the stylesheet draws', () => {
  const { container } = render(<StyleGuide />);
  const looks = [...new Set(css.match(/\.chat-[a-z]+(\[[^\]]+\])?/g))];
  expect(looks).toContain('.chat-report[data-superseded]');
  expect(looks.filter((look) => !container.querySelector(look))).toEqual([]);
});

test('the specimen shows every tool block look the stylesheet draws', () => {
  const { container } = render(<StyleGuide />);
  const looks = [...new Set(css.match(/\.tool-[a-z]+/g)), ...new Set(css.match(/\[data-kind='[a-z]+'\]/g))];
  expect(looks).toContain('.tool-fold');
  expect(looks).toContain("[data-kind='hunk']");
  expect(looks.filter((look) => !container.querySelector(look))).toEqual([]);
});

test('the specimen shows a tool call left behind by a run that ended', () => {
  render(<StyleGuide />);
  const tools = within(screen.getByRole('region', { name: 'Tool blocks' }));
  expect(tools.getByText('Stopped', { selector: '.chip' })).toBeVisible();
});

test('the specimen shows the status of a failed and a running call alone on its line', () => {
  render(<StyleGuide />);
  const tools = within(screen.getByRole('region', { name: 'Tool blocks' }));
  expect(tools.getByText('Failed', { selector: '.tool-call .chip' })).toBeVisible();
  expect(tools.getByText('Running', { selector: '.tool-call .loading' })).toBeVisible();
});

test('the specimen shows every status of the answer box and text that was never sent', () => {
  render(<StyleGuide />);
  const boxes = within(screen.getByRole('region', { name: 'Answer box' }));
  expect(boxes.getAllByRole('status').map((status) => status.textContent)).toEqual([
    'Pausing',
    'Resuming',
    'Forge cannot confirm the pause',
  ]);
  expect(boxes.getByPlaceholderText('Not sent')).toHaveValue('Hide old traffic tiles.');
});

test('the specimen shows a paused work group card with every reason its Resume was refused', () => {
  render(<StyleGuide />);
  const card = screen.getByRole('article', { name: 'Paused work group card whose Resume was refused' });
  expect(card).toHaveAttribute('data-attention');
  expect(within(card).getByText('Paused')).toHaveClass('chip', { exact: true });
  const request = within(card).getByText('Could not resume').closest('.group-card-request')!;
  expect(request.querySelectorAll('span')).toHaveLength(2);
});

test('the specimen shows a Quiet list with the details of its selected item', () => {
  render(<StyleGuide />);
  const list = screen.getByRole('region', { name: 'Project labels' });
  expect(list).toHaveClass('pane', 'pane-sidebar');
  expect(list.closest('.dense')).toBeNull();
  expect(within(list).getByRole('button', { current: true })).toHaveTextContent('Backend');
  expect(screen.getByRole('region', { name: 'Backend' })).toHaveClass('pane');
});
