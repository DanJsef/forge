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

async function openLocalChanges() {
  render(<Preview scenario="git-browser" />);
  const navigation = await screen.findByRole('navigation', { name: 'Preview Atlas navigation' });
  await userEvent.click(within(navigation).getByRole('button', { name: 'Git' }));
  await screen.findByRole('region', { name: 'Commit graph' });
  await userEvent.click(screen.getByRole('button', { name: 'Local changes' }));
  return screen.findByRole('region', { name: 'Staged' });
}

const list = (name: 'Staged' | 'Unstaged') => screen.getByRole('region', { name });
const files = (name: 'Staged' | 'Unstaged') =>
  within(list(name))
    .queryAllByRole('button', { name: /^Show / })
    .map((b) => b.textContent);
const show = (name: 'Staged' | 'Unstaged', path: string) =>
  userEvent.click(within(list(name)).getByRole('button', { name: `Show ${path}` }));
const diff = () => screen.getByRole('region', { name: 'Local diff' });
const target = () => screen.getByRole('combobox', { name: 'Command worktree' });

test('Staged and Unstaged show distinct diffs for a partially staged file, including an untracked note, in both display modes', async () => {
  await openLocalChanges();
  expect(files('Staged')).toEqual(['sensor.conf']);
  expect(files('Unstaged')).toEqual(['notes.md', 'sensor.conf']);

  await show('Staged', 'sensor.conf');
  expect(within(diff()).getByText('Staged · HEAD → Index')).toBeVisible();
  // Side by side is the default display, shared with History.
  expect(within(diff()).getByRole('button', { name: 'Side by side' })).toHaveAttribute('aria-pressed', 'true');
  await userEvent.click(within(diff()).getByRole('button', { name: 'Inline' }));
  expect(within(diff()).getByText('-interval = 60')).toBeVisible();
  expect(within(diff()).getByText('+interval = 45')).toBeVisible();
  expect(within(diff()).queryByText('+debug = true')).not.toBeInTheDocument();

  await show('Unstaged', 'sensor.conf');
  expect(within(diff()).getByText('Unstaged · Index → Working files')).toBeVisible();
  expect(within(diff()).getByText('+debug = true')).toBeVisible();
  expect(within(diff()).queryByText('-interval = 60')).not.toBeInTheDocument();
  await userEvent.click(within(diff()).getByRole('button', { name: 'Side by side' }));
  expect(
    within(within(diff()).getByRole('row', { name: /From/ }))
      .getAllByRole('columnheader')
      .map((c) => c.textContent),
  ).toEqual(['From · Index', 'To · Working files']);

  await show('Staged', 'sensor.conf');
  expect(
    within(within(diff()).getByRole('row', { name: /From/ }))
      .getAllByRole('columnheader')
      .map((c) => c.textContent),
  ).toEqual(['From · HEAD', 'To · Index']);
  expect(within(diff()).getByRole('row', { name: /interval = 60/ })).toHaveTextContent('interval = 45');

  await show('Unstaged', 'notes.md');
  await userEvent.click(within(diff()).getByRole('button', { name: 'Inline' }));
  expect(within(diff()).getByText('+remember the tide tables')).toBeVisible();
});

test('staging and unstaging the note, then Commit, records only the staged fix and reports the commit', async () => {
  await openLocalChanges();
  await userEvent.click(within(list('Unstaged')).getByRole('button', { name: 'Stage notes.md' }));
  expect(files('Staged')).toEqual(['notes.md', 'sensor.conf']);
  expect(files('Unstaged')).toEqual(['sensor.conf']);
  await userEvent.click(within(list('Staged')).getByRole('button', { name: 'Unstage notes.md' }));
  expect(files('Staged')).toEqual(['sensor.conf']);
  expect(files('Unstaged')).toEqual(['notes.md', 'sensor.conf']);

  expect(screen.getByText('Commits the 1 staged file on main in /preview/tide')).toBeVisible();
  await userEvent.type(screen.getByRole('textbox', { name: 'Commit message' }), 'Sample every 45 seconds');
  await userEvent.click(screen.getByRole('button', { name: 'Commit' }));
  expect(await screen.findByRole('status', { name: 'Commit result' })).toHaveTextContent(
    /^Committed [0-9a-f]{7} on main\.$/,
  );
  expect(files('Staged')).toEqual([]);
  expect(files('Unstaged')).toEqual(['notes.md', 'sensor.conf']);
  await show('Unstaged', 'sensor.conf');
  await userEvent.click(within(diff()).getByRole('button', { name: 'Inline' }));
  expect(within(diff()).getByText('+debug = true')).toBeVisible();
});

test('staging a whole partially staged file adds its remaining edits; unstaging it leaves it only in Unstaged', async () => {
  await openLocalChanges();
  await userEvent.click(within(list('Unstaged')).getByRole('button', { name: 'Stage sensor.conf' }));
  expect(files('Unstaged')).toEqual(['notes.md']);
  await show('Staged', 'sensor.conf');
  await userEvent.click(within(diff()).getByRole('button', { name: 'Inline' }));
  expect(within(diff()).getByText('+interval = 45')).toBeVisible();
  expect(within(diff()).getByText('+debug = true')).toBeVisible();
  await userEvent.click(within(list('Staged')).getByRole('button', { name: 'Unstage sensor.conf' }));
  expect(files('Staged')).toEqual([]);
  expect(files('Unstaged')).toEqual(['notes.md', 'sensor.conf']);
  await show('Unstaged', 'sensor.conf');
  expect(within(diff()).getByText('+interval = 45')).toBeVisible();
  expect(within(diff()).getByText('+debug = true')).toBeVisible();
});

test('the selected worktree retargets Local changes, staging and Commit, and History keeps its selection', async () => {
  render(<Preview scenario="git-browser" />);
  const navigation = await screen.findByRole('navigation', { name: 'Preview Atlas navigation' });
  await userEvent.click(within(navigation).getByRole('button', { name: 'Git' }));
  const graph = await screen.findByRole('region', { name: 'Commit graph' });
  await userEvent.click(within(graph).getByRole('button', { name: /4ba81b2/ }));
  await userEvent.click(screen.getByRole('button', { name: 'Local changes' }));
  await screen.findByRole('region', { name: 'Staged' });
  await userEvent.selectOptions(target(), 'buoy · tide-buoy');
  expect(await within(list('Unstaged')).findByRole('button', { name: 'Show calibration.md' })).toBeVisible();
  expect(files('Staged')).toEqual([]);
  await userEvent.click(within(list('Unstaged')).getByRole('button', { name: 'Stage calibration.md' }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Commit message' }), 'Calibrate the buoy');
  await userEvent.click(screen.getByRole('button', { name: 'Commit' }));
  expect(await screen.findByRole('status', { name: 'Commit result' })).toHaveTextContent(/on buoy\.$/);

  await userEvent.selectOptions(target(), 'main · tide');
  expect(await within(list('Staged')).findByRole('button', { name: 'Show sensor.conf' })).toBeVisible();
  expect(files('Unstaged')).toEqual(['notes.md', 'sensor.conf']);

  await userEvent.click(screen.getByRole('button', { name: 'History' }));
  expect(
    within(screen.getByRole('region', { name: 'Commit graph' })).getByRole('button', { name: /4ba81b2/ }),
  ).toHaveAttribute('aria-pressed', 'true');
  expect(target()).toHaveDisplayValue('main · tide');
});

test('Commit with nothing staged reports Git’s refusal rather than an ownership warning', async () => {
  await openLocalChanges();
  await userEvent.click(within(list('Staged')).getByRole('button', { name: 'Unstage sensor.conf' }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Commit message' }), 'Nothing');
  await userEvent.click(screen.getByRole('button', { name: 'Commit' }));
  expect(await screen.findByRole('alert')).toHaveTextContent('Git did not commit: nothing added to commit');
  expect(files('Unstaged')).toEqual(['notes.md', 'sensor.conf']);
});

const selected = (name: 'Staged' | 'Unstaged') =>
  within(list(name))
    .queryAllByRole('button', { name: /^Show / })
    .filter((b) => b.getAttribute('aria-pressed') === 'true')
    .map((b) => b.textContent);
const row = (name: 'Staged' | 'Unstaged', path: string) =>
  within(list(name)).getByRole('button', { name: `Show ${path}` });
const menuOf = (name: 'Staged' | 'Unstaged', path: string) => {
  fireEvent.contextMenu(row(name, path));
  return screen.getByRole('menu');
};
const menuLabels = (menu: HTMLElement) =>
  within(menu)
    .getAllByRole('menuitem')
    .map((item) => item.textContent);

test('plain, ⌘ and ⇧ clicks select files per list, and the diff shows the file clicked last', async () => {
  await openLocalChanges();
  await show('Unstaged', 'notes.md');
  expect(selected('Unstaged')).toEqual(['notes.md']);
  fireEvent.click(row('Unstaged', 'sensor.conf'), { metaKey: true });
  expect(selected('Unstaged')).toEqual(['notes.md', 'sensor.conf']);
  expect(within(diff()).getByText('Unstaged · Index → Working files')).toBeVisible();
  await userEvent.click(within(diff()).getByRole('button', { name: 'Inline' }));
  expect(within(diff()).getByText('+debug = true')).toBeVisible();
  fireEvent.click(row('Unstaged', 'notes.md'), { metaKey: true });
  expect(selected('Unstaged')).toEqual(['sensor.conf']);

  // Staged keeps its own selection.
  await show('Staged', 'sensor.conf');
  expect(selected('Staged')).toEqual(['sensor.conf']);
  expect(selected('Unstaged')).toEqual(['sensor.conf']);

  fireEvent.click(row('Unstaged', 'sensor.conf'));
  fireEvent.click(row('Unstaged', 'notes.md'), { shiftKey: true });
  expect(selected('Unstaged')).toEqual(['notes.md', 'sensor.conf']);
  expect(within(diff()).getByText('+remember the tide tables')).toBeVisible();
  await show('Unstaged', 'notes.md');
  expect(selected('Unstaged')).toEqual(['notes.md']);
});

test('Stage all and Unstage all sit in the list headers and move every file', async () => {
  await openLocalChanges();
  await userEvent.click(within(list('Unstaged')).getByRole('button', { name: 'Stage all' }));
  expect(files('Unstaged')).toEqual([]);
  expect(files('Staged')).toEqual(['notes.md', 'sensor.conf']);
  expect(within(list('Unstaged')).getByRole('button', { name: 'Stage all' })).toBeDisabled();
  await userEvent.click(within(list('Staged')).getByRole('button', { name: 'Unstage all' }));
  expect(files('Staged')).toEqual([]);
  expect(files('Unstaged')).toEqual(['notes.md', 'sensor.conf']);
});

test('each list’s menu stages or unstages the whole selection and offers the file actions', async () => {
  await openLocalChanges();
  await show('Unstaged', 'notes.md');
  fireEvent.click(row('Unstaged', 'sensor.conf'), { metaKey: true });
  const unstagedMenu = menuOf('Unstaged', 'sensor.conf');
  expect(menuLabels(unstagedMenu)).toEqual([
    'Stage 2 files',
    'Discard…',
    'Stash…',
    'Reveal in Finder',
    'Open',
    'Copy path',
  ]);
  await userEvent.click(within(unstagedMenu).getByRole('menuitem', { name: 'Stage 2 files' }));
  expect(files('Unstaged')).toEqual([]);
  expect(files('Staged')).toEqual(['notes.md', 'sensor.conf']);

  // Right-clicking a file outside the selection selects just that file.
  const stagedMenu = menuOf('Staged', 'notes.md');
  expect(menuLabels(stagedMenu)).toEqual(['Unstage notes.md', 'Stash…', 'Reveal in Finder', 'Open', 'Copy path']);
  expect(selected('Staged')).toEqual(['notes.md']);
  await userEvent.click(within(stagedMenu).getByRole('menuitem', { name: 'Unstage notes.md' }));
  expect(files('Staged')).toEqual(['sensor.conf']);
  expect(files('Unstaged')).toEqual(['notes.md']);
});

test('Amend loads HEAD’s message, warns that a pushed HEAD will need a forced push, and reports the new commit', async () => {
  await openLocalChanges();
  const amend = screen.getByRole('checkbox', { name: 'Amend the last commit' });
  await userEvent.click(amend);
  expect(screen.getByRole('textbox', { name: 'Commit message' })).toHaveValue('Sample once a minute');
  expect(screen.getByRole('note', { name: 'Amend warning' })).toHaveTextContent(/Push will need the force option/);
  await userEvent.clear(screen.getByRole('textbox', { name: 'Commit message' }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Commit message' }), 'Sample every 45 seconds');
  await userEvent.click(screen.getByRole('button', { name: 'Amend' }));
  expect(await screen.findByRole('status', { name: 'Commit result' })).toHaveTextContent(
    /^Amended HEAD as [0-9a-f]{7} on main\.$/,
  );
  expect(amend).not.toBeChecked();
  expect(files('Staged')).toEqual([]);
  expect(files('Unstaged')).toEqual(['notes.md', 'sensor.conf']);
  // The amended commit is not on the upstream, so amending again needs no warning.
  await userEvent.click(amend);
  expect(screen.getByRole('textbox', { name: 'Commit message' })).toHaveValue('Sample every 45 seconds');
  expect(screen.queryByRole('note', { name: 'Amend warning' })).not.toBeInTheDocument();
});

test('Discard is offered only in Unstaged, names what will be lost, and Cancel changes nothing', async () => {
  await openLocalChanges();
  expect(menuLabels(menuOf('Staged', 'sensor.conf'))).not.toContain('Discard');
  fireEvent.keyDown(document, { key: 'Escape' });
  await show('Unstaged', 'notes.md');
  fireEvent.click(row('Unstaged', 'sensor.conf'), { metaKey: true });
  await userEvent.click(within(menuOf('Unstaged', 'sensor.conf')).getByRole('menuitem', { name: 'Discard…' }));
  const dialog = screen.getByRole('dialog', { name: 'Discard 2 files' });
  expect(dialog).toHaveTextContent('notes.md');
  expect(dialog).toHaveTextContent('sensor.conf');
  expect(dialog).toHaveTextContent((target() as HTMLSelectElement).value);
  expect(dialog).toHaveTextContent('Untracked files are deleted');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  expect(files('Unstaged')).toEqual(['notes.md', 'sensor.conf']);

  await userEvent.click(within(menuOf('Unstaged', 'sensor.conf')).getByRole('menuitem', { name: 'Discard…' }));
  await userEvent.click(
    within(screen.getByRole('dialog', { name: 'Discard 2 files' })).getByRole('button', { name: 'Discard' }),
  );
  expect(files('Unstaged')).toEqual([]);
  expect(files('Staged')).toEqual(['sensor.conf']);
  expect(screen.getByRole('status', { name: 'Commit result' })).toHaveTextContent('Discarded 2 files');
});
