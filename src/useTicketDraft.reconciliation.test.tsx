import { deferred } from './test/deferred';
import { act, renderHook } from '@testing-library/react';
import { vi } from 'vitest';
import type { ForgeApi } from './api';
import type { Label, TicketDetails, TicketMutation } from './generated/contracts';
import type { DependencyChange } from './useTicketView';
import { useTicketCapture, useTicketEditing } from './useTicketDraft';

const ticket: TicketDetails = {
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
  description: null,
  blocker_refs: [],
  dependent_refs: [],
  unmet_blocker_refs: [],
  ancestor_refs: [],
};
const current: TicketDetails = {
  ...ticket,
  title: 'External',
  stage: 'in-progress',
  description: 'External Markdown',
  parent_ref: 'AT-2',
  revision: '2',
};
const label: Label = {
  id: 'one',
  name: 'One',
  project_prefix: 'AT',
  revision: '1',
  created_at: ticket.created_at,
  updated_at: ticket.updated_at,
};
type Context = { ticket: TicketDetails; labels: Label[]; dependencyChange?: DependencyChange; readOnly?: boolean };
function editing() {
  const api = { updateTicket: vi.fn() } as unknown as ForgeApi;
  const onCommitted = vi.fn();
  const onPendingMutationRefsChanged = vi.fn();
  return {
    api,
    onCommitted,
    onPendingMutationRefsChanged,
    ...renderHook(
      (context: Context) => useTicketEditing({ ...context, api, onCommitted, onPendingMutationRefsChanged }),
      { initialProps: { ticket, labels: [] } as Context },
    ),
  };
}

test('retained drafts in different Projects and Tickets remain independent', async () => {
  const api = {
    createTicket: vi.fn().mockRejectedValue(new Error('Definite failure')),
    updateTicket: vi.fn(),
  } as unknown as ForgeApi;
  const secondTicket = { ...ticket, ref: 'AT-2' };
  const { result } = renderHook(() => ({
    atlasCapture: useTicketCapture({
      project: { prefix: 'AT', archived: false },
      api,
      onCreated: vi.fn(),
      onClose: vi.fn(),
    }),
    betaCapture: useTicketCapture({
      project: { prefix: 'BT', archived: false },
      api,
      onCreated: vi.fn(),
      onClose: vi.fn(),
    }),
    first: useTicketEditing({ ticket, api, labels: [], onCommitted: vi.fn() }),
    second: useTicketEditing({ ticket: secondTicket, api, labels: [], onCommitted: vi.fn() }),
  }));
  act(() => {
    result.current.atlasCapture.edit({ title: 'Atlas capture' });
    result.current.first.edit({ title: 'First draft' });
  });
  await act(async () => result.current.atlasCapture.submit());
  expect(result.current.atlasCapture.phase).toBe('failed');
  expect(result.current.betaCapture.fields.title).toBe('');
  expect(result.current.betaCapture.phase).toBe('idle');
  expect(result.current.first.fields.title).toBe('First draft');
  expect(result.current.second.fields.title).toBe('First');
  expect(result.current.second.dirty).toBe(false);
});

test('a clean draft adopts refreshed committed fields without a write', () => {
  const { result, rerender, api } = editing();
  rerender({ ticket: current, labels: [] });
  expect(result.current.fields).toEqual({
    title: 'External',
    stage: 'in-progress',
    description: 'External Markdown',
    parentRef: 'AT-2',
    labelIds: [],
  });
  expect(result.current.committed).toEqual(current);
  expect(result.current.dirty).toBe(false);
  expect(api.updateTicket).not.toHaveBeenCalled();
});

test('dirty refresh requires review, keeps edited fields and moves untouched ones to the newest values', () => {
  const { result, rerender, api, onCommitted } = editing();
  act(() => result.current.edit({ title: 'Local', description: 'Local Markdown', labelIds: ['one'] }));
  rerender({ ticket: current, labels: [label] });
  expect(result.current.fields).toEqual({
    title: 'Local',
    stage: 'in-progress',
    description: 'Local Markdown',
    parentRef: 'AT-2',
    labelIds: ['one'],
  });
  expect(result.current.committed.revision).toBe('2');
  expect(result.current.conflict).toEqual({ current, source: 'refresh' });
  expect(result.current.relationshipView).toEqual(current);
  expect(result.current.canSave).toBe(false);
  act(() => result.current.keepEditedFields());
  expect(result.current.fields).toEqual({
    title: 'Local',
    stage: 'in-progress',
    description: 'Local Markdown',
    parentRef: 'AT-2',
    labelIds: ['one'],
  });
  expect(result.current.committed).toEqual(current);
  expect(result.current.conflict).toBeUndefined();
  expect(result.current.canSave).toBe(true);
  expect(onCommitted).toHaveBeenCalledWith(current);
  expect(api.updateTicket).not.toHaveBeenCalled();
});

test('same-revision updates reach untouched fields, keep edited ones and need no review', () => {
  const { result, rerender } = editing();
  act(() => result.current.edit({ title: 'Local' }));
  const metadata = { ...ticket, labels: [{ id: 'one', name: 'Renamed' }], direct_subticket_count: 1 };
  rerender({ ticket: metadata, labels: [label] });
  expect(result.current.committed).toEqual(metadata);
  expect(result.current.fields.title).toBe('Local');
  expect(result.current.fields.labelIds).toEqual(['one']);
  expect(result.current.conflict).toBeUndefined();
});

test('unavailable Label choices remain visible and block Save until explicitly cleared', async () => {
  const { result, rerender, api } = editing();
  act(() => result.current.edit({ title: 'Local', labelIds: ['one'] }));
  expect(result.current.unknownLabelIds).toEqual(['one']);
  await act(async () => result.current.save());
  expect(api.updateTicket).not.toHaveBeenCalled();
  rerender({ ticket, labels: [label] });
  expect(result.current.canSave).toBe(true);
  rerender({ ticket, labels: [] });
  expect(result.current.fields.labelIds).toEqual(['one']);
  act(() => result.current.edit({ labelIds: [] }));
  expect(result.current.unknownLabelIds).toEqual([]);
  expect(result.current.canSave).toBe(true);
});

test.each(['writing', 'refreshing', 'uncertain', 'refresh-needed'] as const)(
  'Blocking relationship %s defers refreshed fields and gates conflicting actions',
  (phase) => {
    const { result, rerender } = editing();
    act(() => result.current.edit({ title: 'Local' }));
    rerender({ ticket: current, labels: [], dependencyChange: { phase } });
    expect(result.current.committed.revision).toBe('1');
    expect(result.current.conflict).toBeUndefined();
    expect(result.current.canSave).toBe(false);
    expect(result.current.canDiscard).toBe(false);
    expect(result.current.canChangeDependency).toBe(false);
    expect(result.current.uncertain).toBe(phase === 'uncertain');
    rerender({ ticket: current, labels: [], dependencyChange: { phase: 'failed' } });
    expect(result.current.conflict).toEqual({ current, source: 'refresh' });
    expect(result.current.fields.title).toBe('Local');
  },
);

test.each([false, true])('confirmed Blocking relationship reconciles a dirty=%s field draft exactly once', (dirty) => {
  const { result, rerender, api } = editing();
  if (dirty) act(() => result.current.edit({ title: 'Local' }));
  const dependencyChange: DependencyChange = {
    phase: 'complete',
    note: 'Saved',
    details: { ...current, blocker_refs: ['AT-3'], unmet_blocker_refs: ['AT-3'], ready: false },
  };
  rerender({ ticket: dependencyChange.details, labels: [], dependencyChange });
  expect(result.current.relationshipView.blocker_refs).toEqual(['AT-3']);
  if (dirty) {
    expect(result.current.conflict?.current).toEqual(dependencyChange.details);
    expect(result.current.fields.title).toBe('Local');
    act(() => result.current.keepEditedFields());
    expect(result.current.conflict).toBeUndefined();
  } else {
    expect(result.current.fields.title).toBe('External');
    expect(result.current.conflict).toBeUndefined();
  }
  rerender({ ticket: dependencyChange.details, labels: [], dependencyChange });
  expect(result.current.conflict).toBeUndefined();
  expect(api.updateTicket).not.toHaveBeenCalled();
});

test('incoming refresh waits for field submission and is reviewed when definite failure releases it', async () => {
  const { result, rerender, api, onPendingMutationRefsChanged, unmount } = editing();
  const response = deferred<TicketMutation>();
  vi.mocked(api.updateTicket).mockImplementationOnce(() => response.promise);
  act(() => result.current.edit({ title: 'Local' }));
  let pending: Promise<void> | undefined;
  act(() => {
    pending = result.current.save();
  });
  expect(onPendingMutationRefsChanged).toHaveBeenLastCalledWith('AT-1', ['AT-1']);
  rerender({ ticket: current, labels: [] });
  expect(result.current.committed.revision).toBe('1');
  expect(result.current.conflict).toBeUndefined();
  await act(async () => {
    response.reject({ code: 'validation', message: 'Failed' });
    await pending;
  });
  expect(result.current.conflict).toEqual({ current, source: 'refresh' });
  expect(result.current.fields.title).toBe('Local');
  expect(onPendingMutationRefsChanged).toHaveBeenLastCalledWith('AT-1', []);
  unmount();
  expect(onPendingMutationRefsChanged).toHaveBeenLastCalledWith('AT-1', []);
});

test('relationship completion is observable even when it does not change any committed fields', () => {
  const { result, rerender } = editing();
  const dependencyChange: DependencyChange = { phase: 'complete', note: 'Already in requested state', details: ticket };
  rerender({ ticket, labels: [], dependencyChange });
  expect(result.current.completedDependency).toBe(dependencyChange);
  expect(result.current.conflict).toBeUndefined();
});

test('read-only Project context preserves drafts and prevents editing submissions until restored', async () => {
  const { result, rerender, api } = editing();
  act(() => result.current.edit({ title: 'Local' }));
  rerender({ ticket, labels: [], readOnly: true });
  expect(result.current.fields.title).toBe('Local');
  expect(result.current.canSave).toBe(false);
  expect(result.current.canNewSubticket).toBe(false);
  expect(result.current.canChangeDependency).toBe(false);
  await act(async () => result.current.save());
  expect(api.updateTicket).not.toHaveBeenCalled();
  rerender({ ticket, labels: [], readOnly: false });
  expect(result.current.canSave).toBe(true);
});

test('capture also retains its values through Project archive without submitting', async () => {
  const api = { createTicket: vi.fn() } as unknown as ForgeApi;
  const { result, rerender } = renderHook(
    ({ archived }) =>
      useTicketCapture({ project: { prefix: 'AT', archived }, api, onCreated: vi.fn(), onClose: vi.fn() }),
    { initialProps: { archived: false } },
  );
  act(() => result.current.edit({ title: 'Local', parentRef: 'AT-2' }));
  rerender({ archived: true });
  await act(async () => result.current.submit());
  expect(api.createTicket).not.toHaveBeenCalled();
  expect(result.current.fields).toMatchObject({ title: 'Local', parentRef: 'AT-2' });
  rerender({ archived: false });
  expect(result.current.fields.title).toBe('Local');
});

test.each([false, true])(
  'Trash-to-active transition preserves draft and reviews restoration when dirty=%s',
  (dirty) => {
    const { result, rerender } = editing();
    if (dirty) act(() => result.current.edit({ title: 'Local' }));
    const trashed = { ...ticket, trashed_at: '2026-01-02T00:00:00Z', revision: '2' };
    rerender({ ticket: trashed, labels: [] });
    expect(result.current.committed.trashed_at).not.toBeNull();
    expect(result.current.fields.title).toBe(dirty ? 'Local' : 'First');
    const restored = { ...ticket, revision: '3' };
    rerender({ ticket: restored, labels: [] });
    expect(result.current.committed.trashed_at).toBeNull();
    if (dirty) {
      expect(result.current.conflict).toEqual({ current: restored, source: 'refresh' });
      act(() => result.current.discard());
    } else expect(result.current.conflict).toBeUndefined();
    expect(result.current.fields.title).toBe('First');
  },
);
