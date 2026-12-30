import { ticketsCrumb } from './test/appFixtures';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, vi } from 'vitest';
import { App } from './App';
import { type RefreshEvent, UncertainOutcome } from './api';
import type { Label, TicketListItem } from './generated/contracts';
import { invoke } from '@tauri-apps/api/core';
import { DraftGuardProvider } from './DraftGuard';
import {
  atlas,
  ticket,
  ticketDetails,
  backendLabel,
  lastDraftState,
  api,
  linkBlocker,
  openCreate,
  openLabels,
} from './test/appFixtures';
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

beforeEach(() => {
  vi.unstubAllGlobals();
  vi.mocked(invoke).mockImplementation(async (command) => (command === 'discover_work_group_parents' ? [] : undefined));
  localStorage.clear();
  document.documentElement.style.removeProperty('--interface-scale');
});

test('project label management is separate from ticket Save and targets labels by ID', async () => {
  const mockApi = api([atlas], [ticket]);
  const platformLabel = { ...backendLabel, name: 'Platform', revision: 'label-revision-2' };
  vi.mocked(mockApi.listLabels).mockResolvedValueOnce([backendLabel]).mockResolvedValue([platformLabel]);
  vi.mocked(mockApi.renameLabel).mockResolvedValue({ label: platformLabel, changed: true, replayed: false });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  await userEvent.clear(await screen.findByLabelText('Title'));
  await userEvent.type(screen.getByLabelText('Title'), 'Draft survives management');
  await userEvent.click(ticketsCrumb());

  await openLabels();
  const name = screen.getByRole('textbox', { name: 'Name' });
  await userEvent.clear(name);
  await userEvent.type(name, 'Platform');
  await userEvent.click(screen.getByRole('button', { name: 'Rename' }));

  expect(mockApi.renameLabel).toHaveBeenCalledWith({
    request_key: expect.any(String),
    project_prefix: 'AT',
    id: 'label-backend',
    expected_revision: 'label-revision-1',
    input: { name: 'Platform' },
  });
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
  expect((await screen.findAllByText('Platform')).length).toBeGreaterThan(0);
  await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
  await userEvent.click(screen.getByRole('button', { name: /Map the terrain/ }));
  expect(await screen.findByLabelText('Title')).toHaveValue('Draft survives management');
});

test('label deletion confirms exact assignment scope and preserves a ticket draft', async () => {
  const labeled = { ...ticket, labels: [{ id: backendLabel.id, name: backendLabel.name }] };
  const mockApi = api([atlas], [labeled]);
  vi.mocked(mockApi.listLabels).mockResolvedValueOnce([backendLabel]).mockResolvedValue([]);
  vi.mocked(mockApi.getTicket).mockResolvedValue({ ...ticketDetails, ...labeled });
  vi.mocked(mockApi.previewDeleteLabel).mockResolvedValue({
    label: backendLabel,
    scope: { affected_refs: ['AT-1', 'AT-2'] },
    affected_count: 2,
  });
  vi.mocked(mockApi.deleteLabel).mockResolvedValue({
    label: backendLabel,
    scope: { affected_refs: ['AT-1', 'AT-2'] },
    affected_count: 2,
    changed: true,
    replayed: false,
  });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  await userEvent.clear(await screen.findByLabelText('Title'));
  await userEvent.type(screen.getByLabelText('Title'), 'Draft survives deletion');
  await userEvent.click(ticketsCrumb());

  await openLabels();
  await userEvent.click(screen.getByRole('button', { name: 'Delete label' }));
  expect(await screen.findByText('2 tickets use this label, including tickets in Trash.')).toBeVisible();
  expect(screen.getByText('Affected: AT-1, AT-2')).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: 'Confirm label deletion' }));

  expect(mockApi.deleteLabel).toHaveBeenCalledWith({
    request_key: expect.any(String),
    project_prefix: 'AT',
    id: 'label-backend',
    expected_revision: 'label-revision-1',
    expected_scope: { affected_refs: ['AT-1', 'AT-2'] },
  });
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
  await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
  await userEvent.click(screen.getByRole('button', { name: /Map the terrain/ }));
  expect(await screen.findByLabelText('Title')).toHaveValue('Draft survives deletion');
});

test('changed label assignment membership refreshes scope and requires reconfirmation', async () => {
  const mockApi = api([atlas], [ticket]);
  vi.mocked(mockApi.listLabels).mockResolvedValue([backendLabel]);
  vi.mocked(mockApi.previewDeleteLabel)
    .mockResolvedValueOnce({ label: backendLabel, scope: { affected_refs: ['AT-1'] }, affected_count: 1 })
    .mockResolvedValueOnce({ label: backendLabel, scope: { affected_refs: ['AT-2'] }, affected_count: 1 });
  vi.mocked(mockApi.deleteLabel).mockRejectedValueOnce({
    code: 'revision_conflict',
    message: 'The label assignment scope changed since it was previewed.',
    details: {},
  });
  render(<App api={mockApi} />);
  await openLabels();
  await userEvent.click(await screen.findByRole('button', { name: 'Delete label' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Confirm label deletion' }));

  expect(
    await screen.findByText('The affected tickets changed. Review the refreshed scope before confirming again.'),
  ).toBeVisible();
  expect(screen.getByText('Affected: AT-2')).toBeVisible();
  expect(mockApi.deleteLabel).toHaveBeenCalledTimes(1);
});

test('a concurrent label rename refreshes with the authoritative revision before reconfirmation', async () => {
  const renamed = { ...backendLabel, name: 'Platform', revision: 'label-revision-2' };
  const mockApi = api([atlas], [ticket]);
  vi.mocked(mockApi.listLabels).mockResolvedValue([backendLabel]);
  let resolveRefresh!: (preview: { label: Label; scope: { affected_refs: string[] }; affected_count: number }) => void;
  vi.mocked(mockApi.previewDeleteLabel)
    .mockResolvedValueOnce({ label: backendLabel, scope: { affected_refs: ['AT-1'] }, affected_count: 1 })
    .mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveRefresh = resolve;
        }),
    );
  vi.mocked(mockApi.deleteLabel).mockRejectedValueOnce({
    code: 'revision_conflict',
    message: 'The label changed since it was loaded.',
    details: { current: renamed },
  });
  render(<App api={mockApi} />);
  await openLabels();
  await userEvent.click(await screen.findByRole('button', { name: 'Delete label' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Confirm label deletion' }));

  await waitFor(() =>
    expect(mockApi.previewDeleteLabel).toHaveBeenLastCalledWith('AT', 'label-backend', 'label-revision-2'),
  );
  expect(screen.queryByRole('button', { name: 'Confirm label deletion' })).not.toBeInTheDocument();
  await act(async () => resolveRefresh({ label: renamed, scope: { affected_refs: ['AT-1'] }, affected_count: 1 }));
  expect(await screen.findByRole('alertdialog', { name: 'Delete Platform' })).toBeVisible();
  expect(
    screen.getByText('The affected tickets changed. Review the refreshed scope before confirming again.'),
  ).toBeVisible();
});

test.each(['AT-1', 'AT-2', 'AT-3'])(
  'hidden relationship endpoints gate Label deletion only when its exact scope includes %s',
  async (affectedRef) => {
    const blocker: TicketListItem = { ...ticket, ref: 'AT-2', title: 'Required first' };
    const unrelated: TicketListItem = { ...ticket, ref: 'AT-3', title: 'Unrelated' };
    const mockApi = api([atlas], [ticket, blocker, unrelated]);
    vi.mocked(mockApi.listLabels).mockResolvedValue([backendLabel]);
    vi.mocked(mockApi.addDependency).mockRejectedValue(new UncertainOutcome());
    vi.mocked(mockApi.previewDeleteLabel).mockResolvedValue({
      label: backendLabel,
      scope: { affected_refs: [affectedRef] },
      affected_count: 1,
    });
    render(<App api={mockApi} />);
    await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
    await linkBlocker('AT-2');
    expect(await screen.findByText('Dependency outcome not confirmed')).toBeVisible();
    await userEvent.click(ticketsCrumb());
    await openLabels();
    await userEvent.click(screen.getByRole('button', { name: 'Delete label' }));
    const confirm = await screen.findByRole('button', { name: 'Confirm label deletion' });
    if (affectedRef === 'AT-3') expect(confirm).toBeEnabled();
    else {
      expect(confirm).toBeDisabled();
      expect(
        screen.getByText(
          new RegExp(`resolve the pending ticket request before deleting this label: ${affectedRef}`, 'i'),
        ),
      ).toBeVisible();
    }
    expect(mockApi.deleteLabel).not.toHaveBeenCalled();
  },
);

test('native draft guard distinguishes an uncertain relationship write from a confirmed refresh failure', async () => {
  const blocker: TicketListItem = { ...ticket, ref: 'AT-2', title: 'Required first' };
  const mockApi = api([atlas], [ticket, blocker]);
  vi.mocked(mockApi.addDependency)
    .mockRejectedValueOnce(new UncertainOutcome())
    .mockResolvedValueOnce({ blocker, dependent: ticket, changed: false, replayed: true });
  render(
    <DraftGuardProvider>
      <App api={mockApi} />
    </DraftGuardProvider>,
  );
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  await linkBlocker('AT-2');
  expect(await screen.findByText('Dependency outcome not confirmed')).toBeVisible();
  await waitFor(() =>
    expect(lastDraftState()).toEqual({
      request: { hasDraft: false, uncertain: true, generation: expect.any(Number) },
    }),
  );
  vi.mocked(mockApi.getTicket).mockRejectedValueOnce({ message: 'Read unavailable' });
  await userEvent.click(screen.getByRole('button', { name: 'Retry same request' }));
  expect(await screen.findByText('Dependency refresh needed')).toBeVisible();
  await waitFor(() =>
    expect(lastDraftState()).toEqual({
      request: { hasDraft: false, uncertain: false, generation: expect.any(Number) },
    }),
  );
  expect(screen.getByRole('button', { name: 'Add dependent' })).toBeDisabled();
  await userEvent.click(screen.getByRole('button', { name: 'Retry refresh' }));
  expect(await screen.findByText('Dependency was already in the requested state.')).toBeVisible();
  expect(screen.getByRole('button', { name: 'Add dependent' })).toBeEnabled();
  expect(mockApi.addDependency).toHaveBeenCalledTimes(2);
});

test('label deletion waits for an uncertain keyed ticket mutation affecting its scope', async () => {
  const labeled = { ...ticket, labels: [{ id: backendLabel.id, name: backendLabel.name }] };
  const mockApi = api([atlas], [labeled]);
  vi.mocked(mockApi.listLabels).mockResolvedValue([backendLabel]);
  vi.mocked(mockApi.getTicket).mockResolvedValue({ ...ticketDetails, ...labeled });
  vi.mocked(mockApi.updateTicket).mockRejectedValue(new UncertainOutcome());
  vi.mocked(mockApi.previewDeleteLabel).mockResolvedValue({
    label: backendLabel,
    scope: { affected_refs: ['AT-1'] },
    affected_count: 1,
  });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  await userEvent.clear(await screen.findByLabelText('Title'));
  await userEvent.type(screen.getByLabelText('Title'), 'Uncertain draft');
  await userEvent.click(screen.getByRole('button', { name: 'Save changes' }));
  expect(await screen.findByText(/could not confirm whether the change committed/i)).toBeVisible();
  await userEvent.click(ticketsCrumb());
  await openLabels();
  await userEvent.click(screen.getByRole('button', { name: 'Delete label' }));

  expect(await screen.findByText(/resolve the pending ticket request before deleting this label: AT-1/i)).toBeVisible();
  expect(screen.getByRole('button', { name: 'Confirm label deletion' })).toBeDisabled();
  expect(mockApi.deleteLabel).not.toHaveBeenCalled();
});

test.each(['AT-1', 'AT-2', 'AT-3'])(
  'pending Trash protects Label deletion only at its root, not affected Subtickets or link endpoints (%s)',
  async (affectedRef) => {
    const mockApi = api([atlas], [ticket]);
    vi.mocked(mockApi.listLabels).mockResolvedValue([backendLabel]);
    vi.mocked(mockApi.previewTrashTicket).mockResolvedValue({
      root: ticket,
      scope: { affected_refs: ['AT-1', 'AT-2'], removed_links: [{ blocker_ref: 'AT-2', dependent_ref: 'AT-3' }] },
      subtree_count: 2,
      removed_link_count: 1,
    });
    vi.mocked(mockApi.trashTicket).mockRejectedValueOnce(new UncertainOutcome());
    vi.mocked(mockApi.previewDeleteLabel).mockResolvedValue({
      label: backendLabel,
      scope: { affected_refs: [affectedRef] },
      affected_count: 1,
    });
    render(<App api={mockApi} />);
    await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
    await userEvent.click(await screen.findByRole('button', { name: 'Move to trash' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Confirm trash' }));
    await screen.findByRole('button', { name: 'Retry same request' });
    await userEvent.click(ticketsCrumb());
    await openLabels();
    await userEvent.click(screen.getByRole('button', { name: 'Delete label' }));
    const confirm = await screen.findByRole('button', { name: 'Confirm label deletion' });
    if (affectedRef === 'AT-1') {
      expect(confirm).toBeDisabled();
      expect(screen.getByText(/resolve the pending ticket request before deleting this label: AT-1/i)).toBeVisible();
    } else expect(confirm).toBeEnabled();
    expect(mockApi.deleteLabel).not.toHaveBeenCalled();
  },
);

const frontendLabel: Label = { ...backendLabel, id: 'label-frontend', name: 'Frontend', revision: 'frontend-1' };
const nameField = () => screen.getByRole('textbox', { name: 'Name' });
const row = (name: string) =>
  within(screen.getByRole('region', { name: 'Project labels' })).getByRole('button', { name });

/** Serves labels a test can change, as the store would after each write. */
function storedLabels(mockApi: ReturnType<typeof api>, labels: Label[]) {
  const stored: { labels: Label[]; required: string | null } = { labels, required: null };
  vi.mocked(mockApi.listLabels).mockImplementation(async () => stored.labels);
  vi.mocked(mockApi.labelSettings).mockImplementation(async () => ({
    labels: stored.labels.map((label, index) => ({ label, ticket_count: index })),
    requirements: [{ action: 'queue_work_group', label_id: stored.required }],
  }));
  vi.mocked(mockApi.setLabelRequirement).mockImplementation(async ({ label_id }) => {
    stored.required = label_id;
  });
  return stored;
}

test('the Labels section sits between Repository and Workflow and left the sidebar', async () => {
  const mockApi = api([atlas]);
  storedLabels(mockApi, [backendLabel, frontendLabel]);
  render(<App api={mockApi} />);
  const sidebar = await screen.findByRole('navigation', { name: 'Atlas navigation' });
  expect(within(sidebar).queryByRole('button', { name: 'Labels' })).not.toBeInTheDocument();
  await openLabels();
  const sections = within(screen.getByRole('navigation', { name: 'Project settings sections' }));
  expect(sections.getAllByRole('button').map((button) => button.textContent?.trim())).toEqual([
    'General',
    'Repository',
    'Labels',
    'Workflow',
    'Archive',
  ]);
  expect(row('Backend')).toHaveAttribute('aria-current', 'true');
  expect(await screen.findByText('Not used by any ticket.')).toBeVisible();
  await userEvent.click(row('Frontend'));
  expect(screen.getByText('Used by 1 ticket, including tickets in Trash.')).toBeVisible();

  await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
  await openLabels();
  expect(row('Backend')).toHaveAttribute('aria-current', 'true');
});

test('a project without labels says so and its first label is created and selected by keyboard', async () => {
  const mockApi = api([atlas]);
  const stored = storedLabels(mockApi, []);
  vi.mocked(mockApi.createLabel).mockImplementation(async () => {
    stored.labels = [backendLabel];
    return { label: backendLabel, changed: true, replayed: false };
  });
  render(<App api={mockApi} />);
  await openLabels();
  expect(screen.getByText('No labels yet.')).toBeVisible();
  expect(await screen.findByText('No label is needed to queue work groups.')).toBeVisible();
  const create = screen.getByRole('button', { name: 'New label' });
  create.focus();
  await userEvent.keyboard('{Enter}');
  expect(nameField()).toHaveFocus();
  await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
  expect(create).toHaveFocus();
  await userEvent.keyboard('{Enter}');
  await userEvent.keyboard('Backend{Enter}');
  await waitFor(() => expect(row('Backend')).toHaveFocus());
  expect(row('Backend')).toHaveAttribute('aria-current', 'true');
  expect(screen.getByText('Label saved.')).toBeVisible();
});

test('a created label is selected among others and a rename keeps its label selected', async () => {
  const mockApi = api([atlas]);
  const stored = storedLabels(mockApi, [backendLabel]);
  vi.mocked(mockApi.createLabel).mockImplementation(async () => {
    stored.labels = [backendLabel, frontendLabel];
    return { label: frontendLabel, changed: true, replayed: false };
  });
  const renamed = { ...frontendLabel, name: 'Apps', revision: 'frontend-2' };
  vi.mocked(mockApi.renameLabel).mockImplementation(async () => {
    stored.labels = [renamed, backendLabel];
    return { label: renamed, changed: true, replayed: false };
  });
  render(<App api={mockApi} />);
  await openLabels();
  await userEvent.click(screen.getByRole('button', { name: 'New label' }));
  await userEvent.type(nameField(), 'Frontend');
  await userEvent.click(screen.getByRole('button', { name: 'Create label' }));
  await waitFor(() => expect(row('Frontend')).toHaveAttribute('aria-current', 'true'));
  await userEvent.clear(nameField());
  await userEvent.type(nameField(), 'Apps');
  await userEvent.click(screen.getByRole('button', { name: 'Rename' }));
  await waitFor(() => expect(row('Apps')).toHaveAttribute('aria-current', 'true'));
  expect(nameField()).toHaveValue('Apps');
  expect(nameField()).toHaveFocus();
});

test('a taken name is refused before it is submitted, ignoring case', async () => {
  const mockApi = api([atlas]);
  storedLabels(mockApi, [backendLabel, { ...frontendLabel, name: 'Straße' }]);
  render(<App api={mockApi} />);
  await openLabels();
  await userEvent.clear(nameField());
  await userEvent.type(nameField(), ' STRASSE {Enter}');
  expect(screen.getByRole('alert')).toHaveTextContent('A label with that name already exists in this project.');
  expect(screen.getByRole('button', { name: 'Rename' })).toBeDisabled();
  await userEvent.clear(nameField());
  await userEvent.type(nameField(), 'BACKEND');
  expect(screen.getByRole('button', { name: 'Rename' })).toBeEnabled();
  await userEvent.click(screen.getByRole('button', { name: 'New label' }));
  await userEvent.type(nameField(), 'backend{Enter}');
  expect(screen.getByRole('button', { name: 'Create label' })).toBeDisabled();
  expect(mockApi.createLabel).not.toHaveBeenCalled();
  expect(mockApi.renameLabel).not.toHaveBeenCalled();
});

test('selecting another label drops an unsaved name', async () => {
  const mockApi = api([atlas]);
  storedLabels(mockApi, [backendLabel, frontendLabel]);
  render(<App api={mockApi} />);
  await openLabels();
  await userEvent.type(nameField(), ' draft');
  await userEvent.click(row('Frontend'));
  expect(nameField()).toHaveValue('Frontend');
  await userEvent.click(row('Backend'));
  expect(nameField()).toHaveValue('Backend');
});

test('the first label is selected after a deletion or when the selected label disappears', async () => {
  const mockApi = api([atlas]);
  const third = { ...backendLabel, id: 'label-third', name: 'Third' };
  const stored = storedLabels(mockApi, [backendLabel, frontendLabel, third]);
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  vi.mocked(mockApi.previewDeleteLabel).mockResolvedValue({
    label: frontendLabel,
    scope: { affected_refs: [] },
    affected_count: 0,
  });
  vi.mocked(mockApi.deleteLabel).mockImplementation(async () => {
    stored.labels = [backendLabel, third];
    return { label: frontendLabel, scope: { affected_refs: [] }, affected_count: 0, changed: true, replayed: false };
  });
  render(<App api={mockApi} />);
  await openLabels();
  await userEvent.click(row('Frontend'));
  await userEvent.click(screen.getByRole('button', { name: 'Delete label' }));
  const confirmation = await screen.findByRole('alertdialog', { name: 'Delete Frontend' });
  const cancel = within(confirmation).getByRole('button', { name: 'Cancel' });
  expect(cancel).toHaveFocus();
  await userEvent.click(cancel);
  expect(screen.getByRole('button', { name: 'Delete label' })).toHaveFocus();
  await userEvent.click(screen.getByRole('button', { name: 'Delete label' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Confirm label deletion' }));
  await waitFor(() => expect(row('Backend')).toHaveFocus());
  expect(row('Backend')).toHaveAttribute('aria-current', 'true');

  await userEvent.click(row('Third'));
  stored.labels = [backendLabel];
  act(() => notify({ status: 'invalidated', code: null, message: null }));
  await waitFor(() => expect(screen.queryByRole('button', { name: 'Third' })).not.toBeInTheDocument());
  expect(row('Backend')).toHaveAttribute('aria-current', 'true');
});

const queueing = () =>
  within(screen.getByRole('group', { name: 'Required to' })).getByRole('checkbox', { name: 'Queue work groups' });
const noneNeeded = 'No label is needed to queue work groups.';

test('the section opens on the required label and falls back to it when the selected one is deleted', async () => {
  const mockApi = api([atlas]);
  const stored = storedLabels(mockApi, [backendLabel, frontendLabel]);
  stored.required = frontendLabel.id;
  vi.mocked(mockApi.deleteLabel).mockImplementation(async () => {
    stored.labels = [frontendLabel];
    return { label: backendLabel, scope: { affected_refs: [] }, affected_count: 0, changed: true, replayed: false };
  });
  render(<App api={mockApi} />);
  await openLabels();
  await waitFor(() => expect(row('Frontend Required')).toHaveAttribute('aria-current', 'true'));
  expect(screen.queryByText(noneNeeded)).not.toBeInTheDocument();
  await userEvent.click(row('Backend'));
  await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
  await openLabels();
  await waitFor(() => expect(row('Frontend Required')).toHaveAttribute('aria-current', 'true'));

  await userEvent.click(row('Backend'));
  await userEvent.click(screen.getByRole('button', { name: 'Delete label' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Confirm label deletion' }));
  await waitFor(() => expect(row('Frontend Required')).toHaveFocus());
  expect(row('Frontend Required')).toHaveAttribute('aria-current', 'true');
});

test('the operator requires a label, replaces it and clears it', async () => {
  const mockApi = api([atlas]);
  storedLabels(mockApi, [backendLabel, frontendLabel]);
  render(<App api={mockApi} />);
  await openLabels();
  expect(await screen.findByText(noneNeeded)).toBeVisible();
  await userEvent.click(row('Frontend'));
  expect(queueing()).not.toBeChecked();
  expect(queueing()).toHaveAccessibleDescription('No label is needed now.');

  queueing().focus();
  await userEvent.keyboard(' ');
  await waitFor(() => expect(queueing()).toBeChecked());
  expect(mockApi.setLabelRequirement).toHaveBeenLastCalledWith({
    project_prefix: 'AT',
    action: 'queue_work_group',
    label_id: frontendLabel.id,
  });
  expect(queueing()).toHaveFocus();
  expect(queueing()).toHaveAccessibleDescription(
    'A ticket needs this label now. Clear this so that no label is needed.',
  );
  expect(row('Frontend Required')).toHaveAttribute('aria-current', 'true');
  expect(screen.queryByText(noneNeeded)).not.toBeInTheDocument();

  await userEvent.click(row('Backend'));
  expect(queueing()).not.toBeChecked();
  expect(queueing()).toHaveAccessibleDescription('A ticket needs Frontend now. Checking this replaces it.');
  await userEvent.click(queueing());
  await waitFor(() => expect(row('Backend Required')).toBeVisible());
  expect(row('Frontend')).toBeVisible();

  await userEvent.click(queueing());
  expect(await screen.findByText(noneNeeded)).toBeVisible();
  expect(mockApi.setLabelRequirement).toHaveBeenLastCalledWith(expect.objectContaining({ label_id: null }));
  expect(queueing()).not.toBeChecked();
  expect(row('Backend')).toHaveAttribute('aria-current', 'true');
});

const requiredRefusal = {
  code: 'domain_restriction',
  message: 'The label "Backend" is required to queue work groups. Require another label or none first.',
  details: { label_id: backendLabel.id, required_by: 'queue_work_group' },
};

test('deleting a required label shows the refusal until another label or none is required', async () => {
  const mockApi = api([atlas]);
  const stored = storedLabels(mockApi, [backendLabel, frontendLabel]);
  stored.required = backendLabel.id;
  vi.mocked(mockApi.previewDeleteLabel).mockImplementation(async () => {
    if (stored.required === backendLabel.id) throw requiredRefusal;
    return { label: backendLabel, scope: { affected_refs: [] }, affected_count: 0 };
  });
  render(<App api={mockApi} />);
  await openLabels();
  await waitFor(() => expect(queueing()).toBeChecked());
  await userEvent.click(screen.getByRole('button', { name: 'Delete label' }));
  const refusal = await screen.findByRole('alert');
  expect(refusal).toHaveTextContent('Backend cannot be deleted yet');
  expect(refusal).toHaveTextContent(requiredRefusal.message);
  expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Delete label' })).not.toBeInTheDocument();
  expect(row('Backend Required')).toHaveAttribute('aria-current', 'true');

  const close = within(refusal).getByRole('button', { name: 'Close' });
  expect(close).toHaveFocus();
  await userEvent.click(close);
  expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Delete label' })).toHaveFocus();

  await userEvent.click(screen.getByRole('button', { name: 'Delete label' }));
  await screen.findByRole('alert');
  await userEvent.click(queueing());
  await waitFor(() => expect(screen.queryByRole('alert')).not.toBeInTheDocument());
  await userEvent.click(screen.getByRole('button', { name: 'Delete label' }));
  expect(await screen.findByRole('button', { name: 'Confirm label deletion' })).toBeVisible();
  expect(mockApi.deleteLabel).not.toHaveBeenCalled();
});

test('confirming the deletion of a label that became required meanwhile shows the refusal', async () => {
  const mockApi = api([atlas]);
  const stored = storedLabels(mockApi, [backendLabel, frontendLabel]);
  vi.mocked(mockApi.deleteLabel).mockImplementation(async () => {
    stored.required = backendLabel.id;
    throw requiredRefusal;
  });
  render(<App api={mockApi} />);
  await openLabels();
  await userEvent.click(await screen.findByRole('button', { name: 'Delete label' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Confirm label deletion' }));
  expect(await screen.findByRole('alert')).toHaveTextContent(requiredRefusal.message);
  expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
  await waitFor(() => expect(row('Backend Required')).toHaveAttribute('aria-current', 'true'));
  expect(queueing()).toBeChecked();
});

test('a failed or unconfirmed requirement change is shown with what applies now', async () => {
  const mockApi = api([atlas]);
  const stored = storedLabels(mockApi, [backendLabel, frontendLabel]);
  render(<App api={mockApi} />);
  await openLabels();
  await screen.findByText(noneNeeded);
  vi.mocked(mockApi.setLabelRequirement).mockImplementationOnce(async () => {
    stored.required = frontendLabel.id;
    throw { code: 'not_found', message: 'Label not found in this project.' };
  });
  await userEvent.click(queueing());
  const failure = await screen.findByRole('alert');
  expect(failure).toHaveTextContent('Label not found in this project.');
  expect(failure).toHaveClass('callout', 'danger');
  expect(queueing()).not.toBeChecked();
  expect(row('Frontend Required')).toBeVisible();

  vi.mocked(mockApi.setLabelRequirement).mockImplementationOnce(async () => {
    stored.required = backendLabel.id;
    throw new UncertainOutcome();
  });
  await userEvent.click(queueing());
  expect(await screen.findByRole('alert')).toHaveTextContent(/could not confirm whether the requirement changed/i);
  expect(queueing()).toBeChecked();
  expect(screen.queryByRole('button', { name: 'Retry same request' })).not.toBeInTheDocument();
});

test('reopening the section closes an empty New label form and selects the required label', async () => {
  const mockApi = api([atlas]);
  storedLabels(mockApi, [backendLabel, frontendLabel]).required = frontendLabel.id;
  render(<App api={mockApi} />);
  await openLabels();
  await screen.findByRole('button', { name: 'Frontend Required' });
  await userEvent.click(screen.getByRole('button', { name: 'New label' }));
  expect(nameField()).toHaveValue('');
  await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
  await openLabels();
  await waitFor(() => expect(row('Frontend Required')).toHaveAttribute('aria-current', 'true'));
  expect(nameField()).toHaveValue('Frontend');
});

test('a failure that was shown is gone when the section is reopened', async () => {
  const mockApi = api([atlas]);
  storedLabels(mockApi, [backendLabel, frontendLabel]).required = frontendLabel.id;
  render(<App api={mockApi} />);
  await openLabels();
  await screen.findByRole('button', { name: 'Frontend Required' });
  await userEvent.click(row('Backend'));
  vi.mocked(mockApi.setLabelRequirement).mockRejectedValueOnce({ code: 'not_found', message: 'Label not found.' });
  await userEvent.click(queueing());
  expect(await screen.findByRole('alert')).toHaveTextContent('Label not found.');
  await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
  await openLabels();
  await waitFor(() => expect(row('Frontend Required')).toHaveAttribute('aria-current', 'true'));
  expect(screen.queryByText('Label not found.')).not.toBeInTheDocument();
});

test('a deletion scope that fails to load after another label was selected shows nothing there', async () => {
  const mockApi = api([atlas]);
  storedLabels(mockApi, [backendLabel, frontendLabel]);
  let fail!: (error: unknown) => void;
  vi.mocked(mockApi.previewDeleteLabel).mockReturnValue(new Promise((_, reject) => (fail = reject)));
  render(<App api={mockApi} />);
  await openLabels();
  await userEvent.click(await screen.findByRole('button', { name: 'Delete label' }));
  await userEvent.click(row('Frontend'));
  expect(row('Frontend')).toHaveAttribute('aria-current', 'true');
  await act(async () => fail({ code: 'not_found', message: 'Scope unavailable.' }));
  expect(screen.getByRole('button', { name: 'Delete label' })).toBeEnabled();
  expect(screen.queryByText('Scope unavailable.')).not.toBeInTheDocument();
});

test('label settings show their shape until they are read', async () => {
  const mockApi = api([atlas]);
  storedLabels(mockApi, [backendLabel]);
  let answer!: () => void;
  const settings = await mockApi.labelSettings('AT');
  vi.mocked(mockApi.labelSettings).mockImplementation(
    () => new Promise((resolve) => (answer = () => resolve(settings))),
  );
  render(<App api={mockApi} />);
  await openLabels();
  expect(screen.getByRole('status', { name: 'Loading label settings' })).toBeInTheDocument();
  await act(async () => answer());
  expect(screen.queryByRole('status', { name: 'Loading label settings' })).not.toBeInTheDocument();
  expect(screen.getByText('Not used by any ticket.')).toBeVisible();
  expect(queueing()).toBeVisible();
});

test('label settings that cannot be read offer no requirement to change', async () => {
  const mockApi = api([atlas]);
  storedLabels(mockApi, [backendLabel]);
  vi.mocked(mockApi.labelSettings).mockRejectedValue({ message: 'Read unavailable' });
  render(<App api={mockApi} />);
  await openLabels();
  expect(await screen.findByRole('alert')).toHaveTextContent('Read unavailable');
  expect(row('Backend')).toHaveAttribute('aria-current', 'true');
  expect(screen.queryByRole('checkbox', { name: 'Queue work groups' })).not.toBeInTheDocument();
  expect(screen.queryByText(noneNeeded)).not.toBeInTheDocument();
});

test('label settings that cannot be read say so in a project without labels, also while creating one', async () => {
  const mockApi = api([atlas]);
  storedLabels(mockApi, []);
  vi.mocked(mockApi.labelSettings).mockRejectedValue({ message: 'Read unavailable' });
  render(<App api={mockApi} />);
  await openLabels();
  const failure = await screen.findByRole('alert');
  expect(failure).toHaveTextContent('Read unavailable');
  expect(failure).toHaveClass('callout', 'danger');
  await userEvent.click(screen.getByRole('button', { name: 'New label' }));
  expect(screen.getByRole('alert')).toHaveTextContent('Read unavailable');
});

test('the palette and the queue dialog offer the tickets that meet a changed requirement', async () => {
  const other = { ...ticket, ref: 'AT-2', title: 'Chart the coast' };
  const mockApi = api([{ ...atlas, repository: '/atlas' }], [ticket, other]);
  const stored = storedLabels(mockApi, [backendLabel]);
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === 'discover_work_group_parents' ? (stored.required ? [other] : [ticket, other]) : undefined,
  );
  render(<App api={mockApi} />);
  await openLabels();
  await screen.findByText(noneNeeded);
  await userEvent.keyboard('{Meta>}k{/Meta}');
  await userEvent.type(screen.getByRole('textbox', { name: /^Search tickets/ }), 'Queue');
  expect(await screen.findByRole('option', { name: /Queue Map the terrain/ })).toBeVisible();
  await userEvent.keyboard('{Escape}');
  await userEvent.click(queueing());
  await waitFor(() => expect(queueing()).toBeChecked());

  await userEvent.keyboard('{Meta>}k{/Meta}');
  await userEvent.type(screen.getByRole('textbox', { name: /^Search tickets/ }), 'Queue');
  expect(await screen.findByRole('option', { name: /Queue Chart the coast/ })).toBeVisible();
  expect(screen.queryByRole('option', { name: /Queue Map the terrain/ })).not.toBeInTheDocument();
  await userEvent.keyboard('{Escape}');

  await userEvent.click(screen.getByRole('button', { name: /^Work groups/ }));
  await userEvent.click((await screen.findAllByRole('button', { name: 'Queue work group' }))[0]);
  await userEvent.click(await screen.findByRole('combobox', { name: 'Agent-ready ticket' }));
  expect(await screen.findByRole('option', { name: /Chart the coast/ })).toBeVisible();
  expect(screen.queryByRole('option', { name: /Map the terrain/ })).not.toBeInTheDocument();
});

test('ticket label choices remain a draft until saved with other fields', async () => {
  const labeled = { ...ticket, labels: [{ id: backendLabel.id, name: backendLabel.name }] };
  const mockApi = api([atlas], [labeled]);
  vi.mocked(mockApi.listLabels).mockResolvedValue([backendLabel]);
  vi.mocked(mockApi.getTicket).mockResolvedValue({ ...ticketDetails, ...labeled });
  vi.mocked(mockApi.updateTicket).mockResolvedValue({
    ticket: { ...ticket, title: 'Together', labels: [], revision: 'ticket-revision-2' },
    description: null,
    changed: true,
    replayed: false,
  });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  await userEvent.click(await screen.findByRole('checkbox', { name: 'Backend' }));
  await userEvent.clear(screen.getByLabelText('Title'));
  await userEvent.type(screen.getByLabelText('Title'), 'Together');
  expect(mockApi.updateTicket).not.toHaveBeenCalled();

  await userEvent.click(screen.getByRole('button', { name: 'Save changes' }));
  expect(mockApi.updateTicket).toHaveBeenCalledWith(
    expect.objectContaining({ input: expect.objectContaining({ label_ids: [] }) }),
  );
  expect(await screen.findByText('Saved')).toBeVisible();
});

test('external label rename refreshes its name without losing a ticket draft', async () => {
  const labeled = { ...ticket, labels: [{ id: backendLabel.id, name: backendLabel.name }] };
  const renamed = { ...backendLabel, name: 'Platform', revision: 'label-revision-2' };
  const mockApi = api([atlas], [labeled]);
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  vi.mocked(mockApi.listLabels).mockResolvedValueOnce([backendLabel]).mockResolvedValue([renamed]);
  vi.mocked(mockApi.getTicket).mockResolvedValue({ ...ticketDetails, ...labeled });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  await userEvent.clear(await screen.findByLabelText('Title'));
  await userEvent.type(screen.getByLabelText('Title'), 'My draft');

  act(() => notify({ status: 'invalidated', code: null, message: null }));

  expect(await screen.findByRole('checkbox', { name: 'Platform' })).toBeChecked();
  expect(screen.getByLabelText('Title')).toHaveValue('My draft');
});

test('unknown selected label IDs stay visible as actionable validation', async () => {
  const missing = { ...ticket, labels: [{ id: 'removed-id', name: 'Old name' }] };
  const mockApi = api([atlas], [missing]);
  vi.mocked(mockApi.getTicket).mockResolvedValue({ ...ticketDetails, ...missing });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  expect(await screen.findByText(/removed-id is no longer available/i)).toBeVisible();
  expect(screen.getByRole('button', { name: 'Save changes' })).toBeDisabled();
  await userEvent.click(screen.getByRole('button', { name: 'Clear unavailable label removed-id' }));
  expect(screen.getByRole('button', { name: 'Save changes' })).toBeEnabled();
});

test('Tab focus stays inside the open dialog', async () => {
  render(<App api={api()} />);
  const dialog = await openCreate();
  const close = within(dialog).getByRole('button', { name: 'Close' });
  close.focus();

  fireEvent.keyDown(close, { key: 'Tab', shiftKey: true });

  expect(within(dialog).getByRole('button', { name: 'Create project' })).toHaveFocus();
});
