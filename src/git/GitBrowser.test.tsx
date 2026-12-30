import { fireEvent, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, vi } from 'vitest';
import type { Project } from '../generated/contracts';
import type { GitApi } from '../gitApi';
import { previewGitApi } from '../preview/gitScenarios';
import { GitBrowser } from './GitBrowser';
import { unsharedControls } from '../test/sharedControls';
import { revealListEnds } from '../test/intersection';

const project: Project = {
  id: 'tide',
  name: 'Tide',
  prefix: 'TD',
  revision: '1',
  created_at: '2026-12-01T10:00:00Z',
  updated_at: '2026-12-01T10:00:00Z',
  archived: false,
  repository: '/preview/tide',
};

/** The preview Git API, with reads that wait while `held` until `release()`. */
function heldApi() {
  const api = previewGitApi(project);
  const waiting: (() => void)[] = [];
  const gate = { held: false, release: () => waiting.splice(0).forEach((resume) => resume()) };
  const hold =
    <A extends unknown[], R>(read: (...args: A) => Promise<R>) =>
    (...args: A) =>
      gate.held ? new Promise<void>((resume) => waiting.push(resume)).then(() => read(...args)) : read(...args);
  const held: GitApi = {
    ...api,
    repository: vi.fn(hold(api.repository)),
    commitPatch: vi.fn(hold(api.commitPatch)),
    localChanges: hold(api.localChanges),
  };
  return { api: held, gate };
}

const graph = () => screen.getByRole('region', { name: 'Commit graph' });
const row = (sha: string) => within(graph()).getByRole('button', { name: new RegExp(sha) });
const details = () => screen.getByRole('region', { name: 'Commit details' });

// These tests act on sidebar rows, so every section starts expanded here.
const expandGitSections = () =>
  localStorage.setItem(
    'forge.gitSections.v1',
    JSON.stringify({ PV: ['Branches', 'Remotes', 'Worktrees'], TD: ['Branches', 'Remotes', 'Worktrees'] }),
  );
beforeEach(expandGitSections);

test('a newly inspected commit shows Reading the diff, never the previous diff, and a refresh does not reread it', async () => {
  const { api, gate } = heldApi();
  render(<GitBrowser project={project} api={api} onSettings={() => {}} />);
  await userEvent.click(await screen.findByRole('button', { name: /4ba81b2/ }));
  expect(await within(details()).findByRole('heading', { name: 'Set the default sampling interval' })).toBeVisible();

  gate.held = true;
  await userEvent.click(row('bf36a10'));
  expect(within(details()).getByRole('status', { name: 'Loading diff' })).toBeInTheDocument();
  expect(
    within(details()).queryByRole('heading', { name: 'Set the default sampling interval' }),
  ).not.toBeInTheDocument();
  gate.held = false;
  gate.release();
  expect(await within(details()).findByRole('heading', { name: 'Start collecting harbor readings' })).toBeVisible();

  const reads = vi.mocked(api.commitPatch).mock.calls.length;
  await userEvent.click(screen.getByRole('button', { name: 'Refresh' }));
  await vi.waitFor(() => expect(api.repository).toHaveBeenCalledTimes(2));
  expect(within(details()).getByRole('heading', { name: 'Start collecting harbor readings' })).toBeVisible();
  expect(api.commitPatch).toHaveBeenCalledTimes(reads);
});

test('Refresh after a failed read shows skeletons instead of the old failure', async () => {
  const { api, gate } = heldApi();
  const read = api.repository;
  api.repository = vi.fn(read).mockRejectedValueOnce({ kind: 'unavailable', message: 'Git could not be read.' });
  render(<GitBrowser project={project} api={api} onSettings={() => {}} />);
  expect(await screen.findByText('Git could not be read.')).toBeVisible();

  gate.held = true;
  await userEvent.click(screen.getByRole('button', { name: 'Refresh' }));
  expect(screen.getByRole('status', { name: 'Loading commits' })).toBeInTheDocument();
  expect(screen.getByRole('status', { name: 'Loading branches' })).toBeInTheDocument();
  expect(screen.queryByText('Git could not be read.')).not.toBeInTheDocument();
  gate.release();
  expect(await screen.findByRole('region', { name: 'Commit graph' })).toBeVisible();
});

test('Refresh shows Reading local changes, never the files, diff or outcome read before it', async () => {
  const { api, gate } = heldApi();
  render(<GitBrowser project={project} api={api} onSettings={() => {}} />);
  await screen.findByRole('region', { name: 'Commit graph' });
  await userEvent.click(screen.getByRole('button', { name: 'Local changes' }));
  const staged = await screen.findByRole('region', { name: 'Staged' });
  await userEvent.click(within(staged).getByRole('button', { name: 'Show sensor.conf' }));
  expect(screen.getByRole('region', { name: 'Local diff' })).toHaveTextContent('interval = 45');

  gate.held = true;
  await userEvent.click(screen.getByRole('button', { name: 'Refresh' }));
  expect(screen.getByRole('status', { name: 'Loading local changes' })).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Show sensor.conf' })).not.toBeInTheDocument();
  expect(screen.getByRole('region', { name: 'Local diff' })).not.toHaveTextContent('interval = 45');
  gate.release();
  expect(await within(staged).findByRole('button', { name: 'Show sensor.conf' })).toBeVisible();
});

test('a branch created before Git refused the switch appears without a manual Refresh', async () => {
  const api = previewGitApi(project);
  api.switchBranch = async (prefix, request) => {
    await api.createBranch(prefix, request.create!);
    return {
      kind: 'switch_refused',
      worktree: request.worktree,
      branch: request.branch,
      still_on: 'main',
      created: true,
      message: 'error: unable to update the working tree',
    };
  };
  render(<GitBrowser project={project} api={api} onSettings={() => {}} />);
  await userEvent.click(await screen.findByRole('button', { name: /bf36a10/ }));
  await userEvent.click(screen.getByRole('button', { name: 'Create branch' }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Branch name' }), 'late');
  await userEvent.click(screen.getByRole('button', { name: 'Create and switch /preview/tide (on main)' }));
  expect(await screen.findByText(/Created late; \/preview\/tide is still on main/)).toBeVisible();
  expect(await within(graph()).findByText('late')).toBeVisible();
});

test('a worktree whose HEAD is on no branch keeps the inspection and says so, loading nothing', async () => {
  const api = previewGitApi(project);
  const read = api.repository;
  api.repository = async (prefix) => {
    const view = await read(prefix);
    return { ...view, worktrees: [...view.worktrees, { path: '/preview/bisect', branch: null, head: 'f'.repeat(40) }] };
  };
  render(<GitBrowser project={project} api={api} onSettings={() => {}} />);
  await userEvent.click(await screen.findByRole('button', { name: /4ba81b2/ }));
  await userEvent.click(screen.getByRole('button', { name: 'detached HEAD · bisect' }));
  expect(screen.getByRole('combobox', { name: 'Command worktree' })).toHaveDisplayValue('detached HEAD · bisect');
  expect(row('4ba81b2')).toHaveAttribute('aria-pressed', 'true');
  expect(screen.getByRole('status', { name: 'Branch result' })).toHaveTextContent(
    'The HEAD of /preview/bisect (fffffff) is on no branch, so the graph does not show it.',
  );
});

test('a context menu is placed in CSS pixels when the interface is zoomed', async () => {
  document.documentElement.style.setProperty('--interface-scale', '2');
  try {
    render(<GitBrowser project={project} api={previewGitApi(project)} onSettings={() => {}} />);
    const target = await screen.findByRole('button', { name: /4ba81b2/ });
    fireEvent.contextMenu(target, { clientX: 300, clientY: 200 });
    // The zoomed body doubles every CSS length, so the pointer at (300, 200) is (150, 100) in CSS pixels.
    expect(screen.getByRole('menu')).toHaveStyle({ left: '150px', top: '100px' });
  } finally {
    document.documentElement.style.removeProperty('--interface-scale');
  }
});

test('a checkout already running is shown and a second one is not started', async () => {
  const api = previewGitApi(project);
  const switchBranch = api.switchBranch;
  let release = () => {};
  const calls = vi.fn();
  api.switchBranch = async (prefix, request) => {
    calls(request.branch);
    await new Promise<void>((resume) => (release = resume));
    return switchBranch(prefix, request);
  };
  render(<GitBrowser project={project} api={api} onSettings={() => {}} />);
  const sidebar = await screen.findByRole('complementary', { name: 'Repository' });
  await userEvent.dblClick(within(sidebar).getByRole('button', { name: 'harbor' }));
  expect(screen.getByRole('status', { name: 'Branch result' })).toHaveTextContent(
    'Checking out harbor in /preview/tide…',
  );
  await userEvent.dblClick(within(sidebar).getByRole('button', { name: 'buoy' }));
  fireEvent.contextMenu(within(sidebar).getByRole('button', { name: 'buoy' }));
  expect(screen.getByRole('menuitem', { name: 'Check out' })).toBeDisabled();
  expect(calls).toHaveBeenCalledTimes(1);
  release();
  expect(await screen.findByText(/Git refused the switch and your edits were kept/)).toBeVisible();
});

test('Escape still closes Rename or delete after the focused button was replaced, and focus returns to the branch', async () => {
  render(<GitBrowser project={project} api={previewGitApi(project)} onSettings={() => {}} />);
  const sidebar = await screen.findByRole('complementary', { name: 'Repository' });
  const harbor = within(sidebar).getByRole('button', { name: 'harbor' });
  harbor.focus();
  fireEvent.contextMenu(harbor);
  await userEvent.click(screen.getByRole('menuitem', { name: 'Rename…' }));
  await userEvent.click(screen.getByRole('button', { name: 'Delete harbor' }));
  // The confirmation replaced the focused button, so focus is no longer inside the sheet.
  expect(screen.getByRole('dialog', { name: 'Delete local branch harbor' })).toBeVisible();
  expect(document.body).toHaveFocus();
  await userEvent.keyboard('{Escape}');
  expect(screen.queryAllByRole('dialog')).toHaveLength(0);
  expect(harbor).toHaveFocus();
});

test('a sheet whose field focuses itself on opening still returns focus to the toolbar button', async () => {
  const api = previewGitApi(project);
  const read = api.repository;
  // origin/main was pruned, so Pull opens with the upstream name in a free-text field that takes focus.
  api.repository = async (prefix) => {
    const view = await read(prefix);
    return { ...view, remote_branches: view.remote_branches.filter((tip) => tip.name !== 'origin/main') };
  };
  render(<GitBrowser project={project} api={api} onSettings={() => {}} />);
  const pull = await screen.findByRole('button', { name: /^Pull/ });
  await userEvent.click(pull);
  expect(within(screen.getByRole('dialog', { name: 'Pull' })).getByRole('textbox')).toHaveValue('main');
  await userEvent.keyboard('{Escape}');
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  expect(pull).toHaveFocus();
});

// Every control the Git module renders comes from src/design/components.css.
test('every Git control uses a shared component class and no label ends in an ellipsis', async () => {
  render(<GitBrowser project={project} api={previewGitApi(project)} onSettings={() => {}} />);
  await screen.findByRole('region', { name: 'Commit graph' });
  const labels = () =>
    [...document.querySelectorAll('button, option, label')].map((element) => element.textContent ?? '');
  const check = () => {
    expect(unsharedControls()).toEqual([]);
    expect(labels().filter((label) => label.trim().endsWith('…'))).toEqual([]);
  };
  check();
  await userEvent.click(within(details()).getByRole('tab', { name: 'Commit' }));
  check();
  fireEvent.contextMenu(row('4ba81b2'));
  check();
  await userEvent.keyboard('{Escape}');
  for (const command of ['Pull', 'Push', 'Create branch']) {
    await userEvent.click(
      within(screen.getByRole('group', { name: 'Git commands' })).getByRole('button', {
        name: new RegExp(`^${command}`),
      }),
    );
    check();
    await userEvent.keyboard('{Escape}');
  }
  const sidebar = screen.getByRole('complementary', { name: 'Repository' });
  fireEvent.contextMenu(within(sidebar).getByRole('button', { name: 'harbor' }));
  await userEvent.click(screen.getByRole('menuitem', { name: 'Rename…' }));
  check();
  await userEvent.click(screen.getByRole('button', { name: 'Rename harbor' }));
  check();
  await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
  await userEvent.click(screen.getByRole('button', { name: 'Delete harbor' }));
  check();
  await userEvent.keyboard('{Escape}');
  await userEvent.click(screen.getByRole('button', { name: 'Local changes' }));
  const staged = await screen.findByRole('region', { name: 'Staged' });
  await userEvent.click(within(staged).getByRole('button', { name: 'Show sensor.conf' }));
  check();
});

test('Check out on a commit detaches the command worktree there and labels its HEAD', async () => {
  const api = previewGitApi(project);
  render(<GitBrowser project={project} api={api} onSettings={() => {}} />);
  // 4ba81b2 is origin/main and has no local branch; the clean worktree is the command worktree.
  await userEvent.selectOptions(await screen.findByRole('combobox', { name: 'Command worktree' }), 'buoy · tide-buoy');
  fireEvent.contextMenu(row('4ba81b2'));
  await userEvent.click(screen.getByRole('menuitem', { name: 'Check out' }));
  expect(
    await screen.findByText(/\/preview\/tide-buoy is now on a detached HEAD at 4ba81b2.*create a branch/),
  ).toBeVisible();
  expect(await within(row('4ba81b2')).findByTitle('HEAD of /preview/tide-buoy')).toHaveTextContent('HEAD');
  expect(within(row('5539086')).getByTitle('HEAD of /preview/tide')).toBeVisible();
});

test('leaving detached commits repeats Git’s warning naming them', async () => {
  const api = previewGitApi(project);
  api.switchBranch = async (_prefix, request) => ({
    kind: 'switched',
    worktree: request.worktree,
    branch: request.branch,
    previous: null,
    created: false,
    warning: null,
    left_behind: 'Warning: you are leaving 1 commit behind, not connected to\nany of your branches:\n\n  abc1234 Drift',
  });
  render(<GitBrowser project={project} api={api} onSettings={() => {}} />);
  const sidebar = await screen.findByRole('complementary', { name: 'Repository' });
  await userEvent.dblClick(within(sidebar).getByRole('button', { name: 'harbor' }));
  expect(
    await screen.findByText(
      /switched from detached HEAD to harbor\. Warning: you are leaving 1 commit behind.*abc1234 Drift/s,
    ),
  ).toBeVisible();
});

test('graph ref chips name the full ref in their title, since a long ref truncates', async () => {
  render(<GitBrowser project={project} api={previewGitApi(project)} onSettings={() => {}} />);
  const commit = await screen.findByRole('button', { name: /4ba81b2/ });
  expect(within(commit).getByTitle('origin/main · Remote-tracking branch, as last fetched')).toHaveTextContent(
    'origin/main',
  );
});

test('branch badges show the exact counts Git reports, and none when the upstream is gone', async () => {
  const api = previewGitApi(project);
  const read = api.repository;
  api.repository = async (prefix) => {
    const view = await read(prefix);
    const tracked = (name: string, tracking: { ahead: number; behind: number } | null) => {
      const tip = view.local_branches.find((branch) => branch.name === name)!;
      tip.upstream = { remote: 'origin', branch: name, tracking };
    };
    tracked('main', { ahead: 412, behind: 3 });
    tracked('harbor', null);
    return view;
  };
  render(<GitBrowser project={project} api={api} onSettings={() => {}} />);
  const branch = async (name: string) => (await screen.findByRole('button', { name })).closest('li')!;
  expect(await branch('main')).toHaveTextContent('main412 ahead3 behind');
  expect((await branch('harbor')).textContent).toBe('harbor');
  const toolbar = screen.getByRole('group', { name: 'Git commands' });
  expect(within(toolbar).getByRole('button', { name: /^Push/ })).toHaveTextContent('Push412 ahead');
  expect(within(toolbar).getByRole('button', { name: /^Pull/ })).toHaveTextContent('Pull3 behind');
});

/** The preview API scaled so one 400-commit page is 4 preview commits. */
function pagedApi() {
  const api = previewGitApi(project);
  const repository = vi.fn((prefix: string, depth = 400) => api.repository(prefix, depth / 100));
  const commitPosition = async (prefix: string, commit: string) => {
    const position = await api.commitPosition(prefix, commit);
    return position === null ? null : position * 100;
  };
  return { ...api, repository, commitPosition };
}

test('revealing the end of the graph loads 400 more commits, and Refresh keeps that depth', async () => {
  const api = pagedApi();
  render(<GitBrowser project={project} api={api} onSettings={() => {}} />);
  await screen.findByRole('region', { name: 'Commit graph' });
  expect(within(graph()).getAllByRole('button', { name: /[0-9a-f]{7}/ })).toHaveLength(4);
  expect(within(graph()).queryByText(/commits$/)).not.toBeInTheDocument();

  await revealListEnds();
  await vi.waitFor(() => expect(within(graph()).getAllByRole('button', { name: /[0-9a-f]{7}/ })).toHaveLength(6));
  expect(api.repository).toHaveBeenLastCalledWith('TD', 800);

  await userEvent.click(screen.getByRole('button', { name: 'Refresh' }));
  await vi.waitFor(() => expect(api.repository).toHaveBeenLastCalledWith('TD', 800));
  expect(within(graph()).getAllByRole('button', { name: /[0-9a-f]{7}/ })).toHaveLength(6);
});

test('a failed page shows a notice with Retry above the graph and keeps the loaded rows', async () => {
  const api = pagedApi();
  render(<GitBrowser project={project} api={api} onSettings={() => {}} />);
  await screen.findByRole('region', { name: 'Commit graph' });
  api.repository.mockRejectedValueOnce({ kind: 'unavailable', message: 'Git could not be read.' });
  await revealListEnds();
  expect(await within(graph()).findByRole('alert')).toHaveTextContent('Git could not be read.');
  expect(within(graph()).getAllByRole('button', { name: /[0-9a-f]{7}/ })).toHaveLength(4);
  await userEvent.click(within(graph()).getByRole('button', { name: 'Retry' }));
  await vi.waitFor(() => expect(within(graph()).getAllByRole('button', { name: /[0-9a-f]{7}/ })).toHaveLength(6));
  expect(within(graph()).queryByRole('alert')).not.toBeInTheDocument();
});

test('clicking a branch whose tip is not loaded loads history down to it and selects it', async () => {
  const api = pagedApi();
  render(<GitBrowser project={project} api={api} onSettings={() => {}} />);
  await screen.findByRole('region', { name: 'Commit graph' });
  const view = await api.repository.mock.results[0].value;
  const outside = view.local_branches.find(
    (tip: { commit: string }) => !view.commits.some((c: { id: string }) => c.id === tip.commit),
  );
  await userEvent.click(screen.getByRole('button', { name: outside.name }));
  await vi.waitFor(() => expect(row(outside.commit.slice(0, 7))).toHaveAttribute('aria-pressed', 'true'));
  expect(api.repository).toHaveBeenLastCalledWith('TD', 800);
  expect(screen.queryByRole('status', { name: 'Branch result' })).not.toBeInTheDocument();
});

test('a failed load toward a commit shows the shared notice in the History pane', async () => {
  const api = pagedApi();
  render(<GitBrowser project={project} api={api} onSettings={() => {}} />);
  await screen.findByRole('region', { name: 'Commit graph' });
  const view = await api.repository.mock.results[0].value;
  const outside = view.local_branches.find(
    (tip: { commit: string }) => !view.commits.some((c: { id: string }) => c.id === tip.commit),
  );
  api.repository.mockRejectedValueOnce({ kind: 'unavailable', message: 'Git could not be read.' });
  await userEvent.click(screen.getByRole('button', { name: outside.name }));
  expect(await within(graph()).findByRole('alert')).toHaveTextContent('Git could not be read.');
  await userEvent.click(within(graph()).getByRole('button', { name: 'Retry' }));
  await vi.waitFor(() => expect(row(outside.commit.slice(0, 7))).toHaveAttribute('aria-pressed', 'true'));
});

test('a row clicked while a branch tip is still loading stays selected', async () => {
  const api = pagedApi();
  let resolve!: (position: number | null) => void;
  const position = api.commitPosition;
  api.commitPosition = (prefix, commit) =>
    new Promise((done) => (resolve = (value) => done(value))).then(() => position(prefix, commit)) as never;
  render(<GitBrowser project={project} api={api} onSettings={() => {}} />);
  await screen.findByRole('region', { name: 'Commit graph' });
  const view = await api.repository.mock.results[0].value;
  const outside = view.local_branches.find(
    (tip: { commit: string }) => !view.commits.some((c: { id: string }) => c.id === tip.commit),
  );
  await userEvent.click(screen.getByRole('button', { name: outside.name }));
  const loaded = view.commits[1].id.slice(0, 7);
  await userEvent.click(row(loaded));
  resolve(null);
  await vi.waitFor(() => expect(api.repository).toHaveBeenLastCalledWith('TD', 400));
  await new Promise((done) => setTimeout(done, 50));
  expect(row(loaded)).toHaveAttribute('aria-pressed', 'true');
  expect(screen.queryByText(/is on no branch/)).not.toBeInTheDocument();
  expect(screen.queryByRole('status', { name: 'Loading older commits' })).not.toBeInTheDocument();
  const calls = api.repository.mock.calls.length;
  await revealListEnds();
  await vi.waitFor(() => expect(api.repository.mock.calls.length).toBeGreaterThan(calls));
});

test('an earlier history load finishing does not clear a later load’s loading marker', async () => {
  const api = pagedApi();
  render(<GitBrowser project={project} api={api} onSettings={() => {}} />);
  await screen.findByRole('region', { name: 'Commit graph' });
  const view = await api.repository.mock.results[0].value;
  const outside = view.local_branches.find(
    (tip: { commit: string }) => !view.commits.some((c: { id: string }) => c.id === tip.commit),
  );
  const held: (() => void)[] = [];
  const read = api.repository.getMockImplementation()!;
  api.repository.mockImplementation(
    (prefix, depth) => new Promise((done) => held.push(() => done(read(prefix, depth)))),
  );
  await userEvent.click(screen.getByRole('button', { name: outside.name }));
  await vi.waitFor(() => expect(held).toHaveLength(1));
  await userEvent.click(screen.getByRole('button', { name: outside.name }));
  await vi.waitFor(() => expect(held).toHaveLength(2));
  held[0]();
  await new Promise((done) => setTimeout(done, 50));
  expect(screen.getByRole('status', { name: 'Loading older commits' })).toBeInTheDocument();
  held[1]();
  await vi.waitFor(() => expect(row(outside.commit.slice(0, 7))).toHaveAttribute('aria-pressed', 'true'));
  expect(screen.queryByRole('status', { name: 'Loading older commits' })).not.toBeInTheDocument();
});

test('a worktree without commits can be selected beside the history and offers nothing that needs a commit', async () => {
  const api = previewGitApi(project);
  const read = api.repository;
  api.repository = async (prefix) => {
    const view = await read(prefix);
    return { ...view, worktrees: [...view.worktrees, { path: '/preview/fresh', branch: 'fresh', head: null }] };
  };
  render(<GitBrowser project={project} api={api} onSettings={() => {}} />);
  await userEvent.click(await screen.findByRole('button', { name: 'fresh · fresh' }));
  expect(screen.getByRole('combobox', { name: 'Command worktree' })).toHaveDisplayValue('fresh · fresh');
  fireEvent.contextMenu(row('4ba81b2'));
  expect(screen.getByRole('menuitem', { name: 'Reset current branch to here' })).toBeDisabled();
  await userEvent.keyboard('{Escape}');
  fireEvent.contextMenu(screen.getByRole('button', { name: 'harbor' }));
  expect(screen.getByRole('menuitem', { name: 'Merge into current' })).toBeDisabled();
  expect(screen.getByRole('menuitem', { name: 'Rebase current onto this' })).toBeDisabled();
});

/** Local changes of /preview/tide, and an agent that commits there behind the operator's back. */
async function openLocalChanges() {
  const api = previewGitApi(project);
  render(<GitBrowser project={project} api={api} onSettings={() => {}} />);
  await screen.findByRole('region', { name: 'Commit graph' });
  await userEvent.click(screen.getByRole('button', { name: 'Local changes' }));
  await screen.findByRole('button', { name: 'Unstage sensor.conf' });
  const agentCommits = async () => {
    const { branch, head } = await api.localChanges('TD', '/preview/tide');
    await api.commit('TD', '/preview/tide', branch, head!.commit, 'Agent work');
  };
  const refresh = async () => {
    await userEvent.click(screen.getByRole('button', { name: 'Refresh' }));
    await screen.findByRole('button', { name: 'Stage sensor.conf' });
  };
  return { api, agentCommits, refresh };
}
const amendBox = () => screen.getByRole('checkbox', { name: 'Amend the last commit' });
const messageBox = () => screen.getByRole('textbox', { name: 'Commit message' });

test('a refresh keeps Amend and its message, and never amends a newer commit than the one it was ticked for', async () => {
  const { api, agentCommits, refresh } = await openLocalChanges();
  const amend = vi.spyOn(api, 'amend');
  const ticked = (await api.localChanges('TD', '/preview/tide')).head!.commit;
  await userEvent.click(amendBox());
  await userEvent.type(messageBox(), ', reworded');
  await agentCommits();
  await refresh();
  expect(amendBox()).toBeChecked();
  expect(messageBox()).toHaveValue('Sample once a minute, reworded');

  await userEvent.click(screen.getByRole('button', { name: 'Amend' }));
  expect(await screen.findByRole('alert')).toHaveTextContent('another latest commit');
  expect(amend).toHaveBeenLastCalledWith('TD', '/preview/tide', 'main', ticked, 'Sample once a minute, reworded');
  expect((await api.localChanges('TD', '/preview/tide')).head!.message).toBe('Agent work');

  // Choosing Amend again takes the newer commit and keeps what was typed.
  await refresh();
  await userEvent.click(amendBox());
  await userEvent.click(amendBox());
  expect(messageBox()).toHaveValue('Sample once a minute, reworded');
  await userEvent.click(screen.getByRole('button', { name: 'Amend' }));
  expect(await screen.findByRole('status', { name: 'Commit result' })).toHaveTextContent('Amended HEAD as');
});

test('unticking Amend clears a message that was not edited', async () => {
  await openLocalChanges();
  await userEvent.click(amendBox());
  expect(messageBox()).toHaveValue('Sample once a minute');
  await userEvent.click(amendBox());
  expect(messageBox()).toHaveValue('');
});

test('Commit is refused after an unseen commit, even when staging read Git again, and a refresh is enough to continue', async () => {
  const { agentCommits, refresh } = await openLocalChanges();
  await userEvent.type(messageBox(), 'Keep notes');
  await agentCommits();
  await userEvent.click(screen.getByRole('button', { name: 'Stage notes.md' }));
  await screen.findByRole('button', { name: 'Unstage notes.md' });
  await userEvent.click(screen.getByRole('button', { name: 'Commit' }));
  expect(await screen.findByRole('alert')).toHaveTextContent('another latest commit');

  await refresh();
  expect(messageBox()).toHaveValue('Keep notes');
  await userEvent.click(screen.getByRole('button', { name: 'Commit' }));
  expect(await screen.findByRole('status', { name: 'Commit result' })).toHaveTextContent('Committed');
});

test('a stash Git saved before failing says so and appears without a manual Refresh', async () => {
  const api = previewGitApi(project);
  const stash = api.stash;
  api.stash = async (...args) => {
    await stash(...args);
    throw { kind: 'unavailable', message: 'The stash was saved, but Git then failed.' };
  };
  render(<GitBrowser project={project} api={api} onSettings={() => {}} />);
  const commands = await screen.findByRole('group', { name: 'Git commands' });
  await userEvent.click(within(commands).getByRole('button', { name: 'Stash' }));
  const sheet = screen.getByRole('dialog', { name: 'Stash' });
  await userEvent.click(within(sheet).getByRole('button', { name: 'Stash' }));
  expect(await screen.findByText('The stash was saved, but Git then failed.')).toBeVisible();
  const stashes = screen.getByRole('group', { name: 'Stashes' });
  expect(await within(stashes).findByRole('button', { name: /^Stashes.*2/ })).toBeVisible();
  expect(screen.getByText('The stash was saved, but Git then failed.')).toBeVisible();
});
