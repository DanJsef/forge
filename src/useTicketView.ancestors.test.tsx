import { deferred } from './test/deferred';
import { act, renderHook, waitFor } from '@testing-library/react';
import { vi } from 'vitest';
import type { ForgeApi, TicketListQuery } from './api';
import type { Stage, TicketListItem, TicketPage } from './generated/contracts';
import { useTicketView } from './useTicketView';
import { stageTotals } from './stageTotals';

const root: TicketListItem = {
  ref: 'AT-1',
  project_prefix: 'AT',
  title: 'Root',
  stage: 'done',
  parent_ref: null,
  parent_title: null,
  direct_subticket_count: 1,
  labels: [],
  ready: false,
  blocked: false,
  revision: '1',
  created_at: '2026-01-01T00:00:00Z',
  updated_at: '2026-01-01T00:00:00Z',
  trashed_at: null,
};
const parent = { ...root, ref: 'AT-2', title: 'Parent', parent_ref: root.ref, parent_title: root.title };
const child = {
  ...root,
  ref: 'AT-3',
  title: 'Child',
  stage: 'to-do' as const,
  parent_ref: parent.ref,
  parent_title: parent.title,
  direct_subticket_count: 0,
};
const rootToDo = { ...root, stage: 'to-do' as const };
const openStages: Stage[] = ['to-do'];
const page = (tickets: TicketListItem[], next_cursor: string | null = null): TicketPage => ({ tickets, next_cursor });
function adapter(): ForgeApi {
  return {
    listTickets: vi.fn().mockResolvedValue(page([child])),
    ticketAncestors: vi.fn().mockResolvedValue([root, parent]),
    listLabels: vi.fn().mockResolvedValue([]),
    ticketBlockerCounts: vi.fn().mockResolvedValue({}),
    ticketSummary: vi.fn().mockResolvedValue({ ticket_count: 3, ready_count: 0 }),
    countTicketsByStage: vi.fn().mockResolvedValue(stageTotals([])),
  } as unknown as ForgeApi;
}

test('filtered descendants wait for strict ancestors, never enumerate the project, and reuse known paths for later matches', async () => {
  const api = adapter();
  const pending = deferred<TicketListItem[]>();
  vi.mocked(api.ticketAncestors).mockImplementationOnce(() => pending.promise);
  vi.mocked(api.listTickets).mockImplementation(async (_prefix, cursor) =>
    cursor ? page([parent, child]) : page([child], 'later'),
  );
  const query: TicketListQuery = { search: 'Child' };
  const { result } = renderHook(() => useTicketView(api, 'AT', 'active', query, 0, undefined, openStages));
  await waitFor(() =>
    expect(api.ticketAncestors).toHaveBeenCalledWith({ project_prefix: 'AT', ticket_refs: ['AT-3'] }),
  );
  expect(result.current.tickets).toEqual([]);
  await act(async () => pending.resolve([root, parent]));
  expect(result.current.tickets).toEqual([child]);
  expect(result.current.contextTickets).toEqual(expect.arrayContaining([root, parent]));
  await act(async () => result.current.more('to-do'));
  // The Done parent belongs to a group that has not loaded.
  expect(result.current.tickets.map((item) => item.ref)).toEqual(['AT-3']);
  expect(api.ticketAncestors).toHaveBeenCalledTimes(1);
  expect(vi.mocked(api.listTickets).mock.calls.map((call) => call[2])).toEqual([
    { ...query, stages: ['to-do'] },
    { ...query, stages: ['to-do'] },
  ]);
});

test('a failed later-page ancestor read retains the valid family and Retry refresh recovers the attempted loaded depth', async () => {
  const api = adapter();
  const otherRoot = { ...root, ref: 'AT-8', title: 'Other root' };
  const later = { ...child, ref: 'AT-9', parent_ref: otherRoot.ref, parent_title: otherRoot.title };
  vi.mocked(api.listTickets).mockImplementation(async (_prefix, cursor) =>
    cursor ? page([later, child]) : page([child], 'later'),
  );
  const query: TicketListQuery = { ready: true };
  const { result } = renderHook(() => useTicketView(api, 'AT', 'active', query, 0, undefined, openStages));
  await waitFor(() => expect(result.current.tickets).toEqual([child]));
  vi.mocked(api.ticketAncestors)
    .mockRejectedValueOnce(new Error('Ancestors unavailable'))
    .mockResolvedValue([root, parent, otherRoot]);
  await act(async () => result.current.more('to-do'));
  expect(result.current.contextRefreshError).toContain('Ancestors unavailable');
  expect(result.current.tickets).toEqual([child]);
  expect(result.current.contextTickets).toEqual(expect.arrayContaining([root, parent]));
  expect(result.current.pages['to-do']).toBe('later');
  act(() => result.current.refresh());
  await waitFor(() => expect(result.current.tickets).toEqual([child, later]));
  expect(api.ticketAncestors).toHaveBeenLastCalledWith({ project_prefix: 'AT', ticket_refs: ['AT-3', 'AT-9'] });
  expect(result.current.contextTickets).toHaveLength(3);
  expect(result.current.contextRefreshError).toBeUndefined();
  expect(result.current.pages['to-do']).toBeNull();
});

test('pagination after failed invalidation resolves ancestors but retains the stale-list warning until replacement refresh updates matching metadata', async () => {
  const api = adapter();
  const initialChild = { ...child, ready: true };
  const later = { ...child, ref: 'AT-4', title: 'Later child' };
  const refreshedChild: TicketListItem = {
    ...child,
    title: 'Updated child',
    stage: 'in-progress',
    ready: false,
    blocked: true,
    revision: '2',
    labels: [{ id: 'label', name: 'Updated label' }],
    direct_subticket_count: 2,
  };
  vi.mocked(api.listTickets).mockResolvedValue(page([initialChild], 'later'));
  const stages: Stage[] = ['to-do', 'in-progress'];
  const { result, rerender } = renderHook(
    ({ version }) => useTicketView(api, 'AT', 'active', undefined, version, undefined, stages),
    {
      initialProps: { version: 0 },
    },
  );
  await waitFor(() => expect(result.current.tickets).toEqual([initialChild]));
  vi.mocked(api.listTickets).mockRejectedValueOnce(new Error('List unavailable'));
  rerender({ version: 1 });
  await waitFor(() => expect(result.current.listRefreshError).toBe('List unavailable'));
  const renamed = { ...root, title: 'Renamed root', revision: '2' };
  const refreshedParent = { ...parent, parent_title: renamed.title, revision: '2' };
  vi.mocked(api.listTickets)
    .mockRejectedValueOnce(new Error('Page unavailable'))
    .mockImplementation(async (_prefix, cursor) => (cursor ? page([later]) : page([refreshedChild, later])));
  vi.mocked(api.ticketAncestors).mockResolvedValue([renamed, refreshedParent]);
  await act(async () => result.current.more('to-do'));
  expect(result.current.groupErrors['to-do']).toBe('Page unavailable');
  expect(result.current.listRefreshError).toBe('List unavailable');
  await act(async () => result.current.more('to-do'));
  expect(api.ticketAncestors).toHaveBeenLastCalledWith({ project_prefix: 'AT', ticket_refs: ['AT-3', 'AT-4'] });
  expect(result.current.tickets).toEqual([initialChild, later]);
  expect(result.current.contextTickets).toEqual(expect.arrayContaining([renamed, refreshedParent]));
  expect(result.current.groupErrors['to-do']).toBeUndefined();
  expect(result.current.listRefreshError).toBe('List unavailable');
  act(() => result.current.refresh());
  // The refreshed child moved to In-progress; groups list in stage order.
  await waitFor(() => expect(result.current.tickets).toEqual([later, refreshedChild]));
  expect(result.current.listRefreshError).toBeUndefined();
});

test.each(['matching revision', 'previously resolved path'] as const)(
  'later-page ancestry rejects a contradictory %s without committing partial context',
  async (contradiction) => {
    const api = adapter();
    const branch = { ...parent, ref: 'AT-8', title: 'Later branch' };
    const later = { ...child, ref: 'AT-9', parent_ref: branch.ref, parent_title: branch.title };
    vi.mocked(api.listTickets).mockImplementation(async (_prefix, cursor) =>
      cursor ? page([later]) : page([child], 'later'),
    );
    const { result } = renderHook(() => useTicketView(api, 'AT', 'active', undefined, 0, undefined, openStages));
    await waitFor(() => expect(result.current.tickets).toEqual([child]));
    const changedRoot = { ...root, title: 'Changed root', revision: '2' };
    vi.mocked(api.ticketAncestors).mockResolvedValueOnce(
      contradiction === 'matching revision'
        ? [root, parent, { ...child, revision: '2' }, { ...branch, parent_ref: child.ref, parent_title: child.title }]
        : [changedRoot, { ...branch, parent_title: changedRoot.title }],
    );
    await act(async () => result.current.more('to-do'));
    expect(api.ticketAncestors).toHaveBeenLastCalledWith({ project_prefix: 'AT', ticket_refs: ['AT-9'] });
    expect(result.current.contextRefreshError).toContain('incomplete');
    expect(result.current.tickets).toEqual([child]);
    expect(result.current.contextTickets).toEqual(expect.arrayContaining([root, parent]));
    vi.mocked(api.ticketAncestors).mockResolvedValue([root, branch]);
    await act(async () => result.current.more('to-do'));
    expect(api.ticketAncestors).toHaveBeenLastCalledWith({ project_prefix: 'AT', ticket_refs: ['AT-9'] });
    expect(result.current.tickets).toEqual([child, later]);
    expect(result.current.contextTickets).toEqual(expect.arrayContaining([root, parent, branch]));
    expect(result.current.contextRefreshError).toBeUndefined();
  },
);

test.each(['query', 'project', 'refresh'] as const)(
  'obsolete %s ancestry success and failure cannot replace the current committed view',
  async (change) => {
    const api = adapter();
    const obsolete = deferred<TicketListItem[]>();
    const obsoleteFailure = deferred<TicketListItem[]>();
    vi.mocked(api.ticketAncestors)
      .mockImplementationOnce(() => obsolete.promise)
      .mockImplementationOnce(() => obsoleteFailure.promise)
      .mockResolvedValue([root, parent]);
    const query: TicketListQuery = { search: 'Child' };
    const { result, rerender } = renderHook(
      ({ prefix, query, version }) => useTicketView(api, prefix, 'active', query, version, undefined, openStages),
      { initialProps: { prefix: 'AT', query, version: 0 } },
    );
    await waitFor(() => expect(api.ticketAncestors).toHaveBeenCalledTimes(1));
    const secondQuery: TicketListQuery = { search: 'New child' };
    rerender({ prefix: 'AT', query: secondQuery, version: 0 });
    await waitFor(() => expect(api.ticketAncestors).toHaveBeenCalledTimes(2));
    const prefix = change === 'project' ? 'BT' : 'AT';
    const newRoot = { ...root, project_prefix: prefix, ref: `${prefix}-10`, title: 'Current root' };
    const newChild = {
      ...child,
      project_prefix: prefix,
      ref: `${prefix}-11`,
      parent_ref: newRoot.ref,
      parent_title: newRoot.title,
    };
    vi.mocked(api.listTickets).mockResolvedValue(page([newChild]));
    vi.mocked(api.ticketAncestors).mockResolvedValue([newRoot]);
    rerender({
      prefix,
      query: change === 'query' ? { search: 'Current' } : secondQuery,
      version: change === 'refresh' ? 1 : 0,
    });
    await waitFor(() => expect(result.current.tickets).toEqual([newChild]));
    await act(async () => {
      obsolete.resolve([root, parent]);
      obsoleteFailure.reject(new Error('Obsolete failure'));
    });
    expect(result.current.tickets).toEqual([newChild]);
    expect(result.current.contextTickets).toEqual([newRoot]);
    expect(result.current.contextRefreshError).toBeUndefined();
    expect(result.current.ancestryLoading).toBe(false);
  },
);

test('later-page ancestry cannot publish after a refresh, and refreshed pages reconcile committed reparenting', async () => {
  const api = adapter();
  const laterRoot = { ...root, ref: 'AT-8', title: 'Later root' };
  const later = { ...child, ref: 'AT-9', parent_ref: laterRoot.ref, parent_title: laterRoot.title };
  vi.mocked(api.listTickets).mockImplementation(async (_prefix, cursor) =>
    cursor ? page([later]) : page([child], 'later'),
  );
  const query: TicketListQuery = { search: 'Child' };
  const { result, rerender } = renderHook(
    ({ version }) => useTicketView(api, 'AT', 'active', query, version, undefined, openStages),
    {
      initialProps: { version: 0 },
    },
  );
  await waitFor(() => expect(result.current.tickets).toEqual([child]));
  const pending = deferred<TicketListItem[]>();
  vi.mocked(api.ticketAncestors)
    .mockImplementationOnce(() => pending.promise)
    .mockResolvedValue([root, parent, laterRoot]);
  act(() => {
    void result.current.more('to-do');
  });
  await waitFor(() => expect(api.ticketAncestors).toHaveBeenCalledTimes(2));
  const reparented = { ...child, parent_ref: root.ref, parent_title: root.title, revision: '2' };
  vi.mocked(api.listTickets).mockResolvedValue(page([reparented]));
  vi.mocked(api.ticketAncestors).mockResolvedValue([root]);
  rerender({ version: 1 });
  await waitFor(() => expect(result.current.tickets).toEqual([reparented]));
  await act(async () => pending.resolve([root, parent, laterRoot]));
  expect(result.current.tickets).toEqual([reparented]);
  expect(result.current.contextTickets).toEqual([root]);
  expect(result.current.pages['to-do']).toBeNull();
});

test('query changes reuse validated project paths but external refresh and confirmed mutations invalidate them', async () => {
  const api = adapter();
  const query: TicketListQuery = { search: 'Child' };
  const { result, rerender } = renderHook(
    ({ query, version }) => useTicketView(api, 'AT', 'active', query, version, undefined, openStages),
    {
      initialProps: { query, version: 0 },
    },
  );
  await waitFor(() => expect(result.current.tickets).toEqual([child]));
  const sibling = { ...child, ref: 'AT-4', title: 'Sibling' };
  vi.mocked(api.listTickets).mockResolvedValue(page([sibling]));
  rerender({ query: { search: 'Sibling' }, version: 0 });
  await waitFor(() => expect(result.current.tickets).toEqual([sibling]));
  expect(api.ticketAncestors).toHaveBeenCalledTimes(1);
  const renamed = { ...root, title: 'Renamed root', revision: '2' };
  vi.mocked(api.ticketAncestors).mockResolvedValue([renamed, { ...parent, parent_title: renamed.title }]);
  rerender({ query: { search: 'Sibling' }, version: 1 });
  await waitFor(() =>
    expect(result.current.contextTickets.find((item) => item.ref === root.ref)?.title).toBe('Renamed root'),
  );
  expect(api.ticketAncestors).toHaveBeenCalledTimes(2);
  const newRoot = { ...root, ref: 'AT-8', title: 'New root' };
  const moved = {
    ...sibling,
    parent_ref: newRoot.ref,
    parent_title: newRoot.title,
    revision: '2',
    description: null,
    blocker_refs: [],
    dependent_refs: [],
    unmet_blocker_refs: [],
    ancestor_refs: [newRoot.ref],
  };
  vi.mocked(api.listTickets).mockResolvedValue(page([moved]));
  const pending = deferred<TicketListItem[]>();
  vi.mocked(api.ticketAncestors).mockImplementationOnce(() => pending.promise);
  act(() => result.current.committed(moved));
  await waitFor(() => expect(api.ticketAncestors).toHaveBeenCalledTimes(3));
  expect(result.current.tickets).toEqual([sibling]);
  await act(async () => pending.resolve([newRoot]));
  expect(result.current.tickets).toEqual([moved]);
  expect(result.current.contextTickets).toEqual([newRoot]);
});

test.each([
  ['missing root', [parent]],
  ['trashed root', [{ ...root, trashed_at: '2026-01-02T00:00:00Z' }, parent]],
  ['wrong project', [{ ...root, project_prefix: 'BT' }, parent]],
  ['cycle', [{ ...root, parent_ref: parent.ref, parent_title: parent.title }, parent]],
] as const)('incomplete ancestry (%s) is retryable without publishing a false root', async (_name, context) => {
  const api = adapter();
  vi.mocked(api.ticketAncestors)
    .mockResolvedValueOnce([...context])
    .mockResolvedValue([root, parent]);
  const query: TicketListQuery = { search: 'Child' };
  const { result } = renderHook(() => useTicketView(api, 'AT', 'active', query, 0, undefined, openStages));
  await waitFor(() => expect(result.current.contextRefreshError).toContain('incomplete'));
  expect(result.current.tickets).toEqual([]);
  expect(result.current.contextTickets).toEqual([]);
  act(() => result.current.refresh());
  await waitFor(() => expect(result.current.tickets).toEqual([child]));
  expect(result.current.contextRefreshError).toBeUndefined();
});

test('failed replacement ancestry retains the valid family but cannot paginate with the previous query cursor', async () => {
  const api = adapter();
  const query: TicketListQuery = { search: 'Child' };
  vi.mocked(api.listTickets).mockResolvedValue(page([child], 'old-cursor'));
  const { result, rerender } = renderHook(
    ({ query }) => useTicketView(api, 'AT', 'active', query, 0, undefined, openStages),
    {
      initialProps: { query },
    },
  );
  await waitFor(() => expect(result.current.pages['to-do']).toBe('old-cursor'));
  const replacementRoot = { ...root, ref: 'AT-8', title: 'Replacement root' };
  const replacement = { ...child, ref: 'AT-9', parent_ref: replacementRoot.ref, parent_title: replacementRoot.title };
  const replacementQuery: TicketListQuery = { search: 'Replacement' };
  vi.mocked(api.listTickets).mockResolvedValue(page([replacement], 'replacement-cursor'));
  vi.mocked(api.ticketAncestors)
    .mockRejectedValueOnce(new Error('Replacement ancestry unavailable'))
    .mockResolvedValue([replacementRoot]);
  rerender({ query: replacementQuery });
  await waitFor(() => expect(result.current.contextRefreshError).toBe('Replacement ancestry unavailable'));
  await waitFor(() => expect(result.current.loadingMore).toBe(false));
  expect(result.current.tickets).toEqual([child]);
  expect(result.current.contextTickets).toEqual(expect.arrayContaining([root, parent]));
  await act(async () => result.current.more('to-do'));
  expect(api.listTickets).not.toHaveBeenCalledWith('AT', 'old-cursor', { ...replacementQuery, stages: ['to-do'] });
  // A group's first page under the new query replaces that group's retained tickets.
  expect(result.current.tickets).toEqual([replacement]);
  expect(result.current.pages['to-do']).toBe('replacement-cursor');
  act(() => result.current.refresh());
  await waitFor(() => expect(result.current.contextTickets).toEqual([replacementRoot]));
  expect(result.current.tickets).toEqual([replacement]);
  expect(result.current.pages['to-do']).toBe('replacement-cursor');
  expect(result.current.contextRefreshError).toBeUndefined();
});

test('Load more cannot consume the previous query cursor while a replacement list is still resolving', async () => {
  const api = adapter();
  const query: TicketListQuery = { search: 'Child' };
  vi.mocked(api.listTickets).mockResolvedValue(page([child], 'old-cursor'));
  const { result, rerender } = renderHook(
    ({ query }) => useTicketView(api, 'AT', 'active', query, 0, undefined, openStages),
    {
      initialProps: { query },
    },
  );
  await waitFor(() => expect(result.current.pages['to-do']).toBe('old-cursor'));
  const pending = deferred<TicketPage>();
  vi.mocked(api.listTickets)
    .mockImplementationOnce(() => pending.promise)
    .mockResolvedValue(page([rootToDo]));
  rerender({ query: { search: 'Root' } });
  await act(async () => result.current.more('to-do'));
  expect(api.listTickets).toHaveBeenCalledTimes(2);
  expect(result.current.tickets).toEqual([child]);
  await act(async () => pending.resolve(page([rootToDo])));
  expect(result.current.tickets).toEqual([rootToDo]);
  expect(result.current.contextTickets).toEqual([]);
});

test('repeated failed ancestry for the same later page does not deepen the group past that page', async () => {
  const api = adapter();
  const otherRoot = { ...root, ref: 'AT-8', title: 'Other root' };
  const later = {
    ...child,
    ref: 'AT-4',
    title: 'Later child',
    parent_ref: otherRoot.ref,
    parent_title: otherRoot.title,
  };
  const extra = { ...child, ref: 'AT-5', title: 'Extra child' };
  const pages: Record<string, TicketPage> = {
    '': page([child], 'later'),
    later: page([later], 'extra'),
    extra: page([extra]),
  };
  vi.mocked(api.listTickets).mockImplementation(async (_prefix, cursor) => pages[cursor ?? '']);
  const { result } = renderHook(() => useTicketView(api, 'AT', 'active', undefined, 0, undefined, openStages));
  await waitFor(() => expect(result.current.tickets).toEqual([child]));
  vi.mocked(api.ticketAncestors).mockRejectedValue(new Error('Ancestors unavailable'));
  for (let attempt = 0; attempt < 3; attempt++) await act(async () => result.current.more('to-do'));
  vi.mocked(api.ticketAncestors).mockResolvedValue([root, parent, otherRoot]);
  act(() => result.current.refresh());
  await waitFor(() => expect(result.current.contextRefreshError).toBeUndefined());
  expect(result.current.tickets).toEqual([child, later]);
  expect(result.current.pages['to-do']).toBe('extra');
});
