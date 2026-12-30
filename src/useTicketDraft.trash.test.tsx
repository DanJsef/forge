import { deferred } from './test/deferred';
import { act, renderHook } from '@testing-library/react';
import { vi } from 'vitest';
import { type ForgeApi, UncertainOutcome } from './api';
import type { TicketDetails, TrashPreview, TrashResult } from './generated/contracts';
import { useTicketEditing } from './useTicketDraft';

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
const preview = {
  root: ticket,
  scope: { affected_refs: ['AT-1', 'AT-2'], removed_links: [{ blocker_ref: 'AT-2', dependent_ref: 'AT-3' }] },
  subtree_count: 2,
  removed_link_count: 1,
};
const receipt: TrashResult = {
  ...preview,
  root: { ...ticket, revision: '2', trashed_at: '2026-01-02T00:00:00Z' },
  changed: true,
  replayed: false,
};
function editing() {
  const api = {
    previewTrashTicket: vi.fn().mockResolvedValue(preview),
    trashTicket: vi.fn().mockResolvedValue(receipt),
    updateTicket: vi.fn(),
  } as unknown as ForgeApi;
  const onTrashed = vi.fn();
  const onPendingMutationRefsChanged = vi.fn();
  const view = renderHook(
    ({ ticket, readOnly }) =>
      useTicketEditing({
        ticket,
        readOnly,
        api,
        labels: [],
        onCommitted: vi.fn(),
        onTrashed,
        onPendingMutationRefsChanged,
      }),
    { initialProps: { ticket, readOnly: false } },
  );
  return { ...view, api, onTrashed, onPendingMutationRefsChanged };
}

test('Trash preview and cancellation never write, and explicit confirmation preserves newer draft edits', async () => {
  const { result, api, onTrashed, onPendingMutationRefsChanged } = editing();
  act(() => result.current.edit({ title: 'Draft' }));
  await act(async () => result.current.trash.loadPreview());
  expect(result.current.trash.preview).toEqual(preview);
  expect(api.trashTicket).not.toHaveBeenCalled();
  act(() => result.current.trash.cancel());
  expect(result.current.trash.preview).toBeUndefined();
  await act(async () => result.current.trash.loadPreview());
  const response = deferred<TrashResult>();
  vi.mocked(api.trashTicket).mockReturnValueOnce(response.promise);
  let pending: Promise<void> | undefined;
  act(() => {
    pending = result.current.trash.confirm();
    result.current.trash.confirm();
  });
  expect(api.trashTicket).toHaveBeenCalledOnce();
  expect(result.current.canSave).toBe(false);
  expect(result.current.canDiscard).toBe(false);
  expect(result.current.canChangeDependency).toBe(false);
  expect(result.current.canNewSubticket).toBe(false);
  expect(onPendingMutationRefsChanged).toHaveBeenLastCalledWith('AT-1', ['AT-1', 'AT-2', 'AT-3']);
  act(() => {
    result.current.edit({ title: 'Newer draft' });
    result.current.discard();
    result.current.trash.cancel();
  });
  expect(result.current.fields.title).toBe('Newer draft');
  await act(async () => {
    response.resolve(receipt);
    await pending;
  });
  expect(onTrashed).toHaveBeenCalledWith(receipt);
  expect(result.current.fields.title).toBe('Newer draft');
  expect(result.current.trash.phase).toBe('complete');
  expect(result.current.canDiscard).toBe(true);
});

test.each(['archive', 'trash'] as const)(
  'uncertain Trash survives external %s and identical retry keeps uncertainty protection while running',
  async (transition) => {
    const { result, api, rerender, onPendingMutationRefsChanged } = editing();
    vi.mocked(api.trashTicket).mockRejectedValueOnce(new UncertainOutcome());
    act(() => result.current.edit({ title: 'Local draft' }));
    await act(async () => result.current.trash.loadPreview());
    await act(async () => result.current.trash.confirm());
    const submitted = structuredClone(vi.mocked(api.trashTicket).mock.calls[0][0]);
    rerender({ ticket: transition === 'trash' ? { ...ticket, ...receipt.root } : ticket, readOnly: true });
    expect(result.current.trash.preview?.scope).toEqual(preview.scope);
    expect(result.current.trash.canRetry).toBe(true);
    expect(result.current.trash.canPreview).toBe(false);
    expect(result.current.trash.canConfirm).toBe(false);
    expect(result.current.canSave).toBe(false);
    expect(result.current.canDiscard).toBe(false);
    act(() => {
      result.current.trash.cancel();
      result.current.discard();
    });
    await act(async () => {
      await result.current.trash.loadPreview();
      await result.current.trash.confirm();
    });
    expect(api.trashTicket).toHaveBeenCalledOnce();
    const response = deferred<TrashResult>();
    vi.mocked(api.trashTicket).mockReturnValueOnce(response.promise);
    let pending: Promise<void> | undefined;
    act(() => {
      pending = result.current.trash.retry();
      result.current.trash.retry();
    });
    expect(result.current.uncertain).toBe(true);
    expect(result.current.trash.canRetry).toBe(false);
    expect(vi.mocked(api.trashTicket).mock.calls[1][0]).toEqual(submitted);
    await act(async () => {
      response.resolve({ ...receipt, replayed: true });
      await pending;
    });
    expect(result.current.uncertain).toBe(false);
    expect(result.current.fields.title).toBe('Local draft');
    expect(result.current.canSave).toBe(false);
    expect(result.current.canDiscard).toBe(true);
    expect(onPendingMutationRefsChanged).toHaveBeenLastCalledWith('AT-1', []);
    rerender({ ticket: { ...ticket, revision: '3' }, readOnly: false });
    expect(result.current.conflict?.source).toBe('refresh');
    expect(result.current.fields.title).toBe('Local draft');
    expect(result.current.trash.preview).toBeUndefined();
    expect(api.trashTicket).toHaveBeenCalledTimes(2);
  },
);

test.each(['archive', 'trash'] as const)(
  'read-only %s discards an unsubmitted preview and ignores late preview responses after restoration',
  async (transition) => {
    const { result, api, rerender } = editing();
    await act(async () => result.current.trash.loadPreview());
    const readOnlyTicket = transition === 'trash' ? { ...ticket, ...receipt.root } : ticket;
    rerender({ ticket: readOnlyTicket, readOnly: true });
    expect(result.current.trash.preview).toBeUndefined();
    rerender({ ticket, readOnly: false });
    const response = deferred<TrashPreview>();
    vi.mocked(api.previewTrashTicket).mockReturnValueOnce(response.promise);
    let pending: Promise<void> | undefined;
    act(() => {
      pending = result.current.trash.loadPreview();
    });
    rerender({ ticket: readOnlyTicket, readOnly: true });
    rerender({ ticket, readOnly: false });
    await act(async () => {
      response.resolve(preview);
      await pending;
    });
    expect(result.current.trash.preview).toBeUndefined();
    await act(async () => result.current.trash.confirm());
    expect(api.trashTicket).not.toHaveBeenCalled();
    await act(async () => result.current.trash.loadPreview());
    expect(result.current.trash.canConfirm).toBe(true);
    expect(api.trashTicket).not.toHaveBeenCalled();
  },
);

test.each([false, true])(
  'a definite rejection resolves pending gates and preserves draft and read-only restrictions (%s)',
  async (readOnly) => {
    const { result, api, rerender } = editing();
    vi.mocked(api.trashTicket)
      .mockRejectedValueOnce(new UncertainOutcome())
      .mockRejectedValueOnce({ code: 'project_archived', message: 'Project is archived' });
    act(() => result.current.edit({ title: 'Local draft' }));
    await act(async () => result.current.trash.loadPreview());
    await act(async () => result.current.trash.confirm());
    rerender({ ticket, readOnly });
    await act(async () => result.current.trash.retry());
    expect(result.current.trash.phase).toBe('failed');
    expect(result.current.trash.note).toBe('Project is archived');
    expect(result.current.uncertain).toBe(false);
    expect(result.current.fields.title).toBe('Local draft');
    expect(result.current.canDiscard).toBe(true);
    expect(result.current.canSave).toBe(!readOnly);
    expect(result.current.canChangeDependency).toBe(!readOnly);
    expect(result.current.canNewSubticket).toBe(!readOnly);
    expect(result.current.trash.canRetry).toBe(false);
    expect(result.current.trash.canConfirm).toBe(false);
    await act(async () => {
      await result.current.trash.retry();
      await result.current.trash.confirm();
    });
    expect(api.trashTicket).toHaveBeenCalledTimes(2);
    if (!readOnly) {
      await act(async () => result.current.trash.loadPreview());
      expect(api.trashTicket).toHaveBeenCalledTimes(2);
      await act(async () => result.current.trash.confirm());
      expect(vi.mocked(api.trashTicket).mock.calls[2][0].request_key).not.toBe(
        vi.mocked(api.trashTicket).mock.calls[0][0].request_key,
      );
    }
  },
);

test('scope conflicts refresh authoritative scope but require another explicit confirmation', async () => {
  const { result, api } = editing();
  const refreshed = {
    ...preview,
    root: { ...ticket, revision: '3' },
    scope: { affected_refs: ['AT-1'], removed_links: [] },
  };
  vi.mocked(api.previewTrashTicket).mockResolvedValueOnce(preview).mockResolvedValueOnce(refreshed);
  vi.mocked(api.trashTicket).mockRejectedValueOnce({ code: 'revision_conflict', details: { current_revision: '3' } });
  await act(async () => result.current.trash.loadPreview());
  await act(async () => result.current.trash.confirm());
  expect(result.current.trash.preview).toEqual(refreshed);
  expect(result.current.trash.note).toMatch(/Review the refreshed scope/);
  expect(api.previewTrashTicket).toHaveBeenLastCalledWith('AT-1', '3');
  expect(api.trashTicket).toHaveBeenCalledOnce();
  await act(async () => result.current.trash.confirm());
  expect(api.trashTicket).toHaveBeenLastCalledWith(
    expect.objectContaining({ expected_revision: '3', expected_scope: { affected_refs: ['AT-1'], removed_links: [] } }),
  );
});

test('restoring editability before resolution does not replace or automatically retry an uncertain Trash submission', async () => {
  const { result, api, rerender } = editing();
  vi.mocked(api.trashTicket).mockRejectedValueOnce(new UncertainOutcome());
  act(() => result.current.edit({ title: 'Draft' }));
  await act(async () => result.current.trash.loadPreview());
  await act(async () => result.current.trash.confirm());
  const request = structuredClone(vi.mocked(api.trashTicket).mock.calls[0][0]);
  rerender({ ticket: { ...ticket, ...receipt.root }, readOnly: true });
  rerender({ ticket: { ...ticket, revision: '3' }, readOnly: false });
  expect(result.current.fields.title).toBe('Draft');
  expect(result.current.canSave).toBe(false);
  expect(result.current.trash.canRetry).toBe(true);
  expect(result.current.trash.canPreview).toBe(false);
  expect(api.trashTicket).toHaveBeenCalledOnce();
  await act(async () => result.current.trash.retry());
  expect(vi.mocked(api.trashTicket).mock.calls[1][0]).toEqual(request);
});

test('an initially running Trash keeps its submission across a read-only transition without adding initial uncertainty protection', async () => {
  const { result, api, rerender } = editing();
  const response = deferred<TrashResult>();
  vi.mocked(api.trashTicket).mockReturnValueOnce(response.promise);
  await act(async () => result.current.trash.loadPreview());
  let pending: Promise<void> | undefined;
  act(() => {
    pending = result.current.trash.confirm();
  });
  expect(result.current.uncertain).toBe(false);
  rerender({ ticket: { ...ticket, ...receipt.root }, readOnly: true });
  expect(result.current.trash.preview?.scope).toEqual(preview.scope);
  expect(result.current.canDiscard).toBe(false);
  await act(async () => {
    response.reject(new UncertainOutcome());
    await pending;
  });
  expect(result.current.trash.canRetry).toBe(true);
  expect(result.current.uncertain).toBe(true);
  expect(api.trashTicket).toHaveBeenCalledOnce();
});

test('failed scope refresh removes the obsolete scope from confirmation', async () => {
  const { result, api } = editing();
  vi.mocked(api.previewTrashTicket)
    .mockResolvedValueOnce(preview)
    .mockRejectedValueOnce(new Error('Cannot read scope'));
  vi.mocked(api.trashTicket).mockRejectedValueOnce({ code: 'revision_conflict' });
  await act(async () => result.current.trash.loadPreview());
  await act(async () => result.current.trash.confirm());
  expect(result.current.trash.preview).toBeUndefined();
  expect(result.current.trash.canConfirm).toBe(false);
  expect(result.current.trash.note).toBe('Cannot read scope');
  await act(async () => result.current.trash.confirm());
  expect(api.trashTicket).toHaveBeenCalledOnce();
});
