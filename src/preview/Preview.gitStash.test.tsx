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

beforeEach(() => {
  vi.clearAllMocks();
  localStorage.clear();
});
afterEach(() => {
  expect(invoke).not.toHaveBeenCalled();
  expect(listen).not.toHaveBeenCalled();
});

async function openGit() {
  render(<Preview scenario="git-browser" />);
  const navigation = await screen.findByRole('navigation', { name: 'Preview Atlas navigation' });
  await userEvent.click(within(navigation).getByRole('button', { name: 'Git' }));
  await screen.findByRole('region', { name: 'Commit graph' });
}

const stashes = () => screen.getByRole('group', { name: 'Stashes' });
const stashRows = () =>
  within(stashes())
    .queryAllByRole('button', { name: /^(WIP|On) / })
    .map((b) => b.textContent);
const openStashes = async () => {
  const toggle = within(stashes()).getByRole('button', { name: /^Stashes/ });
  if (toggle.getAttribute('aria-expanded') === 'false') await userEvent.click(toggle);
};

test('Stashes is collapsed with a count after Tags, and a stash shows its diff in both display modes', async () => {
  await openGit();
  const sections = screen.getAllByRole('group').filter((g) => g.classList.contains('git-section'));
  expect(sections.map((g) => g.getAttribute('aria-label'))).toEqual([
    'Branches',
    'Remotes',
    'Tags',
    'Stashes',
    'Worktrees',
  ]);
  expect(within(stashes()).getByRole('button', { name: /^Stashes/ })).toHaveAttribute('aria-expanded', 'false');
  expect(within(stashes()).getByRole('button', { name: /^Stashes/ })).toHaveTextContent('1');

  await openStashes();
  await userEvent.click(within(stashes()).getByRole('button', { name: 'On main: half-done tide chart' }));
  const details = await screen.findByRole('region', { name: 'Stash details' });
  await userEvent.click(within(details).getByRole('button', { name: 'Inline' }));
  expect(await within(details).findByText('+tide chart, high water at 06:12')).toBeVisible();
  await userEvent.click(within(details).getByRole('button', { name: 'Side by side' }));
  expect(within(details).getByRole('row', { name: /high water/ })).toBeVisible();
});

test('Stash on selected files stashes them with a message, the toolbar Stash takes the rest, and Delete removes only that stash', async () => {
  await openGit();
  await userEvent.click(screen.getByRole('button', { name: 'Local changes' }));
  const unstaged = await screen.findByRole('region', { name: 'Unstaged' });
  const note = await within(unstaged).findByRole('button', { name: 'Show notes.md' });
  fireEvent.contextMenu(note);
  await userEvent.click(await screen.findByRole('menuitem', { name: 'Stash…' }));
  const sheet = screen.getByRole('dialog', { name: 'Stash' });
  await userEvent.type(within(sheet).getByRole('textbox', { name: 'Message (optional)' }), 'tide note');
  await userEvent.click(within(sheet).getByRole('button', { name: 'Stash' }));
  await within(screen.getByRole('region', { name: 'Unstaged' })).findByRole('button', { name: 'Show sensor.conf' });
  expect(
    within(screen.getByRole('region', { name: 'Unstaged' })).queryByRole('button', { name: 'Show notes.md' }),
  ).toBeNull();

  await userEvent.click(
    within(screen.getByRole('group', { name: 'Git commands' })).getByRole('button', { name: 'Stash' }),
  );
  await userEvent.click(within(screen.getByRole('dialog', { name: 'Stash' })).getByRole('button', { name: 'Stash' }));
  expect(await within(screen.getByRole('region', { name: 'Staged' })).findByText('Nothing staged.')).toBeVisible();
  expect(within(screen.getByRole('region', { name: 'Unstaged' })).getByText('No unstaged changes.')).toBeVisible();

  await openStashes();
  expect(stashRows()).toEqual(['WIP on main', 'On main: tide note', 'On main: half-done tide chart']);
  fireEvent.contextMenu(within(stashes()).getByRole('button', { name: 'On main: tide note' }));
  await userEvent.click(await screen.findByRole('menuitem', { name: 'Delete' }));
  await userEvent.click(
    within(screen.getByRole('dialog', { name: 'Delete stash' })).getByRole('button', { name: 'Delete stash' }),
  );
  await screen.findByText(/Deleted stash On main: tide note/);
  expect(stashRows()).toEqual(['WIP on main', 'On main: half-done tide chart']);
});

test('Apply and Pop run from the stash menu without a sheet and report the result or the conflict', async () => {
  await openGit();
  await openStashes();
  fireEvent.contextMenu(within(stashes()).getByRole('button', { name: 'On main: half-done tide chart' }));
  await userEvent.click(await screen.findByRole('menuitem', { name: 'Apply' }));
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(
    await screen.findByText(
      'The stash conflicts with tide.md in /preview/tide; Apply changed nothing and kept the stash.',
    ),
  ).toBeVisible();

  await userEvent.click(screen.getByRole('button', { name: 'Local changes' }));
  fireEvent.contextMenu(await screen.findByRole('button', { name: 'Show notes.md' }));
  await userEvent.click(await screen.findByRole('menuitem', { name: 'Stash…' }));
  await userEvent.click(within(screen.getByRole('dialog', { name: 'Stash' })).getByRole('button', { name: 'Stash' }));
  await openStashes();
  fireEvent.contextMenu(await within(stashes()).findByRole('button', { name: 'WIP on main' }));
  await userEvent.click(await screen.findByRole('menuitem', { name: 'Pop' }));
  expect(await screen.findByText('Popped stash WIP on main onto /preview/tide.')).toBeVisible();
  expect(
    await within(screen.getByRole('region', { name: 'Unstaged' })).findByRole('button', { name: 'Show notes.md' }),
  ).toBeVisible();
  expect(stashRows()).toEqual(['On main: half-done tide chart']);
});
