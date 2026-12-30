import { createPreviewScenario } from './scenarios';

const scope = {
  parent_ref: 'PV-1',
  git: { repository: '/preview/atlas', starting_ref: 'main', feature_branch: 'feature/route-survey' },
};

test('adding to the queue requires current unblocked preparation, freezes settings/branch and notifies; ended work can be retained beside a new group', async () => {
  const { api, groupsApi: groups } = createPreviewScenario('work-group-preparation');
  let hints = 0;
  const unlisten = await groups.onInvalidated(() => {
    hints++;
  });
  await expect(groups.queue({ preparation_id: 'unknown' })).rejects.toThrow('Prepare a current');
  const invalid = await groups.prepareLaunch(
    { ...scope, git: { ...scope.git, feature_branch: 'main' } },
    'preview-confirmation',
    'preview-workflow-1',
  );
  await expect(groups.queue({ preparation_id: invalid.id })).rejects.toThrow('unblocked');
  const stale = await groups.prepareLaunch(scope, 'preview-confirmation', 'preview-workflow-1');
  const [settings] = await api.projectWorkflows('PV');
  await api.updateProjectExecutionSettings({
    project_prefix: 'PV',
    workflow_id: settings.id,
    request_key: 'preview-test-settings',
    expected_revision: settings.revision,
    workflow: settings.workflow,
  });
  await expect(groups.queue({ preparation_id: stale.id })).rejects.toThrow('current');
  const launch = await groups.prepareLaunch(scope, 'preview-confirmation', 'preview-workflow-1');
  const started = (await groups.queue({ preparation_id: launch.id }))!;
  expect(started.feature?.reference).toBe('feature/route-survey');
  expect(started.native.settings_revision).toBe('preview-settings-1-saved');
  expect(hints).toBe(1);
  started.assignments.length = 0;
  expect((await groups.currentGroups())[0]!.assignments.length).toBeGreaterThan(0);
  const again = await groups.prepareLaunch(scope, 'preview-confirmation', 'preview-workflow-1');
  await expect(groups.queue({ preparation_id: again.id })).rejects.toThrow('already owns the live work group');
  await groups.stopGroup({ group_id: started.id });
  const nextLaunch = await groups.prepareLaunch(scope, 'preview-confirmation', 'preview-workflow-1');
  const next = (await groups.queue({ preparation_id: nextLaunch.id }))!;
  expect(next.id).not.toBe(started.id);
  expect((await groups.retainedResults()).map((group) => group.id)).toEqual([started.id]);
  await groups.dismissResult({ group_id: started.id });
  expect(await groups.retainedResults()).toEqual([]);
  expect((await groups.currentGroups())[0]?.id).toBe(next.id);
  unlisten();
});

test('messages enforce target/revision and ended input, inspection validates pages and unsupported actions fail closed', async () => {
  const { groupsApi: groups } = createPreviewScenario('work-group-active');
  const group = (await groups.currentGroups())[0]!;
  const target = { group_id: group.id, assignment_id: group.assignment!.id };
  await expect(groups.sendMessage({ target, expected_input_revision: 0, message: 'stale' })).rejects.toThrow(
    'not admissible',
  );
  await expect(
    groups.sendMessage({
      target: { ...target, assignment_id: 'unknown' },
      expected_input_revision: 1,
      message: 'wrong',
    }),
  ).rejects.toThrow('Unknown');
  await expect(groups.inspectAssignment({ target, offset: -1, limit: 50 })).rejects.toThrow('Unsupported');
  await expect(groups.dismissResult({ group_id: group.id })).rejects.toThrow('Only ended');
  await expect(groups.authorizeAttempt({ target, expected_input_revision: 1 })).rejects.toThrow(
    'Fixture run does not need attention.',
  );
  const updated = await groups.sendMessage({ target, expected_input_revision: 1, message: 'One admission' });
  expect(updated.revision).toBe(2);
  expect(updated.assignment!.input_revision).toBe(2);
  expect(updated.assignment!.conversation).toEqual([]);
  const sent = await groups.inspectAssignment({ target, offset: null, limit: 1 });
  expect(sent.assignment.conversation[0].text).toBe('One admission');
  await expect(groups.sendMessage({ target, expected_input_revision: 1, message: 'One admission' })).rejects.toThrow(
    'not admissible',
  );
  const second = await groups.sendMessage({ target, expected_input_revision: 2, message: 'One admission' });
  expect(second.assignment!.steering_messages.map((message) => message.revision)).toEqual([2, 3]);
  expect(new Set(second.assignment!.steering_messages.map((message) => message.id)).size).toBe(2);
  expect(second.assignment!.steering_messages.map((message) => message.state)).toEqual(['accepted', 'accepted']);
  await groups.stopGroup({ group_id: group.id });
  await expect(groups.sendMessage({ target, expected_input_revision: 3, message: 'Ended' })).rejects.toThrow(
    'not admissible',
  );
  const page = await groups.inspectAssignment({ target, offset: 1, limit: 1 });
  expect(page.total).toBe(4);
  expect(page.assignment.conversation).toHaveLength(1);
  expect(page.assignment.root).toBe('exited');
});

test('a superseded preparation identity cannot start a different branch', async () => {
  const { groupsApi: groups } = createPreviewScenario('work-group-preparation');
  const first = await groups.prepareLaunch(scope, 'preview-confirmation', 'preview-workflow-1');
  const second = await groups.prepareLaunch(
    { ...scope, git: { ...scope.git, feature_branch: 'feature/new-route' } },
    'preview-confirmation',
    'preview-workflow-1',
  );
  await expect(groups.queue({ preparation_id: first.id })).rejects.toThrow('Prepare a current');
  expect(await groups.currentGroups()).toEqual([]);
  const started = (await groups.queue({ preparation_id: second.id }))!;
  expect(started.feature?.reference).toBe('feature/new-route');
  expect(started.preparation_id).toBe(second.id);
  const reset = createPreviewScenario('work-group-preparation');
  expect((await reset.groupsApi.prepareLaunch(scope, 'preview-confirmation', 'preview-workflow-1')).id).toBe(first.id);
});

test('conversation and diagnostic pages have independent retained offsets', async () => {
  const { groupsApi: groups } = createPreviewScenario('work-group-active');
  const group = (await groups.currentGroups())[0]!;
  const target = { group_id: group.id, assignment_id: group.assignment!.id };
  const conversation = await groups.inspectAssignment({ target, offset: null, limit: 1, conversation_only: true });
  expect(conversation.assignment.conversation[0].kind).toBe('assistant');
  expect(conversation.total).toBe(1);
  expect(conversation.offset).toBe(0);
  const logs = await groups.inspectAssignment({ target, offset: null, limit: 1, conversation_only: false });
  expect(logs.assignment.conversation[0].kind).toBe('tool_ended');
  expect(logs.total).toBeGreaterThan(conversation.total);
  expect(logs.offset).toBe(logs.total - 1);
});

test('dismissing a successor does not restore continuation ownership to its source', async () => {
  const { groupsApi: groups } = createPreviewScenario('work-group-stopped');
  const target = { group_id: (await groups.currentGroups())[0]!.id };
  const expected = await groups.inspectRetainedWork(target);
  const successor = await groups.continueRetainedWork({ target, expected });
  await groups.stopGroup({ group_id: successor.id });
  await groups.dismissResult({ group_id: successor.id });
  expect((await groups.inspectRetainedWork(target)).problems).not.toEqual([]);
  await expect(groups.continueRetainedWork({ target, expected })).rejects.toThrow('Unavailable');
});
