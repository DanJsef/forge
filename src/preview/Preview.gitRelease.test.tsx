// FG-144 release walkthroughs at the browser-fixture boundary. Fixtures prove visible
// interaction only — not Git effects, native shortcuts/rendering or live assignment behavior.
import { fireEvent, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { Preview } from './Preview';

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(() => {
    throw new Error('Preview invoked Tauri');
  }),
}));
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(() => {
    throw new Error('Preview subscribed to Tauri');
  }),
}));

// These tests act on sidebar rows, so every section starts expanded here.
const expandGitSections = () =>
  localStorage.setItem(
    'forge.gitSections.v1',
    JSON.stringify({ PV: ['Branches', 'Remotes', 'Worktrees'], TD: ['Branches', 'Remotes', 'Worktrees'] }),
  );
beforeEach(() => {
  vi.clearAllMocks();
  expandGitSections();
});
afterEach(() => {
  expect(invoke).not.toHaveBeenCalled();
  expect(listen).not.toHaveBeenCalled();
});

async function openGit(scenario: string) {
  render(<Preview scenario={scenario} />);
  const navigation = await screen.findByRole('navigation', { name: 'Preview Atlas navigation' });
  await userEvent.click(within(navigation).getByRole('button', { name: 'Git' }));
  return screen.findByRole('region', { name: 'Commit graph' });
}

const graph = () => screen.getByRole('region', { name: 'Commit graph' });
const row = (sha: string) => within(graph()).getByRole('button', { name: new RegExp(sha) });
const details = () => screen.getByRole('region', { name: 'Commit details' });
const diff = () => screen.getByRole('region', { name: 'Diff' });
const target = () => screen.getByRole('combobox', { name: 'Command worktree' });

async function commandClick(element: HTMLElement) {
  const user = userEvent.setup();
  await user.keyboard('{Meta>}');
  await user.click(element);
  await user.keyboard('{/Meta}');
}

test('walkthrough 1: a swapped comparison survives display mode, another worktree’s Local changes and the return to History', async () => {
  await openGit('git-browser');
  expect(target()).toHaveDisplayValue('main · tide');
  await userEvent.click(row('5539086'));
  await commandClick(row('ea573c1'));
  await userEvent.click(within(details()).getByRole('button', { name: 'Swap' }));
  // Side by side is the default display.
  const sides = within(diff()).getByRole('row', { name: /From/ });
  expect(
    within(sides)
      .getAllByRole('columnheader')
      .map((cell) => cell.textContent),
  ).toEqual(['From · ea573c1', 'To · 5539086']);

  await userEvent.click(screen.getByRole('button', { name: 'Local changes' }));
  await screen.findByRole('region', { name: 'Staged' });
  await userEvent.selectOptions(target(), 'buoy · tide-buoy');
  expect(
    await within(screen.getByRole('region', { name: 'Unstaged' })).findByRole('button', {
      name: 'Show calibration.md',
    }),
  ).toBeVisible();

  await userEvent.click(screen.getByRole('button', { name: 'History' }));
  expect(within(row('ea573c1')).getByText('From')).toBeVisible();
  expect(within(row('5539086')).getByText('To')).toBeVisible();
  expect(within(details()).getByRole('heading', { name: 'Compare ea573c1 → 5539086' })).toBeVisible();
  await userEvent.click(within(diff()).getByRole('button', { name: 'Inline' }));
  expect(within(details()).getByText('From ea573c1 → To 5539086')).toBeVisible();
  expect(within(diff()).getByText('-interval = 10')).toBeVisible();
  expect(within(diff()).getByText('+interval = 60')).toBeVisible();
  expect(target()).toHaveDisplayValue('buoy · tide-buoy');
});

test('walkthrough 4: with a running work group, an opened confirmation completes without an ownership warning', async () => {
  await openGit('work-group-streaming');
  fireEvent.contextMenu(screen.getByRole('button', { name: 'harbor' }));
  await userEvent.click(screen.getByRole('menuitem', { name: 'Delete…' }));
  await userEvent.click(screen.getByRole('button', { name: 'Delete harbor' }));
  const confirm = await screen.findByRole('dialog', { name: 'Delete local branch harbor' });
  expect(confirm).not.toHaveTextContent(/work group|assignment|owned|agent/i);
  expect(within(confirm).getByRole('button', { name: 'Delete branch' })).toBeEnabled();
  await userEvent.click(within(confirm).getByRole('button', { name: 'Delete branch' }));
  expect(
    await screen.findByText('Deleted local branch harbor (was bac304d). Remote branches are unchanged.'),
  ).toBeVisible();
  expect(screen.queryByRole('alert')).not.toBeInTheDocument();
});
