import { afterEach, expect, test, vi } from 'vitest';
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));
const onDragDropEvent = vi.fn();
vi.mock('@tauri-apps/api/webview', () => ({
  getCurrentWebview: vi.fn(() => ({ onDragDropEvent })),
}));
import { invoke } from '@tauri-apps/api/core';
import { forgeApi, UncertainOutcome, type FileDropEvent } from './api';
import { CONTENTION_BUDGET_MS, type TicketListItem } from './generated/contracts';

afterEach(() => {
  vi.useRealTimers();
  vi.clearAllMocks();
});

test('a lost mutation reply becomes uncertain at the deadline without replaying the request', async () => {
  vi.useFakeTimers();
  vi.mocked(invoke).mockImplementationOnce(() => new Promise(() => {}));
  const request = { name: 'Atlas', prefix: 'AT', request_key: 'create-atlas' };
  const failure = vi.fn();
  const result = forgeApi.createProject(request).catch(failure);
  await vi.advanceTimersByTimeAsync(CONTENTION_BUDGET_MS + 249);
  expect(failure).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(1);
  await result;
  expect(failure).toHaveBeenCalledExactlyOnceWith(expect.any(UncertainOutcome));
  expect(invoke).toHaveBeenCalledExactlyOnceWith('create_project', { request });
});

test('reads targeted ancestor context without changing committed list records or consuming a cursor', async () => {
  const root: TicketListItem = {
    ref: 'AT-1',
    project_prefix: 'AT',
    title: 'Done root',
    stage: 'done',
    parent_ref: null,
    parent_title: null,
    direct_subticket_count: 3,
    labels: [{ id: 'label-1', name: 'Backend' }],
    ready: false,
    blocked: false,
    revision: 'root-revision',
    created_at: '2026-11-01',
    updated_at: '2026-11-02',
    trashed_at: null,
  };
  vi.mocked(invoke).mockResolvedValue([root]);

  await expect(forgeApi.ticketAncestors({ project_prefix: 'AT', ticket_refs: ['AT-3', 'AT-4'] })).resolves.toEqual([
    root,
  ]);
  expect(invoke).toHaveBeenCalledExactlyOnceWith('ticket_ancestors', {
    request: { project_prefix: 'AT', ticket_refs: ['AT-3', 'AT-4'] },
  });
});

test('propagates incomplete-context errors instead of fabricating an empty ancestor path', async () => {
  const error = { code: 'not_found', message: 'Ancestor missing', details: { ref: 'AT-2' }, retryable: false };
  vi.mocked(invoke).mockRejectedValue(error);

  await expect(forgeApi.ticketAncestors({ project_prefix: 'AT', ticket_refs: ['AT-3'] })).rejects.toBe(error);
  expect(invoke).toHaveBeenCalledTimes(1);
});

test('preserves a successful empty ancestor result for a root ticket', async () => {
  vi.mocked(invoke).mockResolvedValue([]);
  await expect(forgeApi.ticketAncestors({ project_prefix: 'AT', ticket_refs: ['AT-1'] })).resolves.toEqual([]);
});

test('onFileDrop subscribes to webview drag-drop events and converts physical positions to logical viewport pixels', async () => {
  const unlisten = vi.fn();
  let emit: ((event: { payload: unknown }) => void) | undefined;
  onDragDropEvent.mockImplementationOnce(async (handler: (event: { payload: unknown }) => void) => {
    emit = handler;
    return unlisten;
  });

  const originalDpr = window.devicePixelRatio;
  Object.defineProperty(window, 'devicePixelRatio', { configurable: true, value: 2 });
  try {
    const received: FileDropEvent[] = [];
    const stop = await forgeApi.onFileDrop((event) => received.push(event));

    emit?.({ payload: { type: 'enter', paths: ['/tmp/a.png'], position: { x: 600, y: 400 } } });
    emit?.({ payload: { type: 'over', position: { x: 620, y: 440 } } });
    emit?.({ payload: { type: 'drop', paths: ['/tmp/a.png', '/tmp/b.log'], position: { x: 640, y: 460 } } });
    emit?.({ payload: { type: 'leave' } });

    expect(received).toEqual([
      { type: 'enter', paths: ['/tmp/a.png'], position: { x: 300, y: 200 } },
      { type: 'over', position: { x: 310, y: 220 } },
      { type: 'drop', paths: ['/tmp/a.png', '/tmp/b.log'], position: { x: 320, y: 230 } },
      { type: 'leave' },
    ]);

    stop();
    expect(unlisten).toHaveBeenCalledTimes(1);
  } finally {
    Object.defineProperty(window, 'devicePixelRatio', { configurable: true, value: originalDpr });
  }
});

test('pickAttachmentFiles invokes the typed pick_attachment_files command', async () => {
  vi.mocked(invoke).mockResolvedValue(['/tmp/report.pdf', '/tmp/notes.md']);
  await expect(forgeApi.pickAttachmentFiles()).resolves.toEqual(['/tmp/report.pdf', '/tmp/notes.md']);
  expect(invoke).toHaveBeenCalledExactlyOnceWith('pick_attachment_files');
});
