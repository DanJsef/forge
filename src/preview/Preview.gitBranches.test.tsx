import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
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

async function openGit() {
  render(<Preview scenario="git-browser" />);
  const navigation = await screen.findByRole('navigation', { name: 'Preview Atlas navigation' });
  await userEvent.click(within(navigation).getByRole('button', { name: 'Git' }));
  await screen.findByRole('region', { name: 'Commit graph' });
}

const graph = () => screen.getByRole('region', { name: 'Commit graph' });
const row = (sha: string) => within(graph()).getByRole('button', { name: new RegExp(sha) });
const sidebar = () => screen.getByRole('complementary', { name: 'Repository' });
const target = () => screen.getByRole('combobox', { name: 'Command worktree' });
const toolbar = () => screen.getByRole('group', { name: 'Git commands' });
const sheet = () => screen.getByRole('dialog', { name: 'Create branch' });
const form = () => within(sheet()).getByRole('form', { name: 'Create branch' });
const result = () => screen.getByRole('status', { name: 'Branch result' });

async function openCreate() {
  const opener = within(toolbar()).getByRole('button', { name: 'Create branch' });
  await userEvent.click(opener);
  return opener;
}

test('Create branch opens a modal sheet that Escape closes, returning focus to the toolbar', async () => {
  await openGit();
  const opener = await openCreate();
  expect(sheet()).toHaveAttribute('aria-modal', 'true');
  expect(within(form()).getByRole('textbox', { name: 'Branch name' })).toHaveFocus();
  // Focus stays inside the sheet.
  await userEvent.tab({ shift: true });
  expect(sheet()).toContainElement(document.activeElement as HTMLElement);
  await userEvent.keyboard('{Escape}');
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  expect(opener).toHaveFocus();
});

test('Create branch at an ordinary commit names only a local ref, sets no upstream and moves no checkout', async () => {
  await openGit();
  await userEvent.click(row('4ba81b2'));
  await openCreate();
  expect(within(form()).getByText('At 4ba81b2 · no upstream')).toBeVisible();
  expect(within(form()).getByRole('textbox', { name: 'Branch name' })).toHaveValue('');
  await userEvent.type(within(form()).getByRole('textbox', { name: 'Branch name' }), 'keep');
  await userEvent.click(within(form()).getByRole('button', { name: 'Create branch' }));
  expect(await screen.findByText('Created keep at 4ba81b2. No checkout moved.')).toBeVisible();
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  expect(row('4ba81b2')).toHaveTextContent(/^keep origin\/main /);
  expect(target()).toHaveDisplayValue('main · tide');
});

test('Create branch from a remote branch suggests an editable local name and tracks it', async () => {
  await openGit();
  await userEvent.click(within(sidebar()).getByRole('button', { name: 'origin/offshore' }));
  await openCreate();
  const name = within(form()).getByRole('textbox', { name: 'Branch name' });
  expect(name).toHaveValue('offshore');
  expect(within(form()).getByText('At ea573c1 · tracks origin/offshore')).toBeVisible();
  await userEvent.clear(name);
  await userEvent.type(name, 'offshore-fix');
  await userEvent.click(within(form()).getByRole('button', { name: 'Create branch' }));
  expect(
    await screen.findByText('Created offshore-fix at ea573c1, tracking origin/offshore. No checkout moved.'),
  ).toBeVisible();
  expect(within(sidebar()).getByRole('button', { name: 'offshore-fix' })).toBeVisible();
});

test('Create and switch names the target worktree before acting and moves only that checkout', async () => {
  await openGit();
  await userEvent.selectOptions(target(), 'buoy · tide-buoy');
  await userEvent.click(row('bf36a10'));
  await openCreate();
  await userEvent.type(within(form()).getByRole('textbox', { name: 'Branch name' }), 'tune');
  await userEvent.click(within(form()).getByRole('button', { name: 'Create and switch /preview/tide-buoy (on buoy)' }));
  expect(await screen.findByText('Created tune; /preview/tide-buoy switched from buoy to tune.')).toBeVisible();
  expect(target()).toHaveDisplayValue('tune · tide-buoy');
  expect(within(target()).getByRole('option', { name: 'main · tide' })).toBeInTheDocument();
});

test('a switch that would overwrite edits keeps them and offers Create branch only', async () => {
  await openGit();
  await userEvent.click(row('bf36a10'));
  await openCreate();
  await userEvent.type(within(form()).getByRole('textbox', { name: 'Branch name' }), 'back');
  await userEvent.click(within(form()).getByRole('button', { name: 'Create and switch /preview/tide (on main)' }));
  expect(
    await within(await within(sheet()).findByRole('status', { name: 'Branch result' })).findByText(
      /back was not created; \/preview\/tide is still on main\. Git refused the switch and your edits were kept/,
    ),
  ).toBeVisible();
  expect(target()).toHaveDisplayValue('main · tide');
  await userEvent.click(within(sheet()).getByRole('button', { name: 'Create branch only' }));
  expect(await screen.findByText('Created back at bf36a10. No checkout moved.')).toBeVisible();
  expect(target()).toHaveDisplayValue('main · tide');
});

test('checking out an existing local branch from its menu acts on the command worktree only', async () => {
  await openGit();
  await userEvent.click(row('4ba81b2'));
  await openCreate();
  await userEvent.type(within(form()).getByRole('textbox', { name: 'Branch name' }), 'keep');
  await userEvent.click(within(form()).getByRole('button', { name: 'Create branch' }));
  await screen.findByText('Created keep at 4ba81b2. No checkout moved.');
  await userEvent.selectOptions(target(), 'buoy · tide-buoy');
  fireEvent.contextMenu(within(sidebar()).getByRole('button', { name: 'keep' }));
  await userEvent.click(screen.getByRole('menuitem', { name: 'Check out' }));
  expect(await screen.findByText('/preview/tide-buoy switched from buoy to keep.')).toBeVisible();
  expect(target()).toHaveDisplayValue('keep · tide-buoy');
  expect(within(target()).getByRole('option', { name: 'main · tide' })).toBeInTheDocument();
});

test('a checkout that would overwrite edits reports that they were kept', async () => {
  await openGit();
  fireEvent.contextMenu(within(sidebar()).getByRole('button', { name: 'harbor' }));
  await userEvent.click(screen.getByRole('menuitem', { name: 'Check out' }));
  await waitFor(() =>
    expect(result()).toHaveTextContent(
      '/preview/tide is still on main. Git refused the switch and your edits were kept: error: Your local changes',
    ),
  );
  expect(result()).not.toHaveTextContent('was not created');
});

test('Shift+Tab from the sheet itself wraps to its last control instead of leaving the sheet', async () => {
  await openGit();
  await openCreate();
  sheet().focus();
  // The sheet's own handler decides; the browser's default move is what it must prevent.
  expect(fireEvent.keyDown(sheet(), { key: 'Tab', shiftKey: true })).toBe(false);
  expect(within(sheet()).getByRole('button', { name: 'Cancel' })).toHaveFocus();
});

test('Merge into current fast-forwards the command worktree and names what moved', async () => {
  await openGit();
  await userEvent.selectOptions(target(), 'buoy · tide-buoy');
  fireEvent.contextMenu(within(sidebar()).getByRole('button', { name: 'origin/offshore' }));
  await userEvent.click(screen.getByRole('menuitem', { name: 'Merge into current' }));
  expect(await screen.findByText('Fast-forwarded buoy from 65831da to ea573c1 (origin/offshore).')).toBeVisible();
});

test('a conflicting merge reports the paths and that nothing changed; a merged branch is up to date', async () => {
  await openGit();
  fireEvent.contextMenu(within(sidebar()).getByRole('button', { name: 'buoy' }));
  await userEvent.click(screen.getByRole('menuitem', { name: 'Merge into current' }));
  expect(
    await screen.findByText(
      'Merging buoy into main stopped on conflicts in sensor.conf. Forge aborted the merge; nothing changed.',
    ),
  ).toBeVisible();
  fireEvent.contextMenu(within(sidebar()).getByRole('button', { name: 'harbor' }));
  await userEvent.click(screen.getByRole('menuitem', { name: 'Merge into current' }));
  expect(await screen.findByText('main already contains harbor. Nothing changed.')).toBeVisible();
});

test('Merge into current is disabled for the current branch itself', async () => {
  await openGit();
  fireEvent.contextMenu(within(sidebar()).getByRole('button', { name: 'main' }));
  expect(screen.getByRole('menuitem', { name: 'Merge into current' })).toBeDisabled();
});

test('Check out on a remote branch creates the tracking branch and switches the command worktree', async () => {
  await openGit();
  await userEvent.selectOptions(target(), 'buoy · tide-buoy');
  fireEvent.contextMenu(within(sidebar()).getByRole('button', { name: 'origin/offshore' }));
  expect(screen.getByRole('menuitem', { name: 'Check out' })).toHaveAttribute(
    'title',
    'Fetch, then check out in /preview/tide-buoy',
  );
  await userEvent.click(screen.getByRole('menuitem', { name: 'Check out' }));
  expect(
    await screen.findByText(
      'Created offshore; /preview/tide-buoy switched from buoy to offshore. offshore is already up to date with origin/offshore.',
    ),
  ).toBeVisible();
  expect(target()).toHaveDisplayValue('offshore · tide-buoy');
});

test('Rebase current onto this reports a conflict as aborted and is disabled for the current branch', async () => {
  await openGit();
  fireEvent.contextMenu(within(sidebar()).getByRole('button', { name: 'main' }));
  expect(screen.getByRole('menuitem', { name: 'Rebase current onto this' })).toBeDisabled();
  await userEvent.keyboard('{Escape}');
  fireEvent.contextMenu(within(sidebar()).getByRole('button', { name: 'buoy' }));
  await userEvent.click(screen.getByRole('menuitem', { name: 'Rebase current onto this' }));
  expect(
    await screen.findByText(
      'Rebasing main onto buoy stopped on conflicts in sensor.conf. Forge aborted the rebase; nothing changed.',
    ),
  ).toBeVisible();
});

test('Rebase current onto this replays the command worktree branch and names what moved', async () => {
  await openGit();
  await userEvent.selectOptions(target(), 'buoy · tide-buoy');
  fireEvent.contextMenu(within(sidebar()).getByRole('button', { name: 'origin/offshore' }));
  await userEvent.click(screen.getByRole('menuitem', { name: 'Rebase current onto this' }));
  expect(await screen.findByText('Rebased buoy onto origin/offshore: 65831da is now ea573c1.')).toBeVisible();
});

test('Check out on a remote branch whose local name is taken opens Create branch tracking it', async () => {
  await openGit();
  fireEvent.contextMenu(within(sidebar()).getByRole('button', { name: 'origin/buoy' }));
  await userEvent.click(screen.getByRole('menuitem', { name: 'Check out' }));
  expect(
    await screen.findByText(
      'A local branch named buoy already exists and does not track origin/buoy. Choose another name.',
    ),
  ).toBeVisible();
  expect(screen.getByRole('dialog', { name: 'Create branch' })).toHaveTextContent('origin/buoy');
});
