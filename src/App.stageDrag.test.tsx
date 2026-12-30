import { ticketsCrumb } from './test/appFixtures';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, vi } from 'vitest';
import { App } from './App';
import { stageTotals } from './stageTotals';
import { type ForgeApi, type RefreshEvent, UncertainOutcome } from './api';
import type { Project, TicketDetails, TicketListItem } from './generated/contracts';
import { invoke } from '@tauri-apps/api/core';
import { DraftGuardProvider } from './DraftGuard';
import { deferred } from './test/deferred';
import {
  atlas,
  ticket,
  ticketDetails,
  backendLabel,
  lastDraftState,
  api,
  linkBlocker,
  dragTicket,
  stageSection,
  openLabels,
} from './test/appFixtures';
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

beforeEach(() => {
  vi.unstubAllGlobals();
  vi.mocked(invoke).mockImplementation(async (command) => (command === 'discover_work_group_parents' ? [] : undefined));
  localStorage.clear();
  document.documentElement.style.removeProperty('--interface-scale');
});

test('stage drag saves only the selected ticket after confirmation without opening details or expanding Done', async () => {
  const source = { ...ticket, stage: 'in-progress' as const, ready: false };
  const child = { ...ticket, ref: 'AT-2', title: 'Child', parent_ref: ticket.ref, parent_title: ticket.title };
  const mockApi = api([atlas], [source, child]);
  const pending = deferred<Awaited<ReturnType<ForgeApi['updateTicket']>>>();
  vi.mocked(mockApi.updateTicket).mockReturnValueOnce(pending.promise);
  render(<App api={mockApi} />);
  const row = await screen.findByRole('button', { name: /AT-1 Map the terrain/ });
  dragTicket(row, screen.getByRole('heading', { name: 'Done' }));
  expect(mockApi.updateTicket).toHaveBeenCalledWith({
    request_key: expect.any(String),
    reference: 'AT-1',
    expected_revision: 'ticket-revision-1',
    input: { title: null, stage: 'done' },
  });
  expect(within(stageSection('In-progress')).getByRole('button', { name: /AT-1/ })).toBeVisible();
  expect(await screen.findByText(/Moving AT-1 to Done/)).toBeVisible();
  expect(mockApi.getTicket).not.toHaveBeenCalled();
  const saved = { ...source, stage: 'done' as const, revision: 'saved' };
  vi.mocked(mockApi.listTickets)
    .mockClear()
    .mockResolvedValue({ tickets: [saved, child], next_cursor: null });
  vi.mocked(mockApi.countTicketsByStage).mockResolvedValue(stageTotals([saved, child]));
  vi.mocked(mockApi.projectTicketCounts).mockClear();
  await act(async () => pending.resolve({ ticket: saved, description: null, changed: true, replayed: false }));
  expect(await screen.findByText('AT-1 moved to Done.')).toBeVisible();
  // One read per expanded group; collapsed Done stays unloaded.
  expect(vi.mocked(mockApi.listTickets).mock.calls.map((call) => call[2]?.stages)).toEqual([
    ['backlog'],
    ['to-do'],
    ['in-progress'],
  ]);
  expect(mockApi.projectTicketCounts).toHaveBeenCalledTimes(1);
  expect(screen.getByRole('button', { name: /Done 1/ })).toHaveAttribute('aria-expanded', 'false');
  expect(within(stageSection('To-do')).getByRole('button', { name: /AT-2 Child/ })).toBeVisible();
  expect(screen.queryByRole('textbox', { name: 'Title' })).not.toBeInTheDocument();
});

test.each(['backlog', 'to-do', 'in-progress', 'done', 'canceled'] as const)(
  'stage drag can select %s without changing identity, hierarchy or relationships',
  async (target) => {
    const source = {
      ...ticket,
      stage: target === 'done' ? ('canceled' as const) : ('done' as const),
      ready: false,
      blocked: true,
      parent_ref: 'AT-9',
      parent_title: 'Parent',
      labels: [backendLabel],
    };
    const parent = {
      ...ticket,
      ref: 'AT-9',
      title: 'Parent',
      stage: 'backlog' as const,
      ready: false,
      direct_subticket_count: 1,
    };
    const mockApi = api([atlas], [source, parent]);
    let saved: TicketListItem = source;
    vi.mocked(mockApi.listTickets).mockImplementation(async () => ({ tickets: [saved], next_cursor: null }));
    vi.mocked(mockApi.updateTicket).mockImplementation(async () => {
      saved = { ...source, stage: target, revision: 'saved' };
      return { ticket: saved, description: 'Untouched note', replayed: false, changed: true };
    });
    render(<App api={mockApi} />);
    await screen.findByRole('heading', { name: 'Done' });
    await userEvent.click(
      screen.getByRole('button', { name: new RegExp(`${source.stage === 'done' ? 'Done' : 'Canceled'} 1`) }),
    );
    dragTicket(
      screen.getByRole('button', { name: /AT-1 Map the terrain/ }),
      screen.getByRole('heading', {
        name: {
          backlog: 'Backlog',
          'to-do': 'To-do',
          'in-progress': 'In-progress',
          done: 'Done',
          canceled: 'Canceled',
        }[target],
      }),
    );
    expect(await screen.findByText(new RegExp(`AT-1 moved to`))).toBeVisible();
    expect(mockApi.updateTicket).toHaveBeenCalledExactlyOnceWith({
      request_key: expect.any(String),
      reference: 'AT-1',
      expected_revision: 'ticket-revision-1',
      input: { title: null, stage: target },
    });
    expect(mockApi.addDependency).not.toHaveBeenCalled();
    expect(mockApi.removeDependency).not.toHaveBeenCalled();
  },
);

test.each(['escape', 'outside', 'same-stage'] as const)(
  'stage drag cancellation via %s creates no mutation',
  async (kind) => {
    const mockApi = api([atlas], [ticket]);
    render(<App api={mockApi} />);
    const row = await screen.findByRole('button', { name: /AT-1 Map the terrain/ });
    vi.stubGlobal('PointerEvent', MouseEvent);
    fireEvent.pointerDown(row, { button: 0, clientX: 20, clientY: 20 });
    fireEvent.pointerMove(stageSection('Done'), { clientX: 40, clientY: 40 });
    if (kind === 'escape') fireEvent.keyDown(window, { key: 'Escape' });
    fireEvent.pointerUp(kind === 'outside' ? document.body : kind === 'same-stage' ? row : stageSection('Done'), {
      clientX: 40,
      clientY: 40,
    });
    expect(mockApi.updateTicket).not.toHaveBeenCalled();
  },
);

test('stage drag preserves clicks below the threshold and suppresses clicks after a completed drag', async () => {
  const mockApi = api([atlas], [ticket]);
  render(<App api={mockApi} />);
  const row = await screen.findByRole('button', { name: /AT-1 Map the terrain/ });
  vi.stubGlobal('PointerEvent', MouseEvent);
  fireEvent.pointerDown(row, { button: 0, clientX: 20, clientY: 20 });
  fireEvent.pointerMove(row, { clientX: 22, clientY: 21 });
  fireEvent.pointerUp(row, { clientX: 22, clientY: 21 });
  fireEvent.click(row);
  expect(await screen.findByRole('textbox', { name: 'Title' })).toBeVisible();
  await userEvent.click(ticketsCrumb());
  dragTicket(screen.getByRole('button', { name: /AT-1 Map the terrain/ }), stageSection('Done'));
  fireEvent.click(screen.getByRole('button', { name: /AT-1 Map the terrain/ }));
  expect(screen.queryByRole('textbox', { name: 'Title' })).not.toBeInTheDocument();
});

test('stage drag excludes retained dirty drafts until explicit discard and protects their fields', async () => {
  const mockApi = api([atlas], [ticket]);
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Title' }), ' draft');
  await userEvent.click(ticketsCrumb());
  const row = screen.getByRole('button', { name: /AT-1 Map the terrain/ });
  expect(row).toHaveAccessibleDescription('Save or discard this ticket’s draft before moving stages.');
  dragTicket(row, stageSection('Done'));
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
  await userEvent.click(row);
  expect(screen.getByRole('textbox', { name: 'Title' })).toHaveValue('Map the terrain draft');
  await userEvent.click(screen.getByRole('button', { name: 'Discard' }));
  await userEvent.click(ticketsCrumb());
  dragTicket(screen.getByRole('button', { name: /AT-1 Map the terrain/ }), stageSection('Done'));
  expect(mockApi.updateTicket).toHaveBeenCalledTimes(1);
});

test('stage drag uncertain recovery retains the exact request across navigation and gates same-ticket editing but not another ticket', async () => {
  const other = { ...ticket, ref: 'AT-2', title: 'Other ticket' };
  const mockApi = api([atlas], [ticket, other]);
  vi.mocked(mockApi.updateTicket).mockRejectedValueOnce(new UncertainOutcome());
  vi.mocked(mockApi.getTicket).mockImplementation(async (reference) => ({
    ...ticketDetails,
    ...(reference === 'AT-2' ? other : ticket),
  }));
  render(
    <DraftGuardProvider>
      <App api={mockApi} />
    </DraftGuardProvider>,
  );
  dragTicket(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }), stageSection('Done'));
  expect(await screen.findByText(/AT-1: stage outcome not confirmed/)).toBeVisible();
  const request = vi.mocked(mockApi.updateTicket).mock.calls[0][0];
  dragTicket(screen.getByRole('button', { name: /AT-1 Map the terrain/ }), stageSection('Backlog'));
  expect(mockApi.updateTicket).toHaveBeenCalledTimes(1);
  await userEvent.click(screen.getByRole('button', { name: /AT-1 Map the terrain/ }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Title' }), ' later draft');
  expect(screen.getByRole('button', { name: 'Save changes' })).toBeDisabled();
  expect(screen.getByRole('button', { name: 'Add blocker' })).toBeDisabled();
  await userEvent.click(ticketsCrumb());
  await userEvent.click(screen.getByRole('button', { name: /AT-2 Other ticket/ }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Title' }), ' edit');
  expect(screen.getByRole('button', { name: 'Save changes' })).toBeEnabled();
  await openLabels();
  await waitFor(() =>
    expect(lastDraftState()).toEqual({
      request: { hasDraft: true, uncertain: true, generation: expect.any(Number) },
    }),
  );
  await userEvent.click(screen.getByRole('button', { name: 'Retry same request' }));
  expect(mockApi.updateTicket).toHaveBeenCalledTimes(2);
  expect(vi.mocked(mockApi.updateTicket).mock.calls[1][0]).toEqual(request);
  expect(await screen.findByText('AT-1 moved to Done.')).toBeVisible();
});

test.each(['failed', 'conflict'] as const)(
  'stage drag %s retains confirmed placement and permits a fresh gesture without automatic overwrite',
  async (failure) => {
    const mockApi = api([atlas], [ticket]);
    vi.mocked(mockApi.updateTicket).mockRejectedValueOnce(
      failure === 'conflict' ? { code: 'revision_conflict' } : new Error('Storage is busy. Try again.'),
    );
    render(<App api={mockApi} />);
    dragTicket(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }), stageSection('Done'));
    expect(await screen.findByText(failure === 'conflict' ? /changed concurrently/ : /Storage is busy/)).toBeVisible();
    expect(within(stageSection('To-do')).getByRole('button', { name: /AT-1/ })).toBeVisible();
    expect(mockApi.updateTicket).toHaveBeenCalledTimes(1);
    const row = screen.getByRole('button', { name: /AT-1 Map the terrain/ });
    expect(row).not.toHaveAccessibleDescription('Resolve the pending ticket request before moving stages.');
    dragTicket(row, stageSection('Backlog'));
    expect(mockApi.updateTicket).toHaveBeenCalledTimes(2);
    expect(vi.mocked(mockApi.updateTicket).mock.calls[1][0].request_key).not.toBe(
      vi.mocked(mockApi.updateTicket).mock.calls[0][0].request_key,
    );
  },
);

test('stage drag rejects a revision observed between start and drop', async () => {
  const mockApi = api([atlas], [ticket]);
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  render(<App api={mockApi} />);
  const row = await screen.findByRole('button', { name: /AT-1 Map the terrain/ });
  vi.stubGlobal('PointerEvent', MouseEvent);
  fireEvent.pointerDown(row, { button: 0, clientX: 20, clientY: 20 });
  fireEvent.pointerMove(stageSection('Done'), { clientX: 40, clientY: 40 });
  vi.mocked(mockApi.listTickets).mockResolvedValue({
    tickets: [{ ...ticket, title: 'Externally updated', revision: 'newer' }],
    next_cursor: null,
  });
  act(() => notify({ status: 'invalidated', code: null, message: null }));
  await screen.findByRole('button', { name: /AT-1 Externally updated/ });
  fireEvent.pointerUp(stageSection('Done'), { clientX: 40, clientY: 40 });
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
  expect(await screen.findByText(/changed during the drag/)).toBeVisible();
});

test.each(['archive', 'trash'] as const)('stage drag cannot bypass %s read-only views', async (mode) => {
  const mockApi = api([{ ...atlas, archived: mode === 'archive' }], [ticket]);
  vi.mocked(mockApi.listTrashedTickets).mockResolvedValue({
    tickets: [{ ...ticket, trashed_at: 'today' }],
    next_cursor: null,
  });
  render(<App api={mockApi} />);
  await screen.findByRole('heading', { name: 'To-do' });
  if (mode === 'trash') await userEvent.click(screen.getByRole('button', { name: 'Trash' }));
  dragTicket(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }), stageSection('Done'));
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
});

test('stage drag keeps Ready, search, label and sort preferences when a subticket drops over another row and disappears after refresh', async () => {
  const source = { ...ticket, parent_ref: 'AT-9', parent_title: 'Parent', labels: [backendLabel] };
  const done = { ...ticket, ref: 'AT-2', title: 'Done ticket', stage: 'done' as const, ready: false };
  const parent = {
    ...ticket,
    ref: 'AT-9',
    title: 'Parent',
    stage: 'backlog' as const,
    ready: false,
    direct_subticket_count: 1,
  };
  const mockApi = api([atlas], [source, done, parent]);
  let moved = false;
  vi.mocked(mockApi.listLabels).mockResolvedValue([backendLabel]);
  vi.mocked(mockApi.listTickets).mockImplementation(async (_prefix, _cursor, query) => ({
    tickets: moved && query?.ready ? [] : moved ? [{ ...source, stage: 'done', ready: false }, done] : [source, done],
    next_cursor: null,
  }));
  vi.mocked(mockApi.updateTicket).mockImplementation(async () => {
    moved = true;
    return {
      ticket: { ...source, stage: 'done', ready: false, revision: 'saved' },
      description: null,
      changed: true,
      replayed: false,
    };
  });
  render(<App api={mockApi} />);
  await screen.findByRole('heading', { name: 'Done' });
  await userEvent.click(screen.getByRole('button', { name: /Done 1/ }));
  await userEvent.click(screen.getByRole('button', { name: 'Ready' }));
  await userEvent.selectOptions(screen.getByRole('combobox', { name: 'Sort tickets' }), 'title');
  await userEvent.selectOptions(screen.getByRole('combobox', { name: 'Filter by label' }), backendLabel.id);
  await userEvent.type(screen.getByRole('textbox', { name: 'Search tickets' }), 'terrain');
  await waitFor(() =>
    expect(mockApi.listTickets).toHaveBeenLastCalledWith(
      'AT',
      undefined,
      expect.objectContaining({ search: 'terrain' }),
      50,
    ),
  );
  dragTicket(
    screen.getByRole('button', { name: /AT-1 Map the terrain/ }),
    screen.getByRole('button', { name: /AT-2 Done ticket/ }),
  );
  expect(await screen.findByText('AT-1 moved to Done.')).toBeVisible();
  await waitFor(() => expect(screen.queryByRole('button', { name: /AT-1 Map the terrain/ })).not.toBeInTheDocument());
  expect(screen.getByRole('button', { name: 'Ready' })).toHaveAttribute('aria-pressed', 'true');
  expect(screen.getByRole('combobox', { name: 'Sort tickets' })).toHaveValue('title');
  expect(screen.getByRole('combobox', { name: 'Filter by label' })).toHaveValue(backendLabel.id);
  expect(screen.getByRole('textbox', { name: 'Search tickets' })).toHaveValue('terrain');
  expect(screen.getByRole('button', { name: /Done 0/ })).toHaveAttribute('aria-expanded', 'true');
  expect(vi.mocked(mockApi.updateTicket).mock.calls[0][0].input).toEqual({ title: null, stage: 'done' });
});

test('stage drag ignores stale list reads and reports a post-success refresh failure without repeating the write', async () => {
  const mockApi = api([atlas], [ticket]);
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  render(<App api={mockApi} />);
  const row = await screen.findByRole('button', { name: /AT-1 Map the terrain/ });
  const old = deferred<{ tickets: TicketListItem[]; next_cursor: null }>();
  vi.mocked(mockApi.listTickets).mockReturnValueOnce(old.promise);
  act(() => notify({ status: 'invalidated', code: null, message: null }));
  vi.mocked(mockApi.listTickets).mockRejectedValue(new Error('Read failed after save'));
  const saved = { ...ticket, stage: 'in-progress' as const, ready: false, revision: 'saved' };
  vi.mocked(mockApi.updateTicket).mockResolvedValue({
    ticket: saved,
    description: null,
    changed: true,
    replayed: false,
  });
  dragTicket(row, stageSection('In-progress'));
  expect(await screen.findByText('AT-1 moved to In-progress.')).toBeVisible();
  expect(await screen.findByText(/Ticket list: Read failed after save/)).toBeVisible();
  await act(async () => old.resolve({ tickets: [ticket], next_cursor: null }));
  expect(within(stageSection('In-progress')).getByRole('button', { name: /AT-1/ })).toBeVisible();
  vi.mocked(mockApi.listTickets).mockResolvedValue({ tickets: [saved], next_cursor: null });
  vi.mocked(mockApi.ticketSummary).mockResolvedValue({ ticket_count: 1, ready_count: 0 });
  vi.mocked(mockApi.projectTicketCounts).mockResolvedValue([{ project_prefix: 'AT', unfinished_count: 1 }]);
  await userEvent.click(screen.getByRole('button', { name: 'Retry refresh' }));
  expect(await screen.findByText('1 ticket · Grouped by stage · 0 ready')).toBeVisible();
  expect(await screen.findByRole('button', { name: 'Atlas (AT), 1 unfinished ticket' })).toBeVisible();
  expect(mockApi.updateTicket).toHaveBeenCalledTimes(1);
});

test('stage drag remains excluded during a field save and is restored after saving the draft', async () => {
  const mockApi = api([atlas], [ticket]);
  const write = deferred<Awaited<ReturnType<ForgeApi['updateTicket']>>>();
  vi.mocked(mockApi.updateTicket).mockReturnValueOnce(write.promise);
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Title' }), ' edited');
  await userEvent.click(screen.getByRole('button', { name: 'Save changes' }));
  await userEvent.click(ticketsCrumb());
  dragTicket(screen.getByRole('button', { name: /AT-1 Map the terrain/ }), stageSection('Done'));
  expect(mockApi.updateTicket).toHaveBeenCalledTimes(1);
  const saved = { ...ticket, title: 'Map the terrain edited', revision: 'field-save' };
  vi.mocked(mockApi.listTickets).mockResolvedValue({ tickets: [saved], next_cursor: null });
  await act(async () => write.resolve({ ticket: saved, description: null, changed: true, replayed: false }));
  const row = await screen.findByRole('button', { name: /AT-1 Map the terrain edited/ });
  dragTicket(row, stageSection('Done'));
  expect(mockApi.updateTicket).toHaveBeenCalledTimes(2);
  expect(vi.mocked(mockApi.updateTicket).mock.calls[1][0]).toEqual({
    request_key: expect.any(String),
    reference: 'AT-1',
    expected_revision: 'field-save',
    input: { title: null, stage: 'done' },
  });
});

test('stage drag protects both endpoints of an uncertain relationship request', async () => {
  const blocker = { ...ticket, ref: 'AT-2', title: 'Blocker' };
  const mockApi = api([atlas], [ticket, blocker]);
  vi.mocked(mockApi.addDependency).mockRejectedValueOnce(new UncertainOutcome());
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  await linkBlocker('AT-2');
  await screen.findByText('Dependency outcome not confirmed');
  await userEvent.click(ticketsCrumb());
  for (const name of [/AT-1 Map the terrain/, /AT-2 Blocker/]) {
    const row = screen.getByRole('button', { name });
    expect(row).toHaveAccessibleDescription('Resolve the pending ticket request before moving stages.');
    dragTicket(row, stageSection('Done'));
  }
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
});

test('stage drag protects every ticket in a pending Trash subtree', async () => {
  const child = { ...ticket, ref: 'AT-2', title: 'Child', parent_ref: ticket.ref, parent_title: ticket.title };
  const mockApi = api([atlas], [ticket, child]);
  const scope = { affected_refs: ['AT-1', 'AT-2'], removed_links: [] };
  vi.mocked(mockApi.previewTrashTicket).mockResolvedValue({
    root: ticket,
    scope,
    subtree_count: 2,
    removed_link_count: 0,
  });
  vi.mocked(mockApi.trashTicket).mockRejectedValueOnce(new UncertainOutcome());
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  await userEvent.click(screen.getByRole('button', { name: 'Move to trash' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Confirm trash' }));
  await screen.findByRole('button', { name: 'Retry same request' });
  await userEvent.click(ticketsCrumb());
  dragTicket(screen.getByRole('button', { name: /AT-2 Child/ }), stageSection('Done'));
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
});

test('stage drag pending child stage prevents confirming a Trash scope affecting it', async () => {
  const child = { ...ticket, ref: 'AT-2', title: 'Child', parent_ref: ticket.ref, parent_title: ticket.title };
  const mockApi = api([atlas], [ticket, child]);
  vi.mocked(mockApi.updateTicket).mockRejectedValueOnce(new UncertainOutcome());
  vi.mocked(mockApi.previewTrashTicket).mockResolvedValue({
    root: ticket,
    scope: { affected_refs: ['AT-1', 'AT-2'], removed_links: [] },
    subtree_count: 2,
    removed_link_count: 0,
  });
  render(<App api={mockApi} />);
  dragTicket(await screen.findByRole('button', { name: /AT-2 Child/ }), stageSection('Done'));
  await screen.findByText(/AT-2: stage outcome not confirmed/);
  await userEvent.click(screen.getByRole('button', { name: /AT-1 Map the terrain/ }));
  await userEvent.click(screen.getByRole('button', { name: 'Move to trash' }));
  expect(await screen.findByRole('button', { name: 'Confirm trash' })).toBeDisabled();
  expect(mockApi.trashTicket).not.toHaveBeenCalled();
});

test('stage drag cancels when a project becomes archived during a gesture', async () => {
  const mockApi = api([atlas], [ticket]);
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  render(<App api={mockApi} />);
  const row = await screen.findByRole('button', { name: /AT-1 Map the terrain/ });
  vi.stubGlobal('PointerEvent', MouseEvent);
  fireEvent.pointerDown(row, { button: 0, clientX: 20, clientY: 20 });
  fireEvent.pointerMove(stageSection('Done'), { clientX: 40, clientY: 40 });
  vi.mocked(mockApi.listProjects).mockResolvedValue([{ ...atlas, archived: true, revision: 'archived' }]);
  act(() => notify({ status: 'invalidated', code: null, message: null }));
  await screen.findByText('Read-only archived project');
  fireEvent.pointerUp(stageSection('Done'), { clientX: 40, clientY: 40 });
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
});

test('stage drag supersedes an older detail read opened while its write is pending', async () => {
  const mockApi = api([atlas], [ticket]);
  const write = deferred<Awaited<ReturnType<ForgeApi['updateTicket']>>>();
  const oldDetail = deferred<TicketDetails>();
  const saved = { ...ticket, stage: 'in-progress' as const, ready: false, revision: 'saved' };
  vi.mocked(mockApi.updateTicket).mockReturnValueOnce(write.promise);
  vi.mocked(mockApi.getTicket)
    .mockReturnValueOnce(oldDetail.promise)
    .mockResolvedValue({ ...ticketDetails, ...saved });
  render(<App api={mockApi} />);
  dragTicket(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }), stageSection('In-progress'));
  await userEvent.click(screen.getByRole('button', { name: /AT-1 Map the terrain/ }));
  vi.mocked(mockApi.listTickets).mockResolvedValue({ tickets: [saved], next_cursor: null });
  await act(async () => write.resolve({ ticket: saved, description: null, changed: true, replayed: false }));
  expect(await screen.findByRole('combobox', { name: 'Stage' })).toHaveValue('in-progress');
  await act(async () => oldDetail.resolve(ticketDetails));
  expect(screen.getByRole('combobox', { name: 'Stage' })).toHaveValue('in-progress');
  expect(mockApi.updateTicket).toHaveBeenCalledTimes(1);
});

test('stage drag drops onto the header of an empty expanded stage without changing collapse preferences', async () => {
  const mockApi = api([atlas], [ticket]);
  const saved = { ...ticket, stage: 'backlog' as const, ready: false, revision: 'saved' };
  vi.mocked(mockApi.updateTicket).mockImplementation(async () => {
    vi.mocked(mockApi.listTickets).mockResolvedValue({ tickets: [saved], next_cursor: null });
    return { ticket: saved, description: null, changed: true, replayed: false };
  });
  render(<App api={mockApi} />);
  const row = await screen.findByRole('button', { name: /AT-1 Map the terrain/ });
  expect(screen.getByRole('button', { name: /Backlog 0/ })).toHaveAttribute('aria-expanded', 'true');
  dragTicket(row, screen.getByRole('heading', { name: 'Backlog' }));
  expect(await screen.findByText('AT-1 moved to Backlog.')).toBeVisible();
  expect(within(stageSection('Backlog')).getByRole('button', { name: /AT-1 Map the terrain/ })).toBeVisible();
  expect(screen.getByRole('button', { name: /Backlog 1/ })).toHaveAttribute('aria-expanded', 'true');
  expect(screen.getByRole('button', { name: /Done 0/ })).toHaveAttribute('aria-expanded', 'false');
});

test('stage drag scrolls at the viewport edge and resolves the destination after scrolling', async () => {
  const mockApi = api([atlas], [ticket]);
  render(<App api={mockApi} />);
  const row = await screen.findByRole('button', { name: /AT-1 Map the terrain/ });
  // Only the layout/animation boundary is substituted: this is not native scrolling proof.
  let frame!: FrameRequestCallback;
  const animation = vi.spyOn(window, 'requestAnimationFrame').mockImplementation((callback) => {
    frame = callback;
    return 1;
  });
  let scrolled = false;
  const scroll = vi.spyOn(window, 'scrollBy').mockImplementation(() => {
    scrolled = true;
  });
  const originalHitTest = Object.getOwnPropertyDescriptor(document, 'elementFromPoint');
  Object.defineProperty(document, 'elementFromPoint', {
    configurable: true,
    value: () => (scrolled ? screen.getByRole('heading', { name: 'Done' }) : row),
  });
  try {
    vi.stubGlobal('PointerEvent', MouseEvent);
    fireEvent.pointerDown(row, { button: 0, clientX: 20, clientY: 20 });
    fireEvent.pointerMove(row, { clientX: 40, clientY: window.innerHeight - 10 });
    act(() => frame(0));
    expect(scroll).toHaveBeenCalledWith(0, 12);
    fireEvent.pointerUp(row, { clientX: 40, clientY: window.innerHeight - 10 });
    expect(mockApi.updateTicket).toHaveBeenCalledWith(
      expect.objectContaining({ reference: 'AT-1', input: { title: null, stage: 'done' } }),
    );
    await screen.findByText('AT-1 moved to Done.');
  } finally {
    animation.mockRestore();
    scroll.mockRestore();
    if (originalHitTest) Object.defineProperty(document, 'elementFromPoint', originalHitTest);
    else Reflect.deleteProperty(document, 'elementFromPoint');
  }
});

test('stage drag scrolls up at the bottom edge of the fixed ticket-list header', async () => {
  const mockApi = api([atlas], [ticket]);
  render(<App api={mockApi} />);
  const row = await screen.findByRole('button', { name: /AT-1 Map the terrain/ });
  let frame!: FrameRequestCallback;
  const animation = vi.spyOn(window, 'requestAnimationFrame').mockImplementation((callback) => {
    frame = callback;
    return 1;
  });
  const scroll = vi.spyOn(window, 'scrollBy').mockImplementation(() => undefined);
  // The header publishes its height as the page's scroll padding; layout itself is not simulated.
  document.documentElement.style.scrollPaddingTop = '150px';
  try {
    vi.stubGlobal('PointerEvent', MouseEvent);
    fireEvent.pointerDown(row, { button: 0, clientX: 20, clientY: 400 });
    fireEvent.pointerMove(row, { clientX: 40, clientY: 170 });
    act(() => frame(0));
    expect(scroll).toHaveBeenCalledWith(0, -12);
    fireEvent.keyDown(window, { key: 'Escape' });
  } finally {
    document.documentElement.style.scrollPaddingTop = '';
    animation.mockRestore();
    scroll.mockRestore();
  }
});

test('stage drag keeps exit uncertainty protection while the identical retry is running', async () => {
  const mockApi = api([atlas], [ticket]);
  const retry = deferred<Awaited<ReturnType<ForgeApi['updateTicket']>>>();
  vi.mocked(mockApi.updateTicket).mockRejectedValueOnce(new UncertainOutcome()).mockReturnValueOnce(retry.promise);
  render(
    <DraftGuardProvider>
      <App api={mockApi} />
    </DraftGuardProvider>,
  );
  dragTicket(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }), stageSection('Done'));
  const retryButton = await screen.findByRole('button', { name: 'Retry same request' });
  await waitFor(() =>
    expect(lastDraftState()).toEqual({
      request: { hasDraft: true, uncertain: true, generation: expect.any(Number) },
    }),
  );
  await userEvent.click(retryButton);
  expect(retryButton).toBeDisabled();
  expect(lastDraftState()).toEqual({
    request: { hasDraft: true, uncertain: true, generation: expect.any(Number) },
  });
  expect(vi.mocked(mockApi.updateTicket).mock.calls[1][0]).toEqual(vi.mocked(mockApi.updateTicket).mock.calls[0][0]);
  await act(async () => retry.resolve({ ticket, description: null, changed: true, replayed: true }));
  await waitFor(() =>
    expect(lastDraftState()).toEqual({
      request: { hasDraft: false, uncertain: false, generation: expect.any(Number) },
    }),
  );
});

test('historical archive confirmation and obsolete Project reads cannot replace a newer restored state or release reconciliation gates', async () => {
  const historical = { ...atlas, archived: true, revision: 'historical' };
  const current = { ...atlas, name: 'Atlas current', revision: 'external-restore' };
  const mockApi = api([atlas]);
  vi.mocked(mockApi.archiveProject)
    .mockRejectedValueOnce(new UncertainOutcome())
    .mockResolvedValueOnce({ project: historical, changed: true });
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Project settings' }));
  await userEvent.click(screen.getByRole('button', { name: 'Archive' }));
  await userEvent.click(screen.getByRole('button', { name: 'Archive project' }));
  await userEvent.click(screen.getByRole('button', { name: 'Confirm archive' }));
  const old = deferred<Project[]>();
  const reconciliation = deferred<Project[]>();
  const newest = deferred<Project[]>();
  vi.mocked(mockApi.listProjects)
    .mockImplementationOnce(() => old.promise)
    .mockImplementationOnce(() => reconciliation.promise)
    .mockImplementationOnce(() => newest.promise);
  act(() => notify({ status: 'invalidated', code: null, message: null }));
  await userEvent.click(screen.getByRole('button', { name: 'Retry same request' }));
  await waitFor(() => expect(mockApi.listProjects).toHaveBeenCalledTimes(3));
  expect(screen.queryByText('Read-only archived project')).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Archive project' })).toBeDisabled();
  act(() => notify({ status: 'invalidated', code: null, message: null }));
  await act(async () => reconciliation.resolve([historical]));
  expect(screen.queryByText('Read-only archived project')).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Archive project' })).toBeDisabled();
  await act(async () => newest.resolve([current]));
  expect(await screen.findByRole('button', { name: 'Atlas current (AT), 0 unfinished tickets' })).toBeVisible();
  expect(screen.getByRole('button', { name: 'Archive project' })).toBeEnabled();
  await act(async () => old.resolve([historical]));
  expect(screen.queryByText('Read-only archived project')).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Atlas current (AT), 0 unfinished tickets' })).toBeVisible();
  expect(mockApi.archiveProject).toHaveBeenCalledTimes(2);
  expect(mockApi.restoreProject).not.toHaveBeenCalled();
});
