import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { vi } from 'vitest';
import { App } from '../App';
import { UncertainOutcome } from '../api';
import { DraftGuardProvider } from '../DraftGuard';
import { createPreviewScenario } from './scenarios';

async function openWorkflows(
  change?: (scenario: ReturnType<typeof createPreviewScenario>) => void,
  name = 'project-workflows',
) {
  const scenario = createPreviewScenario(name);
  const guard = vi.spyOn(scenario.draftTransport, 'setDraftState');
  change?.(scenario);
  render(
    <DraftGuardProvider transport={scenario.draftTransport}>
      <App api={scenario.api} groupsApi={scenario.groupsApi} gitApi={scenario.gitApi} />
    </DraftGuardProvider>,
  );
  await userEvent.click(await screen.findByRole('button', { name: 'Project settings' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Workflow' }));
  await screen.findByRole('region', { name: 'Workflow spine' });
  return { ...scenario, guard };
}
const switcher = () => screen.getByRole('combobox', { name: 'Workflow' });
const options = () =>
  within(switcher())
    .getAllByRole('option')
    .map((option) => option.textContent);
const shown = () => within(switcher()).getByRole<HTMLOptionElement>('option', { selected: true }).textContent;
const button = (name: string) => screen.getByRole('button', { name });
async function switchTo(name: RegExp) {
  await userEvent.selectOptions(switcher(), within(switcher()).getByRole('option', { name }));
  await screen.findByRole('region', { name: 'Workflow spine' });
}
/** Edits the shown workflow's Implement instructions. */
async function edit(value: string) {
  const spine = screen.getByRole('region', { name: 'Workflow spine' });
  await userEvent.click(within(spine).getByRole('button', { name: /^ImplementImplementer/ }));
  fireEvent.change(instructions(), { target: { value } });
}
/** The shown workflow's; the others stay mounted but hidden. */
const instructions = () => screen.getByRole('textbox', { name: 'Instructions' });
async function choose(action: string) {
  await userEvent.click(button('Workflow actions'));
  await userEvent.click(screen.getByRole('menuitem', { name: action }));
}
async function openNew() {
  await choose('New workflow');
  return screen.getByRole('dialog', { name: 'New workflow' });
}
async function openRename() {
  await choose('Rename');
  return screen.getByRole('dialog', { name: 'Rename workflow' });
}
async function submitName(dialog: HTMLElement, name: string) {
  const field = within(dialog).getByLabelText('Name');
  await userEvent.clear(field);
  if (name) await userEvent.type(field, name);
  await userEvent.click(within(dialog).getByRole('button', { name: 'Rename workflow' }));
}
/** The project is archived elsewhere while its settings are open. */
const archivedMeanwhile = { code: 'domain_restriction', message: 'Restore the project before changing it.' };

const thisProject = (dialog: HTMLElement) => within(dialog).getByRole('group', { name: 'This project' });
const optionNames = (element: HTMLElement) =>
  within(element)
    .getAllByRole('option')
    .map((option) => option.textContent);

test('the dropdown opens on the default and marks it and the workflows with unsaved edits', async () => {
  await openWorkflows();
  expect(options()).toEqual(['Standard · default', 'Large feature with a design review', 'Small fix']);
  expect(shown()).toBe('Standard · default');
  await switchTo(/Small fix/);
  expect(switcher()).toHaveFocus();
  await edit('Fix it quickly');
  expect(options()).toEqual(['Standard · default', 'Large feature with a design review', 'Small fix · unsaved']);
});

test('each workflow keeps its own unsaved edits, and Save and Discard act on the shown one', async () => {
  const { api, guard } = await openWorkflows();
  await edit('Standard draft');
  await switchTo(/Small fix/);
  await edit('Small draft');
  await switchTo(/Standard/);
  expect(instructions()).toHaveValue('Standard draft');
  await userEvent.click(button('Save workflow'));
  expect(await screen.findByRole('status')).toHaveTextContent('Execution settings saved');
  const saved = await api.projectWorkflows('PV');
  expect(saved.map(({ workflow }) => workflow.ticket[0].targets[0].target === 'Standard draft')).toEqual([
    true,
    false,
    false,
  ]);
  // The other workflow's edits still hold back quitting.
  expect(guard.mock.calls.at(-1)?.[0].hasDraft).toBe(true);
  await switchTo(/Small fix · unsaved/);
  expect(instructions()).toHaveValue('Small draft');
  await userEvent.click(button('Discard'));
  await waitFor(() => expect(guard.mock.calls.at(-1)?.[0].hasDraft).toBe(false));
  expect(options()).toEqual(['Standard · default', 'Large feature with a design review', 'Small fix']);
});

test('an uncertain save or a conflict in one workflow does not hold up another', async () => {
  const { api, guard } = await openWorkflows();
  const update = vi.spyOn(api, 'updateProjectExecutionSettings');
  await edit('Uncertain draft');
  update.mockRejectedValueOnce(new UncertainOutcome());
  await userEvent.click(button('Save workflow'));
  await screen.findByRole('button', { name: 'Retry same request' });

  await switchTo(/Large feature/);
  await edit('Conflicting draft');
  const [, large] = await api.projectWorkflows('PV');
  await api.updateProjectExecutionSettings({
    project_prefix: 'PV',
    workflow_id: large.id,
    request_key: 'elsewhere',
    expected_revision: large.revision,
    workflow: { ...large.workflow, preparation: [] },
  });
  await screen.findByRole('complementary', { name: 'Review current execution settings' });
  expect(button('Save workflow')).toBeDisabled();

  await switchTo(/Small fix/);
  await edit('Saved at once');
  await userEvent.click(button('Save workflow'));
  expect(await screen.findByRole('status')).toHaveTextContent('Execution settings saved');
  expect(guard.mock.calls.at(-1)?.[0]).toMatchObject({ hasDraft: true, uncertain: true });
  await switchTo(/Standard/);
  expect(button('Retry same request')).toBeEnabled();
});

test('New workflow copies the saved steps of its source, opens the copy and leaves the default alone', async () => {
  const { api } = await openWorkflows();
  await switchTo(/Small fix/);
  await edit('Not saved yet');
  const dialog = await openNew();
  const from = within(dialog).getByLabelText(/^Start from/);
  await userEvent.type(within(dialog).getByLabelText('Name'), 'Hotfix');
  await userEvent.selectOptions(from, within(thisProject(dialog)).getByRole('option', { name: 'Small fix' }));
  await userEvent.click(within(dialog).getByRole('button', { name: 'Create workflow' }));
  await waitFor(() => expect(shown()).toBe('Hotfix'));
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(switcher()).toHaveFocus();
  expect(options()).toEqual(expect.arrayContaining(['Standard · default', 'Small fix · unsaved', 'Hotfix']));
  const workflows = await api.projectWorkflows('PV');
  const named = (name: string) => workflows.find((workflow) => workflow.name === name)!;
  expect(named('Hotfix').workflow).toEqual(named('Small fix').workflow);
  expect(named('Hotfix').workflow.combined).toEqual([]);
  // The new workflow opens clean.
  expect(button('Discard')).toBeDisabled();
});

test('Start from lists each unarchived project’s workflows under its name and copies the chosen one', async () => {
  const { api } = await openWorkflows();
  const dialog = await openNew();
  const beacon = await within(dialog).findByRole('group', { name: 'Preview Beacon (BC)' });
  const from = within(dialog).getByLabelText(/^Start from/);
  expect(optionNames(from)[0]).toBe('Built-in workflow');
  expect(
    within(from)
      .getAllByRole<HTMLOptGroupElement>('group')
      .map((group) => group.label),
  ).toEqual(['This project', 'Preview Beacon (BC)']);
  expect(optionNames(thisProject(dialog))).toEqual(['Standard', 'Large feature with a design review', 'Small fix']);
  expect(optionNames(beacon)).toEqual(['Standard', 'Small fix']);

  await userEvent.type(within(dialog).getByLabelText('Name'), 'Beacon fix');
  await userEvent.selectOptions(from, within(beacon).getByRole('option', { name: 'Small fix' }));
  await userEvent.click(within(dialog).getByRole('button', { name: 'Create workflow' }));
  await waitFor(() => expect(shown()).toBe('Beacon fix'));
  const copy = (await api.projectWorkflows('PV')).find(({ name }) => name === 'Beacon fix')!;
  expect(copy.workflow.merger.target).toBe('Merge the Beacon way.');
  expect(await api.projectWorkflows('BC')).toHaveLength(2);
});

test('a source whose project was archived meanwhile is refused with the reason', async () => {
  const { api } = await openWorkflows();
  const dialog = await openNew();
  const beacon = await within(dialog).findByRole('group', { name: 'Preview Beacon (BC)' });
  const { listProjects } = api;
  api.listProjects = async () => (await listProjects()).map((p) => ({ ...p, archived: p.prefix !== 'PV' }));
  await userEvent.type(within(dialog).getByLabelText('Name'), 'Beacon fix');
  await userEvent.selectOptions(
    within(dialog).getByLabelText(/^Start from/),
    within(beacon).getByRole('option', { name: 'Small fix' }),
  );
  await userEvent.click(within(dialog).getByRole('button', { name: 'Create workflow' }));
  expect(await within(dialog).findByRole('alert')).toHaveTextContent('Preview Beacon was archived.');
  expect(within(dialog).getByLabelText('Name')).toHaveValue('Beacon fix');
  expect(await api.projectWorkflows('PV')).toHaveLength(3);
});

test('when other projects’ workflows cannot be read, New workflow says so and the rest still works', async () => {
  await openWorkflows(({ api }) => {
    api.workflowStartingPoints = vi.fn().mockRejectedValue(new Error('Fixture read unavailable.'));
  });
  const dialog = await openNew();
  expect(await within(dialog).findByRole('status')).toHaveTextContent('Fixture read unavailable.');
  await userEvent.type(within(dialog).getByLabelText('Name'), 'Hotfix');
  await userEvent.selectOptions(within(dialog).getByLabelText(/^Start from/), 'Small fix');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Create workflow' }));
  await waitFor(() => expect(shown()).toBe('Hotfix'));
});

test('a refused name says why and keeps what was entered', async () => {
  await openWorkflows();
  const dialog = await openNew();
  const create = within(dialog).getByRole('button', { name: 'Create workflow' });
  await userEvent.click(create);
  expect(await within(dialog).findByRole('alert')).toHaveTextContent('Workflow name cannot be blank.');
  await userEvent.type(within(dialog).getByLabelText('Name'), 'small FIX');
  await userEvent.selectOptions(
    within(dialog).getByLabelText(/^Start from/),
    within(thisProject(dialog)).getByRole('option', { name: 'Standard' }),
  );
  await userEvent.click(create);
  expect(await within(dialog).findByRole('alert')).toHaveTextContent('already exists in this project');
  expect(within(dialog).getByLabelText('Name')).toHaveValue('small FIX');
  expect(within(dialog).getByLabelText(/^Start from/)).toHaveDisplayValue('Standard');
  await userEvent.keyboard('{Escape}');
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(button('Workflow actions')).toHaveFocus();
});

test('a create without an answer can only repeat the same request', async () => {
  const { api, guard } = await openWorkflows();
  const create = vi.spyOn(api, 'createWorkflow').mockRejectedValueOnce(new UncertainOutcome());
  const dialog = await openNew();
  await userEvent.type(within(dialog).getByLabelText('Name'), 'Hotfix');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Create workflow' }));
  const retry = await within(dialog).findByRole('button', { name: 'Retry same request' });
  expect(within(dialog).getByRole('button', { name: 'Cancel' })).toBeDisabled();
  expect(guard.mock.calls.at(-1)?.[0].uncertain).toBe(true);
  await userEvent.click(retry);
  await waitFor(() => expect(shown()).toBe('Hotfix'));
  expect(create.mock.calls[1]).toEqual(create.mock.calls[0]);
});

test('Rename applies at once and keeps the unsaved step edits, which can still be saved', async () => {
  const { api } = await openWorkflows();
  await switchTo(/Small fix/);
  await edit('Small draft');
  const dialog = await openRename();
  expect(within(dialog).getByLabelText('Name')).toHaveValue('Small fix');
  expect(within(dialog).queryByLabelText(/^Start from/)).toBeNull();
  await submitName(dialog, 'SMALL FIX');
  await waitFor(() => expect(shown()).toBe('SMALL FIX · unsaved'));
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(button('Workflow actions')).toHaveFocus();
  expect(instructions()).toHaveValue('Small draft');
  await userEvent.click(button('Save workflow'));
  expect(await screen.findByRole('status')).toHaveTextContent('Execution settings saved');
  const saved = (await api.projectWorkflows('PV')).find(({ name }) => name === 'SMALL FIX')!;
  expect(saved.workflow.ticket[0].targets[0].target).toBe('Small draft');
});

test('a refused rename says why and keeps what was entered', async () => {
  const { api } = await openWorkflows();
  await switchTo(/Small fix/);
  const dialog = await openRename();
  await submitName(dialog, '');
  expect(await within(dialog).findByRole('alert')).toHaveTextContent('Workflow name cannot be blank.');
  await submitName(dialog, 'standard');
  expect(await within(dialog).findByRole('alert')).toHaveTextContent('already exists in this project');
  vi.spyOn(api, 'renameWorkflow').mockRejectedValueOnce(archivedMeanwhile);
  await submitName(dialog, 'Hotfix');
  expect(await within(dialog).findByRole('alert')).toHaveTextContent(archivedMeanwhile.message);
  expect(within(dialog).getByLabelText('Name')).toHaveValue('Hotfix');
  await userEvent.keyboard('{Escape}');
  expect(shown()).toBe('Small fix');
});

test('a rename without an answer can only repeat the same request', async () => {
  const { api, guard } = await openWorkflows();
  const rename = vi.spyOn(api, 'renameWorkflow').mockRejectedValueOnce(new UncertainOutcome());
  const dialog = await openRename();
  await submitName(dialog, 'Usual');
  const retry = await within(dialog).findByRole('button', { name: 'Retry same request' });
  expect(guard.mock.calls.at(-1)?.[0].uncertain).toBe(true);
  await userEvent.click(retry);
  await waitFor(() => expect(shown()).toBe('Usual · default'));
  expect(rename.mock.calls[1]).toEqual(rename.mock.calls[0]);
});

test('Make default moves the mark at once and keeps the unsaved step edits', async () => {
  const { groupsApi } = await openWorkflows();
  await switchTo(/Small fix/);
  await edit('Small draft');
  await choose('Make default');
  await waitFor(() => expect(shown()).toBe('Small fix · default · unsaved'));
  expect(options()).toEqual(['Small fix · default · unsaved', 'Large feature with a design review', 'Standard']);
  expect(instructions()).toHaveValue('Small draft');
  expect((await groupsApi.workGroupQueue('PV')).workflows[0].name).toBe('Small fix');
  await userEvent.click(button('Workflow actions'));
  expect(screen.getByRole('menuitem', { name: 'Make default' })).toBeDisabled();
});

test('a failed Make default says why, and choosing it again clears the reason', async () => {
  const { api } = await openWorkflows();
  await switchTo(/Small fix/);
  vi.spyOn(api, 'makeDefaultWorkflow')
    .mockRejectedValueOnce(archivedMeanwhile)
    .mockRejectedValueOnce(new UncertainOutcome());
  await choose('Make default');
  expect(await screen.findByRole('alert')).toHaveTextContent(archivedMeanwhile.message);
  expect(options()[0]).toBe('Standard · default');
  await choose('Make default');
  await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent('Outcome not confirmed'));
  await choose('Make default');
  await waitFor(() => expect(shown()).toBe('Small fix · default'));
  expect(screen.queryByRole('alert')).toBeNull();
});

async function openDelete(name: string) {
  await choose('Delete');
  return screen.getByRole('dialog', { name: `Delete ${name}` });
}
const confirmDelete = (dialog: HTMLElement) =>
  userEvent.click(within(dialog).getByRole('button', { name: 'Delete workflow' }));

test('Delete is the only action in the danger tone', async () => {
  await openWorkflows();
  await userEvent.click(button('Workflow actions'));
  const danger = screen.getAllByRole('menuitem').filter((item) => item.classList.contains('danger-text'));
  expect(danger.map((item) => item.textContent)).toEqual(['Delete']);
});

test('Delete asks first, mentions unsaved edits, and then shows the default workflow', async () => {
  const { api, guard } = await openWorkflows();
  await switchTo(/Large feature/);
  expect(await openDelete('Large feature with a design review')).not.toHaveTextContent('unsaved');
  await switchTo(/Small fix/);
  expect(screen.queryByRole('dialog')).toBeNull();
  await edit('Small draft');
  const dialog = await openDelete('Small fix');
  expect(dialog).toHaveTextContent('Its unsaved edits are deleted too.');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
  expect(button('Workflow actions')).toHaveFocus();
  expect(instructions()).toHaveValue('Small draft');

  await confirmDelete(await openDelete('Small fix'));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  expect(options()).toEqual(['Standard · default', 'Large feature with a design review']);
  expect(shown()).toBe('Standard · default');
  expect(switcher()).toHaveFocus();
  expect(await api.projectWorkflows('PV')).toHaveLength(2);
  // Its edits no longer hold back quitting.
  expect(guard.mock.calls.at(-1)?.[0].hasDraft).toBe(false);
});

test('deleting the default workflow, or in a project archived meanwhile, is refused with the reason', async () => {
  const { api } = await openWorkflows();
  const standard = await openDelete('Standard');
  await confirmDelete(standard);
  expect(await within(standard).findByRole('alert')).toHaveTextContent(
    'Standard is the default workflow. Choose another default first.',
  );
  await switchTo(/Small fix/);
  vi.spyOn(api, 'deleteWorkflow').mockRejectedValueOnce(archivedMeanwhile);
  const small = await openDelete('Small fix');
  await confirmDelete(small);
  expect(await within(small).findByRole('alert')).toHaveTextContent(archivedMeanwhile.message);
  expect(options()).toHaveLength(3);
});

test('deleting a workflow that queued groups use is refused, naming their tickets', async () => {
  await openWorkflows(undefined, 'work-groups-queue-workflows');
  await switchTo(/Large feature/);
  const dialog = await openDelete('Large feature with a design review');
  await confirmDelete(dialog);
  expect(await within(dialog).findByRole('alert')).toHaveTextContent(
    'Queued work groups use Large feature with a design review: PV-42.',
  );
  expect(shown()).toBe('Large feature with a design review');
});

test('a delete without an answer repeats the same request', async () => {
  const { api } = await openWorkflows();
  await switchTo(/Small fix/);
  const remove = vi.spyOn(api, 'deleteWorkflow').mockRejectedValueOnce(new UncertainOutcome());
  const dialog = await openDelete('Small fix');
  await confirmDelete(dialog);
  expect(await within(dialog).findByRole('alert')).toHaveTextContent('Retry the same request.');
  await confirmDelete(dialog);
  await waitFor(() => expect(shown()).toBe('Standard · default'));
  expect(remove.mock.calls[1]).toEqual(remove.mock.calls[0]);
});

test('an archived project’s workflows can be viewed and switched but not changed or added to', async () => {
  await openWorkflows(({ api }) => {
    const { listProjects } = api;
    api.listProjects = async () => (await listProjects()).map((project) => ({ ...project, archived: true }));
  });
  expect(screen.queryByRole('button', { name: 'Workflow actions' })).toBeNull();
  await switchTo(/Small fix/);
  expect(shown()).toBe('Small fix');
  for (const add of screen.getAllByRole('button', { name: /^Add .* step$/ })) expect(add).toBeDisabled();
  expect(button('Save workflow')).toBeDisabled();
});

test('the page shows a skeleton until its workflow is open', async () => {
  const scenario = createPreviewScenario('project-workflows');
  const read = scenario.api.projectWorkflows.bind(scenario.api);
  const answers: (() => void)[] = [];
  vi.spyOn(scenario.api, 'projectWorkflows').mockImplementation(async (prefix) => {
    await new Promise<void>((resolve) => answers.push(resolve));
    return read(prefix);
  });
  render(
    <DraftGuardProvider transport={scenario.draftTransport}>
      <App api={scenario.api} groupsApi={scenario.groupsApi} gitApi={scenario.gitApi} />
    </DraftGuardProvider>,
  );
  await userEvent.click(await screen.findByRole('button', { name: 'Project settings' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Workflow' }));
  const loading = () => screen.queryByRole('status', { name: 'Loading workflows' });
  // First the list of workflows is read, then the shown one's steps.
  expect(loading()).toBeInTheDocument();
  answers.shift()!();
  expect(await screen.findByRole('combobox', { name: 'Workflow' })).toBeInTheDocument();
  expect(loading()).toBeInTheDocument();
  await waitFor(() => expect(answers).not.toHaveLength(0));
  answers.forEach((answer) => answer());
  await screen.findByRole('region', { name: 'Workflow spine' });
  expect(loading()).toBeNull();
});

test('workflows that cannot be read say so and can be read again', async () => {
  const { api, groupsApi } = createPreviewScenario('project-workflows');
  const read = api.projectWorkflows;
  api.projectWorkflows = vi.fn().mockRejectedValue(new Error('Fixture read unavailable.'));
  render(<App api={api} groupsApi={groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Project settings' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Workflow' }));
  expect(await screen.findByRole('alert')).toHaveTextContent('Fixture read unavailable.');
  api.projectWorkflows = read;
  await userEvent.click(button('Refresh settings'));
  expect(await screen.findByRole('combobox', { name: 'Workflow' })).toBeVisible();
});
