import { render, screen, within } from '@testing-library/react';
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

async function openPull(scenario: string, worktree?: string) {
  render(<Preview scenario={scenario} />);
  const navigation = await screen.findByRole('navigation', { name: 'Preview Atlas navigation' });
  await userEvent.click(within(navigation).getByRole('button', { name: 'Git' }));
  await screen.findByRole('region', { name: 'Commit graph' });
  if (worktree) await userEvent.selectOptions(target(), worktree);
  await userEvent.click(pullButton());
  expect(screen.getByRole('dialog', { name: 'Pull' })).toHaveAttribute('aria-modal', 'true');
  return screen.getByRole('region', { name: 'Pull' });
}

const target = () => screen.getByRole('combobox', { name: 'Command worktree' });
const pullButton = () =>
  within(screen.getByRole('group', { name: 'Git commands' })).getByRole('button', { name: /^Pull/ });

const branch = (pull: HTMLElement) => within(pull).getByRole('combobox', { name: 'Remote branch' });
const confirm = (pull: HTMLElement) => within(pull).getByRole('button', { name: 'Pull' });

test('Pull preselects the upstream only on its own remote and shows remote/branch → local branch before acting', async () => {
  const pull = await openPull('git-pull');
  expect(within(pull).getByRole('combobox', { name: 'Remote' })).toHaveDisplayValue('origin');
  expect(branch(pull)).toHaveDisplayValue('main');
  expect(within(pull).getByText('Pull origin/main → main')).toBeVisible();
  expect(confirm(pull).parentElement).toHaveClass('dialog-actions');
  await userEvent.selectOptions(within(pull).getByRole('combobox', { name: 'Remote' }), 'upstream');
  expect(branch(pull)).toHaveDisplayValue('Choose a remote branch');
  expect(confirm(pull)).toBeDisabled();
  expect(within(pull).queryByText(/^Pull upstream\//)).not.toBeInTheDocument();
  await userEvent.selectOptions(branch(pull), 'release');
  expect(within(pull).getByText('Pull upstream/release → main')).toBeVisible();
});

test('a branch without an upstream requires an explicit choice, then a one-off Pull reports the advance', async () => {
  const pull = await openPull('git-pull', 'buoy · tide-buoy');
  expect(branch(pull)).toHaveDisplayValue('Choose a remote branch');
  expect(confirm(pull)).toBeDisabled();
  await userEvent.selectOptions(branch(pull), 'offshore');
  expect(within(pull).getByText('Pull origin/offshore → buoy')).toBeVisible();
  await userEvent.click(confirm(pull));
  expect(await within(pull).findByRole('status')).toHaveTextContent(
    'Fetched origin/offshore. buoy advanced from 65831da to ea573c1.',
  );
  expect(target()).toHaveDisplayValue('buoy · tide-buoy');
  expect(
    within(screen.getByRole('region', { name: 'Commit graph' })).getByRole('button', { name: /ea573c1/ }),
  ).toHaveTextContent(/^buoy origin\/offshore/);
});

test('Pull reports already up to date and a divergence where the fetch succeeded but the local branch did not move', async () => {
  const pull = await openPull('git-pull');
  await userEvent.click(confirm(pull));
  expect(await within(pull).findByRole('status')).toHaveTextContent('Fetched origin/main. main is already up to date.');
  await userEvent.selectOptions(branch(pull), 'offshore');
  await userEvent.click(confirm(pull));
  expect(await within(pull).findByText(/could not fast-forward/)).toHaveTextContent(
    'Fetched origin/offshore, but main could not fast-forward because the branches have diverged. main did not move; nothing was merged or rebased.',
  );
  expect(within(pull).queryByRole('button', { name: /Compare/ })).not.toBeInTheDocument();
});

test('an overwrite refusal says the edits were kept, and a retry is refused again under the same checks', async () => {
  const pull = await openPull('git-pull-dirty', 'buoy · tide-buoy');
  await userEvent.selectOptions(branch(pull), 'offshore');
  await userEvent.click(confirm(pull));
  const refused =
    'Fetched origin/offshore, but fast-forwarding buoy would overwrite local changes. Your edits were kept and buoy did not move.';
  expect(await within(pull).findByText(/would overwrite/)).toHaveTextContent(refused);
  await userEvent.click(confirm(pull));
  expect(await within(pull).findByText(/would overwrite/)).toHaveTextContent(refused);
  expect(
    within(screen.getByRole('region', { name: 'Commit graph' })).getByRole('button', { name: /65831da/ }),
  ).toHaveTextContent(/^buoy origin\/buoy/);
});

test('a remote branch that has not been fetched yet can be typed as the Pull source', async () => {
  const pull = await openPull('git-pull');
  await userEvent.selectOptions(branch(pull), 'Other branch');
  await userEvent.type(within(pull).getByRole('textbox', { name: 'Remote branch name' }), 'hotfix');
  expect(within(pull).getByText('Pull origin/hotfix → main')).toBeVisible();
  await userEvent.click(confirm(pull));
  expect(await within(pull).findByRole('status')).toHaveTextContent(
    'Could not fetch origin/hotfix. Nothing changed locally.',
  );
});

test('a Pull while Local changes is open reads the selected worktree’s lists from Git again', async () => {
  render(<Preview scenario="git-pull" />);
  const navigation = await screen.findByRole('navigation', { name: 'Preview Atlas navigation' });
  await userEvent.click(within(navigation).getByRole('button', { name: 'Git' }));
  await screen.findByRole('region', { name: 'Commit graph' });
  await userEvent.selectOptions(target(), 'buoy · tide-buoy');
  await userEvent.click(screen.getByRole('button', { name: 'Local changes' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Show calibration.md' }));
  expect(screen.getByRole('heading', { name: 'Unstaged · Index → Working files' })).toBeVisible();
  await userEvent.click(pullButton());
  const pull = screen.getByRole('region', { name: 'Pull' });
  await userEvent.selectOptions(branch(pull), 'offshore');
  await userEvent.click(confirm(pull));
  expect(await within(pull).findByRole('status')).toHaveTextContent('buoy advanced');
  expect(await screen.findByRole('heading', { name: 'Select a file' })).toBeVisible();
  expect(await screen.findByRole('button', { name: 'Show calibration.md' })).toBeVisible();
});

test('after the worktree switches to a branch without an upstream, Pull requires an explicit remote branch again', async () => {
  const pull = await openPull('git-pull');
  expect(branch(pull)).toHaveDisplayValue('main');
  await userEvent.keyboard('{Escape}');
  expect(pullButton()).toHaveFocus();
  const graph = screen.getByRole('region', { name: 'Commit graph' });
  await userEvent.click(within(graph).getByRole('button', { name: /5539086/ }));
  await userEvent.click(screen.getByRole('button', { name: 'Create branch' }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Branch name' }), 'fix');
  await userEvent.click(screen.getByRole('button', { name: 'Create and switch /preview/tide (on main)' }));
  expect(await screen.findByText('Created fix; /preview/tide switched from main to fix.')).toBeVisible();
  expect(target()).toHaveDisplayValue('fix · tide');
  await userEvent.click(pullButton());
  const again = screen.getByRole('region', { name: 'Pull' });
  expect(branch(again)).toHaveDisplayValue('Choose a remote branch');
  expect(confirm(again)).toBeDisabled();
  expect(within(again).queryByText(/→ fix$/)).not.toBeInTheDocument();
});

test('Pull opens on Fast-forward only and a diverged Rebase or Merge reports the aborted conflict', async () => {
  const pull = await openPull('git-pull');
  const mode = within(pull).getByRole('combobox', { name: 'Integrate' });
  expect(mode).toHaveValue('fast_forward_only');
  await userEvent.selectOptions(branch(pull), 'offshore');
  await userEvent.selectOptions(mode, 'rebase');
  await userEvent.click(confirm(pull));
  expect(await within(pull).findByRole('status')).toHaveTextContent(
    'Fetched origin/offshore. Rebasing main onto origin/offshore stopped on conflicts in station. Forge aborted the rebase; nothing changed.',
  );
  await userEvent.selectOptions(mode, 'merge');
  await userEvent.click(confirm(pull));
  expect(await within(pull).findByRole('status')).toHaveTextContent(
    'Fetched origin/offshore. Merging origin/offshore into main stopped on conflicts in station. Forge aborted the merge; nothing changed.',
  );
});
