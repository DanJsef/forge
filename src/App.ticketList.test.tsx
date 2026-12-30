import { ticketsCrumb } from './test/appFixtures';
import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, vi } from 'vitest';
import { App } from './App';
import { type RefreshEvent } from './api';
import type { StageTotals } from './generated/contracts';
import { invoke } from '@tauri-apps/api/core';
import { atlas, beta, ticket, ticketDetails, api } from './test/appFixtures';
import { revealListEnds } from './test/intersection';
import type { ForgeApi } from './api';
import type { TicketPage } from './generated/contracts';
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

// The To-do group pages through `pages`, keyed by cursor; other groups are empty; a project-wide read gets all.
function toDoPages(mockApi: ForgeApi, pages: Record<string, TicketPage>) {
  vi.mocked(mockApi.listTickets).mockImplementation(async (_prefix, cursor, query) =>
    !query?.stages
      ? { tickets: Object.values(pages).flatMap((page) => page.tickets), next_cursor: null }
      : query.stages[0] === 'to-do'
        ? pages[cursor ?? '']
        : { tickets: [], next_cursor: null },
  );
}

beforeEach(() => {
  vi.unstubAllGlobals();
  vi.mocked(invoke).mockImplementation(async (command) => (command === 'discover_work_group_parents' ? [] : undefined));
  localStorage.clear();
  document.documentElement.style.removeProperty('--interface-scale');
});

test('ticket list uses stage order and keeps completed groups collapsed', async () => {
  const done = { ...ticket, ref: 'AT-2', title: 'Finished work', stage: 'done' as const };
  render(<App api={api([atlas], [done, ticket])} />);

  expect(await screen.findByRole('heading', { name: 'Backlog' })).toBeVisible();
  const headings = screen.getAllByRole('heading', { level: 3 }).map((heading) => heading.textContent);
  expect(headings).toEqual(['Backlog', 'To-do', 'In-progress', 'Done', 'Canceled']);
  expect(screen.getByRole('button', { name: /Map the terrain/ })).toBeVisible();
  expect(screen.queryByRole('button', { name: /Finished work/ })).not.toBeInTheDocument();

  await userEvent.click(screen.getByRole('button', { name: /^Done 1$/ }));
  expect(screen.getByRole('button', { name: /Finished work/ })).toBeVisible();
});

test('stage add captures in that stage and keeps optional fields collapsed', async () => {
  const mockApi = api([atlas]);
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Add ticket to To-do' }));
  const dialog = screen.getByRole('dialog', { name: 'New ticket' });
  expect(within(dialog).getByLabelText('Stage')).toHaveValue('to-do');
  expect(within(dialog).getByLabelText('Title')).toHaveFocus();
  expect(within(dialog).getByRole('combobox', { name: 'Parent ticket' })).not.toBeVisible();
  await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
  await waitFor(() => expect(screen.getByRole('button', { name: 'Add ticket to To-do' })).toHaveFocus());
});

test('desktop ticket search and readiness filters use project query controls with a clear empty result', async () => {
  const mockApi = api([atlas], [ticket]);
  vi.mocked(mockApi.listTickets).mockImplementation(async (_prefix, _cursor, query) => ({
    tickets: query?.ready ? [] : [ticket],
    next_cursor: null,
  }));
  render(<App api={mockApi} />);
  await screen.findByRole('button', { name: /Map the terrain/ });

  await userEvent.type(screen.getByRole('textbox', { name: 'Search tickets' }), 'AT-1');
  await waitFor(() => expect(vi.mocked(mockApi.listTickets).mock.calls.at(-1)?.[2]).toMatchObject({ search: 'AT-1' }));
  await userEvent.click(screen.getByRole('button', { name: 'Ready' }));
  expect(await screen.findByText('No tickets match these filters.')).toBeVisible();
  expect(vi.mocked(mockApi.listTickets).mock.calls.at(-1)?.[2]).toMatchObject({ search: 'AT-1', ready: true });

  await userEvent.click(screen.getByRole('button', { name: 'Clear filters' }));
  expect(await screen.findByRole('button', { name: /Map the terrain/ })).toBeVisible();
});

test('opening a filtered ticket loads unfiltered hierarchy and relationship context', async () => {
  const parent = { ...ticket, ref: 'AT-2', title: 'Parent outside search', ready: false };
  const child = { ...ticket, title: 'Matching child', parent_ref: parent.ref, parent_title: parent.title };
  const details = { ...ticketDetails, ...child, ancestor_refs: [parent.ref] };
  const mockApi = api([atlas], [parent, child]);
  vi.mocked(mockApi.listTickets).mockImplementation(async (_prefix, _cursor, query) => ({
    tickets: query?.search ? [child] : [parent, child],
    next_cursor: null,
  }));
  vi.mocked(mockApi.getTicket).mockResolvedValue(details);
  render(<App api={mockApi} />);
  await userEvent.type(await screen.findByRole('textbox', { name: 'Search tickets' }), 'Matching');
  const row = await screen.findByRole('button', { name: /Matching child/ });
  expect(row).toHaveAccessibleName(/^AT-1 Matching child · Parent: Parent outside search · /);
  await userEvent.click(row);

  expect(await screen.findByRole('navigation', { name: 'Breadcrumb' })).toHaveTextContent('Parent outside search');
  expect(
    within(screen.getByRole('combobox', { name: 'Parent ticket' })).getByRole('option', {
      name: 'AT-2 · Parent outside search',
    }),
  ).toBeInTheDocument();
});

test('an open parent displays a subticket loaded on a later list page', async () => {
  const child = { ...ticket, ref: 'AT-2', title: 'Later child', parent_ref: ticket.ref, parent_title: ticket.title };
  const mockApi = api([atlas], [ticket, child]);
  toDoPages(mockApi, {
    '': { tickets: [ticket], next_cursor: 'second' },
    second: { tickets: [child], next_cursor: null },
  });
  vi.mocked(mockApi.getTicket).mockResolvedValue({ ...ticketDetails, direct_subticket_count: 1 });
  render(<App api={mockApi} />);
  await screen.findByRole('button', { name: /AT-1 Map the terrain/ });
  await revealListEnds();
  await waitFor(() => expect(mockApi.listTickets).toHaveBeenCalledWith('AT', 'second', { stages: ['to-do'] }, 50));
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  expect(await screen.findByRole('button', { name: /AT-2 Later child/ })).toBeVisible();
});

test('a failed relationship read warns while keeping the independently loaded ticket open', async () => {
  const mockApi = api([atlas], [ticket]);
  vi.mocked(mockApi.listTickets).mockImplementation(async (_prefix, _cursor, query) => {
    if (!query) throw { code: 'read_failed', message: 'Context unavailable' };
    return { tickets: [ticket], next_cursor: null };
  });
  render(<App api={mockApi} />);
  await userEvent.type(await screen.findByRole('textbox', { name: 'Search tickets' }), 'Map');
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  expect(await screen.findByRole('textbox', { name: 'Title' })).toHaveValue(ticket.title);
  expect(await screen.findByText(/Ticket relationships: Context unavailable/)).toBeVisible();
  expect(screen.getByRole('button', { name: 'Retry refresh' })).toBeVisible();
});

test('a ticket mutation re-runs the active search instead of leaving a stale match', async () => {
  const mockApi = api([atlas], [ticket]);
  let current = ticket;
  vi.mocked(mockApi.listTickets).mockImplementation(async (_prefix, _cursor, query) => ({
    tickets: query?.search && !current.title.toLowerCase().includes(query.search.toLowerCase()) ? [] : [current],
    next_cursor: null,
  }));
  vi.mocked(mockApi.updateTicket).mockImplementation(async () => {
    current = { ...ticket, title: 'Chart another area', revision: 'ticket-revision-2' };
    return { ticket: current, description: null, changed: true, replayed: false };
  });
  render(<App api={mockApi} />);
  await userEvent.type(await screen.findByRole('textbox', { name: 'Search tickets' }), 'Map');
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  await userEvent.clear(await screen.findByLabelText('Title'));
  await userEvent.type(screen.getByLabelText('Title'), 'Chart another area');
  await userEvent.click(screen.getByRole('button', { name: 'Save changes' }));
  await screen.findByText('Saved');
  await userEvent.click(ticketsCrumb());
  expect(await screen.findByText('No tickets match these filters.')).toBeVisible();
});

test('descending stage sort reverses groups while generated title sort keeps fixed groups', async () => {
  render(<App api={api([atlas], [ticket])} />);
  await screen.findByRole('button', { name: /Map the terrain/ });
  await userEvent.selectOptions(screen.getByRole('combobox', { name: 'Sort tickets' }), 'stage');
  await waitFor(() =>
    expect(screen.getAllByRole('heading', { level: 3 }).map((heading) => heading.textContent)).toEqual([
      'Canceled',
      'Done',
      'In-progress',
      'To-do',
      'Backlog',
    ]),
  );

  await userEvent.selectOptions(screen.getByRole('combobox', { name: 'Sort tickets' }), 'title');
  await waitFor(() =>
    expect(screen.getAllByRole('heading', { level: 3 }).map((heading) => heading.textContent)).toEqual([
      'Backlog',
      'To-do',
      'In-progress',
      'Done',
      'Canceled',
    ]),
  );
});

test.each([
  [0, 'tickets'],
  [1, 'ticket'],
  [2, 'tickets'],
] as const)('ticket counts use the correct noun for %s', async (count, noun) => {
  const mockApi = api([atlas]);
  vi.mocked(mockApi.ticketSummary).mockResolvedValue({ ticket_count: count, ready_count: 0 });
  vi.mocked(mockApi.projectTicketCounts).mockResolvedValue([{ project_prefix: 'AT', unfinished_count: count }]);
  render(<App api={mockApi} />);
  expect(await screen.findByText(`${count} ${noun} · Grouped by stage · 0 ready`)).toBeVisible();
  expect(screen.getByRole('button', { name: `Atlas (AT), ${count} unfinished ${noun}` })).toBeVisible();
});

test('navigation icons are decorative and keep the controls named', async () => {
  render(<App api={api([atlas, { ...beta, archived: true }])} />);
  await screen.findByRole('navigation', { name: 'Atlas navigation' });
  for (const name of [
    'Search tickets, projects and commands',
    'Create project',
    'Keyboard shortcuts',
    'Tickets',
    'Trash',
    'Project settings',
    'Archived projects (1)',
    'New ticket',
  ]) {
    const icon = screen.getByRole('button', { name }).querySelector('svg');
    expect(icon).toHaveAttribute('aria-hidden', 'true');
    expect(icon).toHaveAttribute('focusable', 'false');
  }
});

test('ticket workspace labels follow the copy rules', async () => {
  render(<App api={api([atlas], [ticket])} />);
  expect(await screen.findByRole('button', { name: 'Queue work group' })).toBeVisible();
  expect(screen.getByRole('button', { name: 'New ticket' })).toHaveTextContent(/^New ticket/);
  const addToStage = await screen.findByRole('button', { name: 'Add ticket to Backlog' });
  expect(addToStage).toHaveTextContent('');
  expect(addToStage.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');
});

test('project archive confirmation is an in-place danger callout with the destructive action first', async () => {
  render(<App api={api([atlas], [ticket])} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Project settings' }));
  await userEvent.click(screen.getByRole('button', { name: 'Archive' }));
  await userEvent.click(screen.getByRole('button', { name: 'Archive project' }));
  const confirmation = screen.getByRole('alertdialog', { name: 'Archive Atlas' });
  expect(confirmation).toHaveClass('callout', 'danger');
  const actions = within(confirmation).getAllByRole('button');
  expect(actions.map((button) => button.textContent)).toEqual(['Confirm archive', 'Cancel']);
  expect(actions[0]).toHaveClass('secondary-button', 'danger-text');
});

test('an empty ticket description is a plain muted sentence', async () => {
  render(<App api={api([atlas], [ticket])} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1/ }));
  await userEvent.click(await screen.findByRole('tab', { name: 'Preview' }));
  expect(screen.getByText('No description.')).toHaveClass('empty-state');
});

test('unfiltered summary comes from the committed project, not the loaded page', async () => {
  const mockApi = api([atlas], [ticket]);
  vi.mocked(mockApi.listTickets).mockResolvedValue({ tickets: [ticket], next_cursor: 'more' });
  vi.mocked(mockApi.ticketSummary).mockResolvedValue({ ticket_count: 29, ready_count: 5 });
  render(<App api={mockApi} />);
  expect(await screen.findByText('29 tickets · Grouped by stage · 5 ready')).toBeVisible();
  await userEvent.type(screen.getByRole('textbox', { name: 'Search tickets' }), 'no match');
  await waitFor(() =>
    expect(mockApi.listTickets).toHaveBeenCalledWith(
      'AT',
      undefined,
      expect.objectContaining({ search: 'no match' }),
      50,
    ),
  );
  expect(screen.getByText('29 tickets · Grouped by stage · 5 ready')).toBeVisible();
});

test('ticket list can continue through the opaque project cursor', async () => {
  const later = { ...ticket, ref: 'AT-2', title: 'Later page' };
  const mockApi = api([atlas], [ticket]);
  toDoPages(mockApi, {
    '': { tickets: [ticket], next_cursor: 'opaque-next' },
    'opaque-next': { tickets: [later], next_cursor: null },
  });
  render(<App api={mockApi} />);

  await screen.findByRole('button', { name: /Map the terrain/ });
  await revealListEnds();
  expect(mockApi.listTickets).toHaveBeenCalledWith('AT', 'opaque-next', { stages: ['to-do'] }, 50);
  expect(await screen.findByRole('button', { name: /Later page/ })).toBeVisible();
});

test('refresh re-reads every loaded ticket page and preserves selection beyond page one', async () => {
  const later = { ...ticket, ref: 'AT-2', title: 'Later page' };
  const refreshedLater = { ...later, title: 'Later page from CLI', revision: 'ticket-revision-2' };
  const mockApi = api([atlas], [ticket]);
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  toDoPages(mockApi, {
    '': { tickets: [ticket], next_cursor: 'page-2' },
    'page-2': { tickets: [later], next_cursor: null },
  });
  render(<App api={mockApi} />);
  await screen.findByRole('button', { name: /Map the terrain/ });
  await revealListEnds();
  const selected = await screen.findByRole('button', { name: /Later page/ });
  selected.focus();

  toDoPages(mockApi, {
    '': { tickets: [ticket], next_cursor: 'refreshed-page-2' },
    'refreshed-page-2': { tickets: [refreshedLater], next_cursor: null },
  });
  act(() => notify({ status: 'invalidated', code: null, message: null }));

  const refreshed = await screen.findByRole('button', { name: /Later page from CLI/ });
  expect(refreshed).toHaveFocus();
  expect(mockApi.listTickets).toHaveBeenCalledWith('AT', 'refreshed-page-2', { stages: ['to-do'] }, 50);
});

test('wake or resume always requests a fresh committed view', async () => {
  const mockApi = api([atlas], [ticket]);
  render(<App api={mockApi} />);
  await screen.findByRole('button', { name: /Map the terrain/ });
  const initialProjectReads = vi.mocked(mockApi.listProjects).mock.calls.length;
  const initialListReads = vi.mocked(mockApi.listTickets).mock.calls.length;
  Object.defineProperty(document, 'visibilityState', { configurable: true, value: 'visible' });

  act(() => document.dispatchEvent(new Event('visibilitychange')));

  await waitFor(() => expect(mockApi.listProjects).toHaveBeenCalledTimes(initialProjectReads + 1));
  await waitFor(() => expect(mockApi.listTickets).toHaveBeenCalledTimes(initialListReads * 2));
});

const totals = (partial: Partial<StageTotals>): StageTotals => ({
  backlog: 0,
  'to-do': 0,
  'in-progress': 0,
  done: 0,
  canceled: 0,
  ...partial,
});

test('stage headers show exact stage totals while only part of a stage is loaded, collapsed groups included', async () => {
  const mockApi = api([atlas], [ticket]);
  vi.mocked(mockApi.listTickets).mockResolvedValue({ tickets: [ticket], next_cursor: 'more' });
  vi.mocked(mockApi.countTicketsByStage).mockResolvedValue(totals({ backlog: 240, done: 12 }));
  render(<App api={mockApi} />);

  expect(await screen.findByRole('button', { name: /^Backlog 240$/ })).toHaveAttribute('aria-expanded', 'true');
  expect(screen.getByRole('button', { name: /^Done 12$/ })).toHaveAttribute('aria-expanded', 'false');
  expect(mockApi.countTicketsByStage).toHaveBeenCalledWith('AT', {});
});

test('with filters on, stage totals decide which groups open unless the operator overrides them', async () => {
  const mockApi = api([atlas], [ticket]);
  vi.mocked(mockApi.countTicketsByStage).mockImplementation(async (_prefix, query) =>
    query.search ? totals({ done: 3 }) : totals({ backlog: 1 }),
  );
  vi.mocked(mockApi.listTickets).mockImplementation(async (_prefix, _cursor, query) => ({
    tickets: query?.search ? [] : [ticket],
    next_cursor: query?.search ? 'more' : null,
  }));
  render(<App api={mockApi} />);
  await screen.findByRole('button', { name: /Map the terrain/ });

  await userEvent.type(screen.getByRole('textbox', { name: 'Search tickets' }), 'finished');
  const done = await screen.findByRole('button', { name: /^Done 3$/ });
  expect(done).toHaveAttribute('aria-expanded', 'true');
  expect(screen.getByRole('button', { name: /^Canceled 0$/ })).toHaveAttribute('aria-expanded', 'false');
  expect(mockApi.countTicketsByStage).toHaveBeenLastCalledWith('AT', expect.objectContaining({ search: 'finished' }));

  await userEvent.click(done);
  expect(done).toHaveAttribute('aria-expanded', 'false');
});

test("turning on a filter never reads Done or Canceled on the previous query's totals", async () => {
  const mockApi = api([atlas], [ticket]);
  vi.mocked(mockApi.countTicketsByStage).mockImplementation(async (_prefix, query) =>
    query.ready || query.search ? totals({ backlog: 1 }) : totals({ backlog: 1, done: 4, canceled: 2 }),
  );
  vi.mocked(mockApi.listTickets).mockResolvedValue({ tickets: [ticket], next_cursor: null });
  render(<App api={mockApi} />);
  await screen.findByRole('button', { name: /Map the terrain/ });

  await userEvent.click(screen.getByRole('button', { name: 'Ready' }));
  await waitFor(() =>
    expect(mockApi.countTicketsByStage).toHaveBeenLastCalledWith('AT', expect.objectContaining({ ready: true })),
  );
  await userEvent.click(screen.getByRole('button', { name: 'Ready' }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Search tickets' }), 'm');
  await waitFor(() =>
    expect(mockApi.countTicketsByStage).toHaveBeenLastCalledWith('AT', expect.objectContaining({ search: 'm' })),
  );
  await act(() => new Promise((resolve) => setTimeout(resolve, 50)));

  const closedReads = vi
    .mocked(mockApi.listTickets)
    .mock.calls.filter(([, , query]) => query?.stages?.some((stage) => stage === 'done' || stage === 'canceled'));
  expect(closedReads).toEqual([]);
});

test('Trash stage headers show the Trash totals', async () => {
  const mockApi = api([atlas], [ticket]);
  vi.mocked(mockApi.countTicketsByStage).mockImplementation(async (_prefix, _query, trash) =>
    trash ? totals({ canceled: 4 }) : totals({ backlog: 1 }),
  );
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Trash' }));

  expect(await screen.findByRole('button', { name: /^Canceled 4$/ })).toBeVisible();
  expect(mockApi.countTicketsByStage).toHaveBeenLastCalledWith('AT', {}, true);
});

const finished = { ...ticket, ref: 'AT-2', title: 'Finished work', stage: 'done' as const };
const stagesRead = (mockApi: ForgeApi) => vi.mocked(mockApi.listTickets).mock.calls.map((call) => call[2]?.stages?.[0]);

test('a collapsed group loads nothing until expanded, and collapsing keeps its tickets', async () => {
  const mockApi = api([atlas], [ticket, finished]);
  render(<App api={mockApi} />);
  await screen.findByRole('button', { name: /Map the terrain/ });
  expect(stagesRead(mockApi)).toEqual(['backlog', 'to-do', 'in-progress']);

  await userEvent.click(screen.getByRole('button', { name: /^Done 1$/ }));
  expect(await screen.findByRole('button', { name: /Finished work/ })).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: /^Done 1$/ }));
  await userEvent.click(screen.getByRole('button', { name: /^Done 1$/ }));
  expect(screen.getByRole('button', { name: /Finished work/ })).toBeVisible();
  expect(stagesRead(mockApi).filter((stage) => stage === 'done')).toHaveLength(1);
});

test('a failed group load names its stage at the top of the pane and Retry reloads only that group', async () => {
  const mockApi = api([atlas], [ticket, finished]);
  let failDone = true;
  vi.mocked(mockApi.listTickets).mockImplementation(async (_prefix, _cursor, query) => {
    if (query?.stages?.[0] === 'done' && failDone) throw { code: 'read_failed', message: 'Done unavailable' };
    return { tickets: [ticket, finished], next_cursor: null };
  });
  vi.mocked(mockApi.countTicketsByStage).mockResolvedValue(totals({ 'to-do': 1, done: 1 }));
  render(<App api={mockApi} />);
  await screen.findByRole('button', { name: /Map the terrain/ });
  await userEvent.click(screen.getByRole('button', { name: /^Done 1$/ }));
  const notice = await screen.findByRole('alert');
  expect(notice).toHaveTextContent('Done tickets could not be loaded. Done unavailable');
  failDone = false;
  const reads = vi.mocked(mockApi.listTickets).mock.calls.length;
  await userEvent.click(within(notice).getByRole('button', { name: 'Retry' }));
  expect(await screen.findByRole('button', { name: /Finished work/ })).toBeVisible();
  expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  expect(stagesRead(mockApi).slice(reads)).toEqual(['done']);
});

test('a group whose first page failed retries when its end is scrolled near', async () => {
  const now = vi.spyOn(Date, 'now').mockReturnValue(10_000);
  const mockApi = api([atlas], [ticket, finished]);
  let failDone = true;
  vi.mocked(mockApi.listTickets).mockImplementation(async (_prefix, _cursor, query) => {
    if (query?.stages?.[0] === 'done' && failDone) throw { code: 'read_failed', message: 'Done unavailable' };
    return { tickets: [ticket, finished], next_cursor: null };
  });
  vi.mocked(mockApi.countTicketsByStage).mockResolvedValue(totals({ 'to-do': 1, done: 1 }));
  render(<App api={mockApi} />);
  await screen.findByRole('button', { name: /Map the terrain/ });
  await userEvent.click(screen.getByRole('button', { name: /^Done 1$/ }));
  await screen.findByRole('alert');
  failDone = false;
  await revealListEnds();
  now.mockReturnValue(12_000);
  await act(async () => void document.dispatchEvent(new Event('scroll')));
  expect(await screen.findByRole('button', { name: /Finished work/ })).toBeVisible();
  now.mockRestore();
});

test('a failed next group page stops loading on its own and scrolling near the end retries at most every two seconds', async () => {
  const now = vi.spyOn(Date, 'now').mockReturnValue(10_000);
  const second = { ...ticket, ref: 'AT-3', title: 'Second step' };
  const mockApi = api([atlas], [ticket, second]);
  toDoPages(mockApi, { '': { tickets: [ticket], next_cursor: 'next' } });
  render(<App api={mockApi} />);
  await screen.findByRole('button', { name: /^AT-1 Map the terrain/ });
  const nextReads = () => vi.mocked(mockApi.listTickets).mock.calls.filter((call) => call[1] === 'next').length;
  await revealListEnds();
  expect(await screen.findByRole('alert')).toBeVisible();
  await revealListEnds();
  await act(async () => void document.dispatchEvent(new Event('scroll')));
  expect(nextReads()).toBe(1);
  now.mockReturnValue(12_000);
  await act(async () => void document.dispatchEvent(new Event('scroll')));
  await waitFor(() => expect(nextReads()).toBe(2));
  now.mockRestore();
});

test('a next group page whose ancestry fails waits for a scroll instead of re-reading at once', async () => {
  const now = vi.spyOn(Date, 'now').mockReturnValue(10_000);
  const second = { ...ticket, ref: 'AT-3', title: 'Second step', parent_ref: 'AT-9', parent_title: 'Elsewhere' };
  const mockApi = api([atlas], [ticket, second]);
  toDoPages(mockApi, {
    '': { tickets: [ticket], next_cursor: 'next' },
    next: { tickets: [second], next_cursor: null },
  });
  render(<App api={mockApi} />);
  await screen.findByRole('button', { name: /^AT-1 Map the terrain/ });
  vi.mocked(mockApi.ticketAncestors).mockRejectedValue(new Error('Ancestors unavailable'));
  const nextReads = () => vi.mocked(mockApi.listTickets).mock.calls.filter((call) => call[1] === 'next').length;
  await revealListEnds();
  expect(await screen.findByRole('button', { name: 'Retry refresh' })).toBeVisible();
  await revealListEnds();
  expect(nextReads()).toBe(1);
  now.mockRestore();
});

test('arrowing down to a group’s last loaded ticket loads more of that group', async () => {
  // Newest first: the default sort.
  const second = { ...ticket, ref: 'AT-3', title: 'Second step', created_at: '2026-09-19T00:00:00Z' };
  const third = { ...ticket, ref: 'AT-4', title: 'Third step', created_at: '2026-09-18T00:00:00Z' };
  const mockApi = api([atlas], [ticket, second, third]);
  toDoPages(mockApi, {
    '': { tickets: [ticket, second], next_cursor: 'next' },
    next: { tickets: [third], next_cursor: null },
  });
  render(<App api={mockApi} />);
  (await screen.findByRole('button', { name: /^AT-1 Map the terrain/ })).focus();
  await userEvent.keyboard('{ArrowDown}');
  expect(screen.getByRole('button', { name: /^AT-3 Second step/ })).toHaveFocus();
  expect(await screen.findByRole('button', { name: /^AT-4 Third step/ })).toBeVisible();
  expect(mockApi.listTickets).toHaveBeenCalledWith('AT', 'next', { stages: ['to-do'] }, 50);
});

test('Trash reads each expanded stage group separately', async () => {
  const mockApi = api([atlas], [ticket]);
  const trashed = { ...ticket, trashed_at: '2026-09-21T00:00:00Z' };
  vi.mocked(mockApi.listTrashedTickets).mockImplementation(async (_prefix, _cursor, stage) => ({
    tickets: stage === 'to-do' ? [trashed] : [],
    next_cursor: null,
  }));
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Trash' }));
  expect(await screen.findByRole('checkbox', { name: 'Select AT-1 Map the terrain' })).toBeInTheDocument();
  expect(vi.mocked(mockApi.listTrashedTickets).mock.calls.map((call) => call[2])).toEqual([
    'backlog',
    'to-do',
    'in-progress',
  ]);
});

test('a failed search refresh leaves no group announcing it is loading', async () => {
  const mockApi = api([atlas], [ticket]);
  vi.mocked(mockApi.listTickets).mockImplementation(async (_prefix, _cursor, query) => {
    if (query?.search) throw { code: 'read_failed', message: 'Search unavailable' };
    return { tickets: [ticket], next_cursor: null };
  });
  render(<App api={mockApi} />);
  await screen.findByRole('button', { name: /AT-1 Map the terrain/ });
  await userEvent.type(screen.getByRole('textbox', { name: 'Search tickets' }), 'Map');
  expect(await screen.findByText(/Search unavailable/)).toBeVisible();
  expect(screen.queryAllByRole('status', { name: 'Loading tickets' })).toHaveLength(0);
});

function deepTicket(depth: number) {
  const ancestors = Array.from({ length: depth }, (_, index) => ({
    ...ticket,
    ref: `AT-${index + 10}`,
    title: `Level ${index + 1}`,
  }));
  const details = { ...ticketDetails, ancestor_refs: ancestors.map((ancestor) => ancestor.ref) };
  const mockApi = api([atlas], [...ancestors, ticket]);
  vi.mocked(mockApi.getTicket).mockImplementation(async (reference) =>
    reference === ticket.ref ? details : { ...ticketDetails, ...ancestors.find((item) => item.ref === reference)! },
  );
  return mockApi;
}

test('a ticket with four or more ancestors collapses the middle of its trail into a "…" menu', async () => {
  const mockApi = deepTicket(5);
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const bar = await screen.findByRole('navigation', { name: 'Breadcrumb' });
  await waitFor(() => expect(within(bar).getByText('Level 1')).toBeVisible());
  expect(within(bar).getByText('Level 5')).toBeVisible();
  expect(within(bar).queryByText('Level 2')).not.toBeInTheDocument();

  const more = within(bar).getByRole('button', { name: 'Hidden ancestors' });
  more.focus();
  await userEvent.keyboard('{Enter}');
  const menu = screen.getByRole('menu', { name: 'Hidden ancestors' });
  expect(
    within(menu)
      .getAllByRole('menuitem')
      .map((item) => item.textContent),
  ).toEqual(['AT-11 Level 2', 'AT-12 Level 3', 'AT-13 Level 4']);
  expect(within(menu).getAllByRole('menuitem')[0]).toHaveFocus();
  await userEvent.keyboard('s');
  expect(within(menu).getAllByRole('menuitem')[0]).toHaveFocus();
  await userEvent.keyboard('{Escape}');
  expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  expect(more).toHaveFocus();

  // App-wide keys stay quiet while focus is in the menu.
  await userEvent.click(more);
  await userEvent.keyboard('n/');
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  expect(screen.getByRole('menu', { name: 'Hidden ancestors' })).toBeInTheDocument();

  // Leaving the ticket with the menu open closes it for good.
  await userEvent.keyboard('{Meta>}k{/Meta}');
  await userEvent.type(
    screen.getByRole('textbox', { name: 'Search tickets, projects, work groups, modules and actions' }),
    'Level 1',
  );
  await userEvent.keyboard('{Enter}');
  await waitFor(() => expect(bar.querySelector('[aria-current="page"]')).toHaveTextContent('AT-10'));
  await userEvent.keyboard('{Meta>}k{/Meta}');
  await userEvent.type(
    screen.getByRole('textbox', { name: 'Search tickets, projects, work groups, modules and actions' }),
    'Map the terrain',
  );
  await userEvent.keyboard('{Enter}');
  await waitFor(() => expect(bar.querySelector('[aria-current="page"]')).toHaveTextContent('AT-1'));
  expect(screen.queryByRole('menu')).not.toBeInTheDocument();

  await userEvent.click(within(bar).getByRole('button', { name: 'Hidden ancestors' }));
  await userEvent.click(screen.getByRole('menuitem', { name: 'AT-12 Level 3' }));
  await waitFor(() => expect(bar.querySelector('[aria-current="page"]')).toHaveTextContent('AT-12'));
});

test('a ticket with three ancestors shows all of them', async () => {
  render(<App api={deepTicket(3)} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const bar = await screen.findByRole('navigation', { name: 'Breadcrumb' });
  await waitFor(() => expect(within(bar).getByText('Level 2')).toBeVisible());
  expect(within(bar).getByText('Level 1')).toBeVisible();
  expect(within(bar).getByText('Level 3')).toBeVisible();
  expect(within(bar).queryByRole('button', { name: 'Hidden ancestors' })).not.toBeInTheDocument();
});
