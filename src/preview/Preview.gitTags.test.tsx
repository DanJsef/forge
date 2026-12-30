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
    JSON.stringify({
      PV: ['Branches', 'Remotes', 'Tags', 'Worktrees'],
      TD: ['Branches', 'Remotes', 'Tags', 'Worktrees'],
    }),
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
const section = (name: string) => within(sidebar()).getByRole('group', { name });
const result = () => screen.getByRole('status', { name: 'Branch result' });
const groupNames = () =>
  within(sidebar())
    .getAllByRole('group')
    .map((group) => group.getAttribute('aria-label'))
    .filter((name) => ['Branches', 'Remotes', 'Tags', 'Worktrees'].includes(name ?? ''));

test('tags appear in a Tags section after Remotes and as labels on commits the graph already shows', async () => {
  await openGit();
  expect(groupNames()).toEqual(['Branches', 'Remotes', 'Tags', 'Worktrees']);
  const tags = section('Tags');
  expect(within(tags).getByRole('button', { name: /^Tags/ })).toHaveTextContent('Tags2');
  expect(within(tags).getByRole('button', { name: 'v0.1' })).toBeVisible();
  expect(within(tags).getByRole('button', { name: 'v0.0' })).toBeVisible();
  expect(row('bf36a10')).toHaveTextContent(/v0\.1/);
  // v0.0 tags a commit outside the loaded history; no row is added for it.
  expect(within(graph()).queryByRole('button', { name: /7a11e9c/ })).not.toBeInTheDocument();
});

test('Create tag here with a message makes an annotated tag at that commit', async () => {
  await openGit();
  fireEvent.contextMenu(row('65831da'));
  await userEvent.click(screen.getByRole('menuitem', { name: 'Create tag here' }));
  const sheet = screen.getByRole('dialog', { name: 'Create tag' });
  expect(sheet).toHaveTextContent('At 65831da');
  await userEvent.type(within(sheet).getByRole('textbox', { name: 'Tag name' }), 'v1.0');
  await userEvent.type(within(sheet).getByRole('textbox', { name: 'Message (optional)' }), 'First release');
  await userEvent.click(within(sheet).getByRole('button', { name: 'Create tag' }));
  expect(await screen.findByText('Created annotated tag v1.0 at 65831da.')).toBeVisible();
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  expect(row('65831da')).toHaveTextContent(/v1\.0/);
  expect(within(section('Tags')).getByRole('button', { name: 'v1.0' })).toBeVisible();
});

test('the tag menu deletes after a confirmation that the remote tag is unchanged, and copies the name', async () => {
  const user = userEvent.setup();
  await openGit();
  // A tag label on the graph offers the same menu as the sidebar.
  fireEvent.contextMenu(within(row('bf36a10')).getByText('v0.1'));
  await user.click(within(screen.getByRole('menu', { name: 'Tag v0.1' })).getByRole('menuitem', { name: 'Copy name' }));
  expect(await navigator.clipboard.readText()).toBe('v0.1');
  fireEvent.contextMenu(within(section('Tags')).getByRole('button', { name: 'v0.1' }));
  await user.click(screen.getByRole('menuitem', { name: 'Delete' }));
  const confirm = screen.getByRole('dialog', { name: 'Delete tag v0.1' });
  expect(confirm).toHaveTextContent('Delete local tag v0.1 at bf36a10?');
  expect(confirm).toHaveTextContent('The remote tag, if any, is unchanged.');
  await user.click(within(confirm).getByRole('button', { name: 'Delete tag' }));
  expect(await screen.findByText('Deleted local tag v0.1. The remote tag is unchanged.')).toBeVisible();
  expect(result()).toBeVisible();
  expect(within(section('Tags')).queryByRole('button', { name: 'v0.1' })).not.toBeInTheDocument();
  expect(row('bf36a10')).not.toHaveTextContent(/v0\.1/);
});

test('Push to remote sends the tag to the only remote without asking which, and reports a rejection', async () => {
  const user = userEvent.setup();
  await openGit();
  fireEvent.contextMenu(within(section('Tags')).getByRole('button', { name: 'v0.0' }));
  await user.click(screen.getByRole('menuitem', { name: 'Push to remote…' }));
  const sheet = screen.getByRole('dialog', { name: 'Push tag v0.0' });
  expect(within(sheet).queryByRole('combobox')).not.toBeInTheDocument();
  await user.click(within(sheet).getByRole('button', { name: 'Push tag' }));
  expect(await screen.findByText('Pushed tag v0.0 to origin.')).toBeVisible();
  // The preview remote already has a different v0.1.
  fireEvent.contextMenu(within(section('Tags')).getByRole('button', { name: 'v0.1' }));
  await user.click(screen.getByRole('menuitem', { name: 'Push to remote…' }));
  await user.click(
    within(screen.getByRole('dialog', { name: 'Push tag v0.1' })).getByRole('button', { name: 'Push tag' }),
  );
  expect(await screen.findByRole('alert')).toHaveTextContent('origin rejected tag v0.1: [rejected] (already exists)');
});

test('Push to remote asks for the remote when there is more than one', async () => {
  const user = userEvent.setup();
  render(<Preview scenario="git-pull" />);
  const navigation = await screen.findByRole('navigation', { name: 'Preview Atlas navigation' });
  await user.click(within(navigation).getByRole('button', { name: 'Git' }));
  await screen.findByRole('region', { name: 'Commit graph' });
  fireEvent.contextMenu(within(section('Tags')).getByRole('button', { name: 'v0.0' }));
  await user.click(screen.getByRole('menuitem', { name: 'Push to remote…' }));
  const sheet = screen.getByRole('dialog', { name: 'Push tag v0.0' });
  await user.selectOptions(within(sheet).getByRole('combobox', { name: 'Remote' }), 'upstream');
  await user.click(within(sheet).getByRole('button', { name: 'Push tag' }));
  expect(await screen.findByText('Pushed tag v0.0 to upstream.')).toBeVisible();
});

test('Check out on a tag detaches the command worktree at the tag’s commit, like Check out on a commit', async () => {
  const user = userEvent.setup();
  await openGit();
  // The clean worktree is the command worktree, as for Check out on a commit.
  await user.selectOptions(screen.getByRole('combobox', { name: 'Command worktree' }), 'buoy · tide-buoy');
  fireEvent.contextMenu(within(section('Tags')).getByRole('button', { name: 'v0.1' }));
  await user.click(screen.getByRole('menuitem', { name: 'Check out' }));
  expect(await screen.findByText(/\/preview\/tide-buoy is now on a detached HEAD at bf36a10/)).toBeVisible();
});
