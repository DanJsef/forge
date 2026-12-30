import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { vi } from 'vitest';
import { ExecutionSettings } from './ExecutionSettings';
import { UncertainOutcome } from './api';
import type {
  ProjectExecutionMutation,
  ProjectWorkflow,
  UpdateProjectExecutionSettings,
  WorkflowStep,
} from './generated/contracts';
import type { ExecutionChoices } from './generated/orchestration';

const selections = { runtime: 'pi' as const, model: null, reasoning: null };
const step = (name: string, role: WorkflowStep['role'], outcomes: WorkflowStep['outcomes']): WorkflowStep => ({
  name,
  role,
  targets: [{ name: '', target: `${name} target` }],
  ...selections,
  max_runs: 3,
  outcomes,
});
const implement = step('Implement', 'implementer', [
  { name: 'done', hint: 'Committed.', next: null, session: 'continue' },
]);
const review: WorkflowStep = {
  ...step('Review', 'reviewer', [
    { name: 'changes_required', hint: 'Findings.', next: 'Fix', session: 'fresh' },
    { name: 'approved', hint: 'Clean.', next: null, session: 'continue' },
  ]),
  targets: [
    { name: 'Standards', target: 'Standards axis' },
    { name: 'Spec', target: 'Spec axis' },
  ],
};
const fix = step('Fix', 'implementer', [{ name: 'fixed', hint: 'Fixed.', next: 'Review', session: 'continue' }]);
const settings: ProjectWorkflow = {
  id: 'workflow-1',
  name: 'Standard',
  is_default: true,
  revision: 'v1',
  workflow: {
    preparation: [],
    ticket: [implement],
    combined: [review, fix],
    merger: { target: 'Merger target text', ...selections },
  },
};
const saved = async (request: UpdateProjectExecutionSettings): Promise<ProjectExecutionMutation> => ({
  settings: { revision: 'v2', workflow: request.workflow },
  changed: true,
  replayed: false,
});
const sent = (backend: ReturnType<typeof api>, call = 0) =>
  backend.updateProjectExecutionSettings.mock.calls[call][0] as UpdateProjectExecutionSettings;
const stepGroup = (name: string) => screen.getByRole('group', { name });
/** A field in one of the inspected step's groups: Step, Target(s), Agent or Outcomes. */
const stepField = (name: string, label: string) =>
  within(within(stepGroup(name)).getByRole('region', { name: 'Step' })).getByLabelText(label);
const instructions = (name: string, target?: number) =>
  target === undefined
    ? within(stepGroup(name)).getByLabelText('Instructions')
    : within(within(stepGroup(name)).getByRole('group', { name: `Target ${target}` })).getByLabelText('Instructions');
const targetName = (name: string, target: number) =>
  within(within(stepGroup(name)).getByRole('group', { name: `Target ${target}` })).getByLabelText('Name');
const outcome = (name: string, index: number) =>
  within(stepGroup(name)).getByRole('group', { name: `Outcome ${index}` });
const outcomeField = (name: string, index: number, label: string) => within(outcome(name, index)).getByLabelText(label);
const queryOutcomeField = (name: string, index: number, label: string) =>
  within(outcome(name, index)).queryByLabelText(label);
const overview = () => screen.getByRole('group', { name: 'Workflow overview' });
/** Selects a spine node so the inspector shows its fields. */
async function openStep(name: string) {
  const spine = await screen.findByRole('region', { name: 'Workflow spine' });
  await userEvent.click(
    within(spine).getByRole('button', { name: new RegExp(`^${name}(Implementer|Reviewer|Merger|Command)`) }),
  );
}

function api() {
  return {
    releaseIdentity: vi
      .fn()
      .mockResolvedValue({ release: '1.2.3', build: '1', kind: 'release', commit: null, uncommitted_changes: null }),
    nativeRuntimeSettings: vi
      .fn()
      .mockResolvedValue({ selected: null, selection_error: null, detected: [], problems: [] }),
    selectNativeRuntime: vi.fn().mockResolvedValue(undefined),
    claudeCodeSettings: vi
      .fn()
      .mockResolvedValue({ selected: null, selection_error: null, detected: [], problems: [] }),
    selectClaudeCode: vi.fn().mockResolvedValue(undefined),
    claudeCodePreflight: vi.fn(),
    claudeCodeModels: vi.fn().mockResolvedValue([
      {
        value: 'sonnet',
        display_name: 'Sonnet 5.5',
        description: 'Most efficient for simpler tasks',
        supported_effort_levels: ['low', 'high', 'max'],
      },
      {
        value: 'claude-haiku-4-5-20251001',
        display_name: 'Haiku 4.5',
        description: 'Fastest for quick answers',
        supported_effort_levels: [],
      },
    ]),
    projectWorkflows: vi.fn().mockResolvedValue([settings]),
    updateProjectExecutionSettings: vi.fn(),
    executionChoices: vi.fn().mockImplementation(async (model: string | null): Promise<ExecutionChoices> => ({
      models: ['model', 'explorer', 'fast'].map((id) => ({ provider: 'provider', id })),
      model: { provider: 'provider', id: model?.split('/')[1] ?? 'model' },
      supported_reasoning: model === 'provider/fast' ? ['off'] : ['off', 'low', 'high'],
      problems: [],
    })),
  };
}

function editPrompt(value: string) {
  fireEvent.change(instructions('Implement'), { target: { value } });
}

test('the inspector shows the selected step and retains its draft after a failed save', async () => {
  const backend = api();
  backend.updateProjectExecutionSettings.mockRejectedValue(new Error('Disk unavailable'));
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={backend} />);
  await screen.findByRole('region', { name: 'Workflow spine' });
  // Nothing is editable until a step is selected: the inspector shows the overview.
  expect(overview()).toHaveTextContent(
    'PreparationOnce, before any ticket starts · 0 stepsTicketFor each ticket, in parallel · 1 stepCombinedOnce, after every ticket integrates · 2 steps',
  );
  expect(overview()).toHaveTextContent('Needs attention');
  await openStep('Merger');
  expect(within(stepGroup('Merger')).getByLabelText('Instructions')).toHaveValue('Merger target text');
  await openStep('Implement');
  expect(screen.queryByRole('group', { name: 'Integration' })).not.toBeInTheDocument();
  editPrompt('Retain my target');
  await userEvent.selectOptions(screen.getByLabelText('Agent model selection'), 'provider/model');
  await waitFor(() => expect(screen.getByLabelText('Agent reasoning selection')).toBeEnabled());
  await userEvent.selectOptions(screen.getByLabelText('Agent reasoning selection'), 'high');
  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  expect(await screen.findByRole('alert')).toHaveTextContent('Disk unavailable');
  expect(instructions('Implement')).toHaveValue('Retain my target');
  expect(screen.getByLabelText('Agent model selection')).toHaveValue('provider/model');
  expect(screen.getByLabelText('Agent reasoning selection')).toHaveValue('high');
  expect(sent(backend)).toMatchObject({
    expected_revision: 'v1',
    workflow: { ticket: [{ targets: [{ target: 'Retain my target' }], model: 'provider/model', reasoning: 'high' }] },
  });
});

test('uncertain saves replay the exact submitted request and preserve newer edits', async () => {
  const backend = api();
  backend.updateProjectExecutionSettings
    .mockRejectedValueOnce(new UncertainOutcome())
    .mockImplementationOnce(async (request) => ({ ...(await saved(request)), replayed: true }));
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={backend} />);
  await openStep('Implement');
  editPrompt('Submitted');
  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  await screen.findByRole('button', { name: 'Retry same request' });
  editPrompt('Newer draft');
  await userEvent.click(screen.getByRole('button', { name: 'Retry same request' }));
  expect(await screen.findByRole('status')).toHaveTextContent('newer draft');
  expect(sent(backend, 1)).toEqual(sent(backend, 0));
  expect(instructions('Implement')).toHaveValue('Newer draft');
  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  expect(sent(backend, 2)).toMatchObject({
    expected_revision: 'v2',
    workflow: { ticket: [{ targets: [{ target: 'Newer draft' }] }] },
  });
});

test('a revision conflict requires review before retaining the draft against current settings', async () => {
  const backend = api();
  backend.updateProjectExecutionSettings.mockRejectedValueOnce({
    code: 'revision_conflict',
    message: 'Settings changed',
  });
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={backend} />);
  await openStep('Implement');
  editPrompt('My draft');
  backend.projectWorkflows.mockResolvedValue([
    {
      ...settings,
      revision: 'v2',
      workflow: {
        ...settings.workflow,
        combined: [
          {
            ...review,
            targets: [
              review.targets[0],
              { ...review.targets[1], agent: { runtime: 'claude_code', model: 'sonnet', reasoning: null } },
            ],
          },
          fix,
        ],
        merger: { ...selections, runtime: 'claude_code', target: 'External merger target' },
      },
    },
  ]);
  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  await userEvent.click(await screen.findByText('Merger — current settings'));
  expect(screen.getByText('External merger target')).toBeVisible();
  expect(
    screen.getByText(
      'Runtime: Claude Code; model: Inherit Claude Code settings; reasoning: Inherit Claude Code settings',
    ),
  ).toBeVisible();
  await userEvent.click(screen.getByText('Combined · Review — current settings'));
  expect(screen.getByText(/Standards: Standards axis\s+Spec \(Claude Code · sonnet\): Spec axis/)).toBeVisible();
  expect(screen.getByRole('button', { name: 'Save workflow' })).toBeDisabled();
  expect(screen.getByRole('button', { name: 'Discard' })).toBeDisabled();
  expect(instructions('Implement')).toHaveValue('My draft');
  await userEvent.click(screen.getByRole('button', { name: 'Keep my draft' }));
  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  expect(sent(backend, 1)).toMatchObject({
    expected_revision: 'v2',
    workflow: { ticket: [{ targets: [{ target: 'My draft' }] }] },
  });
});

test('edits made during a pending save remain dirty after acknowledgement', async () => {
  const backend = api();
  let complete!: (result: ProjectExecutionMutation) => void;
  backend.updateProjectExecutionSettings.mockImplementation(
    () =>
      new Promise((resolve) => {
        complete = resolve;
      }),
  );
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={backend} />);
  await openStep('Implement');
  editPrompt('Submitted');
  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  editPrompt('Later');
  const submitted = sent(backend);
  await act(async () => complete(await saved(submitted)));
  expect(instructions('Implement')).toHaveValue('Later');
  await waitFor(() => expect(screen.getByRole('button', { name: 'Save workflow' })).toBeEnabled());
});

test('an unconfirmed request stays protected when a replay cannot reach storage', async () => {
  const backend = api();
  backend.updateProjectExecutionSettings
    .mockRejectedValueOnce(new UncertainOutcome())
    .mockRejectedValueOnce({ code: 'storage_open' });
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={backend} />);
  await openStep('Implement');
  editPrompt('Submitted');
  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Retry same request' }));
  expect(await screen.findByRole('alert')).toHaveTextContent('Outcome not confirmed');
  expect(screen.getByRole('button', { name: 'Retry same request' })).toBeEnabled();
});

test('steps, targets, outcomes and routes edit and save as one workflow', async () => {
  const backend = api();
  backend.updateProjectExecutionSettings.mockImplementation(saved);
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={backend} />);
  await openStep('Implement');
  await userEvent.click(screen.getByRole('button', { name: 'Add preparation step' }));
  fireEvent.change(stepField('Step 1', 'Name'), { target: { value: 'Explore' } });
  await userEvent.selectOptions(stepField('Explore', 'Role'), 'reviewer');
  fireEvent.change(instructions('Explore'), { target: { value: 'Map the code' } });
  fireEvent.change(stepField('Explore', 'Max runs'), { target: { value: '1' } });
  fireEvent.change(outcomeField('Explore', 1, 'When to report it'), { target: { value: 'Mapped.' } });

  await openStep('Review');
  const reviewStep = stepGroup('Review');
  await userEvent.click(within(reviewStep).getByRole('button', { name: 'Add target' }));
  fireEvent.change(targetName('Review', 3), { target: { value: 'Security' } });
  fireEvent.change(instructions('Review', 3), { target: { value: 'Check secrets' } });
  await userEvent.click(within(reviewStep).getByRole('button', { name: 'Add outcome' }));
  fireEvent.change(outcomeField('Review', 3, 'Name'), { target: { value: 'blocked' } });
  await userEvent.selectOptions(outcomeField('Review', 3, 'Next'), 'Review');
  await userEvent.selectOptions(outcomeField('Review', 2, 'Next'), 'Fix');
  await userEvent.selectOptions(outcomeField('Review', 2, 'Conversation'), 'fresh');
  await userEvent.click(within(reviewStep).getByRole('button', { name: 'Remove outcome blocked' }));
  // Renaming a step keeps every route that led to it.
  await openStep('Fix');
  const fixName = stepField('Fix', 'Name');
  fireEvent.focus(fixName);
  fireEvent.change(fixName, { target: { value: 'Repair' } });
  fireEvent.blur(fixName);
  await openStep('Review');
  expect(outcomeField('Review', 1, 'Next')).toHaveValue('Repair');

  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  expect(await screen.findByRole('status')).toHaveTextContent('Future groups');
  const { workflow } = sent(backend);
  expect(workflow.preparation).toEqual([
    {
      name: 'Explore',
      role: 'reviewer',
      targets: [{ name: '', target: 'Map the code' }],
      ...selections,
      max_runs: 1,
      outcomes: [{ name: 'done', hint: 'Mapped.', next: null, session: 'continue' }],
    },
  ]);
  expect(workflow.combined[0].targets).toEqual([
    { name: 'Standards', target: 'Standards axis' },
    { name: 'Spec', target: 'Spec axis' },
    { name: 'Security', target: 'Check secrets' },
  ]);
  expect(workflow.combined[0].outcomes).toEqual([
    { name: 'changes_required', hint: 'Findings.', next: 'Repair', session: 'fresh' },
    { name: 'approved', hint: 'Clean.', next: 'Repair', session: 'fresh' },
  ]);
  expect(workflow.combined[1].name).toBe('Repair');
});

test('typing a step name through another step’s name leaves that step’s routes alone', async () => {
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={api()} />);
  await openStep('Implement');
  await userEvent.click(screen.getByRole('button', { name: 'Add combined step' }));
  const name = stepField('Step 3', 'Name');
  await userEvent.clear(name);
  // Passes through “Review”, the name of the step Fix routes to.
  await userEvent.type(name, 'Reviewer');
  await userEvent.tab();
  await openStep('Fix');
  expect(outcomeField('Fix', 1, 'Next')).toHaveValue('Review');

  // Renaming Review through “Reviewer”, now taken, moves its routes once, to the name it ends with.
  await openStep('Review');
  await userEvent.type(stepField('Review', 'Name'), 'er2');
  await userEvent.tab();
  await openStep('Fix');
  expect(outcomeField('Fix', 1, 'Next')).toHaveValue('Reviewer2');
});

test('renaming a step that shares its name with another moves no routes', async () => {
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={api()} />);
  await openStep('Implement');
  await userEvent.click(screen.getByRole('button', { name: 'Add combined step' }));
  const name = stepField('Step 3', 'Name');
  await userEvent.clear(name);
  await userEvent.type(name, 'Review');
  await userEvent.tab();
  await userEvent.type(name, ' spec');
  await userEvent.tab();
  await openStep('Fix');
  expect(outcomeField('Fix', 1, 'Next')).toHaveValue('Review');
});

test('Enter in a step name moves its routes instead of saving them to the old name', async () => {
  const backend = api();
  backend.updateProjectExecutionSettings.mockImplementation(saved);
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={backend} />);
  await openStep('Fix');
  const name = stepField('Fix', 'Name');
  await userEvent.clear(name);
  await userEvent.type(name, 'Repair{Enter}');
  expect(backend.updateProjectExecutionSettings).not.toHaveBeenCalled();
  await openStep('Review');
  expect(outcomeField('Review', 1, 'Next')).toHaveValue('Repair');

  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  expect(sent(backend).workflow.combined[0].outcomes[0].next).toBe('Repair');
});

test('the session choice appears only on routes into an Implementer step', async () => {
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={api()} />);
  await openStep('Review');
  expect(outcomeField('Review', 1, 'Conversation')).toHaveValue('fresh');
  // Done and Reviewer routes always start fresh, so they offer no choice.
  expect(queryOutcomeField('Review', 2, 'Conversation')).not.toBeInTheDocument();
  await openStep('Fix');
  expect(queryOutcomeField('Fix', 1, 'Conversation')).not.toBeInTheDocument();
  await userEvent.selectOptions(stepField('Fix', 'Role'), 'reviewer');
  await openStep('Review');
  expect(queryOutcomeField('Review', 1, 'Conversation')).not.toBeInTheDocument();
  // A single-target role keeps only the first target.
  await userEvent.selectOptions(stepField('Review', 'Role'), 'implementer');
  expect(instructions('Review')).toHaveValue('Standards axis');
  expect(screen.queryByRole('button', { name: 'Add target' })).not.toBeInTheDocument();
});

test('a moved step stays selected at its new position and a removed one clears the selection', async () => {
  const backend = api();
  backend.updateProjectExecutionSettings.mockImplementation(saved);
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={backend} />);
  await openStep('Review');
  const combined = () =>
    within(spine())
      .getAllByRole('button', { name: /^(Review|Fix)(Implementer|Reviewer)/ })
      .map((n) => ({ name: n.querySelector('strong')?.textContent, pressed: n.getAttribute('aria-pressed') }));
  // aria-disabled, not disabled: a disabled button would drop keyboard focus to <body>.
  expect(screen.getByRole('button', { name: 'Move step up' })).toHaveAttribute('aria-disabled', 'true');
  await openStep('Fix');
  expect(screen.getByRole('button', { name: 'Move step down' })).toHaveAttribute('aria-disabled', 'true');
  await userEvent.click(screen.getByRole('button', { name: 'Move step up' }));
  expect(combined()).toEqual([
    { name: 'Fix', pressed: 'true' },
    { name: 'Review', pressed: 'false' },
  ]);
  const moveDown = screen.getByRole('button', { name: 'Move step down' });
  moveDown.focus();
  await userEvent.keyboard('{Enter}');
  expect(combined()).toEqual([
    { name: 'Review', pressed: 'false' },
    { name: 'Fix', pressed: 'true' },
  ]);
  // The inspector survives the move, so a keyboard user keeps their place.
  expect(moveDown).toBeInTheDocument();
  expect(moveDown).toHaveFocus();
  expect(moveDown).toBeEnabled();
  await openStep('Review');
  await userEvent.click(screen.getByRole('button', { name: 'Move step down' }));
  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  await screen.findByRole('status');
  expect(sent(backend).workflow.combined.map((s) => s.name)).toEqual(['Fix', 'Review']);
  await openStep('Implement');
  await userEvent.click(screen.getByRole('button', { name: 'Remove step' }));
  expect(spine().querySelector('[data-part="ticket"] header button')).toHaveFocus();
  expect(
    within(spine()).getByText('No steps. This part is skipped.', { selector: '[data-part="ticket"] *' }),
  ).toBeVisible();
  expect(overview()).toBeVisible();
  expect(within(spine()).queryByRole('button', { pressed: true })).not.toBeInTheDocument();
});

test('Discard clears a rejected save message', async () => {
  const backend = api();
  backend.updateProjectExecutionSettings.mockRejectedValue({ code: 'invalid_input', message: 'Rejected.' });
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={backend} />);
  await openStep('Implement');
  editPrompt('Bad');
  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  expect(await screen.findByRole('alert')).toHaveTextContent('Rejected.');
  await userEvent.click(screen.getByRole('button', { name: 'Discard' }));
  expect(screen.queryByRole('alert')).not.toBeInTheDocument();
});

test('a rejected workflow shows the validation message and keeps the draft', async () => {
  const backend = api();
  backend.updateProjectExecutionSettings.mockRejectedValue({
    code: 'invalid_input',
    message: 'The ticket workflow needs at least one step.',
  });
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={backend} />);
  await openStep('Implement');
  await userEvent.click(screen.getByRole('button', { name: 'Remove step' }));
  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  expect(await screen.findByRole('alert')).toHaveTextContent('The ticket workflow needs at least one step.');
  expect(sent(backend).workflow.ticket).toEqual([]);
  expect(
    within(screen.getByRole('complementary', { name: 'Step inspector' })).queryByLabelText('Instructions'),
  ).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Save workflow' })).toBeEnabled();
});

test('changing models preserves unsupported thinking until the user explicitly changes it', async () => {
  const backend = api();
  backend.projectWorkflows.mockResolvedValue([
    {
      ...settings,
      workflow: { ...settings.workflow, ticket: [{ ...implement, reasoning: 'high' }] },
    },
  ]);
  backend.updateProjectExecutionSettings.mockImplementation(saved);
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={backend} />);
  await openStep('Implement');
  await userEvent.selectOptions(screen.getByLabelText('Agent model selection'), 'provider/fast');
  await screen.findByRole('option', { name: 'Unavailable: high' });
  expect(screen.getByLabelText('Agent reasoning selection')).toHaveValue('high');
  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  expect(backend.updateProjectExecutionSettings).not.toHaveBeenCalled();
  await userEvent.selectOptions(screen.getByLabelText('Agent reasoning selection'), 'off');
  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  expect(sent(backend).workflow.ticket[0]).toMatchObject({
    model: 'provider/fast',
    reasoning: 'off',
  });
});

test('an unlaunchable inherited model shows its diagnosis without hiding physical choices', async () => {
  const backend = api();
  const discover = backend.executionChoices.getMockImplementation()!;
  backend.executionChoices.mockImplementation(async (model) => {
    const choices = await discover(model);
    return model === null
      ? {
          ...choices,
          supported_reasoning: [],
          problems: ['The inherited model is a virtual router. Choose a physical model.'],
        }
      : choices;
  });
  backend.updateProjectExecutionSettings.mockImplementation(saved);
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={backend} />);
  expect(await screen.findByRole('alert')).toHaveTextContent('virtual router');
  await openStep('Implement');
  await userEvent.selectOptions(screen.getByLabelText('Agent model selection'), 'provider/fast');
  await waitFor(() => expect(screen.getByLabelText('Agent reasoning selection')).toHaveTextContent('off'));
  await userEvent.selectOptions(screen.getByLabelText('Agent reasoning selection'), 'off');
  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  expect(sent(backend).workflow.ticket[0]).toMatchObject({
    model: 'provider/fast',
    reasoning: 'off',
  });
});

test('unavailable saved selections stay visible without preventing unrelated target edits', async () => {
  const backend = api();
  backend.projectWorkflows.mockResolvedValue([
    {
      ...settings,
      workflow: { ...settings.workflow, combined: [{ ...review, model: 'old/removed', reasoning: 'obsolete' }, fix] },
    },
  ]);
  backend.updateProjectExecutionSettings.mockImplementation(saved);
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={backend} />);
  await openStep('Review');
  await screen.findByRole('option', { name: 'Unavailable: old/removed' });
  await openStep('Implement');
  editPrompt('Keep this draft');
  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  expect(await screen.findByRole('status')).toHaveTextContent('saved');
  expect(sent(backend).workflow.combined[0]).toMatchObject({
    model: 'old/removed',
    reasoning: 'obsolete',
  });
  expect(instructions('Implement')).toHaveValue('Keep this draft');
  await openStep('Review');
  expect(screen.getByLabelText('Agent model selection')).toHaveValue('old/removed');
});

test('catalog failure preserves drafts and saved selections, and can be retried', async () => {
  const backend = api();
  const discover = backend.executionChoices.getMockImplementation()!;
  backend.executionChoices.mockRejectedValue(new Error('Pi offline'));
  backend.projectWorkflows.mockResolvedValue([
    {
      ...settings,
      workflow: { ...settings.workflow, ticket: [{ ...implement, model: 'provider/model', reasoning: 'high' }] },
    },
  ]);
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={backend} />);
  await openStep('Implement');
  editPrompt('Offline draft');
  expect(screen.getByLabelText('Agent model selection')).toHaveValue('provider/model');
  expect(screen.getByLabelText('Agent reasoning selection')).toHaveValue('high');
  expect((await screen.findAllByText(/Pi offline/)).length).toBeGreaterThan(0);
  backend.executionChoices.mockImplementation(discover);
  await userEvent.click(screen.getByRole('button', { name: 'Refresh Pi choices' }));
  await waitFor(() => expect(screen.queryByText(/Saved: provider\/model/)).not.toBeInTheDocument());
  expect(instructions('Implement')).toHaveValue('Offline draft');
  expect(screen.getByLabelText('Agent reasoning selection')).toHaveValue('high');
});

test('Refresh Pi choices shows loading, never the catalogs read before it', async () => {
  const backend = api();
  const discover = backend.executionChoices.getMockImplementation()!;
  const listModels = backend.claudeCodeModels.getMockImplementation()!;
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={backend} />);
  await openStep('Implement');
  await userEvent.selectOptions(screen.getByLabelText('Agent runtime'), 'claude_code');
  expect(await screen.findByRole('option', { name: 'Sonnet 5.5 · Most efficient for simpler tasks' })).toBeTruthy();

  let release = () => {};
  const held = new Promise<void>((resolve) => (release = resolve));
  backend.executionChoices.mockImplementation((model) => held.then(() => discover(model)));
  backend.claudeCodeModels.mockImplementation(() => held.then(listModels));
  await userEvent.click(screen.getByRole('button', { name: 'Refresh Pi choices' }));
  expect(screen.getByText('Loading Pi choices…')).toBeVisible();
  expect(screen.getByText(/Loading Claude Code models…/)).toBeVisible();
  expect(
    screen.queryByRole('option', { name: 'Sonnet 5.5 · Most efficient for simpler tasks' }),
  ).not.toBeInTheDocument();
  await openStep('Review');
  expect(screen.queryByRole('option', { name: 'provider/explorer' })).not.toBeInTheDocument();
  await act(async () => release());
  expect((await screen.findAllByRole('option', { name: 'provider/explorer' })).length).toBeGreaterThan(0);
  await openStep('Implement');
  expect(await screen.findByRole('option', { name: 'Sonnet 5.5 · Most efficient for simpler tasks' })).toBeTruthy();
});

test('late catalog responses cannot apply thinking choices to a different selected model', async () => {
  const backend = api();
  const discover = backend.executionChoices.getMockImplementation()!;
  let finish!: (choices: Awaited<ReturnType<typeof discover>>) => void;
  backend.executionChoices.mockImplementation((model) =>
    model === 'provider/fast'
      ? new Promise((resolve) => {
          finish = resolve;
        })
      : discover(model),
  );
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={backend} />);
  await openStep('Implement');
  await userEvent.selectOptions(screen.getByLabelText('Agent model selection'), 'provider/fast');
  await userEvent.selectOptions(screen.getByLabelText('Agent model selection'), 'provider/model');
  await act(async () => finish(await discover('provider/fast')));
  await userEvent.selectOptions(screen.getByLabelText('Agent reasoning selection'), 'high');
  expect(screen.getByLabelText('Agent model selection')).toHaveValue('provider/model');
  expect(screen.getByLabelText('Agent reasoning selection')).toHaveValue('high');
});

test('archived projects can settle the original execution save but cannot submit new edits', async () => {
  const backend = api();
  backend.updateProjectExecutionSettings
    .mockRejectedValueOnce(new UncertainOutcome())
    .mockRejectedValueOnce({ code: 'domain_restriction', details: { project_prefix: 'AT', archived: true } });
  const view = render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={backend} />);
  await openStep('Implement');
  editPrompt('Pending execution save');
  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  view.rerender(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={backend} archived />);
  expect(instructions('Implement')).toBeDisabled();
  await userEvent.click(screen.getByRole('button', { name: 'Retry same request' }));
  expect(backend.updateProjectExecutionSettings.mock.calls[1]).toEqual(
    backend.updateProjectExecutionSettings.mock.calls[0],
  );
  expect(screen.queryByText('Outcome not confirmed')).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Save workflow' })).toBeDisabled();
});

test('a hidden Execution editor defers runtime catalog discovery without dropping its draft', async () => {
  const backend = api();
  const editor = (visible: boolean, runtimeVersion: number) => (
    <ExecutionSettings
      api={backend}
      projectPrefix="AT"
      workflowId="workflow-1"
      visible={visible}
      runtimeVersion={runtimeVersion}
    />
  );
  const view = render(editor(true, 0));
  await openStep('Implement');
  editPrompt('My draft');
  backend.executionChoices.mockClear();
  view.rerender(editor(false, 1));
  expect(backend.executionChoices).not.toHaveBeenCalled();
  view.rerender(editor(true, 1));
  expect(backend.executionChoices).toHaveBeenCalledTimes(1);
  expect(instructions('Implement')).toHaveValue('My draft');
});

test('each step chooses its runtime and switching never carries selections across runtimes', async () => {
  const fakeApi = api();
  fakeApi.updateProjectExecutionSettings.mockImplementation(saved);
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={fakeApi} />);
  await openStep('Merger');
  expect(screen.getByLabelText('Agent runtime')).toHaveValue('pi');
  await openStep('Implement');
  await userEvent.selectOptions(screen.getByLabelText('Agent model selection'), 'provider/model');
  await waitFor(() => expect(screen.getByLabelText('Agent reasoning selection')).toBeEnabled());
  await userEvent.selectOptions(screen.getByLabelText('Agent reasoning selection'), 'high');

  await userEvent.selectOptions(screen.getByLabelText('Agent runtime'), 'claude_code');
  expect(screen.getByLabelText('Agent model selection')).toHaveValue('');
  expect(screen.getByLabelText('Agent reasoning selection')).toHaveValue('');
  expect(screen.getAllByRole('option', { name: 'Inherit from Claude Code' })).toHaveLength(2);
  await screen.findByRole('option', { name: 'Sonnet 5.5 · Most efficient for simpler tasks' });
  await userEvent.selectOptions(screen.getByLabelText('Agent model selection'), 'claude-haiku-4-5-20251001');
  expect(screen.getByLabelText('Agent reasoning selection')).toHaveTextContent(/^Inherit from Claude Code$/);
  await userEvent.selectOptions(screen.getByLabelText('Agent model selection'), 'sonnet');
  await userEvent.selectOptions(screen.getByLabelText('Agent reasoning selection'), 'max');
  expect(fakeApi.claudeCodeModels).toHaveBeenCalledTimes(1);
  expect(fakeApi.executionChoices).not.toHaveBeenCalledWith('sonnet');
  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  expect(sent(fakeApi).workflow.ticket[0]).toEqual({
    ...implement,
    runtime: 'claude_code',
    model: 'sonnet',
    reasoning: 'max',
  });
  expect(sent(fakeApi).workflow.merger).toEqual(settings.workflow.merger);

  await userEvent.selectOptions(screen.getByLabelText('Agent runtime'), 'pi');
  expect(screen.getByLabelText('Agent model selection')).toHaveValue('');
  expect(screen.getByLabelText('Agent reasoning selection')).toHaveValue('');
});

test('each parallel target uses the step’s agent until it gets its own, which can be cleared', async () => {
  const backend = api();
  backend.updateProjectExecutionSettings.mockImplementation(saved);
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={backend} />);
  await openStep('Implement');
  expect(screen.queryByRole('combobox', { name: 'Agent' })).not.toBeInTheDocument();
  await openStep('Review');
  const target = (index: number) => within(within(stepGroup('Review')).getByRole('group', { name: `Target ${index}` }));
  for (const index of [1, 2]) {
    expect(target(index).getByLabelText('Agent')).toHaveDisplayValue('Step’s agent');
    expect(target(index).queryByLabelText('Agent runtime')).not.toBeInTheDocument();
  }
  // Both start from the step's agent.
  const stepAgent = within(within(stepGroup('Review')).getByRole('region', { name: 'Agent' }));
  await userEvent.selectOptions(stepAgent.getByLabelText('Agent model selection'), 'provider/model');
  await userEvent.selectOptions(target(1).getByLabelText('Agent'), 'Own agent');
  await userEvent.selectOptions(target(2).getByLabelText('Agent'), 'Own agent');
  expect(target(1).getByLabelText('Agent model selection')).toHaveValue('provider/model');
  await userEvent.selectOptions(target(2).getByLabelText('Agent runtime'), 'claude_code');
  await target(2).findByRole('option', { name: /^Sonnet 5.5/ });
  await userEvent.selectOptions(target(2).getByLabelText('Agent model selection'), 'sonnet');
  await userEvent.selectOptions(target(1).getByLabelText('Agent'), 'Step’s agent');
  expect(target(1).queryByLabelText('Agent runtime')).not.toBeInTheDocument();
  fireEvent.change(targetName('Review', 2), { target: { value: 'Requirements' } });
  await userEvent.click(within(stepGroup('Review')).getByRole('button', { name: 'Add target' }));
  fireEvent.change(instructions('Review', 3), { target: { value: 'Check secrets' } });

  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  const agent = { runtime: 'claude_code', model: 'sonnet', reasoning: null };
  expect(sent(backend).workflow.combined[0]).toEqual({
    ...review,
    model: 'provider/model',
    targets: [
      { name: 'Standards', target: 'Standards axis' },
      { name: 'Requirements', target: 'Spec axis', agent },
      { name: 'Target 3', target: 'Check secrets' },
    ],
  });

  // The last remaining target's agent becomes the step's.
  await userEvent.click(within(stepGroup('Review')).getByRole('button', { name: 'Remove target Target 3' }));
  await userEvent.click(within(stepGroup('Review')).getByRole('button', { name: 'Remove target Standards' }));
  expect(screen.getByLabelText('Agent runtime')).toHaveValue('claude_code');
  expect(screen.getByLabelText('Agent model selection')).toHaveValue('sonnet');
});

test('an unavailable Pi model on a target blocks saving', async () => {
  const backend = api();
  backend.executionChoices.mockImplementation(async (model: string | null) => ({
    models: [{ provider: 'provider', id: 'model' }],
    model: null,
    supported_reasoning: model ? ['off'] : ['off', 'high'],
    problems: [],
  }));
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={backend} />);
  await openStep('Review');
  const target = within(within(stepGroup('Review')).getByRole('group', { name: 'Target 1' }));
  await userEvent.selectOptions(target.getByLabelText('Agent'), 'Own agent');
  await userEvent.selectOptions(target.getByLabelText('Agent reasoning selection'), 'high');
  await userEvent.selectOptions(target.getByLabelText('Agent model selection'), 'provider/model');
  expect(await target.findByRole('alert')).toHaveTextContent('high is unavailable');
  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  expect(screen.getByText(/Choose available Pi model and thinking values/)).toBeVisible();
  expect(backend.updateProjectExecutionSettings).not.toHaveBeenCalled();
});

const spine = () => screen.getByRole('region', { name: 'Workflow spine' });
const routeList = (part: string) =>
  within(within(spine()).getByRole('list', { name: `${part} routes` }))
    .getAllByRole('listitem')
    .map((item) => item.textContent);
const node = (name: RegExp) => within(spine()).getByRole('button', { name });

test('the spine runs from start to done through every part and redraws as the draft changes', async () => {
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={api()} />);
  await openStep('Implement');
  const text = spine().textContent ?? '';
  const order = [
    'Work group starts',
    'Preparation',
    'No steps. This part is skipped.',
    'For each ticket, in parallel',
    'Forge merges into the feature branch',
    'on conflict',
    'Merger',
    'Combined',
    'Work group done',
  ].map((part) => text.indexOf(part));
  expect(order).toEqual([...order].sort((a, b) => a - b));
  expect(order).not.toContain(-1);
  expect(within(spine()).getByRole('button', { name: /^Merger/ })).toHaveTextContent('Pi · inherited model');
  expect(node(/^Implement/)).toHaveTextContent('ImplementImplementerPi · inherited model');
  expect(node(/^Review/)).toHaveTextContent('2 agents in parallel');
  expect(routeList('Ticket')).toEqual(['Implement: done leads to Ticket done']);
  expect(routeList('Combined')).toEqual([
    'Review: changes_required leads to Fix, fresh conversation',
    'Review: approved leads to Combined done',
    'Fix: fixed leads to Review',
  ]);

  await openStep('Review');
  const reviewStep = stepGroup('Review');
  await userEvent.click(within(reviewStep).getByRole('button', { name: 'Remove target Spec' }));
  expect(node(/^Review/)).toHaveTextContent('Pi · inherited model');
  fireEvent.change(outcomeField('Review', 2, 'Name'), { target: { value: 'clean' } });
  await userEvent.selectOptions(outcomeField('Review', 1, 'Next'), 'Review');
  expect(routeList('Combined')).toEqual([
    'Review: changes_required leads to Review',
    'Review: clean leads to Combined done',
    'Fix: fixed leads to Review',
  ]);

  await userEvent.click(within(reviewStep).getByRole('button', { name: 'Add outcome' }));
  await userEvent.selectOptions(outcomeField('Review', 3, 'Next'), 'Fix');
  await openStep('Fix');
  await userEvent.click(screen.getByRole('button', { name: 'Remove step' }));
  expect(routeList('Combined')).toEqual([
    'Review: changes_required leads to Review',
    'Review: clean leads to Combined done',
    'Review:  leads to missing step Fix',
  ]);
  expect(node(/^Review/)).toHaveTextContent('1 route to a missing step');

  await userEvent.click(screen.getByRole('button', { name: 'Add preparation step' }));
  expect(routeList('Preparation')).toEqual(['Step 1: done leads to Preparation done']);
});

const edgeStates = () =>
  [...spine().querySelectorAll('[data-part="combined"] path.spine-edge[d^="M"]:not([d^="M 250 0"])')].map((edge) =>
    edge.hasAttribute('data-active') ? 'active' : edge.hasAttribute('data-dim') ? 'dim' : 'plain',
  );

test('selecting a node presses it, highlights its routes and fills the inspector until closed', async () => {
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={api()} />);
  await screen.findByRole('region', { name: 'Workflow spine' });
  expect(edgeStates()).toEqual(['plain', 'plain', 'plain']);
  await openStep('Fix');
  expect(node(/^Fix/)).toHaveAttribute('aria-pressed', 'true');
  expect(node(/^Review/)).toHaveAttribute('aria-pressed', 'false');
  // Fix's routes touch Review both ways; Review's route to done does not touch Fix.
  expect(edgeStates()).toEqual(['active', 'dim', 'active']);
  const inspector = screen.getByRole('complementary', { name: 'Step inspector' });
  expect(within(inspector).getByRole('group', { name: 'Fix' })).toBeVisible();

  await openStep('Merger');
  expect(within(spine()).getByRole('button', { name: /^Merger/ })).toHaveAttribute('aria-pressed', 'true');
  // Only the band holding the selected step dims; the Merger sits in none.
  expect(edgeStates()).toEqual(['plain', 'plain', 'plain']);
  expect(within(inspector).getByRole('group', { name: 'Merger' })).toBeVisible();

  await userEvent.click(screen.getByRole('button', { name: 'Close inspector' }));
  expect(overview()).toBeVisible();
  expect(within(spine()).getByRole('button', { name: /^Merger/ })).toHaveFocus();
  expect(edgeStates()).toEqual(['plain', 'plain', 'plain']);
});

test('Add step in a band header appends a step and selects it', async () => {
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={api()} />);
  await screen.findByRole('region', { name: 'Workflow spine' });
  await userEvent.click(screen.getByRole('button', { name: 'Add combined step' }));
  expect(node(/^Step 3/)).toHaveAttribute('aria-pressed', 'true');
  expect(stepField('Step 3', 'Name')).toHaveValue('Step 3');
  expect(routeList('Combined')).toContain('Step 3: done leads to Combined done');
});

test('Discard restores the committed workflow', async () => {
  const backend = api();
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={backend} />);
  await openStep('Implement');
  expect(screen.getByRole('button', { name: 'Discard' })).toBeDisabled();
  editPrompt('Throw away');
  await userEvent.click(screen.getByRole('button', { name: 'Add preparation step' }));
  expect(screen.getByText('Unsaved changes')).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: 'Discard' }));
  expect(screen.getByText('No unsaved changes')).toBeVisible();
  expect(routeList('Ticket')).toEqual(['Implement: done leads to Ticket done']);
  expect(within(spine()).queryByRole('list', { name: 'Preparation routes' })).not.toBeInTheDocument();
  await openStep('Implement');
  expect(instructions('Implement')).toHaveValue('Implement target');
  expect(screen.getByRole('button', { name: 'Save workflow' })).toBeDisabled();
  expect(backend.updateProjectExecutionSettings).not.toHaveBeenCalled();
});

test('an archived workflow stays viewable but its inspector and Add step are disabled', async () => {
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={api()} archived />);
  await openStep('Implement');
  expect(instructions('Implement')).toBeDisabled();
  expect(screen.getByRole('button', { name: 'Add ticket step' })).toBeDisabled();
  expect(screen.getByRole('button', { name: 'Close inspector' })).toBeEnabled();
});

test('a command step has a command line and a next step instead of an agent, targets and outcomes', async () => {
  const backend = api();
  backend.updateProjectExecutionSettings.mockImplementation(saved);
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={backend} />);
  await openStep('Implement');
  await userEvent.click(screen.getByRole('button', { name: 'Add ticket step' }));
  fireEvent.change(stepField('Step 2', 'Name'), { target: { value: 'Setup' } });
  await userEvent.selectOptions(stepField('Setup', 'Role'), 'command');
  const setup = stepGroup('Setup');
  expect(within(setup).queryByRole('region', { name: 'Agent' })).not.toBeInTheDocument();
  expect(within(setup).queryByRole('region', { name: 'Outcomes' })).not.toBeInTheDocument();
  expect(within(setup).getByRole('region', { name: 'Command' })).toHaveTextContent('FORGE_TICKET');
  fireEvent.change(within(setup).getByLabelText('Command line'), { target: { value: './dev-worktree-setup' } });
  await userEvent.selectOptions(within(setup).getByLabelText('Next'), 'Implement');

  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  expect(await screen.findByRole('status')).toHaveTextContent('Future groups');
  expect(sent(backend).workflow.ticket[1]).toEqual({
    name: 'Setup',
    role: 'command',
    targets: [],
    ...selections,
    max_runs: 3,
    outcomes: [{ name: 'succeeded', hint: 'The command succeeded.', next: 'Implement', session: 'continue' }],
    command: './dev-worktree-setup',
  });
});

test('a command step whose next step was removed shows it as missing, not Done', async () => {
  render(<ExecutionSettings projectPrefix="AT" workflowId="workflow-1" api={api()} />);
  await openStep('Implement');
  await userEvent.click(screen.getByRole('button', { name: 'Add ticket step' }));
  fireEvent.change(stepField('Step 2', 'Name'), { target: { value: 'Setup' } });
  await userEvent.selectOptions(stepField('Setup', 'Role'), 'command');
  await userEvent.selectOptions(within(stepGroup('Setup')).getByLabelText('Next'), 'Implement');
  await openStep('Implement');
  await userEvent.click(screen.getByRole('button', { name: 'Remove step' }));
  await openStep('Setup');
  const next = within(stepGroup('Setup')).getByLabelText('Next');
  expect(next).toHaveValue('Implement');
  expect(within(next).getByRole('option', { name: 'Missing: Implement' })).toBeDisabled();
  expect(within(stepGroup('Setup')).getByText('Missing: Implement', { selector: 'small' })).toBeVisible();
});
