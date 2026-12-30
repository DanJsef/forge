import { ticketsCrumb } from './test/appFixtures';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, vi } from 'vitest';
import { App } from './App';
import { DraftGuardProvider } from './DraftGuard';
import { UncertainOutcome, type ForgeApi } from './api';
import type { TicketListItem } from './generated/contracts';
import { invoke } from '@tauri-apps/api/core';
import { atlas, makeApi, ticket } from './test/attachmentFixtures';
import { deferred } from './test/deferred';

vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

beforeEach(() => {
  vi.mocked(invoke).mockImplementation(async (command) => (command === 'discover_work_group_parents' ? [] : undefined));
  localStorage.clear();
});

const second: TicketListItem = { ...ticket, ref: 'AT-2', title: 'Chart the coast', revision: 'ticket-revision-2' };
const done: TicketListItem = { ...ticket, ref: 'AT-3', title: 'Already shipped', stage: 'done', ready: false };

function setup(tickets: TicketListItem[] = [ticket, second]) {
  const mockApi = makeApi([atlas], tickets);
  let current = tickets;
  vi.mocked(mockApi.listTickets).mockImplementation(async () => ({ tickets: current, next_cursor: null }));
  render(
    <DraftGuardProvider>
      <App api={mockApi} />
    </DraftGuardProvider>,
  );
  return { mockApi, update: (next: TicketListItem[]) => (current = next) };
}

const checkbox = (reference: string, title: string) =>
  screen.findByRole('checkbox', { name: `Select ${reference} ${title}` });

async function checkBoth() {
  await userEvent.click(await checkbox('AT-1', 'Map the terrain'));
  await userEvent.click(await checkbox('AT-2', 'Chart the coast'));
}

async function moveTo(stage: string) {
  await userEvent.click(screen.getByRole('button', { name: /Move to/ }));
  await userEvent.click(within(screen.getByRole('menu', { name: 'Move to' })).getByRole('menuitem', { name: stage }));
}

test('checked rows replace the header actions and move together in one bulk change', async () => {
  const { mockApi, update } = setup();
  const box = await checkbox('AT-1', 'Map the terrain');
  expect(box).toHaveAttribute('tabindex', '-1');
  await checkBoth();

  expect(screen.getByText('2 selected')).toBeVisible();
  expect(screen.queryByRole('button', { name: 'New ticket' })).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: /AT-1 Map the terrain/ })).toHaveAttribute('data-checked', 'true');

  const moved = [ticket, second].map((item) => ({ ...item, stage: 'done' as const, revision: `${item.ref}-moved` }));
  vi.mocked(mockApi.bulkChangeTickets).mockImplementation(async () => {
    update(moved);
    return { tickets: moved, changed_refs: ['AT-1', 'AT-2'], replayed: false };
  });
  await userEvent.click(screen.getByRole('button', { name: /Move to/ }));
  const menu = screen.getByRole('menu', { name: 'Move to' });
  expect(within(menu).getByRole('menuitem', { name: 'To-do' })).toBeDisabled();
  await userEvent.click(within(menu).getByRole('menuitem', { name: 'Done' }));

  expect(mockApi.bulkChangeTickets).toHaveBeenCalledExactlyOnceWith({
    request_key: expect.any(String),
    tickets: [
      { ref: 'AT-1', expected_revision: 'ticket-revision-1' },
      { ref: 'AT-2', expected_revision: 'ticket-revision-2' },
    ],
    change: { kind: 'set-stage', stage: 'done' },
  });
  expect(await screen.findByText('Moved 2 tickets to Done.')).toBeVisible();
  expect(screen.queryByText('2 selected')).not.toBeInTheDocument();
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
});

test('a conflict changes nothing, names the conflicting tickets, refreshes and keeps the selection', async () => {
  const { mockApi } = setup();
  await checkBoth();
  vi.mocked(mockApi.listTickets).mockClear();
  vi.mocked(mockApi.bulkChangeTickets).mockRejectedValue({
    code: 'revision_conflict',
    message: 'Some selected tickets changed since they were loaded.',
    details: { conflicting_refs: ['AT-2'] },
  });

  await moveTo('Done');

  expect(await screen.findByText(/Nothing moved: AT-2 changed since loaded/)).toBeVisible();
  await waitFor(() => expect(mockApi.listTickets).toHaveBeenCalled());
  expect(screen.getByText('2 selected')).toBeVisible();
});

test('an uncertain outcome retries the identical request', async () => {
  const { mockApi } = setup();
  await checkBoth();
  const retry = deferred<Awaited<ReturnType<ForgeApi['bulkChangeTickets']>>>();
  vi.mocked(mockApi.bulkChangeTickets).mockRejectedValueOnce(new UncertainOutcome()).mockReturnValueOnce(retry.promise);

  await moveTo('Backlog');
  await waitFor(() =>
    expect(invoke).toHaveBeenLastCalledWith('set_draft_state', {
      request: { hasDraft: true, uncertain: true, generation: expect.any(Number) },
    }),
  );
  await userEvent.click(await screen.findByRole('button', { name: 'Retry same request' }));
  await act(async () => retry.resolve({ tickets: [], changed_refs: ['AT-1', 'AT-2'], replayed: true }));

  const calls = vi.mocked(mockApi.bulkChangeTickets).mock.calls;
  expect(calls).toHaveLength(2);
  expect(calls[1][0]).toBe(calls[0][0]);
  expect(await screen.findByText('Moved 2 tickets to Backlog.')).toBeVisible();
});

test('S opens Move to, Escape clears, and stages every ticket is already in are disabled', async () => {
  setup([ticket, done]);
  await userEvent.click(await screen.findByRole('button', { name: /Done 1/ }));
  await userEvent.click(await checkbox('AT-3', 'Already shipped'));

  await userEvent.keyboard('s');
  expect(within(screen.getByRole('menu', { name: 'Move to' })).getByRole('menuitem', { name: 'Done' })).toBeDisabled();
  await userEvent.keyboard('{Escape}');
  expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  expect(screen.getByText('1 selected')).toBeVisible();

  await userEvent.keyboard('{Escape}');
  expect(screen.queryByText('1 selected')).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'New ticket' })).toBeVisible();
});

test('collapsing a stage keeps its checked tickets', async () => {
  setup([ticket, done]);
  await userEvent.click(await screen.findByRole('button', { name: /Done 1/ }));
  await userEvent.click(await checkbox('AT-3', 'Already shipped'));
  await userEvent.click(await checkbox('AT-1', 'Map the terrain'));
  expect(screen.getByText('2 selected')).toBeVisible();

  await userEvent.click(screen.getByRole('button', { name: /Done 1/ }));
  await act(() => new Promise((resolve) => setTimeout(resolve, 20)));
  expect(screen.getByText('2 selected')).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: /Done 1/ }));
  expect(await checkbox('AT-3', 'Already shipped')).toBeChecked();
});

test('changing the sort keeps checked tickets in a collapsed stage', async () => {
  setup([ticket, done]);
  await userEvent.click(await screen.findByRole('button', { name: /Done 1/ }));
  await userEvent.click(await checkbox('AT-3', 'Already shipped'));
  await userEvent.click(screen.getByRole('button', { name: /Done 1/ }));

  await userEvent.selectOptions(screen.getByRole('combobox', { name: 'Sort tickets' }), 'title');
  await act(() => new Promise((resolve) => setTimeout(resolve, 20)));
  expect(screen.getByText('1 selected')).toBeVisible();
});

test('a group opened by search totals stays open, with its checked tickets, while the next query is counted', async () => {
  const { mockApi } = setup([ticket, done]);
  const held = deferred<Awaited<ReturnType<ForgeApi['countTicketsByStage']>>>();
  const counts = vi.mocked(mockApi.countTicketsByStage);
  const base = await counts.getMockImplementation()!('AT', {});
  counts.mockImplementation(async (_prefix, query) =>
    query.search === 'alre' ? held.promise : query.search ? { ...base, backlog: 0, done: 1 } : base,
  );
  const search = await screen.findByRole('textbox', { name: 'Search tickets' });
  await userEvent.type(search, 'alr');
  await userEvent.click(await checkbox('AT-3', 'Already shipped'));
  expect(screen.getByText('1 selected')).toBeVisible();

  await userEvent.type(search, 'e');
  await waitFor(() => expect(counts).toHaveBeenLastCalledWith('AT', expect.objectContaining({ search: 'alre' })));
  await act(() => new Promise((resolve) => setTimeout(resolve, 20)));
  expect(screen.getByRole('button', { name: /^Done/ })).toHaveAttribute('aria-expanded', 'true');
  expect(screen.getByText('1 selected')).toBeVisible();
  await act(async () => held.resolve({ ...base, backlog: 0, done: 1 }));
});

test('clicking a checked row still opens the ticket and the selection survives returning', async () => {
  setup();
  await checkBoth();
  await userEvent.click(screen.getByRole('button', { name: /AT-1 Map the terrain/ }));
  await userEvent.click(await waitFor(() => ticketsCrumb()));
  expect(await screen.findByText('2 selected')).toBeVisible();
});

test('a pending request on a checked ticket disables the actions with a reason naming it', async () => {
  const { mockApi } = setup();
  await checkBoth();
  const pending = deferred<Awaited<ReturnType<ForgeApi['bulkChangeTickets']>>>();
  vi.mocked(mockApi.bulkChangeTickets).mockReturnValueOnce(pending.promise);
  await moveTo('Done');
  expect(screen.getByRole('button', { name: /Move to/ })).toBeDisabled();
  expect(screen.getByText('Wait for the current bulk change to finish.')).toBeVisible();
  await act(async () => pending.resolve({ tickets: [], changed_refs: [], replayed: false }));
});

test('Shift+N uses the focused row, and ignores checked rows', async () => {
  setup();
  await userEvent.click(await checkbox('AT-2', 'Chart the coast'));
  screen.getByRole('button', { name: /AT-1 Map the terrain/ }).focus();
  await userEvent.keyboard('{Shift>}n{/Shift}');
  expect(within(screen.getByRole('dialog', { name: 'New ticket' })).getByLabelText('Parent ticket')).toHaveValue(
    'AT-1',
  );
});

const urgent = { id: 'urgent', project_prefix: 'AT', name: 'urgent', revision: 'l1', created_at: '', updated_at: '' };
const later = { ...urgent, id: 'later', name: 'later' };
const tagged = (item: TicketListItem, ...labels: (typeof urgent)[]) => ({
  ...item,
  labels: labels.map(({ id, name }) => ({ id, name })),
});

test('Labels shows each label across the selection and adds or removes it in one bulk change, keeping the menu open', async () => {
  const { mockApi, update } = setup([tagged(ticket, urgent), second]);
  vi.mocked(mockApi.listLabels).mockResolvedValue([later, urgent]);
  await checkBoth();

  await userEvent.keyboard('l');
  const menu = screen.getByRole('menu', { name: 'Labels' });
  const urgentItem = within(menu).getByRole('menuitemcheckbox', { name: /urgent/ });
  expect(urgentItem).toHaveAttribute('aria-checked', 'mixed');
  expect(within(menu).getByText('1 of 2')).toBeVisible();
  expect(within(menu).getByRole('menuitemcheckbox', { name: /later/ })).toHaveAttribute('aria-checked', 'false');

  const added = [tagged(ticket, urgent), tagged(second, urgent)].map((item) => ({
    ...item,
    revision: `${item.ref}-x`,
  }));
  vi.mocked(mockApi.bulkChangeTickets).mockImplementation(async () => {
    update(added);
    return { tickets: added, changed_refs: ['AT-2'], replayed: false };
  });
  await userEvent.click(urgentItem);
  expect(mockApi.bulkChangeTickets).toHaveBeenCalledWith(
    expect.objectContaining({ change: { kind: 'add-label', label_id: 'urgent' } }),
  );
  expect(await screen.findByText('Added urgent to 1 ticket.')).toBeVisible();
  await waitFor(() =>
    expect(within(menu).getByRole('menuitemcheckbox', { name: /urgent/ })).toHaveAttribute('aria-checked', 'true'),
  );
  expect(screen.getByText('2 selected')).toBeVisible();

  vi.mocked(mockApi.bulkChangeTickets).mockResolvedValue({
    tickets: [],
    changed_refs: ['AT-1', 'AT-2'],
    replayed: false,
  });
  await userEvent.click(within(menu).getByRole('menuitemcheckbox', { name: /urgent/ }));
  expect(mockApi.bulkChangeTickets).toHaveBeenLastCalledWith({
    request_key: expect.any(String),
    tickets: [
      { ref: 'AT-1', expected_revision: 'AT-1-x' },
      { ref: 'AT-2', expected_revision: 'AT-2-x' },
    ],
    change: { kind: 'remove-label', label_id: 'urgent' },
  });
  expect(await screen.findByText('Removed urgent from 2 tickets.')).toBeVisible();

  await userEvent.keyboard('{Escape}');
  expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Labels L' })).toHaveFocus();
  expect(screen.getByText('2 selected')).toBeVisible();
});

test('Labels sits between Move to and Trash and shows an empty state without labels', async () => {
  setup();
  await checkBoth();
  const actions = screen.getAllByRole('button').map((button) => button.textContent);
  const move = actions.findIndex((text) => text?.startsWith('Move to'));
  expect(actions[move + 1]).toMatch(/^Labels/);
  expect(actions[move + 2]).toMatch(/^Trash/);
  await userEvent.click(screen.getByRole('button', { name: 'Labels L' }));
  expect(within(screen.getByRole('menu', { name: 'Labels' })).getByText('This project has no labels.')).toBeVisible();
  await userEvent.keyboard('{Escape}');
  expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  expect(screen.getByText('2 selected')).toBeVisible();
  expect(screen.getByRole('button', { name: 'Labels L' })).toHaveFocus();
});

test('a Labels menu closed by emptying the selection stays closed when a ticket is checked again', async () => {
  setup();
  await checkBoth();
  await userEvent.click(screen.getByRole('button', { name: 'Labels L' }));
  (document.activeElement as HTMLElement).blur();
  await userEvent.keyboard('{Escape}');
  expect(screen.queryByText(/selected/)).not.toBeInTheDocument();
  await userEvent.click(await checkbox('AT-2', 'Chart the coast'));
  expect(screen.queryByRole('menu')).not.toBeInTheDocument();
});

const third: TicketListItem = { ...ticket, ref: 'AT-4', title: 'Survey the hills', revision: 'ticket-revision-4' };
const selectedCount = () => screen.queryByText(/\d+ selected/)?.textContent;

test('shift-click sets the visible range to the clicked state, skipping collapsed stages', async () => {
  setup([ticket, second, done, third]);
  await userEvent.click(await checkbox('AT-1', 'Map the terrain'));
  const user = userEvent.setup();
  await user.keyboard('{Shift>}');
  await user.click(await checkbox('AT-4', 'Survey the hills'));
  await user.keyboard('{/Shift}');
  expect(selectedCount()).toBe('3 selected');
  expect(screen.queryByRole('checkbox', { name: /AT-3/ })).not.toBeInTheDocument();

  await userEvent.click(await checkbox('AT-2', 'Chart the coast'));
  await user.keyboard('{Shift>}');
  await user.click(await checkbox('AT-1', 'Map the terrain'));
  await user.keyboard('{/Shift}');
  expect(selectedCount()).toBe('1 selected');
});

test('⌘-click toggles a row without opening it', async () => {
  setup();
  await screen.findByRole('button', { name: /AT-1 Map the terrain/ });
  const user = userEvent.setup();
  await user.keyboard('{Meta>}');
  await user.click(screen.getByRole('button', { name: /AT-1 Map the terrain/ }));
  await user.keyboard('{/Meta}');
  expect(selectedCount()).toBe('1 selected');
  expect(screen.queryByRole('textbox', { name: 'Title' })).not.toBeInTheDocument();
});

test('x toggles the focused row and shift-arrows (newest first) extend the selection', async () => {
  setup([ticket, second, third]);
  (await screen.findByRole('button', { name: /AT-1 Map the terrain/ })).focus();
  await userEvent.keyboard('x');
  expect(selectedCount()).toBe('1 selected');
  await userEvent.keyboard('x');
  expect(selectedCount()).toBeUndefined();
  await userEvent.keyboard('{Shift>}{ArrowUp}{ArrowUp}{/Shift}');
  expect(selectedCount()).toBe('3 selected');
  expect(screen.getByRole('button', { name: /AT-4 Survey the hills/ })).toHaveFocus();
});

test('⌘A checks every visible row but not from text fields', async () => {
  setup([ticket, second, done]);
  (await screen.findByRole('button', { name: /AT-1 Map the terrain/ })).focus();
  await userEvent.keyboard('{Meta>}a{/Meta}');
  expect(selectedCount()).toBe('2 selected');
  await userEvent.keyboard('{Escape}');
  await userEvent.keyboard('/');
  await userEvent.keyboard('{Meta>}a{/Meta}');
  expect(selectedCount()).toBeUndefined();
});

test('each expanded stage header has a tri-state check-all box', async () => {
  setup([ticket, second, done]);
  const all = await screen.findByRole('checkbox', { name: 'Select all loaded To-do tickets' });
  expect(all).not.toHaveAttribute('tabindex', '-1');
  expect(screen.queryByRole('checkbox', { name: 'Select all loaded Done tickets' })).not.toBeInTheDocument();
  await userEvent.click(await checkbox('AT-1', 'Map the terrain'));
  expect(all).toBePartiallyChecked();
  await userEvent.click(all);
  expect(all).toBeChecked();
  expect(selectedCount()).toBe('2 selected');
  await userEvent.click(all);
  expect(selectedCount()).toBeUndefined();
});

const row = (reference: string) => screen.findByRole('button', { name: new RegExp(`^${reference} `) });
const doneHeading = () => screen.getByRole('heading', { name: 'Done' });

function startDrag(source: HTMLElement, destination: HTMLElement) {
  // jsdom has no PointerEvent constructor; the App stage drag tests use the same stand-in.
  vi.stubGlobal('PointerEvent', MouseEvent);
  fireEvent.pointerDown(source, { button: 0, clientX: 20, clientY: 20 });
  fireEvent.pointerMove(destination, { clientX: 40, clientY: 40 });
}
const drop = (destination: HTMLElement) => fireEvent.pointerUp(destination, { button: 0, clientX: 40, clientY: 40 });

test('dragging a checked row moves the whole selection in one bulk change and reads "N tickets"', async () => {
  const { mockApi, update } = setup([ticket, second, done]);
  await checkBoth();
  const moved = [ticket, second].map((item) => ({ ...item, stage: 'done' as const, revision: `${item.ref}-moved` }));
  vi.mocked(mockApi.bulkChangeTickets).mockImplementation(async () => {
    update([...moved, done]);
    return { tickets: moved, changed_refs: ['AT-1', 'AT-2'], replayed: false };
  });
  startDrag(await row('AT-2'), doneHeading());
  expect(screen.getByText('2 tickets')).toBeVisible();
  drop(doneHeading());

  expect(mockApi.bulkChangeTickets).toHaveBeenCalledExactlyOnceWith({
    request_key: expect.any(String),
    tickets: [
      { ref: 'AT-1', expected_revision: 'ticket-revision-1' },
      { ref: 'AT-2', expected_revision: 'ticket-revision-2' },
    ],
    change: { kind: 'set-stage', stage: 'done' },
  });
  expect(screen.queryByText('2 tickets')).not.toBeInTheDocument();
  expect(await screen.findByText('Moved 2 tickets to Done.')).toBeVisible();
  expect(screen.queryByText('2 selected')).not.toBeInTheDocument();
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
});

test('a selection drag shares the bulk conflict handling', async () => {
  const { mockApi } = setup();
  await checkBoth();
  vi.mocked(mockApi.bulkChangeTickets).mockRejectedValue({
    code: 'revision_conflict',
    message: 'Changed.',
    details: { conflicting_refs: ['AT-2'] },
  });
  startDrag(await row('AT-1'), doneHeading());
  drop(doneHeading());
  expect(await screen.findByText(/Nothing moved: AT-2 changed since loaded/)).toBeVisible();
  expect(screen.getByText('2 selected')).toBeVisible();
});

test('dragging an unchecked row moves only that ticket and keeps the selection', async () => {
  const { mockApi } = setup([ticket, second, third]);
  await checkBoth();
  const saved = { ...third, stage: 'done' as const, revision: 'saved' };
  vi.mocked(mockApi.updateTicket).mockResolvedValue({
    ticket: saved,
    description: null,
    changed: true,
    replayed: false,
  });
  startDrag(await row('AT-4'), doneHeading());
  expect(screen.queryByText('3 tickets')).not.toBeInTheDocument();
  drop(doneHeading());
  expect(mockApi.updateTicket).toHaveBeenCalledExactlyOnceWith(
    expect.objectContaining({ reference: 'AT-4', input: { title: null, stage: 'done' } }),
  );
  expect(mockApi.bulkChangeTickets).not.toHaveBeenCalled();
  expect(await screen.findByText('AT-4 moved to Done.')).toBeVisible();
  expect(screen.getByText('2 selected')).toBeVisible();
});

test('dropping a selection on the stage it is already in is a silent no-op', async () => {
  const { mockApi } = setup([ticket, second, done]);
  await checkBoth();
  startDrag(await row('AT-1'), screen.getByRole('heading', { name: 'To-do' }));
  drop(screen.getByRole('heading', { name: 'To-do' }));
  expect(mockApi.bulkChangeTickets).not.toHaveBeenCalled();
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
  expect(screen.getByText('2 selected')).toBeVisible();
  expect(screen.queryByText(/Moved|Nothing moved/)).not.toBeInTheDocument();
});

test('a checked ticket with a pending request blocks the selection drag and names the ticket', async () => {
  const { mockApi } = setup([ticket, second, third]);
  const pending = deferred<Awaited<ReturnType<ForgeApi['updateTicket']>>>();
  vi.mocked(mockApi.updateTicket).mockReturnValue(pending.promise);
  startDrag(await row('AT-4'), doneHeading());
  drop(doneHeading());
  await userEvent.click(await checkbox('AT-1', 'Map the terrain'));
  await userEvent.click(await checkbox('AT-4', 'Survey the hills'));

  const source = await row('AT-1');
  expect(source).toHaveAttribute('title', 'AT-4 has a pending request.');
  startDrag(source, doneHeading());
  expect(screen.queryByText('2 tickets')).not.toBeInTheDocument();
  drop(doneHeading());
  expect(mockApi.bulkChangeTickets).not.toHaveBeenCalled();
  expect(mockApi.updateTicket).toHaveBeenCalledTimes(1);
});

test('Trash uses the same selection gestures, separately from the active list, with Restore as its bulk action', async () => {
  const trashed = [ticket, second, third].map((item) => ({
    ...item,
    trashed_at: '2026-09-21T00:00:00Z',
    ready: false,
  }));
  const { mockApi } = setup();
  vi.mocked(mockApi.listTrashedTickets).mockResolvedValue({ tickets: trashed, next_cursor: null });
  await userEvent.click(await checkbox('AT-1', 'Map the terrain'));
  await userEvent.click(screen.getByRole('button', { name: 'Trash' }));

  const first = await checkbox('AT-1', 'Map the terrain');
  expect(first).not.toBeChecked();
  expect(selectedCount()).toBeUndefined();
  const user = userEvent.setup();
  await user.click(first);
  await user.keyboard('{Shift>}');
  await user.click(await checkbox('AT-4', 'Survey the hills'));
  await user.keyboard('{/Shift}');
  expect(selectedCount()).toBe('3 selected');
  await user.keyboard('{Escape}');
  expect(selectedCount()).toBeUndefined();

  await user.keyboard('{Meta>}');
  await user.click(screen.getByRole('button', { name: /^AT-2 / }));
  await user.keyboard('{/Meta}');
  expect(selectedCount()).toBe('1 selected');
  screen.getByRole('button', { name: /^AT-2 / }).focus();
  await user.keyboard('x');
  expect(selectedCount()).toBeUndefined();
  await user.keyboard('{Meta>}a{/Meta}');
  expect(selectedCount()).toBe('3 selected');
  expect(screen.getByRole('checkbox', { name: 'Select all loaded To-do tickets' })).toBeChecked();
  await user.click(screen.getByRole('button', { name: /Clear/ }));
  await user.click(await checkbox('AT-2', 'Chart the coast'));

  vi.mocked(mockApi.restoreTickets).mockResolvedValue({
    tickets: [],
    selected_refs: ['AT-2'],
    affected_refs: ['AT-2'],
    changed: true,
    replayed: false,
  });
  await user.click(screen.getByRole('button', { name: 'Restore' }));
  expect(mockApi.restoreTickets).toHaveBeenCalledWith({
    request_key: expect.any(String),
    tickets: [{ ref: 'AT-2', expected_revision: 'ticket-revision-2' }],
  });
  expect(await screen.findByText('Selected: AT-2')).toBeVisible();
  expect(selectedCount()).toBeUndefined();

  await user.click(screen.getByRole('button', { name: 'Tickets' }));
  expect(await checkbox('AT-1', 'Map the terrain')).toBeChecked();
});

test('the ticket list has no title; its summary, actions and bulk change actions live in the Breadcrumb bar', async () => {
  setup();
  const bar = await screen.findByRole('navigation', { name: 'Breadcrumb' });
  expect(await within(bar).findByText('2 tickets · Grouped by stage · 1 ready', { exact: false })).toBeVisible();
  expect(within(bar).getByText('Tickets')).toHaveAttribute('aria-current', 'page');
  expect(screen.queryByRole('heading', { name: 'All tickets' })).toBeNull();
  expect(within(bar).getByRole('button', { name: 'Queue work group' })).toBeVisible();
  expect(within(bar).getByRole('button', { name: 'New ticket' })).toBeVisible();

  await checkBoth();
  expect(within(bar).getByText('2 selected')).toBeVisible();
  expect(within(bar).queryByRole('button', { name: 'New ticket' })).toBeNull();
  for (const name of [/Move to/, /Labels/, /Trash/, /Clear/])
    expect(within(bar).getByRole('button', { name })).toBeVisible();
  await userEvent.keyboard('s');
  expect(screen.getByRole('menu', { name: 'Move to' })).toBeVisible();
});
