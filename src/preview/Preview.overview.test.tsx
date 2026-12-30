import { render, screen, within, waitFor, fireEvent } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { App } from '../App';
import { createPreviewScenario } from './scenarios';
import type { AssignmentSummary, GroupSnapshot } from '../generated/orchestration';

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(() => {
    throw new Error('Preview invoked Tauri');
  }),
}));
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(() => {
    throw new Error('Preview subscribed to Tauri');
  }),
}));
afterEach(() => {
  expect(invoke).not.toHaveBeenCalled();
  expect(listen).not.toHaveBeenCalled();
  localStorage.clear();
});

/** The Breadcrumb bar's button on the overview, whose queue panel has one too, or the Tickets toolbar's. */
function queueButton() {
  return within(screen.getByRole('navigation', { name: 'Breadcrumb' })).getByRole('button', {
    name: 'Queue work group',
  });
}

async function openOverview(scenario = 'work-groups-overview') {
  const preview = createPreviewScenario(scenario);
  render(<App api={preview.api} groupsApi={preview.groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /^Work groups/ }));
  return preview;
}

test('Work groups opens on the overview with a card per live group, not the running group', async () => {
  await openOverview();
  const card = await screen.findByRole('article', { name: 'PV-1 work group' });
  expect(screen.queryByRole('region', { name: 'Live Workbench' })).toBeNull();
  await waitFor(() =>
    expect(screen.getByRole('status')).toHaveTextContent(/^1 of 1 working · 0 need attention · 0 queued$/),
  );
  expect(card).toHaveClass('card', 'group-card');
  expect(within(card.querySelector('header')!).getByText('PV-1')).toBeVisible();
  expect(card).toHaveTextContent(/PV-1 · \d+h? ?\d*m · 1 agent/);
  expect(within(card).getByText('Running')).toHaveClass('chip');
  expect(within(card).getByText('feature/atlas')).toHaveClass('chip', 'ref');
  expect(within(card).getByRole('button', { name: 'Map the terrain' })).toBeVisible();
});

test('cards are ordered by start time, oldest first', async () => {
  const preview = createPreviewScenario('work-groups-overview');
  const [group] = await preview.groupsApi.currentGroups();
  const older = {
    ...group,
    id: 'older',
    started_at: '2026-01-01T00:00:00.000Z',
    status: 'attention' as const,
    scope: { ...group.scope, parent: { ...group.scope.parent, ref: 'PV-2', title: 'Review the route' } },
  };
  vi.spyOn(preview.groupsApi, 'currentGroups').mockResolvedValue([group, older]);
  render(<App api={preview.api} groupsApi={preview.groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Work groups, 1 group needs attention' }));
  await screen.findByRole('article', { name: 'PV-2 work group' });
  expect(screen.getAllByRole('article').map((card) => card.getAttribute('aria-label'))).toEqual([
    'PV-2 work group',
    'PV-1 work group',
  ]);
  expect(screen.getByRole('article', { name: 'PV-2 work group' })).toHaveAttribute('data-attention', 'true');
  await waitFor(() =>
    expect(screen.getByRole('status')).toHaveTextContent('2 of 1 working · 1 needs attention · 0 queued'),
  );
});

test('selecting a card opens the group view and the Work groups crumb returns to the overview', async () => {
  await openOverview();
  await userEvent.click(await screen.findByRole('button', { name: 'Map the terrain' }));
  expect(await screen.findByRole('region', { name: 'Live Workbench' })).toBeVisible();
  await userEvent.click(
    within(screen.getByRole('navigation', { name: 'Breadcrumb' })).getByRole('button', { name: 'Work groups' }),
  );
  expect(await screen.findByRole('article', { name: 'PV-1 work group' })).toBeVisible();
  expect(screen.queryByRole('region', { name: 'Live Workbench' })).toBeNull();
});

test('the overview updates as its group progresses, without reloading', async () => {
  const preview = await openOverview();
  const card = await screen.findByRole('article', { name: 'PV-1 work group' });
  const [group] = await preview.groupsApi.currentGroups();
  vi.spyOn(preview.groupsApi, 'currentGroups').mockResolvedValue([{ ...group, revision: 99, status: 'stopping' }]);
  fireEvent.focus(window);
  await waitFor(() => expect(within(card).getByText('Stopping')).toHaveClass('chip'));
});

test('the empty overview says nothing is running and Queue work group opens the launcher; a group that starts opens', async () => {
  await openOverview('work-group-preparation');
  expect(await screen.findByText('No work group is running.')).toBeVisible();
  await userEvent.click(queueButton());
  await userEvent.click(await screen.findByRole('option', { name: /PV-1 ·/ }));
  await userEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  expect(await screen.findByRole('region', { name: 'Live Workbench' })).toBeVisible();
});

test('an archived project’s overview offers no Queue work group', async () => {
  const preview = createPreviewScenario('work-group-preparation');
  const projects = await preview.api.listProjects();
  vi.spyOn(preview.api, 'listProjects').mockResolvedValue(projects.map((p) => ({ ...p, archived: true })));
  render(<App api={preview.api} groupsApi={preview.groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Work groups' }));
  expect(await screen.findByText('No work group is running.')).toBeVisible();
  expect(screen.queryByRole('button', { name: 'Queue work group' })).toBeNull();
});

test('ended groups appear as compact cards below Running, oldest start first, each with its outcome', async () => {
  await openOverview('work-groups-overview-ended');
  const ended = await screen.findByRole('region', { name: 'Ended' });
  expect(
    within(ended)
      .getAllByRole('article')
      .map((card) => card.getAttribute('aria-label')),
  ).toEqual(['PV-92 work group', 'PV-91 work group', 'PV-90 work group', 'PV-93 work group']);
  const retained = within(ended).getByRole('article', { name: 'PV-92 work group' });
  expect(retained).toHaveClass('card', 'group-card', 'group-card-ended');
  expect(retained).toHaveTextContent(/PV-92 · ended \d+h? ?\d*m ago/);
  expect(within(retained).getByText('Stopped · retained work')).toHaveClass('chip');
  expect(within(retained).getByRole('button', { name: 'Map the terrain' })).toBeVisible();
  expect(within(retained).getByRole('group', { name: /^0 of \d+ integrated$/ })).toHaveClass('progress-track');
  expect(retained).toHaveTextContent(/0 of \d+ integrated · worktree kept, can be continued/);
  const stopped = within(ended).getByRole('article', { name: 'PV-91 work group' });
  expect(within(stopped).getByText('Stopped')).toHaveClass('chip');
  const rejected = within(ended).getByRole('article', { name: 'PV-90 work group' });
  expect(within(rejected).getByText('Start rejected')).toHaveClass('chip', 'danger');
  expect(rejected).toHaveTextContent('Agent runtime changed since preparation.');
  const completed = within(ended).getByRole('article', { name: 'PV-93 work group' });
  expect(within(completed).getByText('Completed')).toHaveClass('chip', 'success');
  expect(completed).toHaveTextContent(/1 of \d+ integrated · feature\/atlas/);
  await waitFor(() =>
    expect(screen.getByRole('status')).toHaveTextContent('3 of 1 working or stopped · 0 need attention'),
  );
});

test('a group finishing cleanup stays in Running until its cleanup has finished', async () => {
  const preview = await openOverview('work-groups-overview-ended');
  const running = await screen.findByRole('region', { name: 'Running' });
  const finishing = within(running).getByRole('article', { name: 'PV-1 work group' });
  expect(within(finishing).getByText('Finishing cleanup')).toHaveClass('chip');
  const [group] = await preview.groupsApi.currentGroups();
  vi.spyOn(preview.groupsApi, 'currentGroups').mockResolvedValue([
    { ...group, revision: 99, finishing_cleanup: false },
  ]);
  fireEvent.focus(window);
  const ended = screen.getByRole('region', { name: 'Ended' });
  await waitFor(() => expect(within(ended).getByRole('article', { name: 'PV-1 work group' })).toBeVisible());
  expect(within(running).queryByRole('article')).toBeNull();
});

test('Dismiss removes an ended card; selecting one opens its group view', async () => {
  await openOverview('work-groups-overview-ended');
  const ended = await screen.findByRole('region', { name: 'Ended' });
  const rejected = within(ended).getByRole('article', { name: 'PV-90 work group' });
  await userEvent.click(within(rejected).getByRole('button', { name: 'Dismiss' }));
  await waitFor(() => expect(within(ended).queryByRole('article', { name: 'PV-90 work group' })).toBeNull());
  const retained = within(ended).getByRole('article', { name: 'PV-92 work group' });
  await userEvent.click(within(retained).getByRole('button', { name: 'Map the terrain' }));
  expect(await screen.findByRole('region', { name: 'Live Workbench' })).toBeVisible();
  expect(screen.getByRole('button', { name: 'Continue work' })).toBeVisible();
});

test('the navigation and project rail count live groups needing attention per project', async () => {
  const preview = createPreviewScenario('work-group-active');
  const [group] = await preview.groupsApi.currentGroups();
  const inProject = (prefix: string, id: string, status: GroupSnapshot['status']) => ({
    ...group,
    id,
    status,
    scope: { ...group.scope, parent: { ...group.scope.parent, project_prefix: prefix, ref: `${prefix}-${id}` } },
  });
  const live = vi
    .spyOn(preview.groupsApi, 'currentGroups')
    .mockResolvedValue([
      inProject('PV', '1', 'attention'),
      inProject('PV', '2', 'attention'),
      inProject('PV', '3', 'running'),
      inProject('BC', '4', 'attention'),
      inProject('BC', '5', 'rejected'),
    ]);
  render(<App api={preview.api} groupsApi={preview.groupsApi} />);
  const groupsNav = await screen.findByRole('button', { name: 'Work groups, 2 groups need attention' });
  expect(within(groupsNav).getByText('2')).toHaveClass('count-badge');
  expect(await screen.findByLabelText('1 work group needs attention in BC')).toHaveClass('count-badge');
  expect(screen.getByLabelText('2 work groups need attention in PV')).toHaveClass('count-badge');

  live.mockResolvedValue([inProject('PV', '1', 'running'), inProject('BC', '5', 'stopped')]);
  fireEvent.focus(window);
  await screen.findByRole('button', { name: 'Work groups' });
  expect(document.querySelector('.count-badge')).toBeNull();
});

async function openCardWith(change: (group: GroupSnapshot) => Partial<GroupSnapshot>) {
  const preview = createPreviewScenario('work-groups-overview');
  const [group] = await preview.groupsApi.currentGroups();
  vi.spyOn(preview.groupsApi, 'currentGroups').mockResolvedValue([{ ...group, ...change(group) }]);
  render(<App api={preview.api} groupsApi={preview.groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /^Work groups/ }));
  return screen.findByRole('article', { name: 'PV-1 work group' });
}

function tickets(group: GroupSnapshot, count: number) {
  const ticket = group.scope.included[0] ?? group.scope.parent;
  return Array.from({ length: count }, (_, i) => ({ ...ticket, ref: `PV-${i + 10}`, title: `Ticket ${i + 10}` }));
}

function summary(ticket_ref: string, label: string, extra: Partial<AssignmentSummary> = {}): AssignmentSummary {
  return {
    id: `${ticket_ref}-${label}`,
    ticket_ref,
    label,
    part: 'ticket',
    activity: '',
    root: 'owned',
    attention: [],
    ...extra,
  };
}

function integrated(ticket_ref: string) {
  return { ticket_ref, assignment_id: ticket_ref, base: 'a', head: 'b', no_change: false };
}

test('a running card shows the progress track, each ticket’s step or Integrated, and the Combined workflow line', async () => {
  const card = await openCardWith((group) => ({
    scope: { ...group.scope, included: tickets(group, 3) },
    integrated: [integrated('PV-10')],
    integration_slot: null,
    workflow_lanes: [
      { part: 'ticket', ticket_ref: 'PV-12', step: 'Plan' },
      { part: 'combined', ticket_ref: 'PV-1', step: 'Verify' },
    ],
    assignments: [summary('PV-11', 'Implement', { activity: 'Running the tests' })],
  }));
  expect(card).toHaveTextContent('1 of 3 integrated · Ticket workflow');
  const segments = card.querySelectorAll('.progress-track > span');
  expect([...segments].map((s) => s.getAttribute('data-state'))).toEqual(['integrated', 'running', 'waiting']);
  const lines = within(within(card).getByRole('list', { name: 'Tickets' })).getAllByRole('listitem');
  expect(lines.map((line) => line.textContent)).toEqual([
    'PV-10Ticket 10Integrated',
    'PV-11Ticket 11Running the testsImplement',
    'PV-12Ticket 12Plan',
    'Combined workflowVerify',
  ]);
  expect(card).not.toHaveAttribute('data-attention');
  expect(card.querySelector('.group-card-request')).toBeNull();
});

test('past four tickets a card lists only running and needs-attention tickets, then the N more line', async () => {
  const card = await openCardWith((group) => ({
    scope: { ...group.scope, included: tickets(group, 6) },
    integrated: [integrated('PV-10'), integrated('PV-11')],
    integration_slot: null,
    workflow_lanes: [],
    assignments: [summary('PV-12', 'Implement'), summary('PV-13', 'Review', { attention: ['Pick one'] })],
  }));
  const lines = within(within(card).getByRole('list', { name: 'Tickets' })).getAllByRole('listitem');
  expect(lines.map((line) => line.textContent)).toEqual([
    'PV-12Ticket 12Implement',
    'PV-13Ticket 13Review',
    '4 more · 2 integrated, 2 waiting',
    'Combined workflowWaiting',
  ]);
  expect(card.querySelectorAll('.progress-track > span')).toHaveLength(6);
});

test('a card that needs attention shows the warning edge and the operator request with its ticket and step', async () => {
  const card = await openCardWith((group) => ({
    status: 'attention',
    scope: { ...group.scope, included: tickets(group, 2) },
    integrated: [],
    workflow_lanes: [],
    assignments: [summary('PV-11', 'Review', { attention: ['Choose an outcome for the review'] })],
  }));
  expect(card).toHaveAttribute('data-attention', 'true');
  const request = card.querySelector('.group-card-request') as HTMLElement;
  expect(within(request).getByText('PV-11 · Review')).toHaveClass('attention-label');
  expect(request).toHaveTextContent('Choose an outcome for the review');
  expect(card.querySelector('.progress-track > [data-state="attention"]')).not.toBeNull();
});

const lane = (step: string | null, part: 'ticket' | 'combined' = 'ticket') => ({
  part,
  ticket_ref: part === 'ticket' ? 'PV-10' : 'PV-1',
  step,
});
const keptImplementer = summary('PV-10', 'Implement', { activity: 'routed to Review' });
const startFailure = 'Workspace creation for PV-10 failed (3 attempts)';

test.each<[string, Partial<GroupSnapshot>, number, line: string, mark: string]>([
  [
    'an idle Implementer and a working Review',
    {
      workflow_lanes: [lane('Review')],
      assignments: [keptImplementer, summary('PV-10', 'Review', { activity: 'Reading the branch' })],
    },
    1,
    'PV-10Ticket 10Reading the branchReview',
    'Working',
  ],
  [
    'a Review target that asks while the other works',
    {
      status: 'attention',
      workflow_lanes: [lane('Review')],
      assignments: [
        keptImplementer,
        summary('PV-10', 'Review · Standards'),
        summary('PV-10', 'Review · Spec', { attention: ['Pick one'] }),
      ],
    },
    1,
    'PV-10Ticket 10Review · Spec',
    'Needs attention',
  ],
  [
    'a Merger that resolves a conflict',
    {
      workflow_lanes: [lane(null)],
      assignments: [keptImplementer, summary('PV-10', 'Merger', { id: 'merger', activity: 'Resolving' })],
      integration_slot: { assignment_id: 'merger', ticket_ref: 'PV-10', publishing: false },
    },
    1,
    'PV-10Ticket 10ResolvingMerger',
    'Working',
  ],
  [
    'an idle Implementer whose Review has not started',
    { workflow_lanes: [lane('Review')], assignments: [keptImplementer] },
    1,
    'PV-10Ticket 10Review',
    'Waiting',
  ],
  [
    'a failed start among more than four tickets',
    {
      status: 'attention',
      workflow_lanes: [],
      assignments: [],
      attention: [startFailure],
      start_failures: { 'PV-10': startFailure },
    },
    5,
    'PV-10Ticket 10Could not start',
    'Needs attention',
  ],
  ...['Verify', 'Review', 'Ponytail'].map((step): [string, Partial<GroupSnapshot>, number, string, string] => [
    `a finished Repair before ${step} in the combined workflow`,
    {
      integrated: [integrated('PV-10')],
      workflow_lanes: [lane(null), lane(step, 'combined')],
      assignments: [
        summary('PV-1', 'Repair', { part: 'combined', activity: 'routed on' }),
        summary('PV-1', step, { part: 'combined', activity: 'Checking' }),
      ],
    },
    1,
    `Combined workflowChecking${step}`,
    'Working',
  ]),
])('the card and the run list agree on %s', async (_, change, count, line, mark) => {
  const card = await openCardWith((group) => ({
    integrated: [],
    integration_slot: null,
    ...change,
    scope: { ...group.scope, included: tickets(group, count), prerequisites: [] },
  }));
  const lines = within(within(card).getByRole('list', { name: 'Tickets' })).getAllByRole('listitem');
  expect(lines.map((item) => item.textContent)).toContain(line);
  await userEvent.click(within(card).getByRole('button', { name: 'Map the terrain' }));
  const runs = within(await screen.findByRole('navigation', { name: 'Runs' }));
  const title = line.startsWith('Combined') ? 'Combined workflow' : 'Ticket 10';
  const item = runs.getByText(title).closest('li')!;
  expect(within(item).getAllByRole('img')[0]).toHaveAccessibleName(mark);
});

test('a card shows no request that a later run of the step replaced', async () => {
  const card = await openCardWith((group) => ({
    scope: { ...group.scope, included: tickets(group, 1) },
    integrated: [],
    attention: [],
    workflow_lanes: [lane('Review')],
    assignments: [
      summary('PV-10', 'Review', { id: 'first', root: 'exited', attention: ['Old question'] }),
      summary('PV-10', 'Review', { id: 'second' }),
    ],
  }));
  expect(card).not.toHaveTextContent('Old question');
  expect(card.querySelector('.progress-track > [data-state="running"]')).not.toBeNull();
});

test('several live groups across two projects: each card opens its own group, not only the oldest', async () => {
  await openOverview('work-groups-overview-many');
  await waitFor(() =>
    expect(screen.getByRole('status')).toHaveTextContent('2 of 3 working · 0 need attention · 0 queued'),
  );
  expect(screen.getAllByRole('article').map((card) => card.getAttribute('aria-label'))).toEqual([
    'PV-2 work group',
    'PV-1 work group',
  ]);
  const newer = screen.getByRole('article', { name: 'PV-1 work group' });
  await userEvent.click(within(newer).getByRole('button', { name: 'Map the terrain' }));
  const workbench = await screen.findByRole('region', { name: 'Live Workbench' });
  // Outlast a refresh: the newer group's view stays open instead of closing back to the overview.
  await new Promise((resolve) => setTimeout(resolve, 300));
  expect(workbench).toBeVisible();
  await userEvent.click(
    within(screen.getByRole('navigation', { name: 'Breadcrumb' })).getByRole('button', { name: 'Work groups' }),
  );
  const older = await screen.findByRole('article', { name: 'PV-2 work group' });
  await userEvent.click(within(older).getByRole('button', { name: 'Review the route' }));
  expect(await screen.findByRole('region', { name: 'Live Workbench' })).toBeVisible();
  await userEvent.click(await screen.findByRole('button', { name: /Preview Beacon \(BC\)/ }));
  await userEvent.click(
    within(screen.getByRole('navigation', { name: 'Preview Beacon navigation' })).getByRole('button', {
      name: /^Work groups/,
    }),
  );
  expect(await screen.findByRole('article', { name: 'BC-1 work group' })).toHaveAttribute('data-attention', 'true');
});

test('a group added while others run and the limit leaves room opens and stays open', async () => {
  await openOverview('work-groups-overview-many');
  await screen.findByRole('article', { name: 'PV-1 work group' });
  await userEvent.click(queueButton());
  await userEvent.click(await screen.findByRole('option', { name: /PV-10 ·/ }));
  await userEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  await screen.findByRole('region', { name: 'Live Workbench' });
  // Outlast the observation of the new group: its view stays open instead of closing back to the overview.
  await new Promise((resolve) => setTimeout(resolve, 300));
  expect(screen.getByRole('region', { name: 'Live Workbench' })).toBeVisible();
  await userEvent.click(
    within(screen.getByRole('navigation', { name: 'Breadcrumb' })).getByRole('button', { name: 'Work groups' }),
  );
  expect(await screen.findByRole('article', { name: 'PV-10 work group' })).toBeVisible();
  expect(screen.getByRole('article', { name: 'PV-1 work group' })).toBeVisible();
});

test('the overview has no title or Back; the Breadcrumb bar holds its summary, Refresh and Queue work group', async () => {
  await openOverview();
  await screen.findByRole('article', { name: 'PV-1 work group' });
  const bar = screen.getByRole('navigation', { name: 'Breadcrumb' });
  expect(within(bar).getByText('Work groups')).toHaveAttribute('aria-current', 'page');
  expect(within(bar).getByText('/')).toHaveAttribute('aria-hidden', 'true');
  await waitFor(() => expect(within(bar).getByRole('status')).toHaveTextContent('1 of 1 working · 0 need attention'));
  expect(screen.queryByRole('heading', { name: 'Work groups' })).toBeNull();
  expect(screen.queryByRole('button', { name: 'Back to tickets' })).toBeNull();
  const start = within(bar).getByRole('button', { name: 'Queue work group' });
  await userEvent.click(start);
  await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
  await waitFor(() => expect(start).toHaveFocus());
  const inPanel = within(screen.getByRole('region', { name: 'Queue' })).getByRole('button', {
    name: 'Queue work group',
  });
  await userEvent.click(inPanel);
  await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
  await waitFor(() => expect(inPanel).toHaveFocus());
});

test('the Work groups crumb stays inert until an admitted Start is first observed', async () => {
  const preview = await openOverview('work-group-preparation');
  expect(await screen.findByText('No work group is running.')).toBeVisible();
  const read = preview.groupsApi.currentGroups;
  let release = () => {};
  const held = new Promise<void>((resolve) => (release = resolve));
  vi.spyOn(preview.groupsApi, 'currentGroups').mockImplementation(() => held.then(read));
  await userEvent.click(queueButton());
  await userEvent.click(await screen.findByRole('option', { name: /PV-1 ·/ }));
  await userEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  const crumb = () =>
    within(screen.getByRole('navigation', { name: 'Breadcrumb' })).getByRole('button', { name: 'Work groups' });
  await userEvent.click(await waitFor(crumb));
  // Still on the group: the crumb is a button, not the current page, and the overview stays hidden.
  expect(crumb()).toBeVisible();
  expect(crumb()).toHaveAttribute('aria-disabled', 'true');
  expect(screen.queryByRole('article', { name: 'PV-1 work group' })).toBeNull();
  release();
  expect(await screen.findByRole('region', { name: 'Live Workbench' })).toBeVisible();
  expect(crumb()).not.toHaveAttribute('aria-disabled');
  await userEvent.click(crumb());
  expect(await screen.findByRole('article', { name: 'PV-1 work group' })).toBeVisible();
  expect(screen.queryByRole('region', { name: 'Live Workbench' })).toBeNull();
});

async function addToQueue(ticket: RegExp) {
  await userEvent.click(queueButton());
  const dialog = await screen.findByRole('dialog', { name: 'Queue work group' });
  await userEvent.click(await within(dialog).findByRole('option', { name: ticket }));
  return dialog;
}

test('with room, Add to queue says the group starts right away and opens it', async () => {
  await openOverview('work-group-preparation');
  expect(await screen.findByText('No work group is running.')).toBeVisible();
  const dialog = await addToQueue(/PV-1 ·/);
  expect(await within(dialog).findByText('Starts right away.')).toBeVisible();
  await userEvent.click(within(dialog).getByRole('button', { name: 'Add to queue' }));
  expect(await screen.findByRole('region', { name: 'Live Workbench' })).toBeVisible();
});

test('without room, the dialog names the place, the group waits in order and starts when the live one ends', async () => {
  const preview = await openOverview('work-group-active');
  await screen.findByRole('article', { name: 'PV-1 work group' });
  expect(within(screen.getByRole('region', { name: 'Queue' })).queryByRole('listitem')).toBeNull();
  const dialog = await addToQueue(/PV-10 ·/);
  expect(await within(dialog).findByText('Waits in place 1 of the queue and starts when there is room.')).toBeVisible();
  await userEvent.click(within(dialog).getByRole('button', { name: 'Add to queue' }));

  const queue = await screen.findByRole('region', { name: 'Queue' });
  await within(queue).findByRole('listitem');
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(screen.queryByRole('region', { name: 'Live Workbench' })).toBeNull();
  expect(queueButton()).toHaveFocus();
  expect(await screen.findByText('PV-10 is queued in place 1.')).toHaveAttribute('role', 'status');
  expect(
    within(queue)
      .getAllByRole('listitem')
      .map((entry) => entry.textContent),
  ).toEqual(['1 · PV-10Prepare the expedition']);

  const [group] = await preview.groupsApi.currentGroups();
  await preview.groupsApi.stopGroup({ group_id: group.id });
  expect(
    await within(queue).findByText('PV-10 starts when a place is free. PV-1 (stopped) still takes a place.'),
  ).toBeVisible();
  expect(queue).toHaveTextContent('1 of 1 stopped');
  const stopped = screen.getByRole('article', { name: 'PV-1 work group' });
  expect(stopped).toHaveTextContent('Still takes a place in the limit until you continue or dismiss it.');
  await userEvent.click(within(stopped).getByRole('button', { name: 'Dismiss' }));
  expect(await screen.findByRole('article', { name: 'PV-10 work group' })).toBeVisible();
  await waitFor(() => expect(within(queue).queryByRole('listitem')).toBeNull());
});

test('a stopped group’s ticket queued afresh starts at a limit of 1 and takes over its place', async () => {
  const preview = await openOverview('work-group-active');
  const [group] = await preview.groupsApi.currentGroups();
  await preview.groupsApi.stopGroup({ group_id: group.id });
  const panel = await screen.findByRole('region', { name: 'Queue' });
  await waitFor(() => expect(panel).toHaveTextContent('1 of 1 stopped'));
  const dialog = await addToQueue(/PV-1 ·/);
  expect(await within(dialog).findByText('Starts right away.')).toBeVisible();
  await userEvent.click(within(dialog).getByRole('button', { name: 'Add to queue' }));
  expect(await screen.findByRole('region', { name: 'Live Workbench' })).toBeVisible();
  await userEvent.click(
    within(screen.getByRole('navigation', { name: 'Breadcrumb' })).getByRole('button', { name: 'Work groups' }),
  );
  await waitFor(() => expect(screen.getByRole('status')).toHaveTextContent(/^1 of 1 working ·/));
  expect(screen.queryByText(/Still takes a place/)).toBeNull();
});

test('a paused group counts without an answer window, and the sentence names it beside a stopped one', async () => {
  const preview = createPreviewScenario('work-group-paused');
  const [paused] = await preview.groupsApi.currentGroups();
  const stopped = {
    ...paused,
    id: 'stopped',
    status: 'stopped' as const,
    feature: null,
    scope: { ...paused.scope, parent: { ...paused.scope.parent, ref: 'PV-2' } },
  };
  const replaced = { ...stopped, id: 'replaced', superseded: true };
  vi.spyOn(preview.groupsApi, 'currentGroups').mockResolvedValue([paused, stopped]);
  vi.spyOn(preview.groupsApi, 'retainedResults').mockResolvedValue([replaced]);
  render(<App api={preview.api} groupsApi={preview.groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /^Work groups/ }));
  const panel = await screen.findByRole('region', { name: 'Queue' });
  await waitFor(() => expect(panel).toHaveTextContent('2 of 1 paused or stopped'));
  expect(
    within(panel).getByText(
      'Over the limit: a group you add starts when 2 places are free. PV-1 (paused) and PV-2 (stopped) still take a place.',
    ),
  ).toBeVisible();
  // Without a feature worktree there is nothing to continue; the replaced group takes no place.
  expect(screen.getAllByText('Still takes a place in the limit until you dismiss it.')).toHaveLength(1);
});

test('unreadable groups say why and offer only Dismiss, and one of a known project keeps its place', async () => {
  const { groupsApi } = await openOverview('work-groups-unreadable');
  const listed = within(await screen.findByRole('region', { name: 'Unreadable' }));
  const known = listed.getByRole('article', { name: 'PV-12 unreadable work group' });
  const unknown = listed.getByRole('article', { name: 'Unknown unreadable work group' });
  expect(within(known).getByText('Unreadable')).toHaveClass('chip', 'danger');
  expect(known).toHaveTextContent('Offline maps');
  expect(known).toHaveTextContent('feature/offline-maps');
  expect(known).toHaveTextContent('A newer Forge saved it, in format 2.');
  expect(known).toHaveTextContent('Still takes a place in the limit until you dismiss it.');
  expect(known).toHaveTextContent('Branches and worktrees stay.');
  expect(unknown).toHaveTextContent('Unknown project');
  expect(unknown).toHaveTextContent('Its group.json is damaged');
  expect(unknown).not.toHaveTextContent('takes a place');
  for (const card of [known, unknown])
    expect(
      within(card)
        .getAllByRole('button')
        .map((button) => button.textContent),
    ).toEqual(['Dismiss']);
  const status = screen.getByRole('status');
  await waitFor(() => expect(status).toHaveTextContent('1 of 1 unreadable · 2 need attention · 0 queued'));
  expect(screen.getByRole('region', { name: 'Queue' })).toHaveTextContent(
    'a group you add starts when a place is free. PV-12 (unreadable) still takes a place.',
  );

  const dismiss = vi.spyOn(groupsApi, 'dismissResult').mockRejectedValueOnce(new Error('Permission denied'));
  await userEvent.click(within(known).getByRole('button', { name: 'Dismiss' }));
  expect(await within(known).findByRole('alert')).toHaveTextContent('Permission denied');
  await userEvent.click(within(known).getByRole('button', { name: 'Dismiss' }));
  await waitFor(() => expect(known).not.toBeInTheDocument());
  expect(dismiss).toHaveBeenLastCalledWith({ group_id: 'preview-newer' });
  await waitFor(() => expect(status).toHaveTextContent('0 of 1 working · 1 needs attention · 0 queued'));
  await userEvent.click(within(unknown).getByRole('button', { name: 'Dismiss' }));
  await waitFor(() => expect(screen.queryByRole('region', { name: 'Unreadable' })).toBeNull());
});

test('a refused addition shows its reason in the dialog and changes nothing', async () => {
  const preview = await openOverview('work-group-active');
  await screen.findByRole('article', { name: 'PV-1 work group' });
  const dialog = await addToQueue(/PV-10 ·/);
  vi.spyOn(preview.groupsApi, 'queue').mockRejectedValueOnce({
    code: 'invalid_input',
    message: 'PV-12 is queued with the branch same. Choose another feature branch name.',
  });
  await userEvent.click(within(dialog).getByRole('button', { name: 'Add to queue' }));
  expect(await within(dialog).findByRole('alert')).toHaveTextContent('PV-12 is queued with the branch same.');
  expect(within(dialog).getByRole('button', { name: 'Add to queue' })).toBeEnabled();
  await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
  expect(within(screen.getByRole('region', { name: 'Queue' })).queryByRole('listitem')).toBeNull();
});

test('a ticket that is already queued says so and offers to open the queue', async () => {
  const preview = createPreviewScenario('work-group-active');
  render(<App api={preview.api} groupsApi={preview.groupsApi} />);
  await screen.findByRole('button', { name: /PV-10 Prepare the expedition/ });
  await userEvent.click(within(await addToQueue(/PV-10 ·/)).getByRole('button', { name: 'Add to queue' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

  const dialog = await addToQueue(/PV-10 ·/);
  expect(await within(dialog).findByText('PV-10 is already queued in place 1.')).toBeVisible();
  expect(within(dialog).queryByRole('button', { name: 'Add to queue' })).toBeNull();
  await userEvent.click(within(dialog).getByRole('button', { name: 'Open queue' }));
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(await screen.findByRole('region', { name: 'Queue' })).toHaveFocus();
});

test('a lost Add to queue response is observed in the queue, never resent', async () => {
  const preview = await openOverview('work-group-active');
  await screen.findByRole('article', { name: 'PV-1 work group' });
  const add = preview.groupsApi.queue;
  const lost = vi.spyOn(preview.groupsApi, 'queue').mockImplementation(async (request) => {
    await add(request);
    throw new Error('Live command response timed out.');
  });
  const dialog = await addToQueue(/PV-10 ·/);
  await userEvent.click(await within(dialog).findByRole('button', { name: 'Add to queue' }));
  expect(await within(dialog).findByRole('alert')).toHaveTextContent('do not resend Add to queue');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Observe outcome' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  await waitFor(() => expect(screen.getByRole('region', { name: 'Queue' })).toHaveTextContent('PV-10'));
  expect(lost).toHaveBeenCalledTimes(1);
});

test('the queue lists its entries in order: being checked, unable to start with the reason, and waiting', async () => {
  const preview = createPreviewScenario('work-groups-overview');
  const entry = (n: number, starting: boolean, reason: string | null) => ({
    ticket_ref: `PV-${n}`,
    title: `Ticket ${n}`,
    starting_ref: 'main',
    feature_branch: `feature/${n}`,
    workflow_id: 'preview-workflow-1',
    starting,
    checking: false,
    reason,
  });
  vi.spyOn(preview.groupsApi, 'workGroupQueue').mockResolvedValue({
    limit: 1,
    answer_window_minutes: 5,
    held_by: null,
    starts_at_once: false,
    starts_in_place: [],
    workflows: [{ id: 'preview-workflow-1', name: 'Standard' }],
    entries: [entry(7, false, 'Branch feature/7 already exists.'), entry(5, true, null), entry(6, false, null)],
  });
  render(<App api={preview.api} groupsApi={preview.groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Work groups' }));
  const queue = await screen.findByRole('list', { name: 'Queued work groups' });
  expect(
    within(queue)
      .getAllByRole('listitem')
      .map((row) => row.textContent),
  ).toEqual([
    '1 · PV-7Ticket 7Cannot start Branch feature/7 already exists.EditRetry',
    '2 · PV-5 · StartingTicket 5',
    '3 · PV-6Ticket 6',
  ]);
  expect(screen.getByRole('region', { name: 'Queue' })).toHaveTextContent('PV-5 is starting.');
});

const pips = (panel: HTMLElement) =>
  [...panel.querySelectorAll('.progress-track > span')].map((pip) => pip.getAttribute('data-state'));

test('the panel sits between Running and Ended with the count, the limit, what starts next and the entries', async () => {
  await openOverview('work-groups-queue-busy');
  const panel = await screen.findByRole('region', { name: 'Queue' });
  expect(
    await within(panel).findByText(/^PV-41 starts when a group finishes, or in 3:\d\d if PV-2 is still unanswered\.$/),
  ).toBeVisible();
  expect(panel).toHaveTextContent('2 of 2 working');
  expect(pips(panel)).toEqual(['working', 'working']);
  expect(within(panel).getByRole('group', { name: 'Work group limit' })).toHaveTextContent('2');
  expect(within(panel).getAllByRole('listitem')).toHaveLength(12);
  expect(within(panel).getByRole('button', { name: 'Queue work group' })).toBeVisible();
  expect(screen.getByRole('status')).toHaveTextContent('2 of 2 working · 2 need attention · 12 queued');
  const regions = ['Running', 'Queue', 'Ended'].map((name) => screen.getByRole('region', { name }));
  expect(regions[0].compareDocumentPosition(regions[1])).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
  expect(regions[1].compareDocumentPosition(regions[2])).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
});

test('an idle card drains the time left to answer; when it runs out the group no longer counts', async () => {
  const preview = createPreviewScenario('work-groups-overview');
  const [group] = await preview.groupsApi.currentGroups();
  const idleFor = (ms: number) => new Date(Date.now() - ms).toISOString();
  vi.spyOn(preview.groupsApi, 'currentGroups').mockResolvedValue([
    { ...group, status: 'attention', idle_since: idleFor(5 * 60_000 - 2_500) },
  ]);
  render(<App api={preview.api} groupsApi={preview.groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /^Work groups/ }));
  const card = await screen.findByRole('article', { name: 'PV-1 work group' });
  await waitFor(() => expect(card).toHaveTextContent(/0:0[1-3] left to answer/));
  expect(card.querySelector<HTMLElement>('.answer-window-bar > span')!.style.width).toMatch(/^0\.\d+%$|^1%$/);
  expect(screen.getByRole('status')).toHaveTextContent('1 of 1 working · 1 needs attention');

  // The window runs out without another observation.
  await waitFor(
    () => expect(card).toHaveTextContent('Not counted towards the limit. It resumes as soon as you answer.'),
    { timeout: 4000 },
  );
  expect(card.querySelector('.answer-window-bar')).toBeNull();
  expect(screen.getByRole('status')).toHaveTextContent('0 of 1 working · 1 needs attention');
  expect(screen.getByRole('region', { name: 'Queue' })).toHaveTextContent('0 of 1 working');
});

test('a group needing attention while another agent in it works shows no time left', async () => {
  const card = await openCardWith(() => ({ status: 'attention', idle_since: null }));
  await waitFor(() => expect(screen.getByRole('status')).toHaveTextContent('1 of 1 working · 1 needs attention'));
  expect(card.querySelector('.answer-window')).toBeNull();
});

test('a group unanswered past its window leaves its place to the next one', async () => {
  await openOverview('work-groups-queue-unanswered');
  const idle = await screen.findByRole('article', { name: 'PV-2 work group' });
  await waitFor(() => expect(idle).toHaveTextContent('Not counted towards the limit.'));
  const panel = screen.getByRole('region', { name: 'Queue' });
  expect(panel).toHaveTextContent('1 of 1 working');
  expect(within(panel).getByText('PV-41 starts when a group finishes.')).toBeVisible();
  expect(panel).not.toHaveTextContent(/answer/);
});

test('the answer window is a row of whole minutes in Project settings, and 0 stops counting idle groups at once', async () => {
  const preview = await openOverview('work-groups-queue-busy');
  const idle = await screen.findByRole('article', { name: 'PV-2 work group' });
  await waitFor(() => expect(idle).toHaveTextContent('left to answer'));
  await userEvent.click(screen.getByRole('button', { name: 'Project settings' }));
  const field = await screen.findByRole('textbox', { name: 'Answer window in minutes' });
  await waitFor(() => expect(field).toHaveValue('5'));
  const save = screen.getByRole('button', { name: 'Save answer window' });
  expect(save).toBeDisabled();
  await userEvent.clear(field);
  await userEvent.type(field, '1.5');
  expect(save).toBeDisabled();
  expect(field).toBeInvalid();
  await userEvent.clear(field);
  await userEvent.type(field, '0{Enter}');
  await waitFor(async () => expect((await preview.groupsApi.workGroupQueue('PV')).answer_window_minutes).toBe(0));
  await waitFor(() => expect(save).toBeDisabled());
  expect(field).toHaveValue('0');

  await userEvent.click(screen.getByRole('button', { name: /^Work groups/ }));
  expect(await screen.findByRole('article', { name: 'PV-2 work group' })).toHaveTextContent('Not counted');
});

test('an answer window that could not be saved keeps the draft and says why', async () => {
  const preview = await openOverview('work-group-active');
  vi.spyOn(preview.groupsApi, 'setAnswerWindow').mockRejectedValue({ code: 'storage', message: 'Disk is full.' });
  await userEvent.click(screen.getByRole('button', { name: 'Project settings' }));
  const field = await screen.findByRole('textbox', { name: 'Answer window in minutes' });
  await waitFor(() => expect(field).toHaveValue('5'));
  await userEvent.clear(field);
  await userEvent.type(field, '12{Enter}');
  expect(await screen.findByRole('alert')).toHaveTextContent('Forge could not safely access its data.');
  expect(field).toHaveValue('12');
});

test('past the limit the extra pips warn and the sentence says how many groups must finish first', async () => {
  await openOverview('work-groups-queue-over');
  const panel = await screen.findByRole('region', { name: 'Queue' });
  expect(await within(panel).findByText('Over the limit: PV-41 starts when 3 groups finish.')).toBeVisible();
  expect(panel).toHaveTextContent('3 of 1 working');
  expect(pips(panel)).toEqual(['working', 'attention', 'attention']);
});

test('an empty queue says when an added group starts, with room and without', async () => {
  await openOverview('work-group-active');
  const panel = await screen.findByRole('region', { name: 'Queue' });
  expect(
    await within(panel).findByText('The queue is empty: a group you add starts when a group finishes.'),
  ).toBeVisible();
  await userEvent.click(within(panel).getByRole('button', { name: 'Raise work group limit' }));
  expect(await within(panel).findByText('The queue is empty: a group you add starts right away.')).toBeVisible();
  expect(panel).toHaveTextContent('1 of 2 working');
  expect(pips(panel)).toEqual(['working', null]);
});

test('raising the limit starts the queued groups that now fit; lowering it stops none and never passes 1', async () => {
  const preview = await openOverview('work-groups-queue-over');
  const panel = await screen.findByRole('region', { name: 'Queue' });
  const raise = await within(panel).findByRole('button', { name: 'Raise work group limit' });
  // Four quick presses, none lost while an earlier one is being saved.
  for (let press = 0; press < 4; press++) await userEvent.click(raise);
  await waitFor(() => expect(panel).toHaveTextContent('5 of 5 working'));
  expect(await screen.findByRole('article', { name: 'PV-41 work group' })).toBeVisible();
  expect(screen.getByRole('article', { name: 'PV-42 work group' })).toBeVisible();
  expect((await preview.groupsApi.workGroupQueue('PV')).limit).toBe(5);

  const lower = within(panel).getByRole('button', { name: 'Lower work group limit' });
  for (let press = 0; press < 6; press++) await userEvent.click(lower);
  await waitFor(() => expect(panel).toHaveTextContent('5 of 1 working'));
  expect(lower).toHaveAttribute('aria-disabled', 'true');
  expect(lower).toHaveFocus();
  expect((await preview.groupsApi.workGroupQueue('PV')).limit).toBe(1);
  expect(within(screen.getByRole('region', { name: 'Running' })).getAllByRole('article')).toHaveLength(5);
});

test('a limit that could not be saved goes back and says why', async () => {
  const preview = await openOverview('work-group-active');
  const panel = await screen.findByRole('region', { name: 'Queue' });
  vi.spyOn(preview.groupsApi, 'setWorkGroupLimit').mockRejectedValue({ code: 'storage', message: 'Disk is full.' });
  await userEvent.click(await within(panel).findByRole('button', { name: 'Raise work group limit' }));
  expect(await within(panel).findByRole('alert')).toHaveTextContent('Forge could not safely access its data.');
  expect(panel).toHaveTextContent('1 of 1 working');
});

test('holding the queue starts nothing, even with room, until it is resumed', async () => {
  const preview = await openOverview('work-group-active');
  const panel = await screen.findByRole('region', { name: 'Queue' });
  await userEvent.click(await within(panel).findByRole('button', { name: 'Hold queue' }));
  const resume = await within(panel).findByRole('button', { name: 'Resume queue' });
  expect(resume).toHaveFocus();
  expect(within(panel).getByText('Held: nothing new starts until you resume the queue.')).toBeVisible();
  expect(screen.getByRole('status')).toHaveTextContent(/^1 of 1 working · 0 need attention · 0 queued · Held$/);

  await userEvent.click(within(panel).getByRole('button', { name: 'Raise work group limit' }));
  await waitFor(async () => expect((await preview.groupsApi.workGroupQueue('PV')).limit).toBe(2));
  const dialog = await addToQueue(/PV-10 ·/);
  expect(
    await within(dialog).findByText('The queue is held, so this group waits in place 1 until you resume it.'),
  ).toBeVisible();
  await userEvent.click(within(dialog).getByRole('button', { name: 'Add to queue' }));
  expect(await within(panel).findByRole('listitem')).toHaveTextContent('PV-10');
  expect(screen.queryByRole('article', { name: 'PV-10 work group' })).toBeNull();

  await userEvent.click(resume);
  expect(await screen.findByRole('article', { name: 'PV-10 work group' })).toBeVisible();
  expect(await within(panel).findByRole('button', { name: 'Hold queue' })).toBeVisible();
  expect(screen.getByText(/^2 of 2 working · 0 need attention · 0 queued$/)).toBeVisible();
});

test('a queue held on opening says Forge was reopened', async () => {
  await openOverview('work-groups-queue-reopened');
  const panel = await screen.findByRole('region', { name: 'Queue' });
  expect(
    await within(panel).findByText('Held because Forge was reopened: nothing new starts until you resume the queue.'),
  ).toBeVisible();
  expect(within(panel).getAllByRole('listitem')).toHaveLength(4);
  expect(screen.getByText('No work group is running.')).toBeVisible();
  await userEvent.click(within(panel).getByRole('button', { name: 'Resume queue' }));
  expect(await screen.findByRole('article', { name: 'PV-42 work group' })).toBeVisible();
  expect(within(panel).getAllByRole('listitem')).toHaveLength(2);
});

test('a hold that could not be saved says why and leaves the queue as it was', async () => {
  const preview = await openOverview('work-group-active');
  const panel = await screen.findByRole('region', { name: 'Queue' });
  vi.spyOn(preview.groupsApi, 'setWorkGroupQueueHeld').mockRejectedValue({ code: 'storage', message: 'Disk is full.' });
  await userEvent.click(await within(panel).findByRole('button', { name: 'Hold queue' }));
  expect(await within(panel).findByRole('alert')).toHaveTextContent('Forge could not safely access its data.');
  expect(within(panel).getByRole('button', { name: 'Hold queue' })).toBeVisible();
});

test('an archived project shows its queue and limit read-only', async () => {
  const preview = createPreviewScenario('work-groups-queue-busy');
  const projects = await preview.api.listProjects();
  vi.spyOn(preview.api, 'listProjects').mockResolvedValue(projects.map((p) => ({ ...p, archived: true })));
  render(<App api={preview.api} groupsApi={preview.groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /^Work groups/ }));
  const panel = await screen.findByRole('region', { name: 'Queue' });
  await waitFor(() => expect(within(panel).getAllByRole('listitem')).toHaveLength(12));
  expect(panel).toHaveTextContent('2 of 2 working');
  expect(panel).toHaveTextContent('Nothing starts while the project is archived.');
  expect(within(panel).queryByRole('button')).toBeNull();
});

const queuePanel = () => screen.getByRole('region', { name: 'Queue' });
const order = () =>
  within(queuePanel())
    .getAllByRole('listitem')
    .map((row) => /PV-\d+/.exec(row.textContent)![0]);
const grip = (ref: string) => within(queuePanel()).getByRole('button', { name: new RegExp(`^Move ${ref},`) });
const savedOrder = async (preview: Awaited<ReturnType<typeof openOverview>>) =>
  (await preview.groupsApi.workGroupQueue('PV')).entries.map((entry) => entry.ticket_ref);
/** Opens an entry's menu and picks an action. */
async function pick(ref: string, action: string) {
  await userEvent.click(within(queuePanel()).getByRole('button', { name: `Actions for ${ref}` }));
  await userEvent.click(within(screen.getByRole('menu', { name: ref })).getByRole('menuitem', { name: action }));
}
/** The over-limit queue: PV-41, PV-42, PV-43, with rows 40px tall from y = 100. */
async function openQueueOfThree() {
  const preview = await openOverview('work-groups-queue-over');
  await screen.findByRole('button', { name: /^Move PV-43,/ });
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
    const row = this.closest('.queue-entry');
    const index = row ? [...row.parentElement!.children].indexOf(row) : 0;
    return new DOMRect(0, 100 + index * 40, 360, row ? 40 : 120);
  });
  return preview;
}
afterEach(() => vi.restoreAllMocks());

test('dragging an entry by its grip shows where it lands and saves the new order', async () => {
  const preview = await openQueueOfThree();
  fireEvent.pointerDown(grip('PV-43'), { button: 0, clientY: 200 });
  fireEvent.pointerMove(window, { clientY: 145 });
  const rows = within(queuePanel()).getAllByRole('listitem');
  expect(rows.map((row) => row.dataset.drop)).toEqual([undefined, 'before', undefined]);
  expect(order()).toEqual(['PV-41', 'PV-42', 'PV-43']);
  fireEvent.pointerUp(window, { clientY: 145 });
  await waitFor(() => expect(order()).toEqual(['PV-41', 'PV-43', 'PV-42']));
  await waitFor(async () => expect(await savedOrder(preview)).toEqual(['PV-41', 'PV-43', 'PV-42']));

  // Past the last entry is the end.
  fireEvent.pointerDown(grip('PV-41'), { button: 0, clientY: 120 });
  fireEvent.pointerMove(window, { clientY: 215 });
  fireEvent.pointerUp(window, { clientY: 215 });
  await waitFor(async () => expect(await savedOrder(preview)).toEqual(['PV-43', 'PV-42', 'PV-41']));
});

test('a drag cancelled with Escape or dropped in place changes nothing', async () => {
  const preview = await openQueueOfThree();
  const move = vi.spyOn(preview.groupsApi, 'moveQueued');
  fireEvent.pointerDown(grip('PV-43'), { button: 0, clientY: 200 });
  fireEvent.pointerMove(window, { clientY: 105 });
  fireEvent.keyDown(window, { key: 'Escape' });
  fireEvent.pointerUp(window, { clientY: 105 });
  fireEvent.pointerDown(grip('PV-42'), { button: 0, clientY: 160 });
  fireEvent.pointerMove(window, { clientY: 130 });
  fireEvent.pointerUp(window, { clientY: 130 });
  expect(move).not.toHaveBeenCalled();
  expect(order()).toEqual(['PV-41', 'PV-42', 'PV-43']);
});

test('arrow keys on a grip move the entry one place, keeping focus and naming the new place', async () => {
  const preview = await openQueueOfThree();
  grip('PV-41').focus();
  expect(grip('PV-41')).toHaveAccessibleName('Move PV-41, place 1 of 3');
  await userEvent.keyboard('{ArrowUp}{ArrowDown}{ArrowDown}{ArrowDown}');
  expect(order()).toEqual(['PV-42', 'PV-43', 'PV-41']);
  expect(grip('PV-41')).toHaveFocus();
  expect(grip('PV-41')).toHaveAccessibleName('Move PV-41, place 3 of 3');
  await userEvent.keyboard('{ArrowUp}');
  await waitFor(async () => expect(await savedOrder(preview)).toEqual(['PV-42', 'PV-41', 'PV-43']));
  expect(order()).toEqual(['PV-42', 'PV-41', 'PV-43']);
  expect(grip('PV-41')).toHaveFocus();
});

test('the menu moves an entry to the top and removes it, leaving the others in order', async () => {
  const preview = await openQueueOfThree();
  await pick('PV-43', 'Move to top');
  await waitFor(() => expect(order()).toEqual(['PV-43', 'PV-41', 'PV-42']));
  await userEvent.click(within(queuePanel()).getByRole('button', { name: 'Actions for PV-43' }));
  expect(screen.getByRole('menuitem', { name: 'Move to top' })).toBeDisabled();
  await userEvent.keyboard('{Escape}');
  await pick('PV-41', 'Remove from queue');
  await waitFor(() => expect(order()).toEqual(['PV-43', 'PV-42']));
  expect(queuePanel()).toHaveFocus();
  expect(await savedOrder(preview)).toEqual(['PV-43', 'PV-42']);
});

test('Edit reopens the dialog filled in, runs the checks again and keeps the place', async () => {
  const preview = await openQueueOfThree();
  await pick('PV-42', 'Edit');
  const dialog = await screen.findByRole('dialog', { name: 'Edit queued work group' });
  const branch = within(dialog).getByRole('textbox', { name: 'New feature branch' });
  const startingRef = within(dialog).getByRole('textbox', { name: 'Starting ref' });
  expect(branch).toHaveValue('feature/pv-42');
  expect(startingRef).toHaveValue('main');
  expect(within(dialog).getByText('Keeps place 2 of the queue.')).toBeVisible();
  const save = within(dialog).getByRole('button', { name: 'Save' });
  await waitFor(() => expect(save).toBeEnabled());

  // A failed check, then a refused save: each says why and can be corrected.
  await userEvent.clear(branch);
  await userEvent.type(branch, 'main');
  await userEvent.click(save);
  expect(await within(dialog).findByRole('alert')).toHaveTextContent('Local branch main already exists.');
  await userEvent.clear(branch);
  await userEvent.type(branch, 'feature/pv-43');
  await userEvent.click(save);
  await waitFor(() =>
    expect(within(dialog).getByRole('alert')).toHaveTextContent('PV-43 is queued with the branch feature/pv-43.'),
  );
  await userEvent.clear(branch);
  await userEvent.type(branch, 'feature/crossings');
  await userEvent.clear(startingRef);
  await userEvent.type(startingRef, 'origin/main');
  await userEvent.click(save);
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  expect(within(queuePanel()).getByRole('button', { name: 'Actions for PV-42' })).toHaveFocus();
  expect(await savedOrder(preview)).toEqual(['PV-41', 'PV-42', 'PV-43']);
  expect((await preview.groupsApi.workGroupQueue('PV')).entries[1]).toMatchObject({
    starting_ref: 'origin/main',
    feature_branch: 'feature/crossings',
  });
});

test('an entry that is Starting offers no change, and one that has just started is refused with the reason', async () => {
  const preview = createPreviewScenario('work-groups-queue-over');
  const read = preview.groupsApi.workGroupQueue;
  vi.spyOn(preview.groupsApi, 'workGroupQueue').mockImplementation(async (prefix) => {
    const queue = await read(prefix);
    queue.entries[0].starting = true;
    return queue;
  });
  render(<App api={preview.api} groupsApi={preview.groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /^Work groups/ }));
  expect(await screen.findByRole('button', { name: 'Actions for PV-41' })).toBeDisabled();
  expect(grip('PV-41')).toBeDisabled();

  const started = 'PV-42 has just started, so it can no longer be changed.';
  vi.spyOn(preview.groupsApi, 'moveQueued').mockRejectedValue({ code: 'invalid_input', message: started });
  await pick('PV-42', 'Move to top');
  expect(await within(queuePanel()).findByRole('alert')).toHaveTextContent(started);
  expect(order()).toEqual(['PV-41', 'PV-42', 'PV-43']);
});

test('the queue can be reordered while nothing is running', async () => {
  const preview = await openQueueOfThree();
  for (const group of await preview.groupsApi.currentGroups())
    vi.spyOn(preview.groupsApi, 'currentGroups').mockResolvedValue([{ ...group, status: 'stopped' }]);
  await preview.groupsApi.setWorkGroupLimit('PV', 1);
  await waitFor(() => expect(screen.getByText('No work group is running.')).toBeVisible());
  await pick('PV-42', 'Move to top');
  await waitFor(() => expect(order()).toEqual(['PV-42', 'PV-41', 'PV-43']));
});

const status = () => screen.getByRole('status');

test('an entry that cannot start says why, offers Edit and Retry, and counts everywhere until Retry clears it', async () => {
  await openOverview('work-groups-queue-busy');
  const row = (await screen.findByRole('button', { name: 'Retry PV-43' })).closest('li')!;
  expect(row).toHaveAttribute('data-attention', 'true');
  expect(row).toHaveTextContent('Cannot start Branch feature/pv-43 already exists.');
  expect(within(row).getByText('Cannot start')).toHaveClass('attention-label');
  expect(within(row).getByRole('button', { name: 'Edit PV-43' })).toBeVisible();
  expect(status()).toHaveTextContent('2 need attention');
  expect(screen.getByRole('button', { name: 'Work groups, 2 groups need attention' })).toBeVisible();
  expect(screen.getByLabelText('2 work groups need attention in PV')).toBeVisible();

  await userEvent.click(within(row).getByRole('button', { name: 'Retry PV-43' }));
  await waitFor(() => expect(row).not.toHaveAttribute('data-attention'));
  expect(within(row).queryByRole('button', { name: 'Retry PV-43' })).toBeNull();
  await waitFor(() => expect(status()).toHaveTextContent('1 needs attention'));
  expect(screen.getByRole('button', { name: 'Work groups, 1 group needs attention' })).toBeVisible();
  expect(screen.getByLabelText('1 work group needs attention in PV')).toBeVisible();
});

test('Edit on an entry that cannot start opens its dialog, and saving clears the reason', async () => {
  await openOverview('work-groups-queue-busy');
  await userEvent.click(await screen.findByRole('button', { name: 'Edit PV-43' }));
  const dialog = await screen.findByRole('dialog', { name: 'Edit queued work group' });
  const branch = within(dialog).getByRole('textbox', { name: 'New feature branch' });
  await userEvent.clear(branch);
  await userEvent.type(branch, 'feature/peaks');
  const save = within(dialog).getByRole('button', { name: 'Save' });
  await waitFor(() => expect(save).toBeEnabled());
  await userEvent.click(save);
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  await waitFor(() => expect(screen.queryByText('Cannot start')).toBeNull());
  expect(screen.getByRole('button', { name: 'Actions for PV-43' })).toHaveFocus();
  await waitFor(() => expect(status()).toHaveTextContent('1 needs attention'));
});

test('when no entry can start the sentence says so; one checked again keeps its reason and refuses a second Retry', async () => {
  const preview = createPreviewScenario('work-groups-queue-over');
  const read = preview.groupsApi.workGroupQueue;
  vi.spyOn(preview.groupsApi, 'workGroupQueue').mockImplementation(async (prefix) => {
    const queue = await read(prefix);
    const entries = queue.entries.map((entry, index) => ({ ...entry, reason: 'No runtime.', checking: index === 0 }));
    return { ...queue, entries };
  });
  const retry = vi.spyOn(preview.groupsApi, 'retryQueued');
  render(<App api={preview.api} groupsApi={preview.groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /^Work groups/ }));
  expect(await screen.findByText('No queued group can start. Fix or retry one.')).toBeVisible();
  const checking = screen.getByRole('button', { name: 'Checking PV-41' });
  expect(checking).toHaveTextContent('Checking…');
  await userEvent.click(checking);
  expect(retry).not.toHaveBeenCalled();
  expect(screen.getByRole('button', { name: 'Edit PV-41' })).toBeDisabled();
  expect(grip('PV-41')).toBeEnabled();
  expect(screen.getByRole('button', { name: 'Retry PV-42' })).toBeEnabled();
});

test('a group rejected before it was first observed closes and its entry shows why in the queue', async () => {
  const preview = await openOverview('work-group-preparation');
  const { groupsApi } = preview;
  await screen.findByText('No work group is running.');
  const add = groupsApi.queue;
  vi.spyOn(groupsApi, 'queue').mockImplementation(async (request) => {
    const group = await add(request);
    vi.spyOn(groupsApi, 'currentGroups').mockResolvedValue([]);
    vi.spyOn(groupsApi, 'reconcileStart').mockResolvedValue(null);
    vi.spyOn(groupsApi, 'queueAttention').mockResolvedValue({ PV: 1 });
    vi.spyOn(groupsApi, 'workGroupQueue').mockResolvedValue({
      limit: 1,
      answer_window_minutes: 5,
      held_by: null,
      starts_at_once: true,
      starts_in_place: [],
      workflows: [{ id: 'preview-workflow-1', name: 'Standard' }],
      entries: [
        {
          ticket_ref: 'PV-1',
          title: 'Map the terrain',
          starting_ref: 'main',
          feature_branch: 'feature/atlas',
          workflow_id: 'preview-workflow-1',
          starting: false,
          checking: false,
          reason: 'The branch is locked.',
        },
      ],
    });
    return group;
  });
  const dialog = await addToQueue(/PV-1 ·/);
  await userEvent.click(within(dialog).getByRole('button', { name: 'Add to queue' }));
  expect(await screen.findByText('The branch is locked.')).toBeVisible();
  expect(screen.queryByText(/Start rejected|rejected Start/)).toBeNull();
  await waitFor(() => expect(status()).toHaveTextContent('0 of 1 working · 1 needs attention · 1 queued'));
});

const crumbs = () => screen.getByRole('navigation', { name: 'Breadcrumb' });
const ticketRow = (ref: string) => screen.findByRole('button', { name: new RegExp(`^${ref} `) });
async function openTicketList(scenario: string) {
  const preview = createPreviewScenario(scenario);
  render(<App api={preview.api} groupsApi={preview.groupsApi} />);
  await ticketRow('PV-41');
  return preview;
}

test('a queued ticket shows its place beside its readiness in the list and on its page, which others do not', async () => {
  await openTicketList('work-groups-queue-busy');
  const row = await ticketRow('PV-41');
  const chip = await within(row).findByText('Queued · 1st');
  expect(chip.className).toBe('chip');
  expect(chip.nextElementSibling).toHaveTextContent('Ready');
  expect(row).toHaveAccessibleName(/ · Queued · 1st · Ready$/);
  for (const [ref, place] of [
    ['PV-42', '2nd'],
    ['PV-44', '4th'],
    ['PV-51', '11th'],
    ['PV-52', '12th'],
  ])
    expect(within(await ticketRow(ref)).getByText(`Queued · ${place}`)).toBeVisible();
  expect(await ticketRow('PV-10')).not.toHaveTextContent('Queued');

  await userEvent.click(row);
  const onPage = await within(crumbs()).findByText('Queued · 1st');
  expect(onPage.className).toBe('chip');
  expect(onPage.nextElementSibling).toHaveTextContent('Ready');
});

test('a queued ticket that cannot start says so in the warning tone, with the reason as its tooltip', async () => {
  await openTicketList('work-groups-queue-busy');
  const reason = 'Branch feature/pv-43 already exists. Choose another feature branch name.';
  const row = await ticketRow('PV-43');
  const chip = await within(row).findByText('Queued · Cannot start');
  expect(chip).toHaveClass('chip', 'warning');
  expect(chip).toHaveAttribute('title', reason);
  expect(row).toHaveAccessibleName(/ · Queued · Cannot start · Ready$/);
  await userEvent.click(row);
  const onPage = await within(crumbs()).findByText('Queued · Cannot start');
  expect(onPage).toHaveClass('chip', 'warning');
  expect(onPage).toHaveAttribute('title', reason);
});

test('queued chips follow reordering, removal and starting while the ticket list or page stays open', async () => {
  const { groupsApi } = await openTicketList('work-groups-queue-over');
  const row = await ticketRow('PV-42');
  await within(row).findByText('Queued · 2nd');
  await groupsApi.moveQueued('PV', 'PV-43', 'PV-41');
  expect(await within(row).findByText('Queued · 3rd')).toBeVisible();
  await groupsApi.removeQueued('PV', 'PV-43');
  expect(await within(row).findByText('Queued · 2nd')).toBeVisible();
  expect(await ticketRow('PV-43')).not.toHaveTextContent('Queued');

  await userEvent.click(row);
  await within(crumbs()).findByText('Queued · 2nd');
  await groupsApi.setWorkGroupLimit('PV', 4);
  expect(await within(crumbs()).findByText('Queued · 1st')).toBeVisible();
  await groupsApi.setWorkGroupLimit('PV', 5);
  await waitFor(() => expect(within(crumbs()).queryByText(/^Queued/)).toBeNull());
});

test('a group queued from the ticket list shows its place there at once', async () => {
  await openTicketList('work-groups-queue-over');
  const dialog = await addToQueue(/PV-10 ·/);
  await userEvent.click(within(dialog).getByRole('button', { name: 'Add to queue' }));
  expect(await within(await ticketRow('PV-10')).findByText('Queued · 4th')).toBeVisible();
});
