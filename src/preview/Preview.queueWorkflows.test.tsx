import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { vi } from 'vitest';
import { App } from '../App';
import { createPreviewScenario } from './scenarios';

async function openQueue(scenario = 'work-groups-queue-workflows') {
  const preview = createPreviewScenario(scenario);
  render(<App api={preview.api} groupsApi={preview.groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /^Work groups/ }));
  await screen.findByRole('list', { name: 'Queued work groups' });
  return preview;
}
const panel = () => screen.getByRole('region', { name: 'Queue' });
const rows = () => within(panel()).getAllByRole('listitem');
async function openAdd() {
  await userEvent.click(within(panel()).getByRole('button', { name: 'Queue work group' }));
  const dialog = await screen.findByRole('dialog', { name: 'Queue work group' });
  await userEvent.click(await within(dialog).findByRole('option', { name: /PV-10 ·/ }));
  return dialog;
}
async function openEdit(ref: string) {
  await userEvent.click(within(panel()).getByRole('button', { name: `Actions for ${ref}` }));
  await userEvent.click(screen.getByRole('menuitem', { name: 'Edit' }));
  return screen.findByRole('dialog', { name: 'Edit queued work group' });
}
const field = (dialog: HTMLElement) => within(dialog).getByRole('combobox', { name: 'Workflow' });
async function press(dialog: HTMLElement, name: string) {
  const button = within(dialog).getByRole('button', { name });
  await waitFor(() => expect(button).toBeEnabled());
  await userEvent.click(button);
}

test('the dialog offers the workflows with the default selected, and the entry names the chosen one', async () => {
  const { groupsApi } = await openQueue();
  const prepare = vi.spyOn(groupsApi, 'prepareLaunch');
  const dialog = await openAdd();
  expect(field(dialog)).toHaveDisplayValue('Standard · default');
  expect(
    within(field(dialog))
      .getAllByRole('option')
      .map((option) => option.textContent),
  ).toEqual(['Standard · default', 'Large feature with a design review', 'Small fix']);
  await userEvent.selectOptions(field(dialog), 'Small fix');
  await press(dialog, 'Add to queue');
  await waitFor(() => expect(rows()).toHaveLength(4));
  expect(rows()[3]).toHaveTextContent('PV-10Prepare the expeditionWorkflow: Small fix');
  // The setup check covered the chosen workflow.
  expect(prepare.mock.calls[0][2]).toBe('preview-workflow-3');
});

test('a new name and a new default reach the entries and the dialog, and entries keep their workflow', async () => {
  const { api } = await openQueue();
  const request = { project_prefix: 'PV', workflow_id: 'preview-workflow-2' };
  await api.renameWorkflow({ ...request, request_key: 'rename', name: 'Large' });
  await api.makeDefaultWorkflow({ ...request, request_key: 'default' });
  await waitFor(() => expect(rows()[1]).toHaveTextContent(/PV-42.*Workflow: Large$/));
  expect(rows()[0]).toHaveTextContent(/Workflow: Standard/);
  const dialog = await openAdd();
  expect(field(dialog)).toHaveDisplayValue('Large · default');
});

test('with one workflow the dialog has no choice and entries name none', async () => {
  const { groupsApi } = await openQueue('work-groups-queue-over');
  const dialog = await openAdd();
  expect(within(dialog).queryByRole('combobox', { name: 'Workflow' })).toBeNull();
  await press(dialog, 'Add to queue');
  await waitFor(() => expect(rows()).toHaveLength(4));
  expect(panel()).not.toHaveTextContent('Workflow');
  expect((await groupsApi.workGroupQueue('PV')).entries[3].workflow_id).toBe('preview-workflow-1');
});

test('Edit shows the entry’s own workflow, and changing it keeps the place', async () => {
  await openQueue();
  const dialog = await openEdit('PV-42');
  expect(field(dialog)).toHaveDisplayValue('Large feature with a design review');
  await userEvent.selectOptions(field(dialog), 'Small fix');
  await press(dialog, 'Save');
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  await waitFor(() => expect(rows()[1]).toHaveTextContent(/PV-42.*Workflow: Small fix/));
});

test('a workflow that is gone is refused, and another must be chosen', async () => {
  const { groupsApi } = await openQueue();
  const dialog = await openAdd();
  await userEvent.selectOptions(field(dialog), 'Small fix');
  const message = 'That workflow does not exist in this project. Choose another workflow.';
  vi.spyOn(groupsApi, 'prepareLaunch').mockRejectedValueOnce({ code: 'not_found', message });
  const read = groupsApi.workGroupQueue;
  vi.spyOn(groupsApi, 'workGroupQueue').mockImplementation(async (prefix) => {
    const queue = await read(prefix);
    return { ...queue, workflows: queue.workflows.filter(({ name }) => name !== 'Small fix') };
  });
  await press(dialog, 'Add to queue');
  expect(await within(dialog).findByRole('alert')).toHaveTextContent(message);
  // The next read of the queue no longer offers it, and nothing is chosen in its place.
  await groupsApi.moveQueued('PV', 'PV-41', null);
  await waitFor(() => expect(field(dialog)).toHaveDisplayValue('Choose a workflow'));
  expect(within(dialog).getByRole('button', { name: 'Add to queue' })).toBeDisabled();
  await userEvent.selectOptions(field(dialog), 'Standard · default');
  await press(dialog, 'Add to queue');
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
});

test('a queue that cannot be read says why nothing can be added', async () => {
  const { api, groupsApi } = createPreviewScenario('work-group-preparation');
  vi.spyOn(groupsApi, 'workGroupQueue').mockRejectedValue(new Error('Fixture queue unavailable.'));
  render(<App api={api} groupsApi={groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Queue work group' }));
  await userEvent.click(await screen.findByRole('option', { name: /PV-1 ·/ }));
  const dialog = screen.getByRole('dialog');
  expect(await within(dialog).findByRole('alert')).toHaveTextContent('Fixture queue unavailable.');
  expect(within(dialog).getByRole('button', { name: 'Add to queue' })).toBeDisabled();
});
