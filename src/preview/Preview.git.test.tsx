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

async function openGit(scenario: string) {
  render(<Preview scenario={scenario} />);
  const navigation = await screen.findByRole('navigation', { name: 'Preview Atlas navigation' });
  await userEvent.click(within(navigation).getByRole('button', { name: 'Git' }));
  return navigation;
}

const graph = () => screen.getByRole('region', { name: 'Commit graph' });
const row = (sha: string) => within(graph()).getByRole('button', { name: new RegExp(sha) });
const details = () => screen.getByRole('region', { name: 'Commit details' });
const diff = () => screen.getByRole('region', { name: 'Diff' });
const target = () => screen.getByRole('combobox', { name: 'Command worktree' });
const toolbar = () => screen.getByRole('group', { name: 'Git commands' });
const sidebar = () => screen.getByRole('complementary', { name: 'Repository' });
const section = (name: string) => within(sidebar()).getByRole('group', { name });
const texts = (elements: HTMLElement[]) => elements.map((element) => element.textContent);
const sides = () => texts(within(within(diff()).getByRole('row', { name: /From/ })).getAllByRole('columnheader'));
const cells = (text: RegExp) => texts(within(within(diff()).getByRole('row', { name: text })).getAllByRole('cell'));

test('Git without a saved repository explains it and leads to Project settings instead of opening a repository', async () => {
  await openGit('ticket-list');
  expect(
    await screen.findByText('No repository is saved for this project. Choose one in Project settings.'),
  ).toBeVisible();
  expect(screen.queryByRole('region', { name: 'Commit graph' })).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Refresh' })).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: 'Open Project settings' }));
  expect(
    await within(screen.getByRole('navigation', { name: 'Breadcrumb' })).findByText('Project settings'),
  ).toHaveAttribute('aria-current', 'page');
  expect(screen.getByRole('button', { name: 'Repository' })).toHaveAttribute('aria-current', 'page');
  await waitFor(() => expect(screen.getByLabelText('Local Git repository root')).toHaveFocus());
});

test('Git and Work groups start with the shared breadcrumb bar, its project switch and command palette', async () => {
  const navigation = await openGit('git-browser');
  await screen.findByRole('region', { name: 'Commit graph' });
  const bar = () => {
    const [palette] = screen.getAllByRole('button', { name: 'Open command palette' });
    expect(screen.getAllByRole('button', { name: 'Open command palette' })).toHaveLength(1);
    return palette.parentElement!;
  };
  expect(within(bar()).getByRole('button', { name: 'Switch project' })).toHaveTextContent('Preview Atlas');
  expect(bar()).toHaveTextContent(/\/Git⌘ K$/);
  await userEvent.click(within(navigation).getByRole('button', { name: 'Work groups' }));
  await waitFor(() =>
    expect(bar()).toHaveTextContent(/\/Work groups0 of 1 working · 0 need attention · 0 queuedQueue work group⌘ K$/),
  );
});

test('the toolbar holds Fetch, Pull, Push with its ahead count, Stash, the command worktree, Create branch and Refresh', async () => {
  const navigation = await openGit('git-browser');
  expect(within(navigation).getByRole('button', { name: 'Git' })).toHaveAttribute('aria-current', 'page');
  await screen.findByRole('region', { name: 'Commit graph' });
  // main is one commit ahead of origin/main and not behind it.
  expect(texts(within(toolbar()).getAllByRole('button'))).toEqual([
    'Fetch',
    'Pull',
    'Push1 ahead',
    'Stash',
    'Create branch',
    'Refresh',
  ]);
  expect(within(toolbar()).getByText('tide')).toBeVisible();
  expect(texts(within(target()).getAllByRole('option'))).toEqual([
    'main · tide',
    'buoy · tide-buoy',
    'forge/7/TD-12 · forge-7-TD-12',
  ]);
  expect(target()).toHaveDisplayValue('main · tide');

  // buoy has no upstream, so Push becomes Publish branch.
  await userEvent.selectOptions(target(), 'buoy · tide-buoy');
  expect(within(toolbar()).queryByRole('button', { name: /^Push/ })).not.toBeInTheDocument();
  expect(within(toolbar()).getByRole('button', { name: 'Publish branch' })).toBeEnabled();
});

test('the sidebar lists every worktree, groups slash-named branches into folders and shows remotes as last fetched', async () => {
  await openGit('git-browser');
  await screen.findByRole('region', { name: 'Commit graph' });
  expect(texts(within(sidebar()).getAllByRole('button', { pressed: undefined }).slice(0, 2))).toEqual([
    'History',
    'Local changes',
  ]);
  expect(
    within(section('Worktrees'))
      .getAllByRole('button', { name: /·/ })
      .map((b) => b.getAttribute('aria-label')),
  ).toEqual(['main · tide', 'buoy · tide-buoy', 'forge/7/TD-12 · forge-7-TD-12']);
  const branches = section('Branches');
  const main = within(branches).getByRole('button', { name: 'main' }).closest('li')!;
  expect(main).toHaveTextContent('main1 ahead');
  expect(main.textContent).not.toMatch(/[↑↓]/);
  expect(within(main).getByRole('img', { name: 'Checked out' })).toBeVisible();
  const folder = within(branches).getByRole('group', { name: 'forge' });
  expect(within(folder).getByRole('button', { name: 'forge/7/TD-12' })).toHaveTextContent('7/TD-12');
  await userEvent.click(within(folder).getByRole('button', { name: 'forge' }));
  expect(within(folder).getByRole('button', { name: 'forge' })).toHaveAttribute('aria-expanded', 'false');
  expect(within(folder).queryByRole('button', { name: 'forge/7/TD-12' })).not.toBeInTheDocument();

  expect(texts(within(section('Remotes')).getAllByRole('button', { name: /^origin\// }))).toEqual([
    'origin/buoy',
    'origin/main',
    'origin/offshore',
  ]);
  await userEvent.type(within(sidebar()).getByRole('searchbox', { name: 'Filter worktrees and branches' }), 'buoy');
  expect(texts(within(section('Remotes')).getAllByRole('button', { name: /^origin\// }))).toEqual(['origin/buoy']);
  expect(within(section('Worktrees')).getAllByRole('button', { name: /·/ })).toHaveLength(1);
});

test('commit rows show ref labels at their actual tips, subject, author, short id and date', async () => {
  await openGit('git-browser');
  await screen.findByRole('region', { name: 'Commit graph' });
  // main is ahead of origin/main, buoy coincides with origin/buoy, origin/offshore exists only remotely.
  expect(row('5539086')).toHaveTextContent(/^main HEAD Sample once a minuteMira Chen5539086/);
  expect(within(row('5539086')).getByText(/2026|11\/30|30/, { selector: 'time' })).toHaveAttribute(
    'datetime',
    '2026-11-30T10:00:00+01:00',
  );
  expect(row('4ba81b2')).toHaveTextContent(/^origin\/main Set the default sampling interval/);
  expect(row('65831da')).toHaveTextContent(/^buoy origin\/buoy HEAD Sample every ten seconds/);
  expect(row('ea573c1')).toHaveTextContent(/^origin\/offshore Sample beyond the breakwater/);
  expect(screen.getByText('Click a commit, then ⌘-click another to compare')).toBeVisible();
  // The checked-out tip is inspected first.
  expect(within(details()).getByRole('heading', { name: 'Sample once a minute' })).toBeVisible();
});

test('a tip shows its diff against its parent side by side by default, Inline on request, without retargeting the worktree', async () => {
  await openGit('git-browser');
  await screen.findByRole('region', { name: 'Commit graph' });
  await userEvent.click(within(section('Remotes')).getByRole('button', { name: 'origin/buoy' }));
  expect(row('65831da')).toHaveAttribute('aria-pressed', 'true');
  expect(within(details()).getByText('From 4ba81b2 → To 65831da')).toBeVisible();
  expect(within(details()).getByRole('tab', { name: 'Changes' })).toHaveAttribute('aria-selected', 'true');
  expect(sides()).toEqual(['From · 4ba81b2', 'To · 65831da']);
  expect(cells(/interval = 30/)).toEqual(['3 interval = 30', '3 interval = 10']);

  await userEvent.click(within(diff()).getByRole('button', { name: 'Inline' }));
  expect(within(diff()).getByText('-interval = 30')).toBeVisible();
  expect(within(diff()).getByText('+interval = 10')).toBeVisible();
  await userEvent.click(row('bf36a10'));
  expect(within(details()).getByRole('heading', { name: 'Start collecting harbor readings' })).toBeVisible();
  expect(within(details()).getByText('From Empty tree → To bf36a10')).toBeVisible();
  expect(within(diff()).getByText('+station = "harbor"')).toBeVisible();
  expect(target()).toHaveDisplayValue('main · tide');
});

test('Changes lists each changed file once with its counts, grouped by directory, and shows only the selected file', async () => {
  await openGit('git-browser');
  await screen.findByRole('region', { name: 'Commit graph' });
  await userEvent.click(row('bf36a10'));
  const files = screen.getByRole('region', { name: 'Changed files' });
  expect(texts(within(files).getAllByRole('button'))).toEqual(['sensor.conf+3−0', 'README.md+1−0']);
  expect(within(files).getByRole('group', { name: 'docs' })).toHaveTextContent('docs/README.md+1−0');
  expect(within(files).getByRole('button', { name: /sensor\.conf/ })).toHaveAttribute('aria-pressed', 'true');
  expect(within(diff()).getByText('sensor.conf')).toBeVisible();
  expect(within(diff()).queryByText('docs/README.md')).not.toBeInTheDocument();

  await userEvent.click(within(files).getByRole('button', { name: /README\.md/ }));
  expect(within(diff()).getByText('docs/README.md')).toBeVisible();
  expect(within(diff()).queryByText('sensor.conf')).not.toBeInTheDocument();
  expect(cells(/Tide station readings/)).toEqual(['', '1 Tide station readings']);
});

test('the Commit tab shows the author, date, full id, parents to inspect, ref labels and Create branch here', async () => {
  await openGit('git-browser');
  await screen.findByRole('region', { name: 'Commit graph' });
  await userEvent.click(row('65831da'));
  await userEvent.click(within(details()).getByRole('tab', { name: 'Commit' }));
  const commit = within(details()).getByRole('tabpanel', { name: 'Commit' });
  expect(commit).toHaveTextContent('AuthorEli Ross');
  expect(commit).toHaveTextContent('65831da' + '0'.repeat(33));
  expect(commit).toHaveTextContent('Branchesbuoyorigin/buoy');
  await userEvent.click(within(commit).getByRole('button', { name: '4ba81b2' }));
  expect(row('4ba81b2')).toHaveAttribute('aria-pressed', 'true');
  await userEvent.click(within(details()).getByRole('button', { name: 'Create branch here' }));
  expect(
    within(screen.getByRole('dialog', { name: 'Create branch' })).getByText('At 4ba81b2 · no upstream'),
  ).toBeVisible();
});

test('a sidebar worktree becomes the command worktree and inspects its HEAD; the toolbar selector keeps the inspection', async () => {
  await openGit('git-browser');
  await screen.findByRole('region', { name: 'Commit graph' });
  await userEvent.click(within(section('Worktrees')).getByRole('button', { name: 'buoy · tide-buoy' }));
  expect(target()).toHaveDisplayValue('buoy · tide-buoy');
  expect(row('65831da')).toHaveAttribute('aria-pressed', 'true');
  expect(within(details()).getByRole('heading', { name: 'Sample every ten seconds' })).toBeVisible();

  await userEvent.click(row('4ba81b2'));
  await userEvent.selectOptions(target(), 'main · tide');
  expect(row('4ba81b2')).toHaveAttribute('aria-pressed', 'true');
  expect(within(details()).getByRole('heading', { name: 'Set the default sampling interval' })).toBeVisible();
  await userEvent.click(within(section('Branches')).getByRole('button', { name: 'buoy' }));
  expect(row('65831da')).toHaveAttribute('aria-pressed', 'true');
  expect(target()).toHaveDisplayValue('main · tide');
});

test('Fetch reports each remote under the toolbar, shows the refreshed tip on the graph and never presents a failed remote as fresh', async () => {
  await openGit('git-fetch');
  await screen.findByRole('region', { name: 'Commit graph' });
  expect(within(section('Remotes')).getByRole('button', { name: 'mirror/main' })).toBeVisible();
  expect(row('4ba81b2')).toHaveTextContent(/^mirror\/main origin\/main /);

  await userEvent.click(within(toolbar()).getByRole('button', { name: 'Fetch' }));
  const results = await screen.findByRole('region', { name: 'Fetch results' });
  expect(texts(within(results).getAllByRole('listitem'))).toEqual([
    'mirror: not fetched. fatal: could not read from remote repository mirror.example:tide.git',
    'origin: fetched. Updated origin/main',
  ]);
  // The refreshed tip moves on the graph; the failed remote keeps its last-known tip, marked stale.
  expect(await screen.findByRole('button', { name: /9d2f0e1/ })).toHaveTextContent(
    /^origin\/main Sample every five minutes/,
  );
  expect(row('4ba81b2')).toHaveTextContent(/^mirror\/main /);
  expect(within(row('4ba81b2')).getByText('mirror/main')).toHaveAttribute(
    'title',
    'mirror/main · Remote-tracking branch, not refreshed: the last fetch from mirror failed',
  );
  expect(within(section('Remotes')).getByText('mirror · fetch failed, last-known state')).toBeVisible();
  expect(within(section('Remotes')).getByText('origin · fetched just now')).toBeVisible();
  // origin/main moved past main: Pull now shows main is one behind.
  expect(within(toolbar()).getByRole('button', { name: /^Pull/ })).toHaveTextContent('Pull1 behind');
  expect(target()).toHaveDisplayValue('main · tide');

  // A later Fetch is a new attempt at every remote.
  await userEvent.click(within(toolbar()).getByRole('button', { name: 'Fetch' }));
  await waitFor(() =>
    expect(texts(within(screen.getByRole('region', { name: 'Fetch results' })).getAllByRole('listitem'))).toEqual([
      'mirror: not fetched. fatal: could not read from remote repository mirror.example:tide.git',
      'origin: fetched. Already up to date',
    ]),
  );
});

const push = () => screen.getByRole('region', { name: 'Push' });
const publish = () => screen.getByRole('region', { name: 'Publish branch' });

test('Push opens as a modal sheet, preselects the upstream only on that remote and reports advanced and up to date', async () => {
  await openGit('git-browser');
  await screen.findByRole('region', { name: 'Commit graph' });
  const opener = within(toolbar()).getByRole('button', { name: /^Push/ });
  await userEvent.click(opener);
  const sheet = screen.getByRole('dialog', { name: 'Push' });
  expect(sheet).toHaveAttribute('aria-modal', 'true');
  expect(sheet).toContainElement(document.activeElement as HTMLElement);
  expect(within(push()).getByRole('combobox', { name: 'Remote' })).toHaveDisplayValue('origin');
  expect(within(push()).getByRole('combobox', { name: 'Remote branch' })).toHaveDisplayValue('main');
  expect(within(push()).getByText('Push main → origin/main')).toBeVisible();
  expect(within(push()).getByRole('button', { name: 'Push' }).parentElement).toHaveClass('dialog-actions');
  await userEvent.click(within(push()).getByRole('button', { name: 'Push' }));
  expect(await within(push()).findByText('Pushed main → origin/main: advanced 4ba81b2 → 5539086.')).toBeVisible();
  expect(row('5539086')).toHaveTextContent(/^main origin\/main HEAD Sample once a minute/);
  await userEvent.click(within(push()).getByRole('button', { name: 'Push' }));
  expect(await within(push()).findByText('origin/main is already up to date with main.')).toBeVisible();

  await userEvent.keyboard('{Escape}');
  expect(screen.queryByRole('dialog', { name: 'Push' })).not.toBeInTheDocument();
  expect(within(toolbar()).getByRole('button', { name: /^Push/ })).toHaveFocus();
  expect(within(toolbar()).getByRole('button', { name: /^Push/ })).toHaveTextContent(/^Push$/);
});

test('Push without an upstream requires a branch choice and a rejected non-fast-forward is reported without forcing', async () => {
  await openGit('git-browser');
  await screen.findByRole('region', { name: 'Commit graph' });
  await userEvent.click(within(section('Worktrees')).getByRole('button', { name: 'buoy · tide-buoy' }));
  const worktree = within(section('Worktrees')).getByRole('button', { name: 'buoy · tide-buoy' });
  fireEvent.keyDown(worktree, { key: 'F10', shiftKey: true });
  await userEvent.click(within(screen.getByRole('menu')).getByRole('menuitem', { name: 'Push' }));
  expect(within(push()).getByRole('combobox', { name: 'Remote branch' })).toHaveDisplayValue('Choose a branch');
  expect(within(push()).getByText('Push buoy → origin/…')).toBeVisible();
  expect(within(push()).getByRole('button', { name: 'Push' })).toBeDisabled();
  await userEvent.selectOptions(within(push()).getByRole('combobox', { name: 'Remote branch' }), 'offshore');
  expect(within(push()).getByText('Push buoy → origin/offshore')).toBeVisible();
  await userEvent.click(within(push()).getByRole('button', { name: 'Push' }));
  expect(
    await within(push()).findByText(
      /^Push rejected: origin\/offshore did not move\. Nothing was overwritten or integrated\./,
    ),
  ).toBeVisible();
  expect(row('ea573c1')).toHaveTextContent(/^origin\/offshore/);
  expect(screen.queryByRole('button', { name: /force/i })).not.toBeInTheDocument();
  const force = within(push()).getByRole('checkbox', { name: 'Force push (with lease)' });
  expect(force).not.toBeChecked();
  await userEvent.click(force);
  expect(
    within(push()).getByText(/^Replaces origin\/offshore with buoy\. Refused if the remote has commits/),
  ).toBeVisible();
  await userEvent.click(within(push()).getByRole('button', { name: 'Push' }));
  expect(
    await within(push()).findByText(/^Force pushed buoy → origin\/offshore with lease: replaced ea573c1 with /),
  ).toBeVisible();
  await userEvent.keyboard('{Escape}');
  expect(worktree).toHaveFocus();
});

test('Publish proposes the local name, refuses an existing destination and identifies the new upstream after creating one', async () => {
  await openGit('git-browser');
  await screen.findByRole('region', { name: 'Commit graph' });
  await userEvent.selectOptions(target(), 'buoy · tide-buoy');
  await userEvent.click(within(toolbar()).getByRole('button', { name: 'Publish branch' }));
  expect(screen.getByRole('dialog', { name: 'Publish branch' })).toBeVisible();
  const name = within(publish()).getByRole('textbox', { name: 'New remote branch' });
  expect(name).toHaveValue('buoy');
  expect(within(publish()).getByText('Publish buoy → origin/buoy')).toBeVisible();
  expect(within(publish()).getByRole('button', { name: 'Publish' }).parentElement).toHaveClass('dialog-actions');
  await userEvent.click(within(publish()).getByRole('button', { name: 'Publish' }));
  expect(
    await within(publish()).findByText(
      'Publish refused: origin/buoy already exists. Publish only creates a new branch; tracking is unchanged.',
    ),
  ).toBeVisible();
  await userEvent.clear(name);
  await userEvent.type(name, 'buoy-fast');
  await userEvent.click(within(publish()).getByRole('button', { name: 'Publish' }));
  expect(
    await within(publish()).findByText('Published origin/buoy-fast; buoy now tracks origin/buoy-fast.'),
  ).toBeVisible();
  expect(row('65831da')).toHaveTextContent(/origin\/buoy-fast/);
  // With an upstream the sheet stays on what it published; the toolbar now offers Push.
  await userEvent.keyboard('{Escape}');
  expect(within(toolbar()).getByRole('button', { name: /^Push/ })).toBeVisible();
});

async function branchMenu(name: string) {
  const button = within(section('Branches')).getByRole('button', { name });
  fireEvent.contextMenu(button);
  return screen.getByRole('menu', { name: `Branch ${name}` });
}

test('renaming a checked-out local branch from its menu keeps its tip and the command worktree on it', async () => {
  await openGit('git-browser');
  await screen.findByRole('region', { name: 'Commit graph' });
  await userEvent.click(within(await branchMenu('buoy')).getByRole('menuitem', { name: 'Rename…' }));
  const sheet = screen.getByRole('dialog', { name: 'Rename or delete buoy' });
  await userEvent.click(within(sheet).getByRole('button', { name: 'Rename buoy' }));
  const name = within(sheet).getByRole('textbox', { name: 'New name for buoy' });
  expect(name).toHaveValue('buoy');
  await userEvent.clear(name);
  await userEvent.type(name, 'buoy-north');
  await userEvent.click(within(sheet).getByRole('button', { name: 'Rename' }));
  expect(await screen.findByRole('status', { name: 'Branch result' })).toHaveTextContent(
    'Renamed buoy to buoy-north at 65831da. No worktree switched.',
  );
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  expect(row('65831da')).toHaveTextContent(/^buoy-north origin\/buoy HEAD Sample every ten seconds/);
  expect(within(target()).getByRole('option', { name: 'buoy-north · tide-buoy' })).toBeInTheDocument();
});

test('deleting a branch checked out in another worktree is refused on every attempt', async () => {
  await openGit('git-browser');
  await screen.findByRole('region', { name: 'Commit graph' });
  await userEvent.click(within(await branchMenu('buoy')).getByRole('menuitem', { name: 'Rename…' }));
  const sheet = screen.getByRole('dialog', { name: 'Rename or delete buoy' });
  for (let attempt = 0; attempt < 2; attempt++) {
    await userEvent.click(within(sheet).getByRole('button', { name: 'Delete buoy' }));
    expect(await within(sheet).findByRole('alert')).toHaveTextContent(
      'buoy is checked out in /preview/tide-buoy, so it was not deleted.',
    );
  }
  expect(screen.queryByRole('dialog', { name: 'Delete local branch buoy' })).not.toBeInTheDocument();
  await userEvent.keyboard('{Escape}');
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  // Focus returns to the branch whose menu opened the sheet.
  expect(within(section('Branches')).getByRole('button', { name: 'buoy' })).toHaveFocus();
  expect(target()).toHaveDisplayValue('main · tide');
});

test('one delete action confirms the local name and tip, warns about hard-to-find commits and leaves the remote branch', async () => {
  await openGit('git-browser');
  await screen.findByRole('region', { name: 'Commit graph' });
  // A branch label on the graph offers the same menu as the sidebar.
  fireEvent.contextMenu(within(row('bac304d')).getByText('harbor'));
  await userEvent.click(
    within(screen.getByRole('menu', { name: 'Branch harbor' })).getByRole('menuitem', { name: 'Delete…' }),
  );
  await userEvent.click(screen.getByRole('button', { name: 'Delete harbor' }));
  const confirm = await screen.findByRole('dialog', { name: 'Delete local branch harbor' });
  expect(confirm).toHaveTextContent('Delete local branch harbor at bac304d?');
  expect(confirm).toHaveTextContent('Commits reachable only from harbor may be hard to find afterward.');
  expect(confirm).toHaveTextContent('Remote branches are unchanged.');
  expect(texts(within(confirm).getAllByRole('button'))).toEqual(['Delete branch', 'Cancel']);
  await userEvent.click(within(confirm).getByRole('button', { name: 'Delete branch' }));
  expect(
    await screen.findByText('Deleted local branch harbor (was bac304d). Remote branches are unchanged.'),
  ).toBeVisible();
  expect(within(section('Branches')).queryByRole('button', { name: 'harbor' })).not.toBeInTheDocument();
  expect(within(section('Remotes')).getByRole('button', { name: 'origin/main' })).toBeVisible();
});

test('double-clicking a local branch checks it out in the command worktree and reports Git’s outcome', async () => {
  await openGit('git-browser');
  await screen.findByRole('region', { name: 'Commit graph' });
  await userEvent.click(
    within(section('Worktrees')).getByRole('button', {
      name: 'forge/7/TD-12 · forge-7-TD-12',
    }),
  );
  await userEvent.dblClick(within(section('Branches')).getByRole('button', { name: 'harbor' }));
  expect(await screen.findByRole('status', { name: 'Branch result' })).toHaveTextContent(
    '/preview/forge-worktrees/forge-7-TD-12 switched from forge/7/TD-12 to harbor.',
  );
  expect(target()).toHaveDisplayValue('harbor · forge-7-TD-12');
  const harbor = within(section('Branches')).getByRole('button', { name: 'harbor' }).closest('li')!;
  expect(within(harbor).getByRole('img', { name: 'Checked out' })).toBeVisible();
});

test('a checkout refused because another worktree has the branch does not claim edits were kept', async () => {
  await openGit('git-browser');
  await screen.findByRole('region', { name: 'Commit graph' });
  await userEvent.dblClick(within(section('Branches')).getByRole('button', { name: 'buoy' }));
  const shown = await screen.findByRole('status', { name: 'Branch result' });
  expect(shown).toHaveTextContent(
    "/preview/tide is still on main. Git refused the switch: fatal: 'buoy' is already used by worktree at '/preview/tide-buoy'",
  );
  expect(shown).not.toHaveTextContent('edits were kept');
  expect(shown).not.toHaveTextContent('was not created');
  expect(target()).toHaveDisplayValue('main · tide');
});

test('context menus open from the keyboard on commit rows, branches, remote branches and worktrees', async () => {
  await openGit('git-browser');
  await screen.findByRole('region', { name: 'Commit graph' });
  const items = (menu: HTMLElement) => texts(within(menu).getAllByRole('menuitem'));

  row('4ba81b2').focus();
  await userEvent.keyboard('{Shift>}{F10}{/Shift}');
  const commit = screen.getByRole('menu', { name: 'Commit 4ba81b2' });
  expect(items(commit)).toEqual([
    'Check out',
    'Create branch here',
    'Create tag here',
    'Reset current branch to here',
    'Compare with the inspected commit',
    'Copy commit ID',
  ]);
  expect(within(commit).getByRole('menuitem', { name: 'Check out' })).toHaveFocus();
  await userEvent.keyboard('{Escape}');
  expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  expect(row('4ba81b2')).toHaveFocus();

  // buoy is checked out in another worktree, so its menu offers to open that worktree.
  within(section('Branches')).getByRole('button', { name: 'buoy' }).focus();
  await userEvent.keyboard('{ContextMenu}');
  expect(items(screen.getByRole('menu', { name: 'Branch buoy' }))).toEqual([
    'Check out',
    'Merge into current',
    'Rebase current onto this',
    'Open its worktree',
    'Create branch here',
    'Rename…',
    'Delete…',
    'Copy name',
  ]);
  await userEvent.click(screen.getByRole('menuitem', { name: 'Open its worktree' }));
  expect(target()).toHaveDisplayValue('buoy · tide-buoy');
  expect(row('65831da')).toHaveAttribute('aria-pressed', 'true');

  within(section('Remotes')).getByRole('button', { name: 'origin/offshore' }).focus();
  await userEvent.keyboard('{ContextMenu}');
  expect(items(screen.getByRole('menu', { name: 'Branch origin/offshore' }))).toEqual([
    'Check out',
    'Merge into current',
    'Rebase current onto this',
    'Create local branch',
    'Delete remote branch',
    'Copy name',
  ]);
  await userEvent.click(screen.getByRole('menuitem', { name: 'Create local branch' }));
  const create = screen.getByRole('dialog', { name: 'Create branch' });
  expect(within(create).getByRole('textbox', { name: 'Branch name' })).toHaveValue('offshore');
  expect(within(create).getByText('At ea573c1 · tracks origin/offshore')).toBeVisible();
  await userEvent.keyboard('{Escape}');

  within(section('Worktrees')).getByRole('button', { name: 'main · tide' }).focus();
  await userEvent.keyboard('{ContextMenu}');
  expect(items(screen.getByRole('menu', { name: 'Worktree /preview/tide' }))).toEqual([
    'Make command worktree',
    'Local changes',
    'Pull',
    'Push',
    'Publish branch',
  ]);
  await userEvent.click(screen.getByRole('menuitem', { name: 'Local changes' }));
  expect(target()).toHaveDisplayValue('main · tide');
  expect(await screen.findByRole('region', { name: 'Staged' })).toBeVisible();
});

test('Copy commit ID copies the full id and Compare with the inspected commit compares From the inspected one', async () => {
  const user = userEvent.setup();
  await openGit('git-browser');
  await screen.findByRole('region', { name: 'Commit graph' });
  fireEvent.contextMenu(row('ea573c1'));
  await user.click(screen.getByRole('menuitem', { name: 'Copy commit ID' }));
  expect(await navigator.clipboard.readText()).toBe('ea573c1' + '0'.repeat(33));
  fireEvent.contextMenu(row('ea573c1'));
  await user.click(screen.getByRole('menuitem', { name: 'Compare with the inspected commit' }));
  expect(within(details()).getByRole('heading', { name: 'Compare 5539086 → ea573c1' })).toBeVisible();
});

async function commandClick(element: HTMLElement) {
  const user = userEvent.setup();
  await user.keyboard('{Meta>}');
  await user.click(element);
  await user.keyboard('{/Meta}');
}

test('click A then ⌘-click B compares From A → To B; Swap reverses labels and diff; a plain click returns to one commit', async () => {
  await openGit('git-browser');
  await screen.findByRole('region', { name: 'Commit graph' });
  await userEvent.click(row('5539086'));
  await commandClick(row('ea573c1'));
  expect(within(row('5539086')).getByText('From')).toBeVisible();
  expect(within(row('ea573c1')).getByText('To')).toBeVisible();
  expect(within(details()).getByRole('heading', { name: 'Compare 5539086 → ea573c1' })).toBeVisible();
  expect(within(details()).getByText('From 5539086 → To ea573c1')).toBeVisible();
  expect(within(toolbar()).getByRole('button', { name: 'Create branch' })).toBeDisabled();
  expect(cells(/north-pier/)).toEqual(['2 station = "north-pier"', '2 station = "offshore"']);
  expect(cells(/interval = 60/)).toEqual(['3 interval = 60', '3 interval = 10']);

  await userEvent.click(within(details()).getByRole('button', { name: 'Swap' }));
  expect(within(row('ea573c1')).getByText('From')).toBeVisible();
  expect(within(row('5539086')).getByText('To')).toBeVisible();
  expect(within(details()).getByText('From ea573c1 → To 5539086')).toBeVisible();
  expect(cells(/interval = 10/)).toEqual(['3 interval = 10', '3 interval = 60']);

  await userEvent.click(row('4ba81b2'));
  expect(within(details()).getByRole('heading', { name: 'Set the default sampling interval' })).toBeVisible();
  expect(within(details()).getByText('From bac304d → To 4ba81b2')).toBeVisible();
  expect(within(details()).queryByRole('button', { name: 'Swap' })).not.toBeInTheDocument();
  expect(within(graph()).queryByText('From')).not.toBeInTheDocument();
  expect(within(toolbar()).getByRole('button', { name: 'Create branch' })).toBeEnabled();
});

test('a compared pair keeps its endpoints across display modes and worktree selection and never retargets commands', async () => {
  await openGit('git-browser');
  await screen.findByRole('region', { name: 'Commit graph' });
  await userEvent.click(row('5539086'));
  await commandClick(row('ea573c1'));
  expect(sides()).toEqual(['From · 5539086', 'To · ea573c1']);
  expect(target()).toHaveDisplayValue('main · tide');

  await userEvent.selectOptions(target(), 'buoy · tide-buoy');
  await userEvent.click(within(diff()).getByRole('button', { name: 'Inline' }));
  expect(within(details()).getByText('From 5539086 → To ea573c1')).toBeVisible();
  expect(within(diff()).getByText('-interval = 60')).toBeVisible();
  expect(within(diff()).getByText('+interval = 10')).toBeVisible();
  expect(within(row('5539086')).getByText('From')).toBeVisible();
  expect(within(row('ea573c1')).getByText('To')).toBeVisible();
  expect(target()).toHaveDisplayValue('buoy · tide-buoy');
});

test('the divider between the graph and the details resizes from the keyboard', async () => {
  await openGit('git-browser');
  await screen.findByRole('region', { name: 'Commit graph' });
  const divider = screen.getByRole('separator', { name: 'Resize graph and details' });
  expect(divider).toHaveAttribute('aria-valuenow', '45');
  divider.focus();
  await userEvent.keyboard('{ArrowDown}{ArrowDown}');
  expect(divider).toHaveAttribute('aria-valuenow', '55');
  await userEvent.keyboard('{ArrowUp}');
  expect(divider).toHaveAttribute('aria-valuenow', '50');
});

test('a saved linked worktree is the default command worktree and its HEAD is inspected first', async () => {
  await openGit('git-linked-worktree');
  await screen.findByRole('region', { name: 'Commit graph' });
  expect(target()).toHaveDisplayValue('buoy · tide-buoy');
  expect(within(toolbar()).getByText('tide-buoy')).toBeVisible();
  expect(within(details()).getByRole('heading', { name: 'Sample every ten seconds' })).toBeVisible();
});

test('a local branch label on a commit row opens its branch menu from the keyboard', async () => {
  await openGit('git-browser');
  await screen.findByRole('region', { name: 'Commit graph' });
  row('bac304d').focus();
  await userEvent.keyboard('{Shift>}{F10}{/Shift}');
  await userEvent.click(screen.getByRole('menuitem', { name: 'Branch harbor' }));
  const branch = screen.getByRole('menu', { name: 'Branch harbor' });
  expect(within(branch).getByRole('menuitem', { name: 'Check out' })).toHaveFocus();
  await userEvent.keyboard('{Escape}');
  expect(row('bac304d')).toHaveFocus();
});

test('while comparing, Compare with the inspected commit is disabled on both ends of the pair', async () => {
  await openGit('git-browser');
  await screen.findByRole('region', { name: 'Commit graph' });
  await userEvent.click(row('5539086'));
  await commandClick(row('ea573c1'));
  for (const sha of ['5539086', 'ea573c1']) {
    fireEvent.contextMenu(row(sha));
    expect(screen.getByRole('menuitem', { name: 'Compare with the inspected commit' })).toBeDisabled();
    await userEvent.keyboard('{Escape}');
  }
  expect(within(details()).getByRole('heading', { name: 'Compare 5539086 → ea573c1' })).toBeVisible();
});

test('Delete remote branch confirms the remote and branch, then removes only the remote-tracking ref', async () => {
  await openGit('git-browser');
  within(section('Remotes')).getByRole('button', { name: 'origin/offshore' }).focus();
  await userEvent.keyboard('{ContextMenu}');
  await userEvent.click(screen.getByRole('menuitem', { name: 'Delete remote branch' }));
  const confirm = screen.getByRole('dialog', { name: 'Delete offshore on origin' });
  expect(within(confirm).getByText(/Delete branch offshore on remote origin/)).toBeVisible();
  expect(within(confirm).getByText(/Local branches are unchanged/)).toBeVisible();
  expect(within(confirm).getByText(/upstream as gone/)).toBeVisible();
  await userEvent.click(within(confirm).getByRole('button', { name: 'Delete remote branch' }));
  expect(await screen.findByText(/Deleted offshore on origin/)).toBeVisible();
  expect(within(section('Remotes')).queryByRole('button', { name: 'origin/offshore' })).not.toBeInTheDocument();
});

test('sidebar sections start collapsed with counts, remember expansion per project and open temporarily for a filter', async () => {
  localStorage.setItem('forge.gitSections.v1', JSON.stringify({ BC: ['Branches'] }));
  const { unmount } = render(<Preview scenario="git-browser" />);
  const navigation = await screen.findByRole('navigation', { name: 'Preview Atlas navigation' });
  await userEvent.click(within(navigation).getByRole('button', { name: 'Git' }));
  await screen.findByRole('region', { name: 'Commit graph' });
  const header = (name: string) => within(section(name)).getByRole('button', { name: new RegExp(`^${name}`) });
  expect(texts(within(sidebar()).getAllByRole('button', { expanded: false }))).toEqual([
    'Branches4',
    'Remotes3',
    'Tags2',
    'Stashes1',
    'Worktrees3',
  ]);
  expect(header('Remotes')).toHaveAttribute('title', 'Remote-tracking branches, as last fetched');
  expect(within(sidebar()).queryByText('as last fetched')).not.toBeInTheDocument();
  expect(within(sidebar()).queryByRole('button', { name: 'main' })).not.toBeInTheDocument();

  await userEvent.click(header('Worktrees'));
  const worktree = within(section('Worktrees')).getByRole('button', { name: 'buoy · tide-buoy' });
  expect(worktree).toHaveAttribute('title', 'Make /preview/tide-buoy the command worktree and inspect its HEAD');
  expect(worktree).toHaveTextContent('buoytide-buoy');

  const filter = within(sidebar()).getByRole('searchbox', { name: 'Filter worktrees and branches' });
  await userEvent.type(filter, 'offshore');
  expect(header('Remotes')).toHaveAttribute('aria-expanded', 'true');
  expect(header('Branches')).toHaveAttribute('aria-expanded', 'false');
  expect(header('Worktrees')).toHaveAttribute('aria-expanded', 'false');
  await userEvent.clear(filter);
  expect(header('Remotes')).toHaveAttribute('aria-expanded', 'false');
  expect(header('Worktrees')).toHaveAttribute('aria-expanded', 'true');

  unmount();
  await openGit('git-browser');
  await screen.findByRole('region', { name: 'Commit graph' });
  expect(header('Worktrees')).toHaveAttribute('aria-expanded', 'true');
  expect(header('Branches')).toHaveAttribute('aria-expanded', 'false');
  expect(JSON.parse(localStorage.getItem('forge.gitSections.v1')!)).toEqual({ BC: ['Branches'], PV: ['Worktrees'] });
});

test('a repository without commits opens with an empty history, and its first commit then appears there', async () => {
  await openGit('git-no-commits');
  expect(
    await within(await screen.findByRole('region', { name: 'Commit graph' })).findByText(/no commits yet/),
  ).toBeVisible();
  expect(target()).toHaveDisplayValue('main · tide');
  for (const name of ['Pull', 'Publish branch', 'Stash', 'Create branch'])
    expect(within(toolbar()).getByRole('button', { name })).toBeDisabled();

  await userEvent.click(screen.getByRole('button', { name: 'Local changes' }));
  const list = (name: string) => screen.getByRole('region', { name });
  await userEvent.click(await within(list('Unstaged')).findByRole('button', { name: 'Stage notes.md' }));
  await userEvent.click(await within(list('Staged')).findByRole('button', { name: 'Unstage notes.md' }));
  await userEvent.click(await within(list('Unstaged')).findByRole('button', { name: 'Stage notes.md' }));
  await within(list('Staged')).findByRole('button', { name: 'Unstage notes.md' });
  expect(screen.getByRole('checkbox', { name: 'Amend the last commit' })).toBeDisabled();
  await userEvent.type(screen.getByRole('textbox', { name: 'Commit message' }), 'Start here');
  await userEvent.click(within(list('Commit')).getByRole('button', { name: 'Commit' }));
  expect(await screen.findByRole('status', { name: 'Commit result' })).toHaveTextContent('Committed c0ffee1 on main.');
  expect(screen.getByRole('checkbox', { name: 'Amend the last commit' })).toBeEnabled();

  await userEvent.click(screen.getByRole('button', { name: 'History' }));
  expect(within(graph()).getByRole('button', { name: /Start here/ })).toBeVisible();
  expect(await within(details()).findByText('remember the tide tables')).toBeVisible();
  expect(within(toolbar()).getByRole('button', { name: 'Stash' })).toBeEnabled();
});
