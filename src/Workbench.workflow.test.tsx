import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, test, vi } from 'vitest';
import { DraftGuardProvider } from './DraftGuard';
import { Workbench } from './Workbench';
import { conversationFixture, reportFixture } from './preview/conversationFixtures';
import type {
  AssignmentSnapshot,
  AssignmentSummary,
  GroupSnapshot,
  ReportReceipt,
  WorkflowLane,
} from './generated/orchestration';

function summary(id: string, ticket_ref: string, label: string, part: AssignmentSummary['part'], root = 'owned') {
  return {
    id,
    ticket_ref,
    label,
    part,
    root,
    activity: 'working',
    attention: [],
  } as AssignmentSummary;
}

function assignment(id: string, role: string, report?: { outcome: string; summary: string }): AssignmentSnapshot {
  const receipts: ReportReceipt[] = report
    ? [
        {
          received_valid: true,
          tool_call_id: 'call-1',
          assignment_id: id,
          input_revision: 1,
          work_generation: 1,
          report,
          invalidated: null,
        },
      ]
    : [];
  return {
    id,
    ticket_ref: 'FG-3',
    input_revision: 1,
    steering_messages: [],
    profile: {
      role,
      model: 'native/model',
      reasoning: 'low',
      configured: { runtime: 'pi', model: null, reasoning: null },
    },
    context: 'Step: Review',
    report_history: receipts,
    result: null,
    activity: 'working',
    input: 'accepted',
    settled: false,
    root: 'owned',
    input_open: true,
    clear_queue_acknowledged: false,
    abort_acknowledged: false,
    conversation: [conversationFixture('message-1', 'assistant', 'Reviewing'), ...receipts.map(reportFixture)],
    attention: [],
    warnings: [],
    workspace: { reference: 'refs/heads/forge/group-1/FG-3', path: '/worktrees/FG-3', commit: 'abc' },
  } as unknown as AssignmentSnapshot;
}

function group(
  lanes: WorkflowLane[],
  assignments: AssignmentSummary[],
  selected: AssignmentSnapshot,
  integrated: string[] = [],
) {
  return {
    workflow_lanes: lanes,
    startup_activity: '',
    assignments,
    integration_slot: null,
    integrated: integrated.map((ticket_ref) => ({
      ticket_ref,
      assignment_id: 'a',
      base: 'abc',
      head: 'def',
      no_change: false,
    })),
    id: 'group-1',
    revision: 3,
    preparation_id: 'prep-1',
    status: 'running',
    scope: {
      parent: { ref: 'FG-1', title: 'Parent' },
      included: [
        { ref: 'FG-2', title: 'First child' },
        { ref: 'FG-3', title: 'Second child' },
      ],
      prerequisites: [],
      starting_point: { commit: 'abc' },
    },
    native: { settings_revision: 'frozen-1', profiles: [] },
    feature: { reference: 'feature/test', path: '/worktrees/feature', commit: 'abc' },
    assignment: selected,
    attention: [],
    warnings: [],
    native_cleanup_pending: false,
    finishing_cleanup: false,
    source_group_id: null,
    started_at: '2026-12-14T00:00:00Z',
  } as unknown as GroupSnapshot;
}

function api(snapshot: GroupSnapshot) {
  return {
    currentGroups: vi.fn().mockResolvedValue([snapshot]),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseGroup: vi.fn(),
    resumeGroup: vi.fn(),
    pauseAssignment: vi.fn(),
    resumeAssignment: vi.fn(),
    retainedResults: vi.fn().mockResolvedValue([]),
    inspectRetainedWork: vi.fn(),
    workGroupQueue: vi.fn(),
    continueRetainedWork: vi.fn(),
    dismissResult: vi.fn(),
    dismissFinding: vi.fn(),
    authorizeAttempt: vi.fn().mockResolvedValue(snapshot),
    chooseOutcome: vi.fn().mockResolvedValue(snapshot),
    sendMessage: vi.fn().mockResolvedValue(snapshot),
    inspectAssignment: vi.fn(async () => ({
      group_id: snapshot.id,
      revision: snapshot.revision,
      offset: 0,
      total: snapshot.assignment!.conversation.length,
      assignment: snapshot.assignment!,
    })),
    assignmentChanges: vi.fn().mockRejectedValue(new Error('No comparison yet.')),
  };
}

const ticketPhase = group(
  [
    { part: 'preparation', ticket_ref: 'FG-1', step: null },
    { part: 'ticket', ticket_ref: 'FG-2', step: null },
    { part: 'ticket', ticket_ref: 'FG-3', step: 'Review' },
  ],
  [
    summary('explore', 'FG-1', 'Explore', 'preparation', 'exited'),
    summary('implement-2', 'FG-2', 'Implement', 'ticket', 'exited'),
    summary('implement-3', 'FG-3', 'Implement', 'ticket'),
    summary('standards', 'FG-3', 'Review · Standards', 'ticket'),
    summary('spec', 'FG-3', 'Review · Spec', 'ticket'),
  ],
  assignment('standards', 'Review · Standards', {
    outcome: 'changes_required',
    summary: '**Two** findings:\n\n- Rename `helper`\n- Drop the unused flag',
  }),
  ['FG-2'],
);

/** Lets every answered read reach the screen. */
const settle = () => act(async () => void (await new Promise((resolve) => setTimeout(resolve))));
const runList = () => screen.findByRole('navigation', { name: 'Runs' });
/** Each lane's button or row text, led by its state mark's name. */
async function laneTexts() {
  const list = within(await runList()).getAllByRole('list')[0];
  return [...list.children].map((lane) => {
    const row = lane.firstElementChild!;
    return `${row.querySelector('[role="img"]')!.getAttribute('aria-label')}: ${row.textContent!.trim()}`;
  });
}
const openRun = async () =>
  (await runList()).querySelector('[aria-current="true"]')?.querySelector('span')?.textContent;

test('lists Preparation, the tickets in scope order and the combined workflow with their states', async () => {
  render(<Workbench api={api(ticketPhase)} />);
  expect(await laneTexts()).toEqual([
    'Done: Preparation',
    'Done: First child FG-2',
    'Working: Second child FG-3',
    'Waiting: Combined workflow',
  ]);
  expect(within(await runList()).getByRole('group', { name: 'Integrated progress' })).toHaveTextContent(
    '1 of 2 integrated',
  );
});

test('leaves Preparation out when the workflow has none', async () => {
  const snapshot = { ...ticketPhase, workflow_lanes: ticketPhase.workflow_lanes.slice(1) };
  render(<Workbench api={api(snapshot)} />);
  expect(await laneTexts()).toHaveLength(3);
  expect(screen.queryByText('Preparation')).not.toBeInTheDocument();
});

test('a ticket whose workflow finished is not done until it integrates, whatever its activity says', async () => {
  const snapshot = group(
    [
      { part: 'ticket', ticket_ref: 'FG-2', step: null },
      { part: 'ticket', ticket_ref: 'FG-3', step: 'Review' },
    ],
    [
      { ...summary('implement-2', 'FG-2', 'Implement', 'ticket', 'exited'), activity: 'integrated; done' },
      { ...summary('standards', 'FG-3', 'Review · Standards', 'ticket'), activity: 'stopped' },
    ],
    assignment('standards', 'Review · Standards'),
  );
  render(<Workbench api={api(snapshot)} />);
  expect(await laneTexts()).toEqual([
    'Waiting: First child FG-2',
    'Working: Second child FG-3',
    'Waiting: Combined workflow',
  ]);
});

test('an ended group marks what it did not finish as stopped', async () => {
  const snapshot = {
    ...ticketPhase,
    status: 'stopped',
    assignments: ticketPhase.assignments.map((run) => ({ ...run, root: 'exited' })),
  } as GroupSnapshot;
  render(<Workbench api={api(snapshot)} />);
  expect(await laneTexts()).toEqual([
    'Done: Preparation',
    'Done: First child FG-2',
    'Stopped: Second child FG-3',
    'Stopped: Combined workflow',
  ]);
});

test('a waiting ticket names the tickets it still waits for', async () => {
  const snapshot = {
    ...ticketPhase,
    assignments: ticketPhase.assignments.filter((run) => run.ticket_ref !== 'FG-3'),
    scope: {
      ...ticketPhase.scope,
      prerequisites: [
        { ticket: { ref: 'FG-2', stage: 'in-progress' }, dependent_refs: ['FG-3'], external: false },
        { ticket: { ref: 'FG-8', stage: 'done', trashed_at: null }, dependent_refs: ['FG-3'], external: true },
        { ticket: { ref: 'FG-9', stage: 'to-do', trashed_at: null }, dependent_refs: ['FG-3'], external: true },
        { ticket: { ref: 'FG-10', stage: 'done', trashed_at: '2026-01-01' }, dependent_refs: ['FG-3'], external: true },
      ],
    },
  } as unknown as GroupSnapshot;
  render(<Workbench api={api(snapshot)} />);
  expect((await laneTexts())[2]).toBe('Waiting: Second child FG-3 · after FG-9, FG-10');
});

test('a ticket that failed to start shows the reason and needs attention, with no run to open', async () => {
  const failure = 'Workspace creation for FG-3 failed at /worktrees/FG-3: File name too long (3 attempts)';
  const failed = {
    ...group(
      [{ part: 'ticket', ticket_ref: 'FG-2', step: 'Implement' }],
      [summary('implement-2', 'FG-2', 'Implement', 'ticket')],
      assignment('implement-2', 'Implement'),
    ),
    status: 'attention',
    attention: [failure],
    start_failures: { 'FG-3': failure },
  } as GroupSnapshot;
  render(<Workbench api={api(failed)} />);
  expect((await laneTexts())[1]).toBe(`Needs attention: Second child FG-3 ${failure}`);
  expect(screen.queryByRole('button', { name: /Second child/ })).not.toBeInTheDocument();
});

test('numbers repeated runs of a step and lists a Merger under the ticket it integrates', async () => {
  const repeated = group(
    [{ part: 'ticket', ticket_ref: 'FG-3', step: null }],
    [
      summary('implement-1', 'FG-3', 'Implement', 'ticket', 'exited'),
      summary('implement-2', 'FG-3', 'Implement', 'ticket', 'exited'),
      summary('merger', 'FG-3', 'Merger', 'ticket'),
    ],
    assignment('merger', 'Merger'),
  );
  render(<Workbench api={api(repeated)} />);
  const runs = await screen.findByRole('list', { name: 'Second child runs' });
  expect(
    within(runs)
      .getAllByRole('button')
      .map((run) => run.firstElementChild!.textContent),
  ).toEqual(['Implement', 'Implement, run 2', 'Merger']);
  expect(await openRun()).toBe('Merger');
});

test('opens on the run that needs attention, else a working one, else the latest', async () => {
  const runs = (roots: string[], attention: string[] = []) =>
    group(
      [{ part: 'ticket', ticket_ref: 'FG-2', step: 'Review' }],
      ['Implement', 'Review', 'Fix'].map((label, index) => ({
        ...summary(label, index ? 'FG-3' : 'FG-2', label, 'ticket', roots[index]),
        attention: index ? [] : attention,
      })),
      assignment('Implement', 'Implement'),
    );
  for (const [snapshot, opened] of [
    [runs(['exited', 'owned', 'exited'], ['Which one?']), 'Implement'],
    [runs(['exited', 'owned', 'exited']), 'Review'],
    [runs(['exited', 'exited', 'exited']), 'Fix'],
  ] as const) {
    const view = render(<Workbench api={api(snapshot)} />);
    expect(await openRun()).toBe(opened);
    view.unmount();
  }
});

test('an Implementer kept idle after it reported is not working: no mark, no activity, not opened first', async () => {
  const snapshot = group(
    [
      { part: 'ticket', ticket_ref: 'FG-2', step: 'Implement' },
      { part: 'ticket', ticket_ref: 'FG-3', step: null },
    ],
    [summary('working', 'FG-2', 'Implement', 'ticket'), summary('kept', 'FG-3', 'Implement', 'ticket')],
    assignment('kept', 'Implement'),
  );
  const live = api(snapshot);
  const view = render(<Workbench api={live} />);
  // Its workflow is done and it awaits integration.
  expect((await laneTexts()).slice(0, 2)).toEqual(['Working: First child FG-2', 'Waiting: Second child FG-3']);
  expect(await screen.findByRole('list', { name: 'First child runs' })).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: /Second child/ }));
  expect(await screen.findByText('Reviewing')).toBeVisible();
  expect(screen.queryByRole('group', { name: 'Current activity' })).not.toBeInTheDocument();
  view.unmount();

  // Its Review runs, then a Merger resolves its conflicts.
  for (const [step, label, slot] of [
    ['Review', 'Review · Spec', null],
    [null, 'Merger', { assignment_id: 'other', ticket_ref: 'FG-3', publishing: false }],
  ] as const) {
    const next = {
      ...snapshot,
      integration_slot: slot,
      workflow_lanes: [{ part: 'ticket', ticket_ref: 'FG-3', step }],
      assignments: [summary('kept', 'FG-3', 'Implement', 'ticket'), summary('other', 'FG-3', label, 'ticket')],
    } as GroupSnapshot;
    const { unmount } = render(<Workbench api={api(next)} />);
    expect((await laneTexts())[1]).toBe('Working: Second child FG-3');
    const runs = within(await screen.findByRole('list', { name: 'Second child runs' })).getAllByRole('button');
    expect(runs.map((run) => run.querySelector('[role="img"]')?.getAttribute('aria-label'))).toEqual([
      undefined,
      'Working',
    ]);
    unmount();
  }
});

/** Review asks on Spec while Standards works, or waits with its outcome. */
function targetAsks(standards: Partial<AssignmentSummary>) {
  const asking = assignment('spec', 'Review · Spec', {
    outcome: 'needs_attention',
    summary: 'Is the rename in scope?',
  });
  const attention = ['FG-3 · Review needs attention: Is the rename in scope?'];
  const snapshot = group(
    [{ part: 'ticket', ticket_ref: 'FG-3', step: 'Review' }],
    [
      { ...summary('standards', 'FG-3', 'Review · Standards', 'ticket'), ...standards },
      { ...summary('spec', 'FG-3', 'Review · Spec', 'ticket'), attention, outcomes: ['approved'] },
    ],
    { ...asking, attention, settled: true, input: 'accounted' },
  );
  return api({ ...snapshot, status: 'attention' });
}
const marks = async () =>
  within(await screen.findByRole('list', { name: 'Second child runs' }))
    .getAllByRole('button')
    .map((run) => run.querySelector('[role="img"]')?.getAttribute('aria-label'));

test('a target that asks can be answered, finished or run again while another works', async () => {
  const live = targetAsks({});
  render(<Workbench api={live} />);
  expect(await marks()).toEqual(['Working', 'Needs attention']);
  expect(await screen.findByRole('region', { name: 'Needs your answer' })).toHaveTextContent('Is the rename in scope?');
  expect(screen.getByRole('button', { name: 'Approved' })).toBeEnabled();
  await userEvent.type(screen.getByRole('textbox', { name: 'Message' }), 'Yes.');
  expect(screen.getByRole('button', { name: 'Answer' })).toBeEnabled();
  await userEvent.click(screen.getByRole('button', { name: 'Run again' }));
  expect(live.authorizeAttempt).toHaveBeenCalledExactlyOnceWith({
    target: { group_id: 'group-1', assignment_id: 'spec' },
    expected_input_revision: 1,
  });
});

test('a target that has its outcome is not marked as working while its step waits for the others', async () => {
  render(<Workbench api={targetAsks({ waits_for_targets: true })} />);
  expect(await marks()).toEqual([undefined, 'Needs attention']);
});

test('only the operator changes the open run, also before the first choice', async () => {
  let hint = () => {};
  const live = api(ticketPhase);
  live.onInvalidated.mockImplementation(async (listener: () => void) => {
    hint = listener;
    return vi.fn();
  });
  render(<Workbench api={live} />);
  expect(await openRun()).toBe('Review · Spec');
  // The open run ends, another one asks, and a new one starts.
  const later = {
    ...ticketPhase,
    revision: 4,
    status: 'attention',
    workflow_lanes: [...ticketPhase.workflow_lanes.slice(0, 2), { part: 'ticket', ticket_ref: 'FG-3', step: 'Fix' }],
    assignments: [
      ...ticketPhase.assignments.map((run) => ({
        ...run,
        root: run.id === 'spec' ? 'exited' : run.root,
        attention: run.id === 'standards' ? ['Which rule wins?'] : [],
      })),
      summary('fix', 'FG-3', 'Fix', 'ticket'),
    ],
  } as GroupSnapshot;
  live.currentGroups.mockResolvedValue([later]);
  hint();
  expect(await screen.findByRole('button', { name: 'Fix Working' })).toBeVisible();
  expect(await openRun()).toBe('Review · Spec');
});

test('the open run stays open when its group ends and becomes a result', async () => {
  let hint = () => {};
  const live = api(ticketPhase);
  live.onInvalidated.mockImplementation(async (listener: () => void) => {
    hint = listener;
    return vi.fn();
  });
  render(<Workbench api={live} groupId="group-1" />);
  await userEvent.click(await screen.findByRole('button', { name: /First child/ }));
  expect(await openRun()).toBe('Implement');
  live.currentGroups.mockResolvedValue([]);
  live.retainedResults.mockResolvedValue([{ ...ticketPhase, revision: 4, status: 'stopped' }] as never);
  hint();
  await waitFor(() => expect(screen.queryByRole('textbox', { name: 'Message' })).not.toBeInTheDocument());
  expect(await openRun()).toBe('Implement');
  expect(screen.getByRole('button', { name: /First child/ })).toHaveAttribute('aria-expanded', 'true');
});

test('a group watched in the background picks its run when the operator first opens it', async () => {
  let hint = () => {};
  const live = api(ticketPhase);
  live.onInvalidated.mockImplementation(async (listener: () => void) => {
    hint = listener;
    return vi.fn();
  });
  const view = render(<Workbench api={live} visible={false} />);
  await waitFor(() => expect(live.currentGroups).toHaveBeenCalled());
  live.currentGroups.mockResolvedValue([
    {
      ...ticketPhase,
      revision: 4,
      assignments: ticketPhase.assignments.map((run) => ({
        ...run,
        attention: run.id === 'standards' ? ['Which rule wins?'] : [],
      })),
    } as GroupSnapshot,
  ]);
  hint();
  await waitFor(() => expect(live.currentGroups).toHaveBeenCalledTimes(2));
  view.rerender(<Workbench api={live} visible />);
  expect(await openRun()).toBe('Review · Standards');
});

test('choosing a ticket opens its run that needs attention, else its latest, from the keyboard too', async () => {
  const asking = {
    ...ticketPhase,
    assignments: ticketPhase.assignments.map((run) => ({
      ...run,
      attention: run.id === 'standards' ? ['Which rule wins?'] : [],
    })),
  } as GroupSnapshot;
  render(<Workbench api={api(asking)} />);
  await userEvent.click(await screen.findByRole('button', { name: /Preparation/ }));
  expect(await openRun()).toBe('Explore');
  expect(screen.getByRole('heading', { level: 2, name: 'Explore' })).toBeVisible();
  await userEvent.tab();
  expect(screen.getByRole('button', { name: 'Explore' })).toHaveFocus();
  await userEvent.tab();
  await userEvent.keyboard('{Enter}');
  expect(await openRun()).toBe('Implement');
  expect(screen.getByRole('list', { name: 'First child runs' })).toBeVisible();
  expect(screen.queryByRole('list', { name: 'Preparation runs' })).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: /Second child/ }));
  expect(await openRun()).toBe('Review · Standards');
});

test('shows a step report as its outcome plus its summary rendered as Markdown', async () => {
  render(<Workbench api={api(ticketPhase)} />);
  await userEvent.click(await screen.findByRole('button', { name: /^Review · Standards/ }));
  const reports = await screen.findByRole('region', { name: 'Report' });
  expect(within(reports).getByText('Changes required')).toBeVisible();
  expect(within(reports).getByText('Two', { selector: 'strong' })).toBeVisible();
  expect(
    within(reports)
      .getAllByRole('listitem')
      .map((item) => item.textContent),
  ).toEqual(['Rename helper', 'Drop the unused flag']);
});

/** FG-3's Review needs attention: its reviewer asked the operator and its session waits, settled and open. */
function reviewAtAttention(outcomes?: string[]) {
  const question = 'Is the flaky test acceptable?';
  const review = {
    ...assignment('review', 'Review', { outcome: 'needs_attention', summary: question }),
    input_revision: 4,
    input: 'accounted',
    settled: true,
    attention: [`FG-3 · Review needs attention: ${question}`],
  } as AssignmentSnapshot;
  const snapshot = group(
    [{ part: 'ticket', ticket_ref: 'FG-3', step: 'Review' }],
    [{ ...summary('review', 'FG-3', 'Review', 'ticket'), outcomes, attention: review.attention }],
    review,
  );
  return { ...snapshot, status: 'attention' } as GroupSnapshot;
}

const target = { group_id: 'group-1', assignment_id: 'review' };

const answerBox = () => screen.findByRole('form', { name: 'Answer box' });
const field = () => screen.findByRole('textbox', { name: 'Message' });

test("the box offers the step's declared outcomes and sends one with the typed note at the current input revision", async () => {
  const live = api(reviewAtAttention(['approved', 'changes_required']));
  render(<Workbench api={live} />);
  expect(await screen.findByRole('region', { name: 'Needs your answer' })).toHaveTextContent(
    'Is the flaky test acceptable?',
  );
  expect(within(await answerBox()).getByRole('button', { name: 'Changes required' })).toBeEnabled();
  await userEvent.type(await field(), 'The flake is known.');
  await userEvent.click(screen.getByRole('button', { name: 'Approved' }));
  expect(live.chooseOutcome).toHaveBeenCalledExactlyOnceWith({
    target,
    expected_input_revision: 4,
    outcome: 'approved',
    note: 'The flake is known.',
  });
  expect(live.sendMessage).not.toHaveBeenCalled();
});

test('an outcome whose response is lost says so, keeps the note and is never resent', async () => {
  const live = api(reviewAtAttention(['approved', 'changes_required']));
  live.chooseOutcome.mockRejectedValue(new Error('lost response.'));
  render(<Workbench api={live} />);
  await userEvent.type(await field(), 'Known flake');
  await userEvent.click(screen.getByRole('button', { name: 'Approved' }));
  expect(await screen.findByRole('alert')).toHaveTextContent(
    'Approved not confirmed. lost response. Forge has not sent it again.',
  );
  expect(await field()).toHaveValue('Known flake');
  expect(screen.getByRole('button', { name: 'Approved' })).toBeDisabled();
  expect(screen.getByRole('button', { name: 'Changes required' })).toBeDisabled();
  expect(live.chooseOutcome).toHaveBeenCalledTimes(1);

  // The run then shows the choice was made after all, so its note is no longer unsent.
  const chosen = reviewAtAttention(['approved']);
  live.currentGroups.mockResolvedValue([
    {
      ...chosen,
      revision: 4,
      assignments: [{ ...chosen.assignments[0], attention: [] }],
      assignment: {
        ...chosen.assignment!,
        attention: [],
        root: 'exited',
        operator_choice: { input_revision: 4, report: { outcome: 'approved', summary: 'Known flake' } },
      },
    },
  ]);
  fireEvent.focus(window);
  await waitFor(() => expect(screen.queryByRole('form', { name: 'Answer box' })).not.toBeInTheDocument());
  expect(screen.queryByText(/not confirmed/)).not.toBeInTheDocument();
});

test("an ended session's step takes a note and an outcome but no answer", async () => {
  const snapshot = reviewAtAttention(['approved']);
  snapshot.assignment = {
    ...snapshot.assignment!,
    root: 'exited',
    settled: false,
    input: 'submitted',
    input_open: false,
  };
  const live = api(snapshot);
  render(<Workbench api={live} />);
  await userEvent.type(await field(), 'One{Enter}Two');
  expect(await field()).toHaveValue('One\nTwo');
  expect(screen.queryByRole('button', { name: 'Answer' })).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Approved' }));
  expect(live.chooseOutcome).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ note: 'One\nTwo' }));
  expect(live.sendMessage).not.toHaveBeenCalled();
});

test('an outcome Forge refuses names what to fix and can be chosen again', async () => {
  const live = api(reviewAtAttention(['approved']));
  const refusal = 'The worktree has changes; a Reviewer must leave it unchanged. Fix the worktree and choose again.';
  live.chooseOutcome.mockRejectedValueOnce({ code: 'invalid_input', message: refusal });
  render(<Workbench api={live} />);
  await userEvent.type(await field(), 'Fine');
  await userEvent.click(screen.getByRole('button', { name: 'Approved' }));
  expect(await screen.findByRole('alert')).toHaveTextContent(refusal);
  expect(screen.getByRole('alert')).not.toHaveTextContent('not confirmed');
  expect(await field()).toHaveValue('Fine');
  await userEvent.click(screen.getByRole('button', { name: 'Approved' }));
  expect(live.chooseOutcome).toHaveBeenCalledTimes(2);
});

test('an outcome past its next step’s max runs shows Forge’s reason, not the old question', async () => {
  const snapshot = reviewAtAttention(['approved', 'changes_required']);
  const reason = 'FG-3 · Review routes to Implement, which already used its max runs (3).';
  snapshot.assignment = {
    ...snapshot.assignment!,
    attention: [reason],
    operator_choice: { input_revision: 4, report: { outcome: 'changes_required', summary: 'Rename it.' } },
  };
  render(<Workbench api={api(snapshot)} />);
  expect(await screen.findByRole('region', { name: 'Needs attention' })).toHaveTextContent(reason);
  expect(screen.queryByRole('region', { name: 'Needs your answer' })).not.toBeInTheDocument();
});

test('Run again reruns the step at its current input revision and keeps the typed text unsent', async () => {
  const live = api(reviewAtAttention(['approved']));
  render(<Workbench api={live} />);
  await userEvent.type(await field(), 'Kept');
  await userEvent.click(screen.getByRole('button', { name: 'Run again' }));
  expect(live.authorizeAttempt).toHaveBeenCalledExactlyOnceWith({ target, expected_input_revision: 4 });
  expect(await field()).toHaveValue('Kept');
  expect(live.sendMessage).not.toHaveBeenCalled();
});

/** The asking run is not the group's first one, and another agent streams between the group's read and the run's. */
function readBehindTheRun(open: AssignmentSnapshot) {
  const snapshot = reviewAtAttention(['approved']);
  const live = api({
    ...snapshot,
    assignments: [{ ...snapshot.assignments[0], attention: open.attention }],
    assignment: assignment('other', 'Implement'),
  });
  live.inspectAssignment.mockResolvedValue({
    group_id: snapshot.id,
    revision: snapshot.revision + 1,
    offset: 0,
    total: open.conversation.length,
    assignment: open,
  });
  return live;
}

test('outcomes and Run again stay available while other agents stream', async () => {
  render(<Workbench api={readBehindTheRun(reviewAtAttention().assignment!)} />);
  expect(await screen.findByRole('button', { name: 'Approved' })).toBeEnabled();
  expect(screen.getByRole('button', { name: 'Run again' })).toBeEnabled();
});

test('a starting run keeps its startup line while other agents stream', async () => {
  render(
    <Workbench api={readBehindTheRun({ ...assignment('review', 'Review'), input: 'not_submitted', root: 'owned' })} />,
  );
  expect(await screen.findByRole('status', { name: 'Startup progress' })).toBeInTheDocument();
});

test("Answer continues the agent's conversation at its current input revision", async () => {
  const live = api(reviewAtAttention(['approved']));
  render(<Workbench api={live} />);
  await userEvent.type(await field(), 'Rerun it once.');
  await userEvent.click(screen.getByRole('button', { name: 'Answer' }));
  await waitFor(() =>
    expect(live.sendMessage).toHaveBeenCalledWith({ target, expected_input_revision: 4, message: 'Rerun it once.' }),
  );
});

test('a Merger at needs attention can be answered or run again but offers no outcome', async () => {
  render(<Workbench api={api(reviewAtAttention())} />);
  const box = within(await answerBox());
  expect(box.getAllByRole('button').map((button) => button.textContent)).toEqual(['Run again', 'Answer']);
  expect(screen.queryByText('Or finish as')).not.toBeInTheDocument();
});

test('a command step has no box while it runs; at needs attention it takes a note, an outcome and Run again', async () => {
  const snapshot = reviewAtAttention(['succeeded']);
  const reason = 'The command exited with status 1.';
  snapshot.assignment = {
    ...snapshot.assignment!,
    command: './setup',
    command_end: 'error',
    report_history: [],
    attention: [reason],
    pause_unavailable: 'A command step cannot pause on its own; pause or stop the group to end it.',
    conversation: [{ ...conversationFixture('output-1', 'assistant', ''), kind: 'command_output', text: 'prepared' }],
  } as AssignmentSnapshot;
  const running = {
    ...snapshot,
    status: 'running',
    assignments: [{ ...snapshot.assignments[0], attention: [] }],
    assignment: { ...snapshot.assignment, command_end: undefined, attention: [], settled: false },
  } as GroupSnapshot;
  const live = api(running);
  render(<Workbench api={live} />);
  const command = await screen.findByRole('region', { name: 'Ran ./setup' });
  expect(within(command).getByText('Running')).toBeVisible();
  expect(within(command).getByRole('group', { name: 'Output' })).toHaveTextContent('prepared');
  expect(screen.queryByRole('form', { name: 'Answer box' })).not.toBeInTheDocument();
  live.currentGroups.mockResolvedValue([{ ...snapshot, revision: 4 }]);
  live.inspectAssignment.mockResolvedValue({
    group_id: 'group-1',
    revision: 4,
    offset: 0,
    total: 1,
    assignment: snapshot.assignment,
  });
  fireEvent.focus(window);
  expect(await screen.findByRole('region', { name: 'Needs attention' })).toHaveTextContent(reason);
  expect(within(screen.getByRole('region', { name: 'Ran ./setup' })).getByText('Failed')).toBeVisible();
  const box = within(await answerBox());
  expect(box.getAllByRole('button').map((button) => button.textContent)).toEqual(['Succeeded', 'Run again']);
  expect(box.getByRole('textbox', { name: 'Message' })).toHaveAttribute('placeholder', 'Note');
});

test.each([
  ['error', 'Failed'],
  ['stopped', 'Stopped'],
] as const)('a command step’s earlier run that ended as %s still says %s', async (command_end, mark) => {
  const snapshot = reviewAtAttention(['succeeded']);
  snapshot.assignment = {
    ...snapshot.assignment!,
    root: 'exited',
    attention: [],
    command: './setup',
    command_end,
    report_history: [],
    conversation: [{ ...conversationFixture('output-1', 'assistant', ''), kind: 'command_output', text: 'boom' }],
  };
  render(<Workbench api={api(snapshot)} />);
  const command = await screen.findByRole('region', { name: 'Ran ./setup' });
  expect(within(command).getByText(mark)).toBeVisible();
});

/** FG-3's Review at work, taking messages; `admit` moves its snapshot past an admitted one. */
function workingReview() {
  const working = group(
    [{ part: 'ticket', ticket_ref: 'FG-3', step: 'Review' }],
    [summary('review', 'FG-3', 'Review', 'ticket')],
    assignment('review', 'Review'),
  );
  const live = api(working);
  const admit = (text: string) => {
    const next = {
      ...working,
      revision: 4,
      assignment: {
        ...working.assignment!,
        input_revision: 2,
        steering_messages: [{ id: 'first', revision: 2, text, state: 'accepted' as const, consumed: true }],
      },
    };
    live.currentGroups.mockResolvedValue([next]);
    fireEvent.focus(window);
  };
  return { live, admit };
}

test('Enter sends the multiline draft once; Shift+Enter and confirming an input method do not send', async () => {
  const { live } = workingReview();
  render(<Workbench api={live} />);
  const text = await field();
  await userEvent.type(text, '{Enter}First line{Shift>}{Enter}{/Shift}Second line');
  fireEvent.keyDown(text, { key: 'Enter', isComposing: true });
  fireEvent.keyDown(text, { key: 'Enter', keyCode: 229 });
  expect(live.sendMessage).not.toHaveBeenCalled();
  expect(text).toHaveValue('First line\nSecond line');
  await userEvent.keyboard('{Enter}{Enter}');
  expect(live.sendMessage).toHaveBeenCalledExactlyOnceWith({
    target,
    expected_input_revision: 1,
    message: 'First line\nSecond line',
  });
});

test('a message the snapshot confirms makes way for the next one before its own response arrives', async () => {
  const { live, admit } = workingReview();
  const reject: ((error: Error) => void)[] = [];
  live.sendMessage.mockImplementation(() => new Promise((_, fail) => reject.push(fail)));
  render(<Workbench api={live} />);
  await userEvent.type(await field(), 'First message{Enter}');
  admit('First message');
  await waitFor(async () => expect(await field()).toHaveValue(''));
  await userEvent.type(await field(), 'Second message{Enter}');
  expect(live.sendMessage).toHaveBeenCalledTimes(2);
  expect(live.sendMessage).toHaveBeenLastCalledWith(
    expect.objectContaining({ expected_input_revision: 2, message: 'Second message' }),
  );
  await act(async () => reject[0](new Error('obsolete response')));
  expect(screen.queryByText(/Delivery uncertain/)).not.toBeInTheDocument();
  expect(await field()).toHaveValue('Second message');
  fireEvent.submit(await answerBox());
  expect(live.sendMessage).toHaveBeenCalledTimes(2);
  await act(async () => reject[1](new Error('current response')));
  expect(await screen.findByText(/Delivery uncertain/)).toBeVisible();
});

test('unsent text and an unconfirmed message stay under the quit warning, also after the group ends', async () => {
  const { live } = workingReview();
  live.sendMessage.mockRejectedValue(new Error('lost response'));
  const transport = {
    setDraftState: vi.fn().mockResolvedValue(undefined),
    acknowledgeQuitDrafts: vi.fn(),
    onQuitDrafts: vi.fn().mockResolvedValue(vi.fn()),
  };
  render(
    <DraftGuardProvider transport={transport}>
      <Workbench api={live} />
    </DraftGuardProvider>,
  );
  await userEvent.type(await field(), 'Unsent');
  await waitFor(() =>
    expect(transport.setDraftState).toHaveBeenLastCalledWith(
      expect.objectContaining({ hasDraft: true, uncertain: false }),
    ),
  );
  await userEvent.keyboard('{Enter}');
  await screen.findByText(/Delivery uncertain/);
  const guarded = expect.objectContaining({ hasDraft: true, uncertain: true });
  await waitFor(() => expect(transport.setDraftState).toHaveBeenLastCalledWith(guarded));
  const [working] = await live.currentGroups();
  live.currentGroups.mockResolvedValue([]);
  live.retainedResults.mockResolvedValue([
    { ...working, revision: 9, status: 'stopped', assignment: { ...working.assignment, root: 'exited' } },
  ]);
  fireEvent.focus(window);
  // The text can no longer be sent, but it stays readable until the operator clears it.
  await waitFor(() => expect(screen.queryByRole('button', { name: 'Send' })).not.toBeInTheDocument());
  expect(transport.setDraftState).toHaveBeenLastCalledWith(guarded);
});

test('a message Forge refuses is not uncertain, can be sent again, and says why after the run finished', async () => {
  const { live } = workingReview();
  const refusal = 'Assignment is completed, input is unresolved, or this action is stale.';
  live.sendMessage.mockRejectedValue({ code: 'invalid_input', message: refusal });
  const transport = {
    setDraftState: vi.fn().mockResolvedValue(undefined),
    acknowledgeQuitDrafts: vi.fn(),
    onQuitDrafts: vi.fn().mockResolvedValue(vi.fn()),
  };
  render(
    <DraftGuardProvider transport={transport}>
      <Workbench api={live} />
    </DraftGuardProvider>,
  );
  await userEvent.type(await field(), 'Too late{Enter}');
  expect((await screen.findByRole('alert')).textContent).toBe(refusal);
  expect(await field()).toHaveValue('Too late');
  await waitFor(() =>
    expect(transport.setDraftState).toHaveBeenLastCalledWith(
      expect.objectContaining({ hasDraft: true, uncertain: false }),
    ),
  );
  await userEvent.click(screen.getByRole('button', { name: 'Send' }));
  expect(live.sendMessage).toHaveBeenCalledTimes(2);
  expect((await screen.findByRole('alert')).textContent).toBe(refusal);
  const [working] = await live.currentGroups();
  live.currentGroups.mockResolvedValue([
    {
      ...working,
      revision: 9,
      assignment: { ...working.assignment!, input_revision: 2, root: 'exited', input_open: false, resume_command: 'x' },
    },
  ]);
  fireEvent.focus(window);
  await waitFor(() => expect(screen.queryByRole('button', { name: 'Send' })).not.toBeInTheDocument());
  expect(screen.getByText(refusal)).toBeVisible();
  // The reason leaves with the text it is about.
  await userEvent.clear(screen.getByRole('textbox', { name: 'Message' }));
  expect(screen.queryByText(refusal)).not.toBeInTheDocument();
});

test('a message whose delivery was unknown stays under the quit warning after another run is opened', async () => {
  const uncertain = { ...assignment('standards', 'Review · Standards'), input: 'uncertain' as const };
  const snapshot = { ...ticketPhase, assignment: uncertain };
  const live = api(snapshot);
  live.inspectAssignment.mockImplementation((async ({ target }: { target: { assignment_id: string } }) => ({
    group_id: snapshot.id,
    revision: snapshot.revision,
    offset: 0,
    total: 0,
    assignment: { ...assignment(target.assignment_id, 'Other'), conversation: [] },
  })) as never);
  const transport = {
    setDraftState: vi.fn().mockResolvedValue(undefined),
    acknowledgeQuitDrafts: vi.fn(),
    onQuitDrafts: vi.fn().mockResolvedValue(vi.fn()),
  };
  render(
    <DraftGuardProvider transport={transport}>
      <Workbench api={live} />
    </DraftGuardProvider>,
  );
  await userEvent.click(await screen.findByRole('button', { name: /^Review · Standards/ }));
  expect(await screen.findByText(/Delivery uncertain/)).toBeVisible();
  const guarded = expect.objectContaining({ uncertain: true });
  await waitFor(() => expect(transport.setDraftState).toHaveBeenLastCalledWith(guarded));
  await userEvent.click(screen.getByRole('button', { name: /^Review · Spec/ }));
  expect(await screen.findByRole('heading', { level: 2, name: 'Review · Spec' })).toBeVisible();
  await waitFor(() => expect(screen.getByRole('textbox', { name: 'Message' })).toBeEnabled());
  expect(screen.queryByText(/Delivery uncertain/)).not.toBeInTheDocument();
  await settle();
  expect(transport.setDraftState).toHaveBeenLastCalledWith(guarded);
  // Seen delivered, it no longer warns.
  live.currentGroups.mockResolvedValue([{ ...snapshot, assignment: { ...uncertain, input: 'accepted' } }]);
  fireEvent.focus(window);
  await userEvent.click(screen.getByRole('button', { name: /^Review · Standards/ }));
  await waitFor(() =>
    expect(transport.setDraftState).toHaveBeenLastCalledWith(expect.objectContaining({ uncertain: false })),
  );
});
