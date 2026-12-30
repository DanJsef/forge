import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, vi } from 'vitest';
import { App } from './App';
import { type RefreshEvent, UncertainOutcome } from './api';
import type { Project } from './generated/contracts';
import { invoke } from '@tauri-apps/api/core';
import { preferencesStorageKey } from './preferences';
import { atlas, ticket, backendLabel, api, openCreate, openLabels } from './test/appFixtures';
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

beforeEach(() => {
  vi.unstubAllGlobals();
  vi.mocked(invoke).mockImplementation(async (command) => (command === 'discover_work_group_parents' ? [] : undefined));
  localStorage.clear();
  document.documentElement.style.removeProperty('--interface-scale');
});

async function fillCreate(dialog: HTMLElement) {
  await userEvent.type(within(dialog).getByLabelText('Project name'), 'Atlas');
  await userEvent.type(within(dialog).getByLabelText('Prefix'), 'at');
}

test('sidebar counts use committed aggregates, survive filtering, and refresh on store invalidation', async () => {
  const mockApi = api([atlas, { ...atlas, id: 'second', name: 'Second project', prefix: 'SP' }], [ticket]);
  let refresh!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    refresh = listener;
    return () => {};
  });
  vi.mocked(mockApi.projectTicketCounts).mockResolvedValue([{ project_prefix: 'AT', unfinished_count: 16 }]);
  render(<App api={mockApi} />);
  expect(await screen.findByRole('button', { name: 'Atlas (AT), 16 unfinished tickets' })).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: 'Ready' }));
  expect(screen.getByRole('button', { name: 'Atlas (AT), 16 unfinished tickets' })).toBeVisible();
  vi.mocked(mockApi.projectTicketCounts).mockResolvedValue([{ project_prefix: 'AT', unfinished_count: 15 }]);
  await act(async () => refresh({ status: 'invalidated', code: null, message: null }));
  expect(await screen.findByRole('button', { name: 'Atlas (AT), 15 unfinished tickets' })).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: 'Search tickets, projects and commands' }));
  await userEvent.type(
    screen.getByRole('textbox', { name: 'Search tickets, projects, work groups, modules and actions' }),
    'Second',
  );
  expect(screen.getByRole('option', { name: /Second project/ })).toBeVisible();
});

test('the rail names a release by its version, and a developer build also by its commit', async () => {
  const { unmount } = render(<App api={api([atlas])} />);
  expect(await screen.findByText('Forge 1.2.3')).toBeVisible();
  unmount();

  const developer = api([atlas]);
  const identity = { release: '1.2.3', build: '1', kind: 'developer', commit: 'abc123def456' } as const;
  vi.mocked(developer.releaseIdentity).mockResolvedValue({ ...identity, uncommitted_changes: true });
  const dirty = render(<App api={developer} />);
  const commit = await screen.findByRole('code');
  expect(commit).toHaveTextContent(/^abc123def456$/);
  expect(commit.parentElement).toHaveTextContent(/^Forge Dev 1\.2\.3 · abc123def456 · uncommitted changes$/);
  dirty.unmount();

  vi.mocked(developer.releaseIdentity).mockResolvedValue({ ...identity, uncommitted_changes: false });
  render(<App api={developer} />);
  expect((await screen.findByRole('code')).parentElement).toHaveTextContent(/^Forge Dev 1\.2\.3 · abc123def456$/);
});

test('keyboard shortcut help opens from the rail and Escape returns focus', async () => {
  render(<App api={api([atlas])} />);
  const trigger = await screen.findByRole('button', { name: 'Keyboard shortcuts' });
  await userEvent.click(trigger);
  expect(screen.getByRole('dialog', { name: 'Keyboard shortcuts' })).toHaveTextContent('Save the draft');
  await userEvent.keyboard('{Escape}');
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  expect(trigger).toHaveFocus();
});

test('Cmd+plus enlarges the production interface and Cmd+0 resets it', () => {
  render(<App api={api()} />);

  fireEvent.keyDown(window, { key: '+', metaKey: true });
  fireEvent.keyDown(window, { key: '+', metaKey: true });
  expect(Number.parseFloat(document.documentElement.style.getPropertyValue('--interface-scale'))).toBeCloseTo(1.4);

  fireEvent.keyDown(window, { key: '0', metaKey: true });
  expect(document.documentElement.style.getPropertyValue('--interface-scale')).toBe('1');
});

test('creating a project from restored archived navigation reveals the new active project', async () => {
  localStorage.setItem(preferencesStorageKey, JSON.stringify({ version: 1, showArchived: true, projects: {} }));
  const mockApi = api();
  vi.mocked(mockApi.projectTicketCounts).mockResolvedValue([{ project_prefix: 'AT', unfinished_count: 0 }]);
  render(<App api={mockApi} />);
  expect(await screen.findByText('No archived projects.')).toBeVisible();
  const dialog = await openCreate();
  await fillCreate(dialog);
  await userEvent.click(within(dialog).getByRole('button', { name: 'Create project' }));
  expect(await screen.findByRole('button', { name: 'Atlas (AT), 0 unfinished tickets' })).toBeVisible();
  expect(screen.queryByText('No archived projects.')).not.toBeInTheDocument();
});

test('create dialog puts initial focus on the project name', async () => {
  render(<App api={api()} />);
  const dialog = await openCreate();
  expect(within(dialog).getByLabelText('Project name')).toHaveFocus();
});

test('a definite failure keeps the draft and reports a useful error', async () => {
  const mockApi = api();
  vi.mocked(mockApi.createProject).mockRejectedValue({
    code: 'prefix_taken',
    message: 'That project prefix is already in use.',
  });
  render(<App api={mockApi} />);
  const dialog = await openCreate();
  await fillCreate(dialog);
  await userEvent.click(within(dialog).getByRole('button', { name: 'Create project' }));

  expect(await within(dialog).findByText('Could not save project')).toBeVisible();
  expect(within(dialog).getByLabelText('Project name')).toHaveValue('Atlas');
  expect(within(dialog).getByLabelText('Prefix')).toHaveValue('AT');
});

test.each([
  ['storage_incompatible', /Update or restart Forge/i],
  ['storage_open', /Check its location, free space, and permissions/i],
  ['storage_corrupt', /does not manage repair or backups/i],
])('startup distinguishes %s without replacing the unavailable committed view', async (code, expected) => {
  const mockApi = api();
  vi.mocked(mockApi.listProjects).mockRejectedValue({ code, message: 'raw storage failure' });
  render(<App api={mockApi} />);

  expect(await screen.findByText('Projects are unavailable.')).toBeVisible();
  expect(screen.getByText(expected)).toBeVisible();
  expect(screen.queryByRole('button', { name: /Atlas/ })).not.toBeInTheDocument();
});

test('an unresolved outcome retries the identical request and blocks accidental resubmission', async () => {
  const mockApi = api();
  let resolveFirst!: (value: { project: Project; changed: boolean }) => void;
  vi.mocked(mockApi.createProject).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        resolveFirst = resolve;
      }),
  );
  render(<App api={mockApi} />);
  const dialog = await openCreate();
  await fillCreate(dialog);
  const submit = within(dialog).getByRole('button', { name: 'Create project' });
  await userEvent.dblClick(submit);
  expect(mockApi.createProject).toHaveBeenCalledTimes(1);
  resolveFirst({ project: atlas, changed: true });
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
});

test('uncertain retry keeps its generated key even while the draft can change', async () => {
  const mockApi = api();
  vi.mocked(mockApi.createProject)
    .mockRejectedValueOnce(new UncertainOutcome())
    .mockResolvedValueOnce({ project: atlas, changed: true });
  render(<App api={mockApi} />);
  const dialog = await openCreate();
  await fillCreate(dialog);
  await userEvent.click(within(dialog).getByRole('button', { name: 'Create project' }));
  expect(await within(dialog).findByText('Outcome not confirmed')).toBeVisible();
  const firstRequest = vi.mocked(mockApi.createProject).mock.calls[0][0];

  await userEvent.type(within(dialog).getByLabelText('Project name'), ' changed draft');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Retry same request' }));
  await waitFor(() => expect(mockApi.createProject).toHaveBeenCalledTimes(2));
  expect(vi.mocked(mockApi.createProject).mock.calls[1][0]).toEqual(firstRequest);
  expect(await within(dialog).findByText('Newer draft retained')).toBeVisible();
  expect(within(dialog).getByLabelText('Project name')).toHaveValue('Atlas changed draft');

  await userEvent.click(within(dialog).getByRole('button', { name: 'Save name' }));
  expect(mockApi.renameProject).toHaveBeenCalledWith(
    expect.objectContaining({
      name: 'Atlas changed draft',
      prefix: 'AT',
      expected_revision: atlas.revision,
    }),
  );
});

test('ticket rows show committed numeric unmet blocker counts', async () => {
  const mockApi = api([atlas], [{ ...ticket, ready: false, blocked: true }]);
  vi.mocked(mockApi.ticketBlockerCounts).mockResolvedValue({ 'AT-1': 2 });
  render(<App api={mockApi} />);
  expect(await screen.findByText('Blocked · 2')).toHaveClass('chip', 'warning');
  expect(mockApi.ticketBlockerCounts).toHaveBeenCalledWith('AT');
});

test('ticket rows that are neither ready nor blocked show no readiness chip', async () => {
  render(<App api={api([atlas], [{ ...ticket, ready: false, blocked: false }])} />);
  const row = await screen.findByRole('button', { name: /^AT-1 Map the terrain/ });
  expect(row.querySelector('.chip')).toBeNull();
});

test('a committed refresh replaces blocked counts and readiness together', async () => {
  const blocked = { ...ticket, blocked: true, ready: false };
  const mockApi = api([atlas], [blocked]);
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  vi.mocked(mockApi.ticketBlockerCounts).mockResolvedValueOnce({ 'AT-1': 2 }).mockResolvedValue({ 'AT-1': 1 });
  render(<App api={mockApi} />);
  expect(await screen.findByText('Blocked · 2')).toBeVisible();
  act(() => notify({ status: 'invalidated', code: null, message: null }));
  expect(await screen.findByText('Blocked · 1')).toBeVisible();
});

test('opening Project settings focuses the open section, not the hidden archive action', async () => {
  render(<App api={api([atlas])} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Project settings' }));
  await waitFor(() => expect(screen.getByRole('button', { name: 'General' })).toHaveFocus());
  await userEvent.click(screen.getByRole('button', { name: 'Archive' }));
  expect(screen.getByRole('button', { name: 'Archive' })).toHaveFocus();
});

test('rename keeps the prefix immutable and focuses the editable name', async () => {
  render(<App api={api([atlas])} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Project settings' }));
  await userEvent.click(screen.getByRole('button', { name: 'Rename project' }));
  const dialog = screen.getByRole('dialog');
  expect(within(dialog).getByLabelText('Project name')).toHaveFocus();
  expect(within(dialog).getByLabelText('Prefix')).toBeDisabled();
});

test('a late successful result keeps edits made after submission', async () => {
  const mockApi = api();
  let resolveCreate!: (value: { project: Project; changed: boolean }) => void;
  vi.mocked(mockApi.createProject).mockImplementation(
    () =>
      new Promise((resolve) => {
        resolveCreate = resolve;
      }),
  );
  render(<App api={mockApi} />);
  const dialog = await openCreate();
  await fillCreate(dialog);
  await userEvent.click(within(dialog).getByRole('button', { name: 'Create project' }));
  await userEvent.type(within(dialog).getByLabelText('Project name'), ' revised');

  resolveCreate({ project: atlas, changed: true });

  expect(await within(dialog).findByText('Newer draft retained')).toBeVisible();
  expect(within(dialog).getByLabelText('Project name')).toHaveValue('Atlas revised');
});

test('Escape closes the dialog and restores focus to its trigger', async () => {
  render(<App api={api()} />);
  const trigger = await screen.findByRole('button', { name: 'Create project' });
  await userEvent.click(trigger);
  expect(screen.getByRole('dialog')).toBeVisible();

  await userEvent.keyboard('{Escape}');

  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  await waitFor(() => expect(trigger).toHaveFocus());
});

test('a refreshed project revision requires explicit review without rebasing the rename draft', async () => {
  const refreshed = { ...atlas, name: 'CLI project name', revision: 'revision-2' };
  const mockApi = api([atlas]);
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  vi.mocked(mockApi.listProjects).mockResolvedValueOnce([atlas]).mockResolvedValue([refreshed]);
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Project settings' }));
  await userEvent.click(screen.getByRole('button', { name: 'Rename project' }));
  const dialog = screen.getByRole('dialog');
  const name = within(dialog).getByLabelText('Project name');
  await userEvent.clear(name);
  await userEvent.type(name, 'My project draft');

  act(() => notify({ status: 'invalidated', code: null, message: null }));

  expect(await within(dialog).findByText('Review refreshed project')).toBeVisible();
  expect(within(dialog).getByText('CLI project name')).toBeVisible();
  expect(name).toHaveValue('My project draft');
  expect(within(dialog).getByRole('button', { name: 'Save name' })).toBeDisabled();
  await userEvent.click(within(dialog).getByRole('button', { name: 'Keep my name draft' }));
  await userEvent.click(within(dialog).getByRole('button', { name: 'Save name' }));
  expect(mockApi.renameProject).toHaveBeenCalledWith(
    expect.objectContaining({
      name: 'My project draft',
      expected_revision: 'revision-2',
    }),
  );
});

test('archive is a separate guarded action and archived projects remain explicitly inspectable', async () => {
  const archived = { ...atlas, archived: true, revision: 'revision-2' };
  const mockApi = api([atlas], [ticket]);
  vi.mocked(mockApi.listLabels).mockResolvedValue([backendLabel]);
  vi.mocked(mockApi.labelSettings).mockResolvedValue({
    labels: [{ label: backendLabel, ticket_count: 2 }],
    requirements: [{ action: 'queue_work_group', label_id: backendLabel.id }],
  });
  vi.mocked(mockApi.archiveProject).mockResolvedValue({ project: archived, changed: true });
  vi.mocked(mockApi.listProjects).mockResolvedValueOnce([atlas]).mockResolvedValue([archived]);
  render(<App api={mockApi} />);

  await userEvent.click(await screen.findByRole('button', { name: 'Project settings' }));
  await userEvent.click(screen.getByRole('button', { name: 'Archive' }));
  expect(await screen.findByRole('button', { name: 'Archive project' })).toBeVisible();
  expect(within(screen.getByRole('navigation', { name: 'Breadcrumb' })).getByText('Project settings')).toHaveAttribute(
    'aria-current',
    'page',
  );
  await userEvent.click(screen.getByRole('button', { name: 'Archive project' }));
  const confirmation = screen.getByRole('alertdialog', { name: 'Archive Atlas' });
  await userEvent.click(within(confirmation).getByRole('button', { name: 'Confirm archive' }));

  expect(mockApi.archiveProject).toHaveBeenCalledWith({
    request_key: expect.any(String),
    prefix: 'AT',
    expected_revision: 'revision-1',
  });
  expect(await screen.findByText('Read-only archived project')).toBeVisible();
  expect(screen.queryByRole('button', { name: 'Rename project' })).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'New ticket' })).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Restore project' })).toBeVisible();
  await openLabels();
  expect(await screen.findByRole('button', { name: 'Backend Required', current: true })).toBeVisible();
  expect(screen.getByRole('checkbox', { name: 'Queue work groups' })).toBeChecked();
  expect(screen.getByRole('checkbox', { name: 'Queue work groups' })).toBeDisabled();
  expect(screen.getByText('A ticket needs this label now.')).toBeVisible();
  expect(
    within(screen.getByRole('region', { name: 'Backend' })).getByText('Used by 2 tickets', { exact: false }),
  ).toBeVisible();
  for (const name of ['New label', 'Rename', 'Delete label'])
    expect(screen.queryByRole('button', { name })).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: /Atlas/ })).not.toBeInTheDocument();

  await userEvent.click(screen.getByRole('button', { name: 'Archived projects (1)' }));
  expect(screen.getByRole('button', { name: /Atlas/ })).toBeVisible();
});

test('an external archive preserves an open ticket draft and makes it read-only until restore', async () => {
  const archived = { ...atlas, archived: true, revision: 'revision-2' };
  const mockApi = api([atlas], [ticket]);
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  vi.mocked(mockApi.listProjects).mockResolvedValueOnce([atlas]).mockResolvedValue([archived]);
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  const title = await screen.findByLabelText('Title');
  await userEvent.clear(title);
  await userEvent.type(title, 'Retained draft');

  act(() => notify({ status: 'invalidated', code: null, message: null }));

  expect(await screen.findByText('Read-only archived project')).toBeVisible();
  expect(title).toHaveValue('Retained draft');
  expect(title).toBeDisabled();
  expect(screen.queryByRole('button', { name: 'Save changes' })).not.toBeInTheDocument();
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
});

test('restoring the last archived project keeps a route back to active navigation', async () => {
  const archived = { ...atlas, archived: true, revision: 'revision-2' };
  const mockApi = api([archived], [ticket]);
  vi.mocked(mockApi.restoreProject).mockResolvedValue({ project: atlas, changed: true });
  vi.mocked(mockApi.listProjects).mockResolvedValueOnce([archived]).mockResolvedValue([atlas]);
  render(<App api={mockApi} />);

  await userEvent.click(await screen.findByRole('button', { name: 'Archived projects (1)' }));
  await userEvent.click(screen.getByRole('button', { name: /Atlas/ }));
  await userEvent.click(await screen.findByRole('button', { name: 'Restore project' }));

  expect(mockApi.restoreProject).toHaveBeenCalledWith({
    request_key: expect.any(String),
    prefix: 'AT',
    expected_revision: 'revision-2',
  });
  const activeNavigation = await screen.findByRole('button', { name: 'Active projects' });
  await userEvent.click(activeNavigation);
  expect(screen.getByRole('button', { name: /Atlas/ })).toBeVisible();
});

test('a capture draft survives an external archive and project restore', async () => {
  const archived = { ...atlas, archived: true, revision: 'revision-2' };
  const mockApi = api([atlas]);
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  vi.mocked(mockApi.listProjects).mockResolvedValueOnce([atlas]).mockResolvedValue([archived]);
  vi.mocked(mockApi.restoreProject).mockResolvedValue({ project: atlas, changed: true });
  render(<App api={mockApi} />);
  await screen.findByText('No tickets yet.');
  await userEvent.keyboard('n');
  const title = screen.getByLabelText('Title');
  await userEvent.type(title, 'Retained capture draft');

  act(() => notify({ status: 'invalidated', code: null, message: null }));
  await screen.findByText('Read-only archived project');
  expect(screen.queryByRole('dialog', { name: 'New ticket' })).not.toBeInTheDocument();
  vi.mocked(mockApi.listProjects).mockResolvedValue([atlas]);
  await userEvent.click(screen.getByRole('button', { name: 'Restore project' }));

  const restoredDialog = await screen.findByRole('dialog', { name: 'New ticket' });
  expect(within(restoredDialog).getByLabelText('Title')).toHaveValue('Retained capture draft');
  expect(mockApi.createTicket).not.toHaveBeenCalled();
});
