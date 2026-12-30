import { createPortal } from 'react-dom';
import { useEffect, useState } from 'react';
import userEvent from '@testing-library/user-event';
import { listen } from '@tauri-apps/api/event';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { invoke } from '@tauri-apps/api/core';
import { afterEach, beforeEach, vi } from 'vitest';
import type { QuitDraftCheck, QuitDraftReply } from './generated/lifecycle';
import { DraftGuardProvider, useDraftGuard } from './DraftGuard';

vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn().mockResolvedValue(undefined) }));

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(invoke).mockResolvedValue(true);
  vi.mocked(listen).mockResolvedValue(() => {});
});
afterEach(() => vi.useRealTimers());

function Draft({
  id,
  dirty,
  uncertain = false,
  subjects,
}: {
  id: string;
  dirty: boolean;
  uncertain?: boolean;
  subjects?: string;
}) {
  useDraftGuard(id, dirty, uncertain, subjects);
  return null;
}

test('reports the aggregate draft and uncertain state to the native lifecycle guard', async () => {
  Object.defineProperty(window, '__TAURI_INTERNALS__', { value: {}, configurable: true });
  const view = render(
    <DraftGuardProvider>
      <Draft id="one" dirty />
      <Draft id="two" dirty uncertain />
    </DraftGuardProvider>,
  );

  await waitFor(() =>
    expect(invoke).toHaveBeenLastCalledWith('set_draft_state', {
      request: { hasDraft: true, uncertain: true, generation: expect.any(Number) },
    }),
  );

  view.rerender(
    <DraftGuardProvider>
      <Draft id="one" dirty={false} />
      <Draft id="two" dirty={false} />
    </DraftGuardProvider>,
  );
  await waitFor(() =>
    expect(invoke).toHaveBeenLastCalledWith('set_draft_state', {
      request: { hasDraft: false, uncertain: false, generation: expect.any(Number) },
    }),
  );
});

// The platform event is the production native quit seam, not a UI-only quit controller.
test('acknowledged quit freeze blocks already-dirty edits, new owners, portal input and submit shortcuts until release', async () => {
  let request!: (event: { payload: { attempt: number; check: number; action: string } }) => void;
  vi.mocked(listen).mockImplementation(async (_event, callback) => {
    request = callback as typeof request;
    return () => {};
  });
  render(
    <DraftGuardProvider>
      <EditableDrafts />
    </DraftGuardProvider>,
  );
  const field = screen.getByLabelText('Existing draft') as HTMLInputElement;
  field.focus();
  field.setSelectionRange(3, 3);
  await act(async () => request({ payload: { attempt: 1, check: 1, action: 'freeze' } }));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith(
      'acknowledge_quit_drafts',
      expect.objectContaining({ request: expect.objectContaining({ attempt: 1, check: 1, frozen: true }) }),
    ),
  );
  await userEvent.type(field, 'new edit');
  await userEvent.click(screen.getByRole('button', { name: 'Another draft', hidden: true }));
  await userEvent.type(screen.getByLabelText('Portal draft'), 'portal edit');
  fireEvent.keyDown(window, { key: 'Enter', metaKey: true });
  expect(field).toHaveValue('Already dirty');
  expect(screen.getByLabelText('Portal draft')).toHaveValue('Portal dirty');
  expect(screen.queryByLabelText('New owner')).not.toBeInTheDocument();
  expect(screen.getByText('Submitted: 0')).toBeInTheDocument();
  await act(async () => request({ payload: { attempt: 1, check: 2, action: 'release' } }));
  expect(field).toHaveFocus();
  expect(field.selectionStart).toBe(3);
  await userEvent.type(field, 'allowed');
  expect(field.value).toContain('allowed');
});

function EditableDrafts() {
  const [text, setText] = useState('Already dirty');
  const [portal, setPortal] = useState('Portal dirty');
  const [another, setAnother] = useState(false);
  const [submitted, setSubmitted] = useState(0);
  useDraftGuard('existing', true);
  useDraftGuard('portal', true);
  useDraftGuard('another', another);
  useEffect(() => {
    const submit = (event: KeyboardEvent) => {
      if (event.metaKey && event.key === 'Enter') setSubmitted((n) => n + 1);
    };
    window.addEventListener('keydown', submit);
    return () => window.removeEventListener('keydown', submit);
  }, []);
  return (
    <>
      <input aria-label="Existing draft" value={text} onChange={(e) => setText(e.target.value)} />
      <button onClick={() => setAnother(true)}>Another draft</button>
      {another && <input aria-label="New owner" />}
      <p>Submitted: {submitted}</p>
      {createPortal(
        <input aria-label="Portal draft" value={portal} onChange={(e) => setPortal(e.target.value)} />,
        document.body,
      )}
    </>
  );
}

function quitEvents() {
  let send!: (event: { payload: QuitDraftCheck }) => void;
  vi.mocked(listen).mockImplementation(async (_event, callback) => {
    send = callback as typeof send;
    return () => {};
  });
  return (attempt: number, check: number, action: QuitDraftCheck['action']) =>
    act(async () => {
      send({ payload: { attempt, check, action } });
    });
}
function lastReply() {
  return (
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === 'acknowledge_quit_drafts')
      .at(-1)?.[1] as { request: QuitDraftReply } | undefined
  )?.request;
}

test('owner and uncertainty-subject changes advance the frozen snapshot even when aggregate flags do not change', async () => {
  const send = quitEvents();
  const view = render(
    <DraftGuardProvider>
      <Draft id="one" dirty uncertain subjects="one pending operation" />
    </DraftGuardProvider>,
  );
  await send(1, 1, 'freeze');
  await waitFor(() => expect(lastReply()?.frozen).toBe(true));
  const confirmed = lastReply()!.state;
  view.rerender(
    <DraftGuardProvider>
      <Draft id="one" dirty uncertain subjects="one pending operation" />
      <Draft id="two" dirty uncertain />
    </DraftGuardProvider>,
  );
  await send(1, 2, 'reconcile');
  await waitFor(() => expect(lastReply()?.check).toBe(2));
  const addedOwner = lastReply()!.state;
  expect(addedOwner).toMatchObject({ hasDraft: true, uncertain: true });
  expect(addedOwner.generation).toBeGreaterThan(confirmed.generation);
  view.rerender(
    <DraftGuardProvider>
      <Draft id="one" dirty uncertain subjects="two pending operations" />
      <Draft id="two" dirty uncertain />
    </DraftGuardProvider>,
  );
  await send(1, 3, 'reconcile');
  await waitFor(() => expect(lastReply()?.check).toBe(3));
  expect(lastReply()!.state.generation).toBeGreaterThan(addedOwner.generation);
  expect(lastReply()!.state).toMatchObject({ hasDraft: true, uncertain: true });
  expect(JSON.stringify(lastReply())).not.toContain('pending operation');
  await send(1, 4, 'release');
});

test('release beats a delayed acknowledgement and a stale release cannot unfreeze a newer attempt', async () => {
  const send = quitEvents();
  let flush!: () => void;
  const delayed = new Promise<void>((resolve) => {
    flush = resolve;
  });
  vi.mocked(invoke).mockImplementation((command) => (command === 'set_draft_state' ? delayed : Promise.resolve(true)));
  render(
    <DraftGuardProvider>
      <EditableDrafts />
    </DraftGuardProvider>,
  );
  await send(1, 1, 'freeze');
  await send(1, 2, 'release');
  await send(2, 3, 'freeze');
  await send(1, 4, 'release');
  await act(async () => {
    flush();
  });
  await waitFor(() => expect(lastReply()?.attempt).toBe(2));
  const replies = vi
    .mocked(invoke)
    .mock.calls.filter(([command]) => command === 'acknowledge_quit_drafts')
    .map(([, args]) => (args as { request: QuitDraftReply }).request);
  expect(replies.find((reply) => reply.attempt === 1)?.frozen).toBe(false);
  expect(replies.find((reply) => reply.attempt === 2)?.frozen).toBe(true);
  await userEvent.type(screen.getByLabelText('Existing draft'), 'blocked');
  expect(screen.getByLabelText('Existing draft')).toHaveValue('Already dirty');
  await send(2, 5, 'release');
});

test('a missing coordinator releases the freeze within its lease and an expired attempt can never approve', async () => {
  vi.useFakeTimers();
  const send = quitEvents();
  vi.mocked(invoke).mockImplementation((command) =>
    command === 'acknowledge_quit_drafts' ? Promise.reject(new Error('ack response lost')) : Promise.resolve(true),
  );
  render(
    <DraftGuardProvider>
      <EditableDrafts />
    </DraftGuardProvider>,
  );
  await send(1, 1, 'freeze');
  await act(async () => {
    await vi.advanceTimersByTimeAsync(4000);
  });
  await send(1, 0, 'renew');
  await act(async () => {
    await vi.advanceTimersByTimeAsync(4000);
  });
  expect(screen.getByRole('status')).toHaveTextContent('editing is disabled');
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1001);
  });
  expect(screen.queryByRole('status')).not.toBeInTheDocument();
  await send(1, 2, 'reconcile');
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1);
  });
  expect(lastReply()).toMatchObject({ attempt: 1, check: 2, frozen: false });
  await send(1, 3, 'freeze');
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1);
  });
  expect(lastReply()?.frozen).toBe(false);
  expect(screen.queryByRole('status')).not.toBeInTheDocument();
});

test('portals inserted after acknowledgement are inert and cannot edit while stopping', async () => {
  const send = quitEvents();
  render(
    <DraftGuardProvider>
      <EditableDrafts />
    </DraftGuardProvider>,
  );
  await send(1, 1, 'freeze');
  await waitFor(() => expect(lastReply()?.frozen).toBe(true));
  const latePortal = document.createElement('div');
  const field = document.createElement('input');
  field.value = 'Retained portal';
  latePortal.append(field);
  document.body.append(latePortal);
  try {
    await waitFor(() => expect(latePortal.inert).toBe(true));
    await userEvent.type(field, 'blocked');
    expect(field.value).toBe('Retained portal');
    await send(1, 2, 'release');
    expect(latePortal.inert).not.toBe(true);
  } finally {
    latePortal.remove();
  }
});

test('a freshly loaded page replies with a newer state than every page before it, with and without a new draft', async () => {
  let previous = 0;
  let loaded = Date.now();
  const clock = vi.spyOn(Date, 'now');
  for (const dirty of [false, true, false]) {
    // A reload evaluates the module again, so nothing the earlier page counted survives.
    vi.resetModules();
    clock.mockReturnValue((loaded += 1000));
    const page = await import('./DraftGuard');
    const PageDraft = ({ dirty }: { dirty: boolean }) => {
      page.useDraftGuard('draft', dirty);
      return null;
    };
    const tree = (dirty: boolean) => (
      <page.DraftGuardProvider>
        <PageDraft dirty={dirty} />
      </page.DraftGuardProvider>
    );
    const send = quitEvents();
    vi.mocked(invoke).mockClear();
    const view = render(tree(dirty));
    await send(1, 1, 'freeze');
    await waitFor(() => expect(lastReply()?.frozen).toBe(true));
    expect(lastReply()!.state.hasDraft).toBe(dirty);
    expect(lastReply()!.state.generation).toBeGreaterThan(previous);
    await send(1, 2, 'release');
    for (let change = 0; change < 20; change++) view.rerender(tree(change % 2 === 0));
    await send(2, 3, 'freeze');
    await waitFor(() => expect(lastReply()?.attempt).toBe(2));
    previous = lastReply()!.state.generation;
    view.unmount();
  }
  clock.mockRestore();
});
