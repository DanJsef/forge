import { deferred } from './test/deferred';
import { act, renderHook } from '@testing-library/react';
import { vi } from 'vitest';
import { type ForgeApi, UncertainOutcome } from './api';
import type { TicketCreateResult, TicketListItem } from './generated/contracts';
import { useTicketCapture } from './useTicketDraft';

const project = { prefix: 'AT', archived: false };
const ticket: TicketListItem = {
  ref: 'AT-1',
  project_prefix: 'AT',
  title: 'Submitted',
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
function capture() {
  const api = { createTicket: vi.fn().mockResolvedValue({ ticket, replayed: false }) } as unknown as ForgeApi;
  const onCreated = vi.fn();
  const onClose = vi.fn();
  return { api, onCreated, onClose, ...renderHook(() => useTicketCapture({ project, api, onCreated, onClose })) };
}

test('capture starts in its intended context and typing never submits it', () => {
  const api = { createTicket: vi.fn() } as unknown as ForgeApi;
  const { result, rerender } = renderHook(
    ({ stage, parent }) =>
      useTicketCapture({
        project,
        api,
        initialStage: stage,
        initialParentRef: parent,
        onCreated: vi.fn(),
        onClose: vi.fn(),
      }),
    { initialProps: { stage: 'to-do' as const, parent: 'AT-1' } },
  );
  expect(result.current.fields).toEqual({ title: '', stage: 'to-do', description: '', parentRef: 'AT-1' });
  act(() => result.current.edit({ title: 'Next thought' }));
  rerender({ stage: 'to-do', parent: 'AT-2' });
  expect(result.current.fields.parentRef).toBe('AT-1');
  expect(result.current.fields.title).toBe('Next thought');
  expect(api.createTicket).not.toHaveBeenCalled();
});

test('capture omits empty optional fields and confirms creation before closing', async () => {
  const { result, api, onCreated, onClose } = capture();
  act(() => result.current.edit({ title: 'Submitted', stage: 'to-do' }));
  await act(async () => result.current.submit());
  expect(api.createTicket).toHaveBeenCalledWith({
    request_key: expect.any(String),
    project_prefix: 'AT',
    title: 'Submitted',
    stage: 'to-do',
  });
  expect(onCreated).toHaveBeenCalledWith(ticket, false);
  expect(onClose).toHaveBeenCalledOnce();
  expect(onCreated.mock.invocationCallOrder[0]).toBeLessThan(onClose.mock.invocationCallOrder[0]);
});

test('uncertain capture retries its immutable snapshot and key despite newer fields', async () => {
  const { result, api, onCreated, onClose } = capture();
  const response = deferred<TicketCreateResult>();
  vi.mocked(api.createTicket)
    .mockImplementationOnce(() => response.promise)
    .mockResolvedValueOnce({ ticket, replayed: true });
  act(() =>
    result.current.edit({ title: 'Submitted', stage: 'to-do', description: 'Original Markdown', parentRef: 'AT-2' }),
  );
  let submission!: Promise<void>;
  act(() => {
    submission = result.current.submit();
  });
  expect(result.current.canCancel).toBe(false);
  expect(result.current.canSubmit).toBe(false);
  const snapshot = structuredClone(vi.mocked(api.createTicket).mock.calls[0][0]);
  expect(snapshot).toEqual({
    request_key: expect.any(String),
    project_prefix: 'AT',
    title: 'Submitted',
    stage: 'to-do',
    description: 'Original Markdown',
    parent_ref: 'AT-2',
  });
  act(() => result.current.edit({ title: 'Newer', stage: 'done', description: '', parentRef: '' }));
  act(() => result.current.cancel());
  expect(onClose).not.toHaveBeenCalled();
  await act(async () => {
    response.reject(new UncertainOutcome());
    await submission;
  });
  expect(result.current.uncertain).toBe(true);
  expect(result.current.canCancel).toBe(false);
  expect(result.current.canSubmit).toBe(true);
  expect(result.current.note).toContain('Retry the same request');
  await act(async () => result.current.submit());
  expect(vi.mocked(api.createTicket).mock.calls[1][0]).toEqual(snapshot);
  expect(result.current.fields).toEqual({ title: 'Newer', stage: 'done', description: '', parentRef: '' });
  expect(result.current.phase).toBe('draft-retained');
  expect(result.current.canCancel).toBe(true);
  expect(onCreated).toHaveBeenCalledWith(ticket, true);
  expect(onClose).not.toHaveBeenCalled();
});

test('late capture success retains changed values and allows another independent submission', async () => {
  const { result, api, onClose } = capture();
  const response = deferred<TicketCreateResult>();
  vi.mocked(api.createTicket).mockImplementationOnce(() => response.promise);
  act(() => result.current.edit({ title: 'Submitted' }));
  let pending!: Promise<void>;
  act(() => {
    pending = result.current.submit();
  });
  const firstKey = vi.mocked(api.createTicket).mock.calls[0][0].request_key;
  act(() => result.current.edit({ title: 'Next ticket' }));
  await act(async () => {
    response.resolve({ ticket, replayed: false });
    await pending;
  });
  expect(result.current.phase).toBe('draft-retained');
  expect(result.current.note).toBe('The submitted ticket was saved. Your newer draft is still here.');
  expect(result.current.fields.title).toBe('Next ticket');
  expect(onClose).not.toHaveBeenCalled();
  await act(async () => result.current.submit());
  expect(vi.mocked(api.createTicket).mock.calls[1][0]).toMatchObject({ title: 'Next ticket' });
  expect(vi.mocked(api.createTicket).mock.calls[1][0].request_key).not.toBe(firstKey);
  expect(onClose).toHaveBeenCalledOnce();
});

test('idle capture can be cancelled without submitting', () => {
  const { result, api, onClose } = capture();
  act(() => result.current.edit({ title: 'Unsubmitted' }));
  act(() => result.current.cancel());
  expect(api.createTicket).not.toHaveBeenCalled();
  expect(onClose).toHaveBeenCalledOnce();
});

test('capture edit-then-revert completes by final values rather than edit history', async () => {
  const { result, api, onClose } = capture();
  const response = deferred<TicketCreateResult>();
  vi.mocked(api.createTicket).mockImplementationOnce(() => response.promise);
  act(() => result.current.edit({ title: 'Submitted' }));
  let submission!: Promise<void>;
  act(() => {
    submission = result.current.submit();
  });
  act(() => result.current.edit({ title: 'Newer', description: 'More', parentRef: 'AT-2', stage: 'done' }));
  act(() => result.current.edit({ title: 'Submitted', description: '', parentRef: '', stage: 'backlog' }));
  await act(async () => {
    response.resolve({ ticket, replayed: false });
    await submission;
  });
  expect(onClose).toHaveBeenCalledOnce();
});

test('definite capture failure preserves values and permits a new key and cancellation', async () => {
  const { result, api, onClose } = capture();
  vi.mocked(api.createTicket).mockRejectedValueOnce({ code: 'validation', message: 'Invalid title' });
  act(() => result.current.edit({ title: 'Submitted' }));
  await act(async () => result.current.submit());
  const firstKey = vi.mocked(api.createTicket).mock.calls[0][0].request_key;
  expect(result.current.fields.title).toBe('Submitted');
  expect(result.current.phase).toBe('failed');
  expect(result.current.note).toBe('Invalid title');
  expect(result.current.canCancel).toBe(true);
  act(() => result.current.edit({ title: 'Corrected' }));
  expect(result.current.phase).toBe('idle');
  await act(async () => result.current.submit());
  expect(vi.mocked(api.createTicket).mock.calls[1][0]).toMatchObject({ title: 'Corrected' });
  expect(vi.mocked(api.createTicket).mock.calls[1][0].request_key).not.toBe(firstKey);
  expect(onClose).toHaveBeenCalledOnce();
});
