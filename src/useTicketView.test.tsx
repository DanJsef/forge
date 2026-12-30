import { deferred } from './test/deferred';
import { act, renderHook, waitFor } from '@testing-library/react';
import { vi } from 'vitest';
import type { ForgeApi, TicketListQuery } from './api';
import type { Stage, TicketDetails, TicketListItem, TicketPage } from './generated/contracts';
import { useTicketView } from './useTicketView';
import { stageTotals } from './stageTotals';

const ticket: TicketListItem = {
  ref: 'AT-1',
  project_prefix: 'AT',
  title: 'First',
  stage: 'to-do',
  parent_ref: null,
  parent_title: null,
  direct_subticket_count: 0,
  labels: [],
  ready: true,
  blocked: false,
  revision: '1',
  created_at: '2026-01-01T00:00:00Z',
  updated_at: '2026-01-01T00:00:00Z',
  trashed_at: null,
};
const detail: TicketDetails = {
  ...ticket,
  description: null,
  blocker_refs: [],
  dependent_refs: [],
  unmet_blocker_refs: [],
  ancestor_refs: [],
};
const page = (tickets: TicketListItem[], next_cursor: string | null = null): TicketPage => ({ tickets, next_cursor });
function adapter() {
  return {
    ticketAncestors: vi.fn().mockResolvedValue([]),
    listTickets: vi.fn().mockResolvedValue(page([ticket])),
    listTrashedTickets: vi.fn().mockResolvedValue(page([])),
    getTicket: vi.fn().mockResolvedValue(detail),
    listLabels: vi.fn().mockResolvedValue([]),
    ticketBlockerCounts: vi.fn().mockResolvedValue({}),
    ticketSummary: vi.fn().mockResolvedValue({ ticket_count: 1, ready_count: 1 }),
    countTicketsByStage: vi.fn().mockResolvedValue(stageTotals([])),
  } as unknown as ForgeApi;
}

test('query exclusion, including an empty page, never closes an independently opened ticket', async () => {
  const api = adapter();
  const query: TicketListQuery = { search: 'absent' };
  const { result, rerender } = renderHook(({ query, version }) => useTicketView(api, 'AT', 'active', query, version), {
    initialProps: { query: undefined as TicketListQuery | undefined, version: 0 },
  });
  await waitFor(() => expect(result.current.tickets).toHaveLength(1));
  act(() => result.current.open(ticket.ref));
  await waitFor(() => expect(result.current.openRef).toBe(ticket.ref));
  vi.mocked(api.listTickets).mockResolvedValue(page([]));
  rerender({ query, version: 1 });
  await waitFor(() => expect(result.current.tickets).toHaveLength(0));
  expect(result.current.openRef).toBe(ticket.ref);
  expect(result.current.detailsByRef[ticket.ref]).toEqual(detail);
});

test('list and detail errors are scoped independently and do not discard last-known committed state', async () => {
  const api = adapter();
  const { result, rerender } = renderHook(({ version }) => useTicketView(api, 'AT', 'active', undefined, version), {
    initialProps: { version: 0 },
  });
  await waitFor(() => expect(result.current.tickets).toHaveLength(1));
  act(() => result.current.open(ticket.ref));
  await waitFor(() => expect(result.current.openRef).toBe(ticket.ref));
  vi.mocked(api.getTicket).mockRejectedValue({ code: 'read_failed', message: 'detail failed' });
  rerender({ version: 1 });
  await waitFor(() => expect(result.current.detailRefreshError).toContain('detail failed'));
  expect(result.current.tickets).toEqual([ticket]);
  vi.mocked(api.getTicket).mockResolvedValue(detail);
  vi.mocked(api.listTickets).mockRejectedValue({ code: 'read_failed', message: 'list failed' });
  rerender({ version: 2 });
  await waitFor(() => expect(result.current.listRefreshError).toContain('list failed'));
  expect(result.current.detailRefreshError).toBeUndefined();
  expect(result.current.openRef).toBe(ticket.ref);
  expect(result.current.tickets).toEqual([ticket]);
});

test('confirmed changes supersede older list and detail responses without repeating a write', async () => {
  const api = adapter();
  const { result, rerender } = renderHook(({ version }) => useTicketView(api, 'AT', 'active', undefined, version), {
    initialProps: { version: 0 },
  });
  await waitFor(() => expect(result.current.tickets).toHaveLength(1));
  act(() => result.current.open(ticket.ref));
  await waitFor(() => expect(result.current.openRef).toBe(ticket.ref));
  const oldList = deferred<TicketPage>();
  const oldDetail = deferred<TicketDetails>();
  vi.mocked(api.listTickets)
    .mockImplementationOnce(() => oldList.promise)
    .mockRejectedValue({ code: 'storage_open', message: 'read failed' });
  vi.mocked(api.getTicket).mockImplementationOnce(() => oldDetail.promise);
  rerender({ version: 1 });
  const updated = { ...detail, title: 'Saved', revision: '2' };
  act(() => result.current.committed(updated));
  await waitFor(() => expect(result.current.detailsByRef[ticket.ref].title).toBe('Saved'));
  await act(async () => {
    oldList.resolve(page([ticket]));
    oldDetail.resolve(detail);
  });
  expect(result.current.tickets[0].title).toBe('Saved');
  expect(result.current.detailsByRef[ticket.ref].title).toBe('Saved');
  expect(result.current.listRefreshError).toBeDefined();
});

const toDoOnly: Stage[] = ['to-do'];

test('loaded depth survives refresh but a changed query starts at page one', async () => {
  const api = adapter();
  vi.mocked(api.listTickets).mockImplementation(async (_prefix, cursor) =>
    cursor ? page([{ ...ticket, ref: 'AT-2' }]) : page([ticket], 'second'),
  );
  const { result, rerender } = renderHook(
    ({ version, query }) => useTicketView(api, 'AT', 'active', query, version, undefined, toDoOnly),
    { initialProps: { version: 0, query: undefined as TicketListQuery | undefined } },
  );
  await waitFor(() => expect(result.current.pages['to-do']).toBe('second'));
  await act(async () => result.current.more('to-do'));
  expect(result.current.tickets).toHaveLength(2);
  rerender({ version: 1, query: undefined });
  await waitFor(() => expect(result.current.tickets).toHaveLength(2));
  expect(vi.mocked(api.listTickets).mock.calls.at(-1)?.slice(1)).toEqual(['second', { stages: ['to-do'] }, 50]);
  rerender({ version: 1, query: { sort: 'title' } });
  await waitFor(() => expect(result.current.tickets).toHaveLength(1));
  expect(vi.mocked(api.listTickets).mock.calls.at(-1)?.[1]).toBeUndefined();
});

test('a refresh re-reads a deep group in pages sized to its depth, capped at 200', async () => {
  const api = adapter();
  const many = (from: number, count: number) =>
    Array.from({ length: count }, (_, i) => ({ ...ticket, ref: `AT-${from + i}` }));
  vi.mocked(api.listTickets).mockImplementation(async (_prefix, cursor) =>
    cursor ? page(many(51, 70)) : page(many(1, 50), 'second'),
  );
  const { result, rerender } = renderHook(
    ({ version }) => useTicketView(api, 'AT', 'active', undefined, version, undefined, toDoOnly),
    { initialProps: { version: 0 } },
  );
  await waitFor(() => expect(result.current.pages['to-do']).toBe('second'));
  await act(async () => result.current.more('to-do'));
  vi.mocked(api.listTickets).mockClear();
  rerender({ version: 1 });
  await waitFor(() => expect(api.listTickets).toHaveBeenCalled());
  expect(vi.mocked(api.listTickets).mock.calls[0].slice(1)).toEqual([undefined, { stages: ['to-do'] }, 120]);
});

test('obsolete pagination errors cannot mark a changed query stale', async () => {
  const api = adapter();
  vi.mocked(api.listTickets).mockResolvedValue(page([ticket], 'second'));
  const { result, rerender } = renderHook(
    ({ query }) => useTicketView(api, 'AT', 'active', query, 0, undefined, toDoOnly),
    { initialProps: { query: undefined as TicketListQuery | undefined } },
  );
  await waitFor(() => expect(result.current.pages['to-do']).toBe('second'));
  const pending = deferred<TicketPage>();
  vi.mocked(api.listTickets)
    .mockImplementationOnce(() => pending.promise)
    .mockResolvedValue(page([]));
  act(() => {
    void result.current.more('to-do');
  });
  rerender({ query: { search: 'missing' } });
  await waitFor(() => expect(result.current.tickets).toHaveLength(0));
  await act(async () => pending.reject({ code: 'read_failed', message: 'old page failed' }));
  expect(result.current.groupErrors).toEqual({});
  expect(result.current.listRefreshError).toBeUndefined();
  expect(result.current.loadingStages).toEqual([]);
});

const done: TicketListItem = { ...ticket, ref: 'AT-3', title: 'Finished', stage: 'done' };
function byStage(api: ForgeApi, tickets: TicketListItem[]) {
  vi.mocked(api.listTickets).mockImplementation(async (_prefix, _cursor, query) =>
    page(tickets.filter((item) => item.stage === query?.stages?.[0])),
  );
}

test('each expanded group pages its own stage; a collapsed group loads only when expanded and keeps its tickets', async () => {
  const api = adapter();
  byStage(api, [ticket, done]);
  const query = { search: 'F' };
  const { result, rerender } = renderHook(
    ({ expanded, version }) => useTicketView(api, 'AT', 'active', query, version, undefined, expanded),
    { initialProps: { expanded: toDoOnly, version: 0 } },
  );
  await waitFor(() => expect(result.current.tickets).toEqual([ticket]));
  expect(vi.mocked(api.listTickets).mock.calls.map((call) => call[2])).toEqual([{ search: 'F', stages: ['to-do'] }]);

  const both: Stage[] = ['to-do', 'done'];
  rerender({ expanded: both, version: 0 });
  await waitFor(() => expect(result.current.tickets).toEqual([ticket, done]));
  rerender({ expanded: toDoOnly, version: 0 });
  expect(result.current.tickets).toEqual([ticket, done]);

  // A refresh re-reads every loaded group, collapsed or not.
  vi.mocked(api.listTickets).mockClear();
  rerender({ expanded: toDoOnly, version: 1 });
  await waitFor(() => expect(api.listTickets).toHaveBeenCalledTimes(2));
  expect(vi.mocked(api.listTickets).mock.calls.map((call) => call[2]?.stages)).toEqual([['to-do'], ['done']]);
  expect(result.current.tickets).toEqual([ticket, done]);
});

test('a failed group load names its stage and retries only that group', async () => {
  const api = adapter();
  byStage(api, [ticket, done]);
  const both: Stage[] = ['to-do', 'done'];
  const { result, rerender } = renderHook(
    ({ expanded }) => useTicketView(api, 'AT', 'active', undefined, 0, undefined, expanded),
    { initialProps: { expanded: toDoOnly } },
  );
  await waitFor(() => expect(result.current.tickets).toEqual([ticket]));
  vi.mocked(api.listTickets).mockRejectedValueOnce({ code: 'read_failed', message: 'done unavailable' });
  rerender({ expanded: both });
  await waitFor(() => expect(result.current.groupErrors.done).toBe('done unavailable'));
  expect(result.current.tickets).toEqual([ticket]);
  await act(async () => result.current.more('done'));
  expect(result.current.groupErrors).toEqual({});
  expect(result.current.tickets).toEqual([ticket, done]);
  expect(vi.mocked(api.listTickets).mock.calls.at(-1)?.[2]).toEqual({ stages: ['done'] });
});

test('Trash pages each expanded stage group with the trash read', async () => {
  const api = adapter();
  vi.mocked(api.listTrashedTickets).mockImplementation(async (_prefix, _cursor, stage) =>
    page(stage === 'done' ? [done] : []),
  );
  const both: Stage[] = ['to-do', 'done'];
  const { result } = renderHook(() => useTicketView(api, 'AT', 'trash', undefined, 0, undefined, both));
  await waitFor(() => expect(result.current.tickets).toEqual([done]));
  expect(vi.mocked(api.listTrashedTickets).mock.calls.map((call) => call[2])).toEqual(['to-do', 'done']);
  expect(api.listTickets).not.toHaveBeenCalled();
});

test('confirmed trash keeps the open ticket read-only even if a previous detail read resolves late', async () => {
  const api = adapter();
  const { result, rerender } = renderHook(({ version }) => useTicketView(api, 'AT', 'active', undefined, version), {
    initialProps: { version: 0 },
  });
  await waitFor(() => expect(result.current.tickets).toHaveLength(1));
  act(() => result.current.open(ticket.ref));
  await waitFor(() => expect(result.current.openRef).toBe(ticket.ref));
  const old = deferred<TicketDetails>();
  vi.mocked(api.getTicket).mockImplementationOnce(() => old.promise);
  rerender({ version: 1 });
  act(() =>
    result.current.trashed({
      root: { ...ticket, trashed_at: '2026-01-02T00:00:00Z' },
      scope: { affected_refs: [ticket.ref], removed_links: [] },
      subtree_count: 1,
      removed_link_count: 0,
      changed: true,
      replayed: false,
    }),
  );
  await act(async () => old.resolve(detail));
  expect(result.current.openRef).toBe(ticket.ref);
  expect(result.current.detailsByRef[ticket.ref].trashed_at).toBeTruthy();
});

test('an obsolete not-found response cannot close a subsequently opened ticket', async () => {
  const api = adapter();
  const newer = { ...detail, ref: 'AT-2', title: 'Second' };
  const missingOld = deferred<TicketDetails>();
  vi.mocked(api.getTicket)
    .mockImplementationOnce(() => missingOld.promise)
    .mockResolvedValue(newer);
  const { result } = renderHook(() => useTicketView(api, 'AT', 'active', undefined, 0));
  await waitFor(() => expect(result.current.tickets).toHaveLength(1));
  act(() => {
    result.current.open('AT-1');
    result.current.open('AT-2');
  });
  await waitFor(() => expect(result.current.openRef).toBe('AT-2'));
  await act(async () => missingOld.reject({ code: 'not_found' }));
  expect(result.current.openRef).toBe('AT-2');
  expect(result.current.detailsByRef['AT-2']).toEqual(newer);
});

test('confirmed absence closes only the still-open identity; read failures do not', async () => {
  const api = adapter();
  const { result, rerender } = renderHook(({ version }) => useTicketView(api, 'AT', 'active', undefined, version), {
    initialProps: { version: 0 },
  });
  await waitFor(() => expect(result.current.tickets).toHaveLength(1));
  act(() => result.current.open(ticket.ref));
  await waitFor(() => expect(result.current.openRef).toBe(ticket.ref));
  vi.mocked(api.getTicket)
    .mockRejectedValueOnce({ code: 'not_found' })
    .mockRejectedValueOnce({ code: 'read_failed', message: 'busy' });
  rerender({ version: 1 });
  await waitFor(() => expect(result.current.detailRefreshError).toContain('busy'));
  expect(result.current.openRef).toBe(ticket.ref);
  vi.mocked(api.getTicket).mockRejectedValue({ code: 'not_found' });
  rerender({ version: 2 });
  await waitFor(() => expect(result.current.openRef).toBeUndefined());
});

test('stage totals stay exact through Load more and follow locally committed stage changes', async () => {
  const api = adapter();
  const second = { ...ticket, ref: 'AT-2', title: 'Second' };
  vi.mocked(api.listTickets)
    .mockResolvedValueOnce(page([ticket], 'next'))
    .mockResolvedValueOnce(page([second]));
  vi.mocked(api.countTicketsByStage).mockResolvedValue({ ...stageTotals([]), 'to-do': 5 });
  const { result } = renderHook(() => useTicketView(api, 'AT', 'active', undefined, 0, undefined, toDoOnly));
  await waitFor(() => expect(result.current.stageTotals?.['to-do']).toBe(5));

  await act(() => result.current.more('to-do'));
  expect(result.current.tickets).toHaveLength(2);
  expect(result.current.stageTotals?.['to-do']).toBe(5);

  act(() => result.current.applyCommittedTicket({ ...second, stage: 'done', revision: '2' }));
  expect(result.current.stageTotals).toMatchObject({ 'to-do': 4, done: 1 });
});
