import { deferred } from './test/deferred';
import { act, renderHook } from '@testing-library/react';
import { vi } from 'vitest';
import { type ForgeApi, UncertainOutcome } from './api';
import type { RestoreResult } from './generated/contracts';
import { useTicketRestoration } from './useTicketRestoration';

const project = { archived: false };
const ticket = { ref: 'AT-1', revision: '1' };
const child = { ref: 'AT-2', revision: '2' };
const confirmed: RestoreResult = {
  tickets: [],
  selected_refs: ['AT-1'],
  affected_refs: ['AT-1'],
  changed: true,
  replayed: false,
};
function restoration() {
  const api = { restoreTickets: vi.fn().mockResolvedValue(confirmed) } as unknown as ForgeApi;
  const onRestored = vi.fn();
  return { api, onRestored, ...renderHook(() => useTicketRestoration({ project, api, onRestored })) };
}

test('a submission captures explicit revisions despite changed or omitted rows; reselection captures a new revision', async () => {
  const { result, api } = restoration();
  const row = { ...ticket };
  act(() => result.current.select(row, true));
  row.revision = 'new revision';
  act(() => result.current.select(child, true));
  // Incoming rows are deliberately not an input: omitted rows cannot prune the selection.
  await act(async () => result.current.submit());
  expect(api.restoreTickets).toHaveBeenCalledWith({
    request_key: expect.any(String),
    tickets: [
      { ref: 'AT-1', expected_revision: '1' },
      { ref: 'AT-2', expected_revision: '2' },
    ],
  });
  act(() => {
    result.current.select(child, false);
    result.current.select({ ...child, revision: '3' }, true);
  });
  await act(async () => result.current.submit());
  expect(vi.mocked(api.restoreTickets).mock.calls[1][0].tickets).toEqual([{ ref: 'AT-2', expected_revision: '3' }]);
});

test('pending and repeated uncertainty lock selection and retry the identical submitted request until replay confirms it', async () => {
  const { result, api, onRestored } = restoration();
  const write = deferred<RestoreResult>();
  vi.mocked(api.restoreTickets)
    .mockImplementationOnce(() => write.promise)
    .mockRejectedValueOnce(new UncertainOutcome())
    .mockResolvedValueOnce({ ...confirmed, replayed: true });
  act(() => result.current.select(ticket, true));
  let pending!: Promise<void>;
  act(() => {
    pending = result.current.submit();
  });
  expect(result.current.pending).toBe(true);
  expect(result.current.canSubmit).toBe(false);
  expect(result.current.canSelect).toBe(false);
  expect(result.current.uncertain).toBe(false);
  const request = vi.mocked(api.restoreTickets).mock.calls[0][0];
  act(() => {
    result.current.select(ticket, false);
    result.current.select(child, true);
    void result.current.submit();
  });
  expect(result.current.selectedCount).toBe(1);
  expect(api.restoreTickets).toHaveBeenCalledTimes(1);
  await act(async () => {
    write.reject(new UncertainOutcome());
    await pending;
  });
  expect(result.current.uncertain).toBe(true);
  expect(result.current.error).toBe('Forge could not confirm whether the change committed. Retry the same request.');
  expect(result.current.canSubmit).toBe(true);
  expect(result.current.canSelect).toBe(false);
  act(() => result.current.select({ ...ticket, revision: 'new revision' }, true));
  let retry!: Promise<void>;
  act(() => {
    retry = result.current.submit();
  });
  expect(result.current.uncertain).toBe(false);
  expect(result.current.error).toBeUndefined();
  expect(result.current.canSelect).toBe(false);
  await act(async () => retry);
  expect(result.current.uncertain).toBe(true);
  expect(vi.mocked(api.restoreTickets).mock.calls[1][0]).toBe(request);
  await act(async () => result.current.submit());
  expect(vi.mocked(api.restoreTickets).mock.calls[2][0]).toBe(request);
  expect(onRestored).toHaveBeenCalledWith({ ...confirmed, replayed: true });
  expect(result.current.result).toEqual({ ...confirmed, replayed: true });
  expect(result.current.selectedCount).toBe(0);
  expect(result.current.uncertain).toBe(false);
  expect(result.current.pending).toBe(false);
  expect(result.current.canSelect).toBe(true);
});

test('definite failure retains explicit selection, reports only usable ancestors, and permits a fresh request', async () => {
  const { result, api, onRestored } = restoration();
  vi.mocked(api.restoreTickets).mockRejectedValueOnce({
    message: 'Include the ancestors.',
    details: {
      missing_ancestors: [{ ref: 'AT-9', title: 'Parent' }, null, { ref: 9, title: 'Invalid' }, { ref: 'AT-8' }],
    },
  });
  act(() => result.current.select(child, true));
  await act(async () => result.current.submit());
  const first = vi.mocked(api.restoreTickets).mock.calls[0][0];
  expect(result.current.error).toBe('Include the ancestors.');
  expect(result.current.missing).toEqual([{ ref: 'AT-9', title: 'Parent' }]);
  expect(result.current.checked.has('AT-2')).toBe(true);
  expect(result.current.checked.has('AT-9')).toBe(false);
  expect(result.current.selectedCount).toBe(1);
  expect(result.current.canSelect).toBe(true);
  expect(result.current.uncertain).toBe(false);
  expect(onRestored).not.toHaveBeenCalled();
  const write = deferred<RestoreResult>();
  vi.mocked(api.restoreTickets).mockImplementationOnce(() => write.promise);
  let pending!: Promise<void>;
  act(() => {
    pending = result.current.submit();
  });
  expect(result.current.error).toBeUndefined();
  expect(result.current.missing).toEqual([]);
  const next = vi.mocked(api.restoreTickets).mock.calls[1][0];
  expect(next.request_key).not.toBe(first.request_key);
  expect(next.tickets).toEqual([{ ref: 'AT-2', expected_revision: '2' }]);
  await act(async () => {
    write.resolve(confirmed);
    await pending;
  });
});

test.each([
  null,
  {},
  { details: null },
  { details: { missing_ancestors: 'invalid' } },
  { details: { missing_ancestors: [null, 1, {}, { ref: 'AT-1', title: 1 }] } },
])('malformed or absent ancestor details preserve fallback feedback (%j)', async (failure) => {
  const { result, api } = restoration();
  vi.mocked(api.restoreTickets).mockRejectedValueOnce(failure);
  act(() => result.current.select(ticket, true));
  await act(async () => result.current.submit());
  expect(result.current.error).toBe('The selected tickets could not be restored.');
  expect(result.current.missing).toEqual([]);
  expect(result.current.selectedCount).toBe(1);
  act(() => result.current.select(ticket, false));
  expect(result.current.error).toBeUndefined();
  expect(result.current.missing).toEqual([]);
});

test.each([
  { changed: true, replayed: false, affected_refs: ['AT-1'] },
  { changed: false, replayed: false, affected_refs: [] },
  { changed: false, replayed: true, affected_refs: ['AT-1'] },
])('confirmation uses returned affected references, including no-op and replay (%j)', async (outcome) => {
  const { result, api, onRestored } = restoration();
  const response = { ...confirmed, selected_refs: ['AT-1', 'AT-2'], ...outcome };
  vi.mocked(api.restoreTickets).mockResolvedValueOnce(response);
  act(() => {
    result.current.select(ticket, true);
    result.current.select(child, true);
  });
  await act(async () => result.current.submit());
  expect(onRestored).toHaveBeenCalledWith(response);
  expect(result.current.result).toEqual(response);
  expect(result.current.checked.has('AT-1')).toBe(outcome.affected_refs.length === 0);
  expect(result.current.checked.has('AT-2')).toBe(true);
  expect(result.current.canSelect).toBe(true);
  const first = vi.mocked(api.restoreTickets).mock.calls[0][0];
  await act(async () => result.current.submit());
  expect(vi.mocked(api.restoreTickets).mock.calls[1][0].request_key).not.toBe(first.request_key);
});

test('prior results survive submission and failure, while selection intent clears all feedback', async () => {
  const { result, api } = restoration();
  const noChange = { ...confirmed, changed: false, affected_refs: [] };
  const write = deferred<RestoreResult>();
  vi.mocked(api.restoreTickets)
    .mockResolvedValueOnce(noChange)
    .mockImplementationOnce(() => write.promise);
  act(() => result.current.select(ticket, true));
  await act(async () => result.current.submit());
  let pending!: Promise<void>;
  act(() => {
    pending = result.current.submit();
  });
  expect(result.current.result).toEqual(noChange);
  await act(async () => {
    write.reject({ message: 'Try again', details: { missing_ancestors: [{ ref: 'AT-9', title: 'Parent' }] } });
    await pending;
  });
  expect(result.current.result).toEqual(noChange);
  expect(result.current.error).toBe('Try again');
  act(() => result.current.select(ticket, false));
  expect(result.current.result).toBeUndefined();
  expect(result.current.error).toBeUndefined();
  expect(result.current.missing).toEqual([]);
});

test('archival gates both selection and execution without discarding a retained uncertain request', async () => {
  const api = {
    restoreTickets: vi.fn().mockRejectedValueOnce(new UncertainOutcome()).mockResolvedValue(confirmed),
  } as unknown as ForgeApi;
  const { result, rerender } = renderHook(
    ({ archived }) => useTicketRestoration({ project: { archived }, api, onRestored: vi.fn() }),
    { initialProps: { archived: true } },
  );
  expect(result.current.canSelect).toBe(false);
  expect(result.current.canSubmit).toBe(false);
  act(() => result.current.select(ticket, true));
  await act(async () => result.current.submit());
  expect(api.restoreTickets).not.toHaveBeenCalled();
  rerender({ archived: false });
  act(() => result.current.select(ticket, true));
  await act(async () => result.current.submit());
  const request = vi.mocked(api.restoreTickets).mock.calls[0][0];
  rerender({ archived: true });
  expect(result.current.uncertain).toBe(true);
  expect(result.current.canSubmit).toBe(false);
  act(() => result.current.select(ticket, false));
  await act(async () => result.current.submit());
  expect(api.restoreTickets).toHaveBeenCalledTimes(1);
  rerender({ archived: false });
  await act(async () => result.current.submit());
  expect(vi.mocked(api.restoreTickets).mock.calls[1][0]).toBe(request);
});

test('late completion belongs to its retained Project and uses its current reconciliation callback', async () => {
  const api = { restoreTickets: vi.fn() } as unknown as ForgeApi;
  const write = deferred<RestoreResult>();
  vi.mocked(api.restoreTickets).mockImplementationOnce(() => write.promise);
  const oldCallback = vi.fn();
  const currentCallback = vi.fn();
  const otherCallback = vi.fn();
  const { result, rerender } = renderHook(
    ({ onRestored }) => ({
      atlas: useTicketRestoration({ project, api, onRestored }),
      boreal: useTicketRestoration({ project, api, onRestored: otherCallback }),
    }),
    { initialProps: { onRestored: oldCallback } },
  );
  act(() => result.current.atlas.select(ticket, true));
  let pending!: Promise<void>;
  act(() => {
    pending = result.current.atlas.submit();
  });
  act(() => result.current.boreal.select({ ref: 'BO-1', revision: 'b1' }, true));
  rerender({ onRestored: currentCallback });
  expect(api.restoreTickets).toHaveBeenCalledTimes(1);
  await act(async () => {
    write.resolve(confirmed);
    await pending;
  });
  expect(currentCallback).toHaveBeenCalledWith(confirmed);
  expect(oldCallback).not.toHaveBeenCalled();
  expect(otherCallback).not.toHaveBeenCalled();
  expect(result.current.boreal.checked.has('BO-1')).toBe(true);
  expect(result.current.boreal.result).toBeUndefined();
  expect(result.current.boreal.canSubmit).toBe(true);
  expect(result.current.atlas.selectedCount).toBe(0);
});

test('empty restoration intent cannot write', async () => {
  const { result, api } = restoration();
  await act(async () => result.current.submit());
  expect(api.restoreTickets).not.toHaveBeenCalled();
});

test('explicit selection controls availability without writing or acquiring uncertainty protection', () => {
  const { result, api } = restoration();
  expect(result.current.selectedCount).toBe(0);
  expect(result.current.canSubmit).toBe(false);
  expect(result.current.canSelect).toBe(true);
  act(() => result.current.select(ticket, true));
  expect(result.current.checked.has('AT-1')).toBe(true);
  expect(result.current.selectedCount).toBe(1);
  expect(result.current.canSubmit).toBe(true);
  expect(result.current.uncertain).toBe(false);
  act(() => result.current.select(ticket, false));
  expect(result.current.checked.has('AT-1')).toBe(false);
  expect(result.current.canSubmit).toBe(false);
  expect(api.restoreTickets).not.toHaveBeenCalled();
});
