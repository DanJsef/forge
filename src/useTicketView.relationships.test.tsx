import { deferred } from './test/deferred';
import { act, renderHook, waitFor } from '@testing-library/react';
import { test, vi } from 'vitest';
import { UncertainOutcome, type ForgeApi, type TicketListQuery } from './api';
import type { DependencyMutation, TicketDetails, TicketListItem } from './generated/contracts';
import { useTicketView } from './useTicketView';
import { stageTotals } from './stageTotals';

const blocker: TicketListItem = {
  ref: 'AT-1',
  project_prefix: 'AT',
  title: 'Blocker',
  stage: 'backlog',
  parent_ref: null,
  parent_title: null,
  direct_subticket_count: 0,
  labels: [],
  ready: false,
  blocked: false,
  revision: 'blocker-1',
  created_at: '2026-01-01T00:00:00Z',
  updated_at: '2026-01-01T00:00:00Z',
  trashed_at: null,
};
const dependent: TicketListItem = {
  ...blocker,
  ref: 'AT-2',
  title: 'Dependent',
  stage: 'to-do',
  ready: true,
  revision: 'dependent-1',
};
const details = (ticket: TicketListItem): TicketDetails => ({
  ...ticket,
  description: null,
  blocker_refs: [],
  dependent_refs: [],
  unmet_blocker_refs: [],
  ancestor_refs: [],
});
const confirmed: DependencyMutation = {
  blocker: { ...blocker, revision: 'blocker-2' },
  dependent: { ...dependent, revision: 'dependent-2', blocked: true, ready: false },
  changed: true,
  replayed: false,
};
const confirmedDetail: TicketDetails = {
  ...details(confirmed.dependent),
  blocker_refs: ['AT-1'],
  unmet_blocker_refs: ['AT-1'],
};
function adapter(): ForgeApi {
  return {
    ticketAncestors: vi.fn().mockResolvedValue([]),
    listTickets: vi.fn().mockResolvedValue({ tickets: [blocker, dependent], next_cursor: null }),
    listTrashedTickets: vi.fn().mockResolvedValue({ tickets: [], next_cursor: null }),
    getTicket: vi.fn().mockImplementation(async (ref) => details(ref === blocker.ref ? blocker : dependent)),
    listLabels: vi.fn().mockResolvedValue([]),
    ticketBlockerCounts: vi.fn().mockResolvedValue({}),
    ticketSummary: vi.fn().mockResolvedValue({ ticket_count: 2, ready_count: 1 }),
    countTicketsByStage: vi.fn().mockResolvedValue(stageTotals([])),
    addDependency: vi.fn().mockResolvedValue(confirmed),
    removeDependency: vi.fn().mockResolvedValue(confirmed),
    updateTicket: vi.fn(),
  } as unknown as ForgeApi;
}

test('confirmed endpoints survive a failed detail read and retry performs only the remaining read', async () => {
  const api = adapter();
  const { result } = renderHook(() => useTicketView(api, 'AT', 'active', undefined, 0));
  await waitFor(() => expect(result.current.tickets).toHaveLength(2));
  act(() => result.current.open(dependent.ref));
  await waitFor(() => expect(result.current.openRef).toBe(dependent.ref));
  vi.mocked(api.listTickets).mockRejectedValue({ message: 'list unavailable' });
  vi.mocked(api.getTicket).mockRejectedValue({ message: 'detail unavailable' });
  await act(async () => result.current.changeDependency(dependent.ref, 'add', blocker, dependent));
  expect(result.current.tickets).toEqual([confirmed.blocker, confirmed.dependent]);
  expect(result.current.dependencyChanges[dependent.ref]).toMatchObject({
    phase: 'refresh-needed',
    note: expect.stringContaining('detail unavailable'),
  });
  expect(result.current.pendingDependencyRefs).toEqual(new Set(['AT-1', 'AT-2']));
  vi.mocked(api.getTicket).mockResolvedValue(confirmedDetail);
  await act(async () => result.current.retryDependency(dependent.ref));
  expect(api.addDependency).toHaveBeenCalledTimes(1);
  expect(result.current.detailsByRef[dependent.ref]).toEqual(confirmedDetail);
  expect(result.current.dependencyChanges[dependent.ref]).toMatchObject({
    phase: 'complete',
    note: 'Dependency updated.',
    details: confirmedDetail,
  });
  expect(result.current.pendingDependencyRefs.size).toBe(0);
});

test('uncertain retry retains both revisions, endpoints, action and request key despite refreshed data and caller edits', async () => {
  const api = adapter();
  const write = deferred<DependencyMutation>();
  vi.mocked(api.removeDependency)
    .mockImplementationOnce(() => write.promise)
    .mockResolvedValue({ ...confirmed, changed: false, replayed: true });
  const { result, rerender } = renderHook(({ query, version }) => useTicketView(api, 'AT', 'active', query, version), {
    initialProps: { query: undefined as TicketListQuery | undefined, version: 0 },
  });
  await waitFor(() => expect(result.current.tickets).toHaveLength(2));
  act(() => result.current.open(dependent.ref));
  await waitFor(() => expect(result.current.openRef).toBe(dependent.ref));
  const selectedBlocker = { ...blocker };
  act(() => {
    void result.current.changeDependency(dependent.ref, 'remove', selectedBlocker, dependent);
  });
  expect(result.current.dependencyChanges[dependent.ref].phase).toBe('writing');
  selectedBlocker.revision = 'caller-edited';
  selectedBlocker.ref = 'AT-99';
  vi.mocked(api.listTickets).mockResolvedValue({
    tickets: [confirmed.blocker, confirmed.dependent],
    next_cursor: null,
  });
  vi.mocked(api.getTicket).mockResolvedValue(confirmedDetail);
  rerender({ query: { sort: 'title' }, version: 1 });
  await waitFor(() => expect(result.current.tickets[0].revision).toBe('blocker-2'));
  await act(async () => write.reject(new UncertainOutcome()));
  expect(result.current.dependencyChanges[dependent.ref].phase).toBe('uncertain');
  const request = vi.mocked(api.removeDependency).mock.calls[0][0];
  expect(request).toEqual({
    request_key: expect.any(String),
    blocker_ref: 'AT-1',
    dependent_ref: 'AT-2',
    expected_blocker_revision: 'blocker-1',
    expected_dependent_revision: 'dependent-1',
  });
  await act(async () => result.current.retryDependency(dependent.ref));
  expect(vi.mocked(api.removeDependency).mock.calls[1][0]).toEqual(request);
  expect(api.addDependency).not.toHaveBeenCalled();
  expect(result.current.dependencyChanges[dependent.ref]).toMatchObject({
    phase: 'complete',
    note: 'Dependency was already in the requested state.',
  });
});

test('a superseded confirmed refresh cannot replace another ticket and returning recovers with a read only', async () => {
  const api = adapter();
  const { result } = renderHook(() => useTicketView(api, 'AT', 'active', undefined, 0));
  await waitFor(() => expect(result.current.tickets).toHaveLength(2));
  act(() => result.current.open(dependent.ref));
  await waitFor(() => expect(result.current.openRef).toBe(dependent.ref));
  const read = deferred<TicketDetails>();
  vi.mocked(api.getTicket)
    .mockImplementationOnce(() => read.promise)
    .mockResolvedValue(details(blocker));
  act(() => {
    void result.current.changeDependency(dependent.ref, 'add', blocker, dependent);
  });
  await waitFor(() => expect(result.current.dependencyChanges[dependent.ref].phase).toBe('refreshing'));
  act(() => {
    result.current.close();
    result.current.open(blocker.ref);
  });
  await waitFor(() => expect(result.current.openRef).toBe(blocker.ref));
  await act(async () => read.resolve(confirmedDetail));
  expect(result.current.openRef).toBe(blocker.ref);
  expect(result.current.detailsByRef[blocker.ref].blocker_refs).toEqual([]);
  expect(result.current.dependencyChanges[blocker.ref]).toBeUndefined();
  expect(result.current.dependencyChanges[dependent.ref]).toMatchObject({
    phase: 'refresh-needed',
    note: expect.stringContaining('superseded'),
  });
  vi.mocked(api.getTicket).mockResolvedValue(confirmedDetail);
  act(() => result.current.open(dependent.ref));
  await waitFor(() => expect(result.current.openRef).toBe(dependent.ref));
  expect(result.current.dependencyChanges[dependent.ref].phase).toBe('refresh-needed');
  await act(async () => result.current.retryDependency(dependent.ref));
  expect(result.current.dependencyChanges[dependent.ref].phase).toBe('complete');
  expect(api.addDependency).toHaveBeenCalledTimes(1);
});

test('a hidden ticket write publishes endpoints without cancelling another ticket opening or using an obsolete query', async () => {
  const api = adapter();
  const write = deferred<DependencyMutation>();
  vi.mocked(api.addDependency).mockImplementationOnce(() => write.promise);
  const { result, rerender } = renderHook(({ query }) => useTicketView(api, 'AT', 'active', query, 0), {
    initialProps: { query: undefined as TicketListQuery | undefined },
  });
  await waitFor(() => expect(result.current.tickets).toHaveLength(2));
  act(() => result.current.open(dependent.ref));
  await waitFor(() => expect(result.current.openRef).toBe(dependent.ref));
  act(() => {
    void result.current.changeDependency(dependent.ref, 'add', blocker, dependent);
    result.current.close();
  });
  const query: TicketListQuery = { search: 'Blocker' };
  vi.mocked(api.listTickets).mockResolvedValue({ tickets: [confirmed.blocker], next_cursor: null });
  rerender({ query });
  await waitFor(() => expect(result.current.tickets).toHaveLength(1));
  const opening = deferred<TicketDetails>();
  vi.mocked(api.getTicket).mockImplementationOnce(() => opening.promise);
  act(() => result.current.open(blocker.ref));
  const readsBeforeCompletion = vi.mocked(api.listTickets).mock.calls.length;
  await act(async () => write.resolve(confirmed));
  expect(result.current.dependencyChanges[dependent.ref].phase).toBe('refresh-needed');
  expect(vi.mocked(api.listTickets).mock.calls[readsBeforeCompletion][2]).toEqual({ ...query, stages: ['backlog'] });
  await act(async () => opening.resolve(details(confirmed.blocker)));
  expect(result.current.openRef).toBe(blocker.ref);
  expect(result.current.reading).toBe(false);
  expect(result.current.dependencyChanges[blocker.ref]).toBeUndefined();
  expect(api.getTicket).toHaveBeenCalledTimes(2);
});

test('independent initiating tickets retain independent requests and release only their own pending endpoints', async () => {
  const api = adapter();
  const third = { ...dependent, ref: 'AT-3' };
  const fourth = { ...blocker, ref: 'AT-4' };
  const firstWrite = deferred<DependencyMutation>();
  const secondWrite = deferred<DependencyMutation>();
  vi.mocked(api.addDependency)
    .mockImplementationOnce(() => firstWrite.promise)
    .mockImplementationOnce(() => secondWrite.promise);
  const { result } = renderHook(() => useTicketView(api, 'AT', 'active', undefined, 0));
  await waitFor(() => expect(result.current.tickets).toHaveLength(2));
  act(() => {
    void result.current.changeDependency(dependent.ref, 'add', blocker, dependent);
    void result.current.changeDependency(third.ref, 'add', fourth, third);
    void result.current.changeDependency(dependent.ref, 'remove', blocker, dependent);
    void result.current.retryDependency(dependent.ref);
  });
  expect(api.addDependency).toHaveBeenCalledTimes(2);
  expect(api.removeDependency).not.toHaveBeenCalled();
  expect(result.current.pendingDependencyRefs).toEqual(new Set(['AT-1', 'AT-2', 'AT-4', 'AT-3']));
  await act(async () => firstWrite.reject(new UncertainOutcome()));
  await act(async () => secondWrite.reject({ code: 'revision_conflict', message: 'Fourth endpoint changed' }));
  expect(result.current.dependencyChanges[dependent.ref].phase).toBe('uncertain');
  expect(result.current.dependencyChanges[third.ref]).toMatchObject({
    phase: 'failed',
    note: 'Fourth endpoint changed',
  });
  expect(result.current.pendingDependencyRefs).toEqual(new Set(['AT-1', 'AT-2']));
  expect(api.updateTicket).not.toHaveBeenCalled();
});

test.each([
  ['add', 'blocker', true, false],
  ['add', 'dependent', true, false],
  ['remove', 'blocker', true, false],
  ['remove', 'dependent', true, false],
  ['add', 'dependent', false, false],
  ['remove', 'blocker', false, false],
  ['add', 'blocker', true, true],
  ['remove', 'dependent', false, true],
] as const)(
  '%s from the %s reconciles committed endpoints and detail (changed=%s, replayed=%s)',
  async (action, direction, changed, replayed) => {
    const api = adapter();
    const mutation = {
      ...confirmed,
      dependent: action === 'add' ? confirmed.dependent : { ...dependent, revision: 'dependent-2' },
      changed,
      replayed,
    };
    const initiating = direction === 'blocker' ? blocker : dependent;
    const latest =
      action === 'remove'
        ? details(direction === 'blocker' ? mutation.blocker : mutation.dependent)
        : direction === 'blocker'
          ? { ...details(confirmed.blocker), dependent_refs: ['AT-2'] }
          : confirmedDetail;
    const { result } = renderHook(() => useTicketView(api, 'AT', 'active', undefined, 0));
    await waitFor(() => expect(result.current.tickets).toHaveLength(2));
    act(() => result.current.open(initiating.ref));
    await waitFor(() => expect(result.current.openRef).toBe(initiating.ref));
    vi.mocked(action === 'add' ? api.addDependency : api.removeDependency).mockResolvedValue(mutation);
    vi.mocked(api.listTickets).mockRejectedValue({ message: 'offline' });
    vi.mocked(api.getTicket).mockResolvedValue(latest);
    await act(async () => result.current.changeDependency(initiating.ref, action, blocker, dependent));
    expect(result.current.tickets).toEqual([mutation.blocker, mutation.dependent]);
    expect(result.current.detailsByRef[initiating.ref]).toEqual(latest);
    expect(result.current.dependencyChanges[initiating.ref]).toMatchObject({
      phase: 'complete',
      note: changed ? 'Dependency updated.' : 'Dependency was already in the requested state.',
    });
    expect(result.current.pendingDependencyRefs.size).toBe(0);
    expect(latest.parent_ref).toBeNull();
    expect(latest.stage).toBe(direction === 'blocker' ? 'backlog' : 'to-do');
  },
);
