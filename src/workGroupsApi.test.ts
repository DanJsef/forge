import { afterEach, expect, test, vi } from 'vitest';
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { workGroupsApi } from './api';

afterEach(() => {
  vi.useRealTimers();
  vi.clearAllMocks();
});

test('maps generated live targets unchanged and registers one invalidation event seam', async () => {
  vi.mocked(invoke).mockResolvedValue(null);
  await workGroupsApi.prepareLaunch({ parent_ref: 'FG-1', git: null }, 'confirmation', 'workflow-1');
  expect(invoke).toHaveBeenLastCalledWith('prepare_work_group_launch', {
    request: { parent_ref: 'FG-1', git: null },
    confirmation: 'confirmation',
    workflowId: 'workflow-1',
  });
  await workGroupsApi.releaseConfirmation('old-confirmation');
  expect(invoke).toHaveBeenLastCalledWith('release_work_group_confirmation', { confirmation: 'old-confirmation' });
  await workGroupsApi.queue({ preparation_id: 'prep-1' });
  expect(invoke).toHaveBeenLastCalledWith('queue_work_group', { request: { preparation_id: 'prep-1' } });
  await workGroupsApi.editQueued({ preparation_id: 'prep-2' });
  expect(invoke).toHaveBeenLastCalledWith('edit_queued_work_group', { request: { preparation_id: 'prep-2' } });
  await workGroupsApi.moveQueued('FG', 'FG-2', 'FG-1');
  expect(invoke).toHaveBeenLastCalledWith('move_queued_work_group', {
    projectPrefix: 'FG',
    ticketRef: 'FG-2',
    before: 'FG-1',
  });
  await workGroupsApi.removeQueued('FG', 'FG-2');
  expect(invoke).toHaveBeenLastCalledWith('remove_queued_work_group', { projectPrefix: 'FG', ticketRef: 'FG-2' });
  await workGroupsApi.workGroupQueue('FG');
  expect(invoke).toHaveBeenLastCalledWith('work_group_queue', { projectPrefix: 'FG' });
  await workGroupsApi.setWorkGroupLimit('FG', 2);
  expect(invoke).toHaveBeenLastCalledWith('set_work_group_limit', { projectPrefix: 'FG', limit: 2 });
  await workGroupsApi.setAnswerWindow('FG', 0);
  expect(invoke).toHaveBeenLastCalledWith('set_answer_window', { projectPrefix: 'FG', minutes: 0 });
  await workGroupsApi.setWorkGroupQueueHeld('FG', true);
  expect(invoke).toHaveBeenLastCalledWith('set_work_group_queue_held', { projectPrefix: 'FG', held: true });
  await workGroupsApi.reconcileStart({ preparation_id: 'prep-1' });
  expect(invoke).toHaveBeenLastCalledWith('reconcile_work_group_start', { request: { preparation_id: 'prep-1' } });
  await workGroupsApi.currentGroups();
  expect(invoke).toHaveBeenLastCalledWith('current_work_groups');
  await workGroupsApi.retainedResults();
  expect(invoke).toHaveBeenLastCalledWith('retained_work_group_results');
  await workGroupsApi.unreadableGroups();
  expect(invoke).toHaveBeenLastCalledWith('unreadable_work_groups');
  await workGroupsApi.inspectAssignment({
    target: { group_id: 'group-1', assignment_id: 'pass-2' },
    offset: 50,
    limit: 50,
  });
  expect(invoke).toHaveBeenLastCalledWith('inspect_work_group_assignment', {
    request: { target: { group_id: 'group-1', assignment_id: 'pass-2' }, offset: 50, limit: 50 },
  });
  await workGroupsApi.assignmentChanges({ group_id: 'group-1', assignment_id: 'pass-2' });
  expect(invoke).toHaveBeenLastCalledWith('work_group_assignment_changes', {
    request: { group_id: 'group-1', assignment_id: 'pass-2' },
  });
  await workGroupsApi.dismissResult({ group_id: 'ended-group' });
  expect(invoke).toHaveBeenLastCalledWith('dismiss_work_group_result', { request: { group_id: 'ended-group' } });
  await workGroupsApi.stopGroup({ group_id: 'group-1' });
  expect(invoke).toHaveBeenLastCalledWith('stop_work_group', { request: { group_id: 'group-1' } });
  await workGroupsApi.pauseGroup({ group_id: 'group-1' });
  expect(invoke).toHaveBeenLastCalledWith('pause_work_group', { request: { group_id: 'group-1' } });
  await workGroupsApi.resumeGroup({ group_id: 'group-1' });
  expect(invoke).toHaveBeenLastCalledWith('resume_work_group', { request: { group_id: 'group-1' } });
  const target = { group_id: 'group-1', assignment_id: 'agent-1' };
  await workGroupsApi.pauseAssignment({ target, expected_input_revision: 2 });
  expect(invoke).toHaveBeenLastCalledWith('pause_work_group_assignment', {
    request: { target, expected_input_revision: 2 },
  });
  await workGroupsApi.chooseOutcome({ target, expected_input_revision: 2, outcome: 'approved', note: 'Flake.' });
  expect(invoke).toHaveBeenLastCalledWith('choose_work_group_outcome', {
    request: { target, expected_input_revision: 2, outcome: 'approved', note: 'Flake.' },
  });
  await workGroupsApi.resumeAssignment({ target, expected_input_revision: 3, message: '' });
  expect(invoke).toHaveBeenLastCalledWith('resume_work_group_assignment', {
    request: { target, expected_input_revision: 3, message: '' },
  });
  await workGroupsApi.authorizeAttempt({
    target: { group_id: 'group-1', assignment_id: 'pass-failed' },
    expected_input_revision: 2,
  });
  expect(invoke).toHaveBeenLastCalledWith('authorize_work_group_attempt', {
    request: { target: { group_id: 'group-1', assignment_id: 'pass-failed' }, expected_input_revision: 2 },
  });
  const hint = vi.fn();
  await workGroupsApi.onInvalidated(hint);
  expect(listen).toHaveBeenCalledWith('forge://work-group', hint);
});

test('a lost attempt acknowledgement becomes uncertainty without a second invocation', async () => {
  vi.useFakeTimers();
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  const result = workGroupsApi.authorizeAttempt({
    target: { group_id: 'live', assignment_id: 'failed-pass' },
    expected_input_revision: 1,
  });
  const rejected = expect(result).rejects.toThrow(/^Live command response timed out; do not blindly retry\.$/);
  await vi.advanceTimersByTimeAsync(10_000);
  await rejected;
  expect(invoke).toHaveBeenCalledTimes(1);
});

test('a lost Add to queue acknowledgement becomes uncertainty without a second invocation', async () => {
  vi.useFakeTimers();
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  const result = workGroupsApi.queue({ preparation_id: 'prep-unknown' });
  const rejected = expect(result).rejects.toThrow(/^Live command response timed out; do not blindly retry\.$/);
  await vi.advanceTimersByTimeAsync(10_000);
  await rejected;
  expect(invoke).toHaveBeenCalledTimes(1);
});
