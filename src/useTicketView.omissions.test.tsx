import { deferred } from './test/deferred';
import { act, renderHook, waitFor } from '@testing-library/react';
import { vi } from 'vitest';
import { useTicketView } from './useTicketView';
import type { ForgeApi, TicketListQuery } from './api';
import type { Stage, TicketDetails, TicketListItem, TicketPage } from './generated/contracts';
import { stageTotals } from './stageTotals';

const ticket: TicketListItem = {
  ref: 'AT-1',
  project_prefix: 'AT',
  title: 'Parent',
  stage: 'to-do',
  parent_ref: null,
  parent_title: null,
  direct_subticket_count: 1,
  labels: [],
  ready: true,
  blocked: false,
  revision: '1',
  created_at: '2026-01-01T00:00:00Z',
  updated_at: '2026-01-01T00:00:00Z',
  trashed_at: null,
};
const child: TicketListItem = {
  ...ticket,
  ref: 'AT-2',
  title: 'Child',
  parent_ref: ticket.ref,
  parent_title: ticket.title,
  direct_subticket_count: 0,
};
const detail: TicketDetails = {
  ...ticket,
  description: null,
  blocker_refs: [],
  dependent_refs: [],
  unmet_blocker_refs: [],
  ancestor_refs: [],
};
const openStages: Stage[] = ['to-do', 'in-progress'];
const page = (tickets: TicketListItem[], next_cursor: string | null = null): TicketPage => ({ tickets, next_cursor });
function adapter(): ForgeApi {
  return {
    ticketAncestors: vi.fn().mockResolvedValue([]),
    listTickets: vi.fn().mockResolvedValue(page([ticket])),
    listTrashedTickets: vi.fn().mockResolvedValue(page([])),
    getTicket: vi.fn().mockResolvedValue(detail),
    listLabels: vi.fn().mockResolvedValue([]),
    ticketBlockerCounts: vi.fn().mockResolvedValue({}),
    ticketSummary: vi.fn().mockResolvedValue({ ticket_count: 2, ready_count: 2 }),
    countTicketsByStage: vi.fn().mockResolvedValue(stageTotals([])),
  } as unknown as ForgeApi;
}

// This is the context supplied by TicketWorkspace to the details view.
const displayedContext = (value: ReturnType<typeof useTicketView>) => value.relationshipTickets;

test('loaded second-page subtickets remain available to the open ticket context', async () => {
  const api = adapter();
  vi.mocked(api.listTickets).mockImplementation(async (_prefix, cursor) =>
    cursor ? page([child]) : page([ticket], 'second'),
  );
  const { result } = renderHook(() => useTicketView(api, 'AT', 'active', undefined, 0, undefined, openStages));
  await waitFor(() => expect(result.current.tickets).toHaveLength(1));
  await act(async () => result.current.more('to-do'));
  act(() => result.current.open(ticket.ref));
  await waitFor(() => expect(result.current.openRef).toBe(ticket.ref));
  expect(displayedContext(result.current).map((item) => item.ref)).toContain(child.ref);
});

test('reopening a filtered blocker refreshes readiness of out-of-filter dependents', async () => {
  const api = adapter();
  const query: TicketListQuery = { search: 'Parent' };
  let blocker: TicketListItem = { ...ticket, stage: 'done', ready: false };
  let dependent: TicketListItem = { ...child, ready: true, blocked: false };
  vi.mocked(api.listTickets).mockImplementation(async (_prefix, _cursor, q) =>
    page(q ? [blocker] : [blocker, dependent]),
  );
  vi.mocked(api.getTicket).mockImplementation(async () => ({ ...detail, ...blocker, dependent_refs: [dependent.ref] }));
  const { result } = renderHook(() => useTicketView(api, 'AT', 'active', query, 0));
  await waitFor(() => expect(result.current.tickets).toHaveLength(1));
  act(() => result.current.open(ticket.ref));
  await waitFor(() => expect(result.current.relationshipTickets).toHaveLength(2));
  blocker = { ...blocker, stage: 'in-progress', revision: '2' };
  dependent = { ...dependent, ready: false, blocked: true };
  act(() => result.current.committed({ ...detail, ...blocker }));
  await waitFor(() =>
    expect(displayedContext(result.current).find((item) => item.ref === child.ref)?.blocked).toBe(true),
  );
});

test('failed post-commit relationship refresh retains known context and retry updates derived readiness', async () => {
  const api = adapter();
  const query: TicketListQuery = { search: 'Parent' };
  let dependent = { ...child, ready: true, blocked: false };
  let failContext = false;
  vi.mocked(api.listTickets).mockImplementation(async (_prefix, _cursor, filter) => {
    if (!filter && failContext) throw { code: 'read_failed', message: 'Context unavailable' };
    return page(filter ? [ticket] : [ticket, dependent]);
  });
  const { result } = renderHook(() => useTicketView(api, 'AT', 'active', query, 0, undefined, openStages));
  await waitFor(() => expect(result.current.tickets).toHaveLength(1));
  act(() => result.current.open(ticket.ref));
  await waitFor(() => expect(result.current.relationshipTickets).toHaveLength(2));
  failContext = true;
  act(() => result.current.committed({ ...detail, stage: 'in-progress', revision: '2' }));
  await waitFor(() => expect(result.current.relationshipRefreshError).toContain('Context unavailable'));
  expect(result.current.relationshipTickets.find((item) => item.ref === child.ref)?.ready).toBe(true);
  expect(result.current.openRef).toBe(ticket.ref);
  failContext = false;
  dependent = { ...dependent, ready: false, blocked: true };
  act(() => result.current.refresh());
  await waitFor(() =>
    expect(result.current.relationshipTickets.find((item) => item.ref === child.ref)?.blocked).toBe(true),
  );
  expect(result.current.relationshipRefreshError).toBeUndefined();
});

test('completion of a save in a hidden ticket does not cancel opening another ticket', async () => {
  const api = adapter();
  const otherDetails = { ...detail, ref: child.ref, title: child.title };
  const { result } = renderHook(() => useTicketView(api, 'AT', 'active', undefined, 0, undefined, openStages));
  await waitFor(() => expect(result.current.tickets).toHaveLength(1));
  act(() => result.current.open(ticket.ref));
  await waitFor(() => expect(result.current.openRef).toBe(ticket.ref));
  act(() => result.current.close());
  const pendingB = deferred<TicketDetails>();
  vi.mocked(api.getTicket).mockImplementationOnce(() => pendingB.promise);
  act(() => result.current.open(child.ref));
  vi.mocked(api.listTickets).mockResolvedValue(page([{ ...ticket, title: 'A save confirmed', revision: '2' }]));
  act(() => result.current.committed({ ...detail, title: 'A save confirmed', revision: '2' }));
  await act(async () => pendingB.resolve(otherDetails));
  expect(result.current.openRef).toBe(child.ref);
  expect(result.current.reading).toBe(false);
  expect(result.current.tickets[0].title).toBe('A save confirmed');
});

test('relationship-context read failure retains detail and exposes incomplete context', async () => {
  const api = adapter();
  const query: TicketListQuery = { search: 'Parent' };
  vi.mocked(api.listTickets).mockImplementation(async (_prefix, _cursor, q) => {
    if (!q) throw { code: 'storage_open', message: 'Relationship context unavailable' };
    return page([ticket]);
  });
  const { result } = renderHook(() => useTicketView(api, 'AT', 'active', query, 0, undefined, openStages));
  await waitFor(() => expect(result.current.tickets).toHaveLength(1));
  act(() => result.current.open(ticket.ref));
  await waitFor(() => expect(result.current.openRef).toBe(ticket.ref));
  await waitFor(() => expect(result.current.relationshipRefreshError).toBeDefined());
  expect(result.current.detailsByRef[ticket.ref]).toEqual(detail);
});
