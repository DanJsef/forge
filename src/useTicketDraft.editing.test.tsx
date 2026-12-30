import { deferred } from './test/deferred';
import { act, renderHook } from '@testing-library/react';
import { vi } from 'vitest';
import { type ForgeApi, UncertainOutcome } from './api';
import type { TicketDetails, TicketListItem, TicketMutation } from './generated/contracts';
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

function editing(initial = ticket) {
  const api = {
    updateTicket: vi.fn().mockResolvedValue({
      ticket: { ...initial, title: 'Submitted', revision: '2' },
      description: initial.description,
      changed: true,
      replayed: false,
    }),
  } as unknown as ForgeApi;
  let incoming = initial;
  const onCommitted = vi.fn((next: TicketListItem) => {
    incoming = { ...incoming, ...next };
    view.rerender({ ticket: incoming });
  });
  const view = renderHook(
    ({ ticket }) =>
      useTicketEditing({
        ticket,
        api,
        labels: initial.labels.map((label) => ({
          ...label,
          project_prefix: 'AT',
          revision: '1',
          created_at: ticket.created_at,
          updated_at: ticket.updated_at,
        })),
        onCommitted,
      }),
    { initialProps: { ticket: initial } },
  );
  return {
    ...view,
    api,
    onCommitted,
    refresh(next: TicketDetails) {
      incoming = next;
      view.rerender({ ticket: next });
    },
  };
}

test('editing initializes from committed fields and only submits changed fields on explicit Save', async () => {
  const { result, api, onCommitted } = editing();
  vi.mocked(api.updateTicket).mockResolvedValue({
    ticket: { ...ticket, title: 'Edited', revision: '2' },
    description: null,
    changed: true,
    replayed: false,
  });
  expect(result.current.fields).toEqual({
    title: 'First',
    stage: 'to-do',
    description: '',
    parentRef: '',
    labelIds: [],
  });
  expect(result.current.canSave).toBe(false);
  act(() => result.current.edit({ title: 'Edited' }));
  expect(api.updateTicket).not.toHaveBeenCalled();
  await act(async () => result.current.save());
  expect(api.updateTicket).toHaveBeenCalledWith({
    request_key: expect.any(String),
    reference: 'AT-1',
    expected_revision: '1',
    input: { title: 'Edited', stage: null },
  });
  expect(result.current.phase).toBe('saved');
  expect(result.current.dirty).toBe(false);
  expect(result.current.fields.title).toBe('Edited');
  expect(result.current.committed.revision).toBe('2');
  expect(onCommitted).toHaveBeenCalledWith(expect.objectContaining({ title: 'Edited', revision: '2' }), false);
});

test('all supported fields stay separate from committed state and retain clear-field patch semantics', async () => {
  const label = { id: 'label-1', name: 'Route', project_prefix: 'AT', revision: '1' };
  const initial = { ...ticket, description: 'Old Markdown', parent_ref: 'AT-2', labels: [label] };
  const { result, api } = editing(initial);
  act(() => result.current.edit({ title: 'Submitted', stage: 'done', description: '', parentRef: '', labelIds: [] }));
  expect(result.current.committed).toEqual(initial);
  expect(result.current.dirty).toBe(true);
  await act(async () => result.current.save());
  expect(api.updateTicket).toHaveBeenCalledWith({
    request_key: expect.any(String),
    reference: 'AT-1',
    expected_revision: '1',
    input: { title: 'Submitted', stage: 'done', description: null, parent_ref: null, label_ids: [] },
  });
});

test('nonempty Markdown and parent choices use changed patches and untouched fields remain omitted', async () => {
  const { result, api } = editing();
  act(() => result.current.edit({ description: 'Markdown', parentRef: 'AT-2' }));
  await act(async () => result.current.save());
  expect(api.updateTicket).toHaveBeenCalledWith({
    request_key: expect.any(String),
    reference: 'AT-1',
    expected_revision: '1',
    input: { title: null, stage: null, description: 'Markdown', parent_ref: 'AT-2' },
  });
});

test('reverting all fields restores clean comparisons and Discard never submits', () => {
  const { result, api } = editing();
  act(() =>
    result.current.edit({
      title: 'Local',
      stage: 'done',
      description: 'Markdown',
      parentRef: 'AT-2',
      labelIds: ['one'],
    }),
  );
  expect(result.current.dirty).toBe(true);
  act(() => result.current.discard());
  expect(result.current.fields).toEqual({
    title: 'First',
    stage: 'to-do',
    description: '',
    parentRef: '',
    labelIds: [],
  });
  expect(result.current.dirty).toBe(false);
  act(() =>
    result.current.edit({
      title: 'Local',
      stage: 'done',
      description: 'Markdown',
      parentRef: 'AT-2',
      labelIds: ['one'],
    }),
  );
  act(() => result.current.edit({ title: 'First', stage: 'to-do', description: '', parentRef: '', labelIds: [] }));
  expect(result.current.dirty).toBe(false);
  expect(result.current.canSave).toBe(false);
  expect(api.updateTicket).not.toHaveBeenCalled();
});

test('Label ordering is not a dirty change and assignments are replaced by ID', async () => {
  const labels = [
    { id: 'one', name: 'One', project_prefix: 'AT', revision: '1' },
    { id: 'two', name: 'Two', project_prefix: 'AT', revision: '1' },
  ];
  const { result, api } = editing({ ...ticket, labels });
  act(() => result.current.edit({ labelIds: ['two', 'one'] }));
  expect(result.current.dirty).toBe(false);
  act(() => result.current.edit({ labelIds: ['two'] }));
  await act(async () => result.current.save());
  expect(api.updateTicket).toHaveBeenCalledWith(
    expect.objectContaining({ input: { title: null, stage: null, label_ids: ['two'] } }),
  );
});

test('uncertain Save retries the immutable request while retaining newer typing', async () => {
  const { result, api, onCommitted } = editing();
  vi.mocked(api.updateTicket)
    .mockRejectedValueOnce(new UncertainOutcome())
    .mockResolvedValueOnce({
      ticket: { ...ticket, title: 'Submitted', revision: '2' },
      description: null,
      changed: true,
      replayed: true,
    });
  act(() => result.current.edit({ title: 'Submitted' }));
  await act(async () => result.current.save());
  const submitted = structuredClone(vi.mocked(api.updateTicket).mock.calls[0][0]);
  expect(result.current.uncertain).toBe(true);
  expect(result.current.canDiscard).toBe(false);
  expect(result.current.canSave).toBe(false);
  expect(result.current.canChangeDependency).toBe(false);
  act(() => result.current.edit({ title: 'Submitted plus newer typing', labelIds: ['unknown'] }));
  await act(async () => {
    result.current.discard();
    await result.current.save();
  });
  expect(api.updateTicket).toHaveBeenCalledOnce();
  await act(async () => result.current.retry());
  expect(vi.mocked(api.updateTicket).mock.calls[1][0]).toEqual(submitted);
  expect(result.current.fields.title).toBe('Submitted plus newer typing');
  expect(result.current.fields.labelIds).toEqual(['unknown']);
  expect(result.current.phase).toBe('newer');
  expect(result.current.note).toBe('The submitted fields were saved. Your newer edits are still in the draft.');
  expect(result.current.committed.revision).toBe('2');
  expect(onCommitted).toHaveBeenCalledWith(expect.objectContaining({ title: 'Submitted' }), true);
});

test.each([
  ['title', 'Submitted', 'Newer'],
  ['description', 'Submitted Markdown', 'Newer Markdown'],
] as const)('late %s success cannot erase newer writing', async (field, submitted, newer) => {
  const { result, api } = editing();
  const response = deferred<TicketMutation>();
  vi.mocked(api.updateTicket).mockImplementationOnce(() => response.promise);
  act(() => result.current.edit({ [field]: submitted }));
  let pending: Promise<void> | undefined;
  act(() => {
    pending = result.current.save();
  });
  const snapshot = structuredClone(vi.mocked(api.updateTicket).mock.calls[0][0]);
  expect(snapshot).toEqual({
    request_key: expect.any(String),
    reference: 'AT-1',
    expected_revision: '1',
    input:
      field === 'title'
        ? { title: 'Submitted', stage: null }
        : { title: null, stage: null, description: 'Submitted Markdown' },
  });
  expect(result.current.phase).toBe('saving');
  expect(result.current.canSave).toBe(false);
  act(() => result.current.edit({ [field]: newer }));
  await act(async () => {
    response.resolve({
      ticket: { ...ticket, title: field === 'title' ? submitted : ticket.title, revision: '2' },
      description: field === 'description' ? submitted : null,
      changed: true,
      replayed: false,
    });
    await pending;
  });
  expect(result.current.phase).toBe('newer');
  expect(result.current.fields[field]).toBe(newer);
  expect(vi.mocked(api.updateTicket).mock.calls[0][0]).toEqual(snapshot);
});

test('editing after submission and reverting still reports newer edits', async () => {
  const { result, api } = editing();
  const response = deferred<TicketMutation>();
  vi.mocked(api.updateTicket).mockImplementationOnce(() => response.promise);
  act(() => result.current.edit({ title: 'Submitted' }));
  let pending: Promise<void> | undefined;
  act(() => {
    pending = result.current.save();
  });
  act(() => result.current.edit({ title: 'Newer' }));
  act(() => result.current.edit({ title: 'Submitted' }));
  await act(async () => {
    response.resolve({
      ticket: { ...ticket, title: 'Submitted', revision: '2' },
      description: null,
      changed: true,
      replayed: false,
    });
    await pending;
  });
  expect(result.current.phase).toBe('newer');
  expect(result.current.fields.title).toBe('Submitted');
  expect(result.current.dirty).toBe(false);
});

test('a definite Ticket failure keeps the draft and permits a new request key', async () => {
  const { result, api } = editing();
  vi.mocked(api.updateTicket).mockRejectedValueOnce({ code: 'storage', message: 'Disk unavailable' });
  act(() => result.current.edit({ title: 'Submitted' }));
  await act(async () => result.current.save());
  const firstKey = vi.mocked(api.updateTicket).mock.calls[0][0].request_key;
  expect(result.current.phase).toBe('failed');
  expect(result.current.note).toMatch(/disk may be full/i);
  expect(result.current.note).toMatch(/does not manage backups/i);
  expect(result.current.fields.title).toBe('Submitted');
  expect(result.current.canSave).toBe(true);
  await act(async () => result.current.save());
  expect(vi.mocked(api.updateTicket).mock.calls[1][0].request_key).not.toBe(firstKey);
});

test('stale Ticket edits require explicit review and a separate guarded Save', async () => {
  const { result, api, onCommitted } = editing();
  const current = {
    ...ticket,
    title: 'Someone else title',
    stage: 'in-progress' as const,
    parent_ref: 'AT-2',
    revision: '2',
  };
  vi.mocked(api.updateTicket).mockRejectedValueOnce({
    code: 'revision_conflict',
    message: 'stale',
    details: { current },
  });
  act(() => result.current.edit({ title: 'My title' }));
  await act(async () => result.current.save());
  expect(result.current.conflict).toMatchObject({ current, source: 'save' });
  expect(result.current.committed.revision).toBe('1');
  expect(result.current.fields.stage).toBe('to-do');
  expect(result.current.canSave).toBe(false);
  expect(result.current.canChangeDependency).toBe(false);
  act(() => result.current.edit({ title: 'My newer title' }));
  act(() => result.current.keepEditedFields());
  expect(result.current.fields).toMatchObject({ title: 'My newer title', stage: 'in-progress', parentRef: 'AT-2' });
  expect(result.current.committed.revision).toBe('2');
  expect(api.updateTicket).toHaveBeenCalledOnce();
  expect(onCommitted).toHaveBeenCalledWith(current);
  await act(async () => result.current.save());
  expect(api.updateTicket).toHaveBeenNthCalledWith(
    2,
    expect.objectContaining({ expected_revision: '2', input: { title: 'My newer title', stage: null } }),
  );
});

test('Discard during conflict adopts the current record and notifies committed views', async () => {
  const { result, api, onCommitted } = editing();
  const current = { ...ticket, title: 'Current title', stage: 'in-progress' as const, revision: '2' };
  vi.mocked(api.updateTicket).mockRejectedValueOnce({ code: 'revision_conflict', details: { current } });
  act(() => result.current.edit({ title: 'My title' }));
  await act(async () => result.current.save());
  act(() => result.current.discard());
  expect(result.current.committed).toEqual(current);
  expect(result.current.fields.title).toBe('Current title');
  expect(result.current.fields.stage).toBe('in-progress');
  expect(result.current.dirty).toBe(false);
  expect(result.current.conflict).toBeUndefined();
  expect(onCommitted).toHaveBeenCalledWith(current);
  expect(api.updateTicket).toHaveBeenCalledOnce();
});

test('an incompatible process keeps the Ticket draft and requests update or restart', async () => {
  const { result, api } = editing();
  vi.mocked(api.updateTicket).mockRejectedValue({
    code: 'storage_incompatible',
    message: 'This Forge process is incompatible with the stored data. Update or restart Forge.',
  });
  act(() => result.current.edit({ title: 'Draft survives upgrade' }));
  await act(async () => result.current.save());
  expect(result.current.phase).toBe('failed');
  expect(result.current.note).toMatch(/Update or restart Forge/);
  expect(result.current.fields.title).toBe('Draft survives upgrade');
});
