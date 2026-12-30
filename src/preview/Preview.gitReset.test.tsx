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

beforeEach(() => vi.clearAllMocks());
afterEach(() => {
  expect(invoke).not.toHaveBeenCalled();
  expect(listen).not.toHaveBeenCalled();
});

async function openGit(scenario = 'git-browser') {
  render(<Preview scenario={scenario} />);
  const navigation = await screen.findByRole('navigation', { name: 'Preview Atlas navigation' });
  await userEvent.click(within(navigation).getByRole('button', { name: 'Git' }));
  await screen.findByRole('region', { name: 'Commit graph' });
}

const graph = () => screen.getByRole('region', { name: 'Commit graph' });
const row = (sha: string) => within(graph()).getByRole('button', { name: new RegExp(sha) });

async function openReset(sha: string, title: string) {
  fireEvent.contextMenu(row(sha));
  await userEvent.click(screen.getByRole('menuitem', { name: 'Reset current branch to here' }));
  return screen.getByRole('dialog', { name: title });
}

test('Reset offers Soft, Mixed (default) and Hard and warns when Push will need force', async () => {
  await openGit();
  let sheet = await openReset('4ba81b2', 'Reset main to 4ba81b2');
  expect(within(sheet).getByRole('radio', { name: /^Mixed/ })).toBeChecked();
  expect(within(sheet).getByRole('radio', { name: /^Soft/ })).toBeVisible();
  expect(within(sheet).getByRole('radio', { name: /^Hard/ })).toBeVisible();
  expect(within(sheet).queryByText(/force/)).not.toBeInTheDocument();
  await userEvent.keyboard('{Escape}');
  sheet = await openReset('bac304d', 'Reset main to bac304d');
  expect(within(sheet).getByText(/Push will then need the force option/)).toBeVisible();
  await userEvent.click(within(sheet).getByRole('button', { name: 'Reset' }));
  expect(await screen.findByText('Reset main from 5539086 to bac304d (mixed).')).toBeVisible();
});

test('Hard asks for confirmation naming the worktree and what is lost', async () => {
  await openGit();
  const sheet = await openReset('4ba81b2', 'Reset main to 4ba81b2');
  await userEvent.click(within(sheet).getByRole('radio', { name: /^Hard/ }));
  await userEvent.click(within(sheet).getByRole('button', { name: 'Reset' }));
  const confirm = within(sheet).getByRole('alertdialog', { name: 'Confirm hard reset' });
  expect(confirm).toHaveTextContent(
    'Staged and unstaged changes in /preview/tide will be lost. Untracked files are kept.',
  );
  await userEvent.click(within(confirm).getByRole('button', { name: 'Reset hard' }));
  expect(await screen.findByText('Reset main from 5539086 to 4ba81b2 (hard).')).toBeVisible();
});

test('On a detached HEAD the sheet resets HEAD only', async () => {
  await openGit('git-detached');
  await userEvent.selectOptions(
    screen.getByRole('combobox', { name: 'Command worktree' }),
    screen.getByRole('option', { name: /detached/ }),
  );
  await openReset('4ba81b2', 'Reset HEAD to 4ba81b2');
});
