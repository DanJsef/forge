import { ticketsCrumb } from './test/appFixtures';
import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, vi } from 'vitest';
import { App } from './App';
import { type RefreshEvent } from './api';
import type { Project, TicketDetails, TicketListItem } from './generated/contracts';
import { invoke } from '@tauri-apps/api/core';
import { preferencesStorageKey } from './preferences';
import { atlas, ticket, ticketDetails, api } from './test/appFixtures';
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

beforeEach(() => {
  vi.unstubAllGlobals();
  vi.mocked(invoke).mockImplementation(async (command) => (command === 'discover_work_group_parents' ? [] : undefined));
  localStorage.clear();
  document.documentElement.style.removeProperty('--interface-scale');
});

test('corrupt or missing navigation preferences fall back without domain writes', async () => {
  localStorage.setItem(preferencesStorageKey, '{not json');
  const corruptApi = api([atlas], [ticket]);
  const first = render(<App api={corruptApi} />);
  expect(await screen.findByRole('button', { name: /Map the terrain/ })).toBeVisible();
  expect(corruptApi.createProject).not.toHaveBeenCalled();
  expect(corruptApi.updateTicket).not.toHaveBeenCalled();
  first.unmount();

  localStorage.setItem(
    preferencesStorageKey,
    JSON.stringify({
      version: 1,
      selectedProjectId: 'missing-project',
      showArchived: false,
      projects: {
        [atlas.id]: {
          view: 'active',
          search: '',
          labelId: '',
          ticketFilter: 'all',
          sort: 'created_at',
          direction: 'desc',
          collapsed: ['done', 'canceled'],
          selectedTicketRef: 'AT-404',
          ticketOpen: true,
        },
      },
    }),
  );
  const missingApi = api([atlas], [ticket]);
  vi.mocked(missingApi.getTicket).mockRejectedValue({ code: 'not_found', message: 'Ticket not found' });
  render(<App api={missingApi} />);

  expect(await screen.findByRole('button', { name: /Map the terrain/ })).toBeVisible();
  expect(screen.queryByRole('heading', { name: 'Map the terrain' })).not.toBeInTheDocument();
  expect(missingApi.createProject).not.toHaveBeenCalled();
  expect(missingApi.updateTicket).not.toHaveBeenCalled();
});

test('relaunch restores an archived project trash view for read-only inspection', async () => {
  const archived = { ...atlas, archived: true, revision: 'revision-2' };
  const trashed = { ...ticket, trashed_at: '2026-09-21T00:00:00Z', ready: false };
  localStorage.setItem(
    preferencesStorageKey,
    JSON.stringify({
      version: 1,
      selectedProjectId: atlas.id,
      showArchived: false,
      projects: {
        [atlas.id]: {
          view: 'trash',
          search: '',
          labelId: '',
          ticketFilter: 'all',
          sort: 'created_at',
          direction: 'desc',
          collapsed: ['done', 'canceled'],
          selectedTicketRef: 'AT-1',
          ticketOpen: false,
        },
      },
    }),
  );
  const mockApi = api([archived]);
  vi.mocked(mockApi.listTrashedTickets).mockResolvedValue({ tickets: [trashed], next_cursor: null });
  render(<App api={mockApi} />);

  expect(await screen.findByText('Read-only archived project')).toBeVisible();
  expect(screen.getByRole('button', { name: 'Active projects' })).toBeVisible();
  expect(await screen.findByRole('button', { name: /Map the terrain/ })).toBeVisible();
  expect(screen.getByRole('button', { name: 'Trash' })).toHaveAttribute('aria-current', 'page');
});

test('relaunch reads the open ticket independently without traversing later pages', async () => {
  const later = { ...ticket, ref: 'AT-2', title: 'Later page ticket' };
  localStorage.setItem(
    preferencesStorageKey,
    JSON.stringify({
      version: 1,
      selectedProjectId: atlas.id,
      showArchived: false,
      projects: {
        [atlas.id]: {
          view: 'active',
          search: '',
          labelId: '',
          ticketFilter: 'all',
          sort: 'created_at',
          direction: 'desc',
          collapsed: ['done', 'canceled'],
          selectedTicketRef: later.ref,
          ticketOpen: true,
        },
      },
    }),
  );
  const mockApi = api([atlas], [ticket]);
  vi.mocked(mockApi.listTickets)
    .mockResolvedValueOnce({ tickets: [ticket], next_cursor: 'page-2' })
    .mockResolvedValueOnce({ tickets: [later], next_cursor: null })
    .mockResolvedValue({ tickets: [ticket, later], next_cursor: null });
  vi.mocked(mockApi.getTicket).mockResolvedValue({ ...ticketDetails, ...later });
  render(<App api={mockApi} />);

  expect(await screen.findByRole('heading', { name: 'Later page ticket' })).toBeVisible();
  expect(mockApi.listTickets).not.toHaveBeenCalledWith('AT', 'page-2');
  await userEvent.keyboard('{Escape}');
  expect(screen.getByRole('button', { name: /^To-do 1$/ })).toBeVisible();
});

test('relaunch restores the last project, ticket page, and each project query', async () => {
  const beta: Project = { ...atlas, id: 'project-2', name: 'Beta', prefix: 'BT' };
  const betaTicket: TicketListItem = { ...ticket, ref: 'BT-1', project_prefix: 'BT', title: 'Beta ticket' };
  const mockApi = api([atlas, beta], [ticket]);
  vi.mocked(mockApi.listTickets).mockImplementation(async (prefix) => ({
    tickets: prefix === 'AT' ? [ticket] : [betaTicket],
    next_cursor: null,
  }));
  vi.mocked(mockApi.getTicket).mockImplementation(async (reference) =>
    reference === 'AT-1' ? ticketDetails : { ...ticketDetails, ...betaTicket },
  );
  const first = render(<App api={mockApi} />);

  await userEvent.type(await screen.findByRole('textbox', { name: 'Search tickets' }), 'Map');
  await userEvent.selectOptions(screen.getByRole('combobox', { name: 'Sort tickets' }), 'title');
  await userEvent.click(screen.getByRole('button', { name: /Beta/ }));
  await userEvent.click(await screen.findByRole('button', { name: /Beta ticket/ }));
  expect(await screen.findByRole('heading', { name: 'Beta ticket' })).toBeVisible();

  first.unmount();
  render(<App api={mockApi} />);

  expect(await screen.findByRole('heading', { name: 'Beta ticket' })).toBeVisible();
  await userEvent.keyboard('{Escape}');
  await userEvent.click(screen.getByRole('button', { name: /Atlas/ }));
  expect(await screen.findByRole('textbox', { name: 'Search tickets' })).toHaveValue('Map');
  expect(screen.getByRole('combobox', { name: 'Sort tickets' })).toHaveValue('title');
});

test('ticket drafts survive switching projects', async () => {
  const beta: Project = { ...atlas, id: 'project-2', name: 'Beta', prefix: 'BT' };
  const betaTicket: TicketListItem = { ...ticket, ref: 'BT-1', project_prefix: 'BT', title: 'Beta ticket' };
  const mockApi = api([atlas, beta], [ticket]);
  vi.mocked(mockApi.listTickets).mockImplementation(async (prefix) => ({
    tickets: prefix === 'AT' ? [ticket] : [betaTicket],
    next_cursor: null,
  }));
  vi.mocked(mockApi.getTicket).mockImplementation(async (reference) =>
    reference === 'AT-1' ? ticketDetails : { ...ticketDetails, ...betaTicket },
  );
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  await userEvent.clear(await screen.findByLabelText('Title'));
  await userEvent.type(screen.getByLabelText('Title'), 'Atlas draft');

  await userEvent.click(screen.getByRole('button', { name: /Beta/ }));
  await userEvent.click(await screen.findByRole('button', { name: /Beta ticket/ }));
  await userEvent.click(screen.getByRole('button', { name: /Atlas/ }));
  await waitFor(() => expect(document.getElementById('title-AT-1')).toHaveValue('Atlas draft'));
});

test('external refresh updates committed views but preserves a focused stale draft and caret', async () => {
  const current = { ...ticket, title: 'CLI title', stage: 'in-progress' as const, revision: 'ticket-revision-2' };
  const mockApi = api([atlas], [ticket]);
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  vi.mocked(mockApi.getTicket)
    .mockResolvedValueOnce(ticketDetails)
    .mockResolvedValue({ ...ticketDetails, ...current });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  vi.mocked(mockApi.listTickets).mockResolvedValue({ tickets: [current], next_cursor: null });
  const title = (await screen.findByLabelText('Title')) as HTMLInputElement;
  await userEvent.clear(title);
  await userEvent.type(title, 'My draft');
  title.setSelectionRange(2, 2);

  act(() => notify({ status: 'invalidated', code: null, message: null }));

  expect(await screen.findByText('Review refreshed ticket')).toBeVisible();
  expect(title).toHaveValue('My draft');
  expect(title).toHaveFocus();
  expect(title.selectionStart).toBe(2);
  expect(screen.getAllByText('CLI title')).not.toHaveLength(0);
  await userEvent.click(ticketsCrumb());
  expect(screen.getByRole('button', { name: /CLI title/ })).toBeVisible();
});

test('external graph refresh updates relationships and readiness while preserving a focused draft', async () => {
  const blocker: TicketListItem = { ...ticket, ref: 'AT-2', title: 'CLI blocker', revision: 'blocker-revision-1' };
  const dependentAfter = { ...ticket, blocked: true, ready: false, revision: 'ticket-revision-2' };
  const latest: TicketDetails = {
    ...ticketDetails,
    ...dependentAfter,
    blocker_refs: ['AT-2'],
    unmet_blocker_refs: ['AT-2'],
  };
  const mockApi = api([atlas], [ticket, blocker]);
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  vi.mocked(mockApi.listTickets)
    .mockResolvedValueOnce({ tickets: [ticket, blocker], next_cursor: null })
    .mockResolvedValue({ tickets: [dependentAfter, blocker], next_cursor: null });
  vi.mocked(mockApi.getTicket).mockResolvedValueOnce(ticketDetails).mockResolvedValue(latest);
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  const title = (await screen.findByLabelText('Title')) as HTMLInputElement;
  await userEvent.clear(title);
  await userEvent.type(title, 'Graph-safe draft');
  title.setSelectionRange(3, 3);

  act(() => notify({ status: 'invalidated', code: null, message: null }));

  expect(await screen.findByText('Review refreshed ticket')).toBeVisible();
  expect(screen.getByRole('button', { name: /AT-2.*CLI blocker/ })).toBeVisible();
  expect(screen.getByText('Blocked · 1')).toBeVisible();
  expect(screen.getByText('Blocked · 1')).toHaveClass('chip', 'warning');
  expect(title).toHaveValue('Graph-safe draft');
  expect(title).toHaveFocus();
  expect(title.selectionStart).toBe(3);
});

test('invalidation supersedes a ticket detail read already in flight', async () => {
  const current = { ...ticketDetails, title: 'CLI title', revision: 'ticket-revision-2' };
  const mockApi = api([atlas], [ticket]);
  let notify!: (event: RefreshEvent) => void;
  let resolveOld!: (value: TicketDetails) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  vi.mocked(mockApi.getTicket)
    .mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveOld = resolve;
        }),
    )
    .mockResolvedValue(current);
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));

  act(() => notify({ status: 'invalidated', code: null, message: null }));

  expect(await screen.findByRole('heading', { name: 'CLI title' })).toBeVisible();
  resolveOld(ticketDetails);
  await waitFor(() => expect(screen.getByRole('heading', { name: 'CLI title' })).toBeVisible());
});

test('background read failure keeps the last view stale and retryable', async () => {
  const refreshed = { ...ticket, title: 'Visible after retry', revision: 'ticket-revision-2' };
  const mockApi = api([atlas], [ticket]);
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  render(<App api={mockApi} />);
  expect(await screen.findByRole('button', { name: /Map the terrain/ })).toBeVisible();
  vi.mocked(mockApi.listTickets)
    .mockRejectedValueOnce({ code: 'contention', message: 'Forge is busy.' })
    .mockResolvedValue({ tickets: [refreshed], next_cursor: null });

  act(() => notify({ status: 'invalidated', code: null, message: null }));

  expect(await screen.findByText('This ticket view may be out of date.')).toBeVisible();
  expect(screen.getByRole('button', { name: /Map the terrain/ })).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: 'Retry refresh' }));
  expect(await screen.findByRole('button', { name: /Visible after retry/ })).toBeVisible();
  expect(screen.queryByText('This ticket view may be out of date.')).not.toBeInTheDocument();
});

test('an already-open desktop preserves its committed view and states the corruption recovery boundary', async () => {
  const mockApi = api([atlas], [ticket]);
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  render(<App api={mockApi} />);
  expect(await screen.findByRole('button', { name: /Map the terrain/ })).toBeVisible();

  act(() => notify({ status: 'failed', code: 'storage_corrupt', message: 'corrupt' }));

  expect(await screen.findByText(/does not manage repair or backups/i)).toBeVisible();
  expect(screen.getByRole('button', { name: /Map the terrain/ })).toBeVisible();
});

test('description opens in a safe local Markdown preview and only follows HTTP links', async () => {
  const mockApi = api([atlas], [ticket]);
  const markdown = [
    '# Notes',
    '',
    '- first item',
    '',
    '```ts',
    'const local = true;',
    '```',
    '',
    '[Website](https://example.com/docs)',
    '[Script](javascript:alert(1))',
    '[Local file](file:///etc/passwd)',
    '[Executable](data:text/html,unsafe)',
    '[Mail](mailto:person@example.com)',
    '[Protocol relative](//example.com/path)',
    '![Remote image](https://example.com/tracker.png)',
    '![Local image](file:///tmp/private.png)',
    '<script>alert("no")</script>',
    '<iframe src="https://example.com/embed"></iframe>',
    '<img src="https://example.com/raw.png">',
  ].join('\n');
  vi.mocked(mockApi.getTicket).mockResolvedValue({ ...ticketDetails, description: markdown });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));

  expect(screen.getByRole('tab', { name: 'Preview' })).toHaveAttribute('aria-selected', 'true');
  expect(screen.getByRole('heading', { name: 'Notes' })).toBeVisible();
  expect(screen.getByText('first item')).toBeVisible();
  expect(screen.getByText('const local = true;')).toBeVisible();
  expect(document.querySelector('img:not(.brand-mark), iframe, script')).toBeNull();
  for (const name of ['Script', 'Local file', 'Executable', 'Mail', 'Protocol relative']) {
    expect(screen.queryByRole('link', { name })).not.toBeInTheDocument();
  }

  await userEvent.click(screen.getByRole('link', { name: 'Website' }));
  expect(mockApi.openExternalUrl).toHaveBeenCalledWith('https://example.com/docs');
});

test('Write and Preview preserve the unsaved source and caret without saving', async () => {
  const mockApi = api([atlas], [ticket]);
  vi.mocked(mockApi.getTicket).mockResolvedValue({ ...ticketDetails, description: 'Saved note' });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  const previewTab = screen.getByRole('tab', { name: 'Preview' });
  previewTab.focus();
  await userEvent.keyboard('{ArrowLeft}');
  expect(screen.getByRole('tab', { name: 'Write' })).toHaveFocus();
  expect(screen.getByRole('tab', { name: 'Write' })).toHaveAttribute('aria-selected', 'true');
  const source = screen.getByLabelText('Description Markdown') as HTMLTextAreaElement;
  await userEvent.type(source, ' with draft');
  source.setSelectionRange(4, 4);

  await userEvent.click(screen.getByRole('tab', { name: 'Preview' }));
  expect(within(screen.getByRole('tabpanel')).getByText('Saved note with draft')).toBeVisible();
  await userEvent.click(screen.getByRole('tab', { name: 'Write' }));
  expect(source).toHaveValue('Saved note with draft');
  expect(source.selectionStart).toBe(4);
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
});

test('description Write control is wired to explicit Save', async () => {
  const mockApi = api([atlas], [ticket]);
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  await userEvent.click(screen.getByRole('tab', { name: 'Write' }));
  await userEvent.type(screen.getByLabelText('Description Markdown'), 'Submitted Markdown');
  await userEvent.click(screen.getByRole('button', { name: 'Save changes' }));
  expect(mockApi.updateTicket).toHaveBeenCalledWith(
    expect.objectContaining({ input: expect.objectContaining({ description: 'Submitted Markdown' }) }),
  );
});
