import { StrictMode } from 'react';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, test, vi } from 'vitest';
import { App } from '../App';
import type { GroupSnapshot, RetainedWorkPlan } from '../generated/orchestration';
import { openWorkGroup } from '../test/openWorkGroup';
import { unsharedControls } from '../test/sharedControls';
import { createPreviewScenario } from './scenarios';

beforeEach(() => localStorage.clear());

const bar = () => within(screen.getByRole('navigation', { name: 'Breadcrumb' }));
const dialog = () => screen.findByRole('dialog', { name: /^Continue / });
const confirm = async () => within(await dialog()).getByRole('button', { name: 'Continue work' });

async function open(scenario: string, change: Partial<GroupSnapshot> = {}, plan?: Partial<RetainedWorkPlan>) {
  const { api, groupsApi } = createPreviewScenario(scenario);
  const [group] = await groupsApi.currentGroups();
  if (Object.keys(change).length) vi.spyOn(groupsApi, 'currentGroups').mockResolvedValue([{ ...group, ...change }]);
  if (plan) {
    const inspected = await groupsApi.inspectRetainedWork({ group_id: group.id });
    vi.spyOn(groupsApi, 'inspectRetainedWork').mockResolvedValue({ ...inspected, ...plan });
  }
  const continued = vi.spyOn(groupsApi, 'continueRetainedWork');
  render(
    <StrictMode>
      <App api={api} groupsApi={groupsApi} />
    </StrictMode>,
  );
  await openWorkGroup();
  await screen.findByRole('navigation', { name: 'Runs' });
  return { groupsApi, group, continued };
}
const continueWork = () => userEvent.click(bar().getByRole('button', { name: 'Continue work' }));

test.each([
  ['a stopped group that kept its work', 'work-group-tickets-stopped', {}, true],
  ['a stopped group without kept work', 'work-group-tickets-stopped', { feature: null }, false],
  ['a rejected group', 'work-group-tickets-stopped', { status: 'rejected', feature: null }, false],
  ['a completed group', 'work-group-tickets-completed', {}, false],
] as const)('%s offers its next step in the bar', async (_, scenario, change, continues) => {
  await open(scenario, change);
  expect(bar().getByRole('button', { name: 'Dismiss' })).toHaveClass('secondary-button');
  expect(bar().queryByRole('button', { name: 'Stop group' })).not.toBeInTheDocument();
  const button = bar().queryByRole('button', { name: 'Continue work' });
  if (continues) expect(button).toHaveClass('primary-button');
  else expect(button).not.toBeInTheDocument();
  expect(await screen.findByRole('region', { name: 'Conversation' })).toBeVisible();
  expect(screen.queryByRole('textbox', { name: 'Message' })).not.toBeInTheDocument();
  expect(screen.queryByText(/live-only|Work group completed|Stopped conversations/)).not.toBeInTheDocument();
});

test('a working group offers Stop group and neither Dismiss nor Continue work', async () => {
  await open('work-group-tickets');
  expect(bar().getByRole('button', { name: 'Stop group' })).toBeEnabled();
  expect(bar().queryByRole('button', { name: /^(Dismiss|Continue work)$/ })).not.toBeInTheDocument();
});

test('Continue work says what happens to every ticket, then starts and opens the new group', async () => {
  const { continued } = await open('work-group-tickets-stopped');
  await continueWork();
  const shown = within(await dialog());
  const rows = (name: string) =>
    within(shown.getByRole('list', { name }))
      .getAllByRole('listitem')
      .map((row) => row.textContent);
  expect(rows('Stay integrated')).toEqual(['PV-13 · Store map tiles on disk']);
  expect(rows('Picked up again')).toEqual([
    'PV-14 · Show cached tiles without a network',
    'PV-15 · Download a region for later',
    'PV-16 · Clear old tiles automatically · after PV-15',
  ]);
  expect(rows('Need something from you first')).toEqual([
    expect.stringMatching(/^PV-17 · Show the space maps use in settings.*merge is still in progress/),
  ]);
  expect(unsharedControls(await dialog())).toEqual([]);
  expect(continued).not.toHaveBeenCalled();
  await userEvent.click(await confirm());
  expect(await bar().findByText('Running')).toBeVisible();
  expect(bar().getByRole('button', { name: 'Stop group' })).toBeEnabled();
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  expect(continued).toHaveBeenCalledTimes(1);
});

test.each([
  ['the only workflow of the project', {}, 'Standard'],
  ['a workflow other than the default', { workflow_name: 'Small fix' }, 'Small fix'],
])('Continue work names %s', async (_, plan, name) => {
  await open('work-group-tickets-stopped', {}, plan);
  await continueWork();
  expect(within(await dialog()).getByText(`Uses the ${name} workflow.`)).toBeVisible();
  expect(await confirm()).toBeEnabled();
});

test('Continue work says when it uses the group’s own copy because its workflow was deleted', async () => {
  const { api, groupsApi } = createPreviewScenario('work-group-tickets-stopped');
  const [{ id, workflow_id }] = await groupsApi.currentGroups();
  const stale = await groupsApi.inspectRetainedWork({ group_id: id });
  const request = { project_prefix: 'PV', request_key: 'preview' };
  const { workflow } = await api.createWorkflow({ ...request, name: 'Small fix', source_workflow_id: null });
  await api.makeDefaultWorkflow({ ...request, workflow_id: workflow.id });
  await api.deleteWorkflow({ ...request, workflow_id });
  await expect(groupsApi.continueRetainedWork({ target: { group_id: id }, expected: stale })).rejects.toThrow(
    'Inspect again',
  );
  render(<App api={api} groupsApi={groupsApi} />);
  await openWorkGroup();
  await continueWork();
  expect(
    within(await dialog()).getByText('The Standard workflow was deleted. Uses this group’s own copy of its steps.'),
  ).toBeVisible();
  await userEvent.click(await confirm());
  expect(await bar().findByText('Running')).toBeVisible();
});

test('a ticket waiting for one that is blocked, or for one outside the group, needs something first', async () => {
  await open(
    'work-group-tickets-stopped',
    {},
    {
      integrated: ['PV-13', 'PV-14'],
      reusable: {},
      blocked: { 'PV-14': 'Integrated child PV-14 requires PV-90.', 'PV-15': 'Ticket was canceled.' },
      waiting: { 'PV-16': ['PV-15'], 'PV-17': ['PV-90', 'PV-91'] },
    },
  );
  await continueWork();
  const shown = within(await dialog());
  expect(
    within(shown.getByRole('list', { name: 'Need something from you first' }))
      .getAllByRole('listitem')
      .map((row) => row.textContent!.slice(0, 5)),
  ).toEqual(['PV-14', 'PV-15', 'PV-16', 'PV-17']);
  expect(shown.getByText(/after PV-90, PV-91/)).toBeVisible();
  expect(within(shown.getByRole('list', { name: 'Stay integrated' })).getAllByRole('listitem')).toHaveLength(1);
  expect(shown.queryByRole('list', { name: 'Picked up again' })).not.toBeInTheDocument();
  expect(shown.getByText('Nothing can be picked up yet.')).toBeVisible();
  expect(await confirm()).toBeDisabled();
});

test('the dialog says when only the combined workflow is left', async () => {
  const integrated = ['PV-13', 'PV-14', 'PV-15', 'PV-16', 'PV-17'];
  await open(
    'work-group-tickets-stopped',
    {},
    { integrated, reusable: {}, blocked: {}, waiting: {}, combined_verification: true },
  );
  await continueWork();
  expect(within(await dialog()).getByText('Only the combined workflow is left to run.')).toBeVisible();
  expect(await confirm()).toBeEnabled();
});

test('a problem blocks confirming; Escape closes the dialog and returns focus', async () => {
  const { continued } = await open(
    'work-group-tickets-stopped',
    {},
    { problems: ['Project repository or availability changed.'] },
  );
  await continueWork();
  expect(within(await dialog()).getByText('Project repository or availability changed.')).toBeVisible();
  expect(await confirm()).toBeDisabled();
  await userEvent.keyboard('{Escape}');
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  await waitFor(() => expect(bar().getByRole('button', { name: 'Continue work' })).toHaveFocus());
  expect(continued).not.toHaveBeenCalled();
});

test('another live group of the ticket refuses Continue work and can be opened', async () => {
  const { api, groupsApi } = createPreviewScenario('work-group-tickets-stopped');
  const [stopped] = await groupsApi.currentGroups();
  const other = { ...stopped, id: 'other', status: 'running', started_at: new Date().toISOString() } as GroupSnapshot;
  vi.spyOn(groupsApi, 'currentGroups').mockResolvedValue([other, stopped]);
  render(<App api={api} groupsApi={groupsApi} />);
  const rail = await screen.findByRole('complementary', { name: 'Projects' });
  await userEvent.click(await within(rail).findByRole('button', { name: /^Work groups/ }));
  const ended = within(await screen.findByRole('region', { name: 'Ended' }));
  await userEvent.click(ended.getByRole('button', { name: 'Offline maps' }));
  await continueWork();
  const shown = within(await dialog());
  expect(shown.getByText(/PV-12 already owns the live work group/)).toBeVisible();
  expect(await confirm()).toBeDisabled();
  await userEvent.click(shown.getByRole('button', { name: 'Open work group' }));
  expect(await bar().findByText('Running')).toBeVisible();
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
});

test('a queued group of the ticket refuses Continue work and leads to the queue', async () => {
  const { groupsApi } = await open(
    'work-group-tickets-stopped',
    {},
    { problems: ["PV-12 is queued. It starts from its project's queue when there is room."] },
  );
  const queue = await groupsApi.workGroupQueue('PV');
  const entry = { ticket_ref: 'PV-12', title: 'Offline maps' } as (typeof queue.entries)[number];
  vi.spyOn(groupsApi, 'workGroupQueue').mockResolvedValue({ ...queue, entries: [entry] });
  await continueWork();
  const shown = within(await dialog());
  expect(shown.getByText(/PV-12 is queued/)).toBeVisible();
  expect(await confirm()).toBeDisabled();
  await userEvent.click(shown.getByRole('button', { name: 'Open queue' }));
  expect(await screen.findByRole('region', { name: 'Queue' })).toBeVisible();
});

test.each([
  [{ finishing_cleanup: true }, 'Finishing cleanup'],
  [{ native_cleanup_pending: true }, 'Forge cannot confirm that an agent has exited'],
])('Dismiss and Continue work are unavailable during %o, with the reason as title', async (change, reason) => {
  await open('work-group-tickets-stopped', change);
  for (const name of ['Dismiss', 'Continue work']) {
    expect(bar().getByRole('button', { name })).toBeDisabled();
    expect(bar().getByRole('button', { name })).toHaveAttribute('title', reason);
  }
});

test('a failed inspection says so and starts nothing', async () => {
  const { groupsApi, continued } = await open('work-group-tickets-stopped');
  vi.spyOn(groupsApi, 'inspectRetainedWork').mockRejectedValue(new Error('Repository unavailable'));
  await continueWork();
  const shown = within(await dialog());
  expect(shown.getByRole('alert')).toHaveTextContent('Repository unavailable');
  expect(shown.queryByRole('button', { name: 'Continue work' })).not.toBeInTheDocument();
  expect(continued).not.toHaveBeenCalled();
});

test('an unconfirmed Continue work says so, is sent once, and needs a new inspection', async () => {
  const { groupsApi, continued } = await open('work-group-tickets-stopped');
  continued.mockRejectedValue(new Error('reply lost'));
  const inspect = vi.spyOn(groupsApi, 'inspectRetainedWork');
  await continueWork();
  const button = await confirm();
  fireEvent.click(button);
  fireEvent.click(button);
  const shown = within(await dialog());
  expect(await shown.findByRole('alert')).toHaveTextContent(/not confirmed.*reply lost/i);
  expect(shown.queryByRole('button', { name: 'Continue work' })).not.toBeInTheDocument();
  await userEvent.click(shown.getByRole('button', { name: 'Close' }));
  fireEvent.focus(window);
  await continueWork();
  await confirm();
  expect(inspect).toHaveBeenCalledTimes(2);
  expect(continued).toHaveBeenCalledTimes(1);
});

test('an unconfirmed Dismiss says so and is sent once', async () => {
  const { groupsApi } = await open('work-group-tickets-stopped');
  const dismiss = vi.spyOn(groupsApi, 'dismissResult').mockRejectedValue(new Error('reply lost'));
  const button = bar().getByRole('button', { name: 'Dismiss' });
  fireEvent.click(button);
  fireEvent.click(button);
  expect(await screen.findByRole('alert')).toHaveTextContent(/not confirmed.*reply lost/i);
  fireEvent.focus(window);
  await waitFor(() => expect(button).toBeEnabled());
  expect(dismiss).toHaveBeenCalledTimes(1);
});

test('Tab stays in the dialog while Continue work is starting', async () => {
  const { continued } = await open('work-group-tickets-stopped');
  continued.mockReturnValue(new Promise(() => {}));
  await continueWork();
  await userEvent.click(await confirm());
  const shown = await dialog();
  for (const button of within(shown).getAllByRole('button')) expect(button).toBeDisabled();
  await userEvent.tab();
  expect(shown).toHaveFocus();
  await userEvent.tab({ shift: true });
  expect(shown).toHaveFocus();
});

const refusal = { code: 'invalid_input', message: 'Retained work changed.' };

test('a Continue work Forge refuses says why, not that it is unconfirmed', async () => {
  const { continued } = await open('work-group-tickets-stopped');
  continued.mockRejectedValue(refusal);
  await continueWork();
  await userEvent.click(await confirm());
  const alert = await within(await dialog()).findByRole('alert');
  expect(alert.textContent).toBe('Could not continue the workRetained work changed.');
});

test('a Dismiss Forge refuses says why, not that it is unconfirmed', async () => {
  const { groupsApi } = await open('work-group-tickets-stopped');
  vi.spyOn(groupsApi, 'dismissResult').mockRejectedValue(refusal);
  await userEvent.click(bar().getByRole('button', { name: 'Dismiss' }));
  expect((await screen.findByRole('alert')).textContent).toBe('Retained work changed.');
});

test('a Stop Forge refuses says why, not that it is unconfirmed', async () => {
  const { groupsApi } = await open('work-group-tickets');
  vi.spyOn(groupsApi, 'stopGroup').mockRejectedValue(refusal);
  await userEvent.click(bar().getByRole('button', { name: 'Stop group' }));
  expect((await screen.findByRole('alert')).textContent).toBe('Could not stop the groupRetained work changed.');
});

test('a failed Dismiss shows only on its own result', async () => {
  const { api, groupsApi } = createPreviewScenario('work-group-multiple-results');
  vi.spyOn(groupsApi, 'dismissResult').mockRejectedValue(new Error('reply lost'));
  render(<App api={api} groupsApi={groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /PV-1 Map the terrain/ }));
  await userEvent.click(await screen.findByRole('button', { name: 'View work group result' }));
  await userEvent.click(bar().getByRole('button', { name: 'Dismiss' }));
  expect(await screen.findByText(/Dismiss not confirmed/)).toBeVisible();
  const chooser = bar().getByRole('combobox', { name: 'Work group result' });
  const [first, second] = within(chooser).getAllByRole('option');
  await userEvent.selectOptions(chooser, second);
  expect(screen.queryByText(/Dismiss not confirmed/)).not.toBeInTheDocument();
  await userEvent.selectOptions(chooser, first);
  expect(screen.getByText(/Dismiss not confirmed/)).toBeVisible();
});

test('a group back after a crash says Forge did not close normally and can be continued', async () => {
  await open('work-group-after-crash');
  expect(bar().getByText('Stopped')).toBeVisible();
  expect(screen.getByRole('region', { name: 'Needs attention' })).toHaveTextContent('Forge did not close normally');
  await continueWork();
  await userEvent.click(await confirm());
  expect(await bar().findByText('Running')).toBeVisible();
  expect(screen.queryByRole('region', { name: 'Needs attention' })).not.toBeInTheDocument();
});

test('the overview counts a group back after a crash as needing attention until it is dismissed', async () => {
  const { api, groupsApi } = createPreviewScenario('work-group-after-crash');
  render(<App api={api} groupsApi={groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /^Work groups/ }));
  const ended = within(await screen.findByRole('region', { name: 'Ended' }));
  const card = ended.getByRole('article', { name: 'PV-1 work group' });
  expect(card).toHaveAttribute('data-attention');
  expect(within(card).getByText('Forge did not close normally')).toHaveClass('attention-label');
  expect(card).toHaveTextContent('Continue its work or dismiss it.');
  expect(bar().getByRole('status')).toHaveTextContent('1 needs attention');
  await userEvent.click(within(card).getByRole('button', { name: 'Dismiss' }));
  await waitFor(() => expect(bar().getByRole('status')).toHaveTextContent('0 need attention'));
});
