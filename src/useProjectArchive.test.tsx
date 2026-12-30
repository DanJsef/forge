import { deferred } from './test/deferred';
import { act, renderHook } from '@testing-library/react';
import { vi } from 'vitest';
import { type ForgeApi, UncertainOutcome } from './api';
import type { Project, ProjectMutation } from './generated/contracts';
import { useProjectArchive } from './useProjectArchive';

const project: Project = {
  id: 'atlas',
  prefix: 'AT',
  name: 'Atlas',
  revision: 'original',
  archived: false,
  created_at: '',
  updated_at: '',
};
function setup(initial = project) {
  const api = {
    archiveProject: vi.fn().mockResolvedValue({ project: { ...project, archived: true }, changed: true }),
    restoreProject: vi.fn().mockResolvedValue({ project, changed: true }),
  } as unknown as ForgeApi;
  const refreshProject = vi.fn().mockReturnValue({ readVersion: 2, result: Promise.resolve(true) });
  return {
    api,
    refreshProject,
    ...renderHook(
      ({ current, readVersion }) => useProjectArchive({ project: current, api, refreshProject, readVersion }),
      { initialProps: { current: initial, readVersion: 1 } },
    ),
  };
}

test('archive requires review, cancellation sends nothing, and sending exclusively protects the original request', async () => {
  const { result, api } = setup();
  await act(async () => result.current.confirmArchive());
  expect(api.archiveProject).not.toHaveBeenCalled();
  act(() => result.current.reviewArchive());
  expect(result.current.confirming).toBe(true);
  act(() => result.current.cancelArchive());
  expect(result.current.confirming).toBe(false);
  expect(api.archiveProject).not.toHaveBeenCalled();
  const write = deferred<ProjectMutation>();
  vi.mocked(api.archiveProject).mockImplementationOnce(() => write.promise);
  act(() => result.current.reviewArchive());
  let sending!: Promise<void>;
  act(() => {
    sending = result.current.confirmArchive();
  });
  expect(result.current.protectExit).toBe(true);
  expect(result.current.canArchive).toBe(false);
  expect(result.current.canRestore).toBe(false);
  act(() => {
    void result.current.confirmArchive();
    void result.current.restore();
    void result.current.retry();
  });
  expect(api.archiveProject).toHaveBeenCalledTimes(1);
  expect(api.restoreProject).not.toHaveBeenCalled();
  expect(api.archiveProject).toHaveBeenCalledWith({
    prefix: 'AT',
    expected_revision: 'original',
    request_key: expect.any(String),
  });
  await act(async () => {
    write.reject(new UncertainOutcome());
    await sending;
  });
  expect(result.current.protectExit).toBe(true);
  expect(result.current.canRetry).toBe(true);
  expect(result.current.message).toContain('Archive request');
});

test('confirmation ends write recovery before reading current state, and failed refresh retries only reads', async () => {
  const { result, api, refreshProject } = setup();
  const read = deferred<boolean>();
  refreshProject
    .mockReturnValueOnce({ readVersion: 2, result: read.promise })
    .mockReturnValueOnce({ readVersion: 3, result: Promise.resolve(false) })
    .mockReturnValueOnce({ readVersion: 4, result: Promise.resolve(true) });
  act(() => result.current.reviewArchive());
  let completion!: Promise<void>;
  act(() => {
    completion = result.current.confirmArchive();
  });
  await act(async () => {
    await Promise.resolve();
  });
  expect(refreshProject).toHaveBeenCalledTimes(1);
  expect(result.current.protectExit).toBe(false);
  expect(result.current.canArchive).toBe(false);
  expect(result.current.canRetry).toBe(false);
  expect(result.current.message).toContain('confirmed');
  await act(async () => {
    read.resolve(false);
    await completion;
  });
  expect(result.current.canRetryRefresh).toBe(true);
  expect(result.current.message).toContain('current project state is unavailable');
  await act(async () => {
    await result.current.retry();
    await result.current.restore();
  });
  act(() => result.current.reviewArchive());
  expect(result.current.confirming).toBe(false);
  await act(async () => result.current.retryRefresh());
  expect(result.current.canRetryRefresh).toBe(true);
  await act(async () => result.current.retryRefresh());
  expect(result.current.canArchive).toBe(true);
  expect(api.archiveProject).toHaveBeenCalledTimes(1);
  expect(api.restoreProject).not.toHaveBeenCalled();
  expect(refreshProject).toHaveBeenCalledTimes(3);
});

test('revision conflict releases write protection but gates fresh actions until current state is read', async () => {
  const { result, api, refreshProject, rerender } = setup();
  vi.mocked(api.archiveProject).mockRejectedValueOnce({ code: 'revision_conflict', message: 'Revision changed.' });
  const read = deferred<boolean>();
  refreshProject.mockReturnValueOnce({ readVersion: 2, result: read.promise });
  act(() => result.current.reviewArchive());
  let completion!: Promise<void>;
  act(() => {
    completion = result.current.confirmArchive();
  });
  await act(async () => {
    await Promise.resolve();
  });
  expect(refreshProject).toHaveBeenCalledTimes(1);
  expect(result.current.protectExit).toBe(false);
  expect(result.current.canArchive).toBe(false);
  expect(result.current.canRetry).toBe(false);
  await act(async () => {
    read.resolve(false);
    await completion;
  });
  expect(result.current.canRetryRefresh).toBe(true);
  rerender({ current: { ...project, revision: 'current' }, readVersion: 2 });
  expect(result.current.canArchive).toBe(true);
  await act(async () => result.current.confirmArchive());
  expect(api.archiveProject).toHaveBeenCalledTimes(1);
  act(() => result.current.reviewArchive());
  await act(async () => result.current.confirmArchive());
  const calls = vi.mocked(api.archiveProject).mock.calls;
  expect(calls[1][0].request_key).not.toBe(calls[0][0].request_key);
  expect(calls[1][0].expected_revision).toBe('current');
});

test.each(['archive', 'restore'] as const)(
  '%s recovery preserves the exact original request across repeated uncertainty and opposite committed states',
  async (kind) => {
    const initial = { ...project, archived: kind === 'restore' };
    const { result, rerender, api, refreshProject } = setup(initial);
    const mutation = vi.mocked(kind === 'archive' ? api.archiveProject : api.restoreProject);
    mutation.mockRejectedValueOnce(new UncertainOutcome()).mockRejectedValueOnce(new UncertainOutcome());
    if (kind === 'archive') act(() => result.current.reviewArchive());
    await act(async () => (kind === 'archive' ? result.current.confirmArchive() : result.current.restore()));
    const original = mutation.mock.calls[0][0];
    rerender({ current: { ...initial, archived: !initial.archived, revision: 'external' }, readVersion: 7 });
    expect(result.current.canArchive).toBe(false);
    expect(result.current.canRestore).toBe(false);
    expect(result.current.message).toContain(kind === 'archive' ? 'Archive request' : 'Restore request');
    expect(result.current.protectExit).toBe(true);
    act(() => result.current.reviewArchive());
    await act(async () => {
      await result.current.confirmArchive();
      await result.current.restore();
    });
    expect(mutation).toHaveBeenCalledTimes(1);
    await act(async () => result.current.retry());
    expect(result.current.canRetry).toBe(true);
    expect(result.current.protectExit).toBe(true);
    const write = deferred<ProjectMutation>();
    mutation.mockImplementationOnce(() => write.promise);
    let retry!: Promise<void>;
    act(() => {
      retry = result.current.retry();
      void result.current.retry();
    });
    expect(result.current.canRetry).toBe(false);
    expect(result.current.protectExit).toBe(true);
    expect(mutation).toHaveBeenCalledTimes(3);
    expect(mutation.mock.calls[1][0]).toEqual(original);
    expect(mutation.mock.calls[2][0]).toEqual(original);
    await act(async () => {
      write.resolve({ project: initial, changed: true });
      await retry;
    });
    expect(refreshProject).toHaveBeenCalledTimes(1);
    expect(result.current.protectExit).toBe(false);
  },
);

test.each(['archive', 'restore'] as const)(
  'definite %s failure releases the request and a later deliberate submission has a fresh key',
  async (kind) => {
    const { result, api } = setup({ ...project, archived: kind === 'restore' });
    const mutation = vi.mocked(kind === 'archive' ? api.archiveProject : api.restoreProject);
    mutation.mockRejectedValueOnce({ code: 'invalid_input', message: 'Could not write.' });
    if (kind === 'archive') act(() => result.current.reviewArchive());
    await act(async () => (kind === 'archive' ? result.current.confirmArchive() : result.current.restore()));
    expect(result.current.protectExit).toBe(false);
    expect(result.current.canRetry).toBe(false);
    expect(result.current.message).toBe('Could not write.');
    if (kind === 'archive') act(() => result.current.reviewArchive());
    await act(async () => (kind === 'archive' ? result.current.confirmArchive() : result.current.restore()));
    expect(mutation.mock.calls[1][0].request_key).not.toBe(mutation.mock.calls[0][0].request_key);
  },
);

test('independent Projects retain action availability while another request is unresolved', async () => {
  const first = setup();
  const second = setup({ ...project, id: 'beta', prefix: 'BT' });
  vi.mocked(first.api.archiveProject).mockRejectedValueOnce(new UncertainOutcome());
  act(() => first.result.current.reviewArchive());
  await act(async () => first.result.current.confirmArchive());
  expect(first.result.current.canArchive).toBe(false);
  expect(second.result.current.canArchive).toBe(true);
  act(() => second.result.current.reviewArchive());
  await act(async () => second.result.current.confirmArchive());
  expect(second.api.archiveProject).toHaveBeenCalledWith({
    prefix: 'BT',
    expected_revision: 'original',
    request_key: expect.any(String),
  });
  expect(first.result.current.protectExit).toBe(true);
});

test('only an accepted read at or after the reconciliation trigger can release action gates', async () => {
  const { result, rerender, refreshProject } = setup();
  const read = deferred<boolean>();
  refreshProject.mockReturnValueOnce({ readVersion: 10, result: read.promise });
  act(() => result.current.reviewArchive());
  let completion!: Promise<void>;
  act(() => {
    completion = result.current.confirmArchive();
  });
  await act(async () => {
    await Promise.resolve();
  });
  rerender({ current: { ...project, revision: 'pre-confirmation' }, readVersion: 9 });
  expect(result.current.canArchive).toBe(false);
  await act(async () => {
    read.resolve(false);
    await completion;
  });
  expect(result.current.canRetryRefresh).toBe(true);
  rerender({ current: { ...project, revision: 'accepted' }, readVersion: 11 });
  expect(result.current.canArchive).toBe(true);
  expect(result.current.canRetryRefresh).toBe(false);
});

test('a changed committed revision invalidates unsubmitted review and requires fresh confirmation', async () => {
  const { result, rerender, api } = setup();
  act(() => result.current.reviewArchive());
  rerender({ current: { ...project, revision: 'changed' }, readVersion: 2 });
  expect(result.current.confirming).toBe(false);
  expect(result.current.canArchive).toBe(true);
  expect(result.current.message).toContain('Review');
  await act(async () => result.current.confirmArchive());
  expect(api.archiveProject).not.toHaveBeenCalled();
  act(() => result.current.reviewArchive());
  await act(async () => result.current.confirmArchive());
  expect(api.archiveProject).toHaveBeenCalledWith({
    prefix: 'AT',
    expected_revision: 'changed',
    request_key: expect.any(String),
  });
});
