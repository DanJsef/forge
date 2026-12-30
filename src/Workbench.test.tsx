import { conversationFixture, reportFixture } from './preview/conversationFixtures';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { Workbench as LiveWorkbench } from './Workbench';
import { useMemo, useState, type ComponentProps } from 'react';
import userEvent from '@testing-library/user-event';
import type { WorkGroupsApi } from './api';
import type {
  AssignmentPage,
  ConversationBlock,
  GroupSnapshot,
  InspectAssignment,
  ToolStatus,
} from './generated/orchestration';

type Snapshot = () => Promise<GroupSnapshot | null>;
type SingleGroupApi = Omit<
  NonNullable<ComponentProps<typeof LiveWorkbench>['api']>,
  'currentGroups' | 'pauseGroup' | 'resumeGroup'
> & {
  snapshot: Snapshot;
};
/** These cases observe one live group at a time; the adapter serves it as the live-groups list. */
function RuntimeWorkbench({
  api,
  ...props
}: Omit<ComponentProps<typeof LiveWorkbench>, 'api'> & { api: SingleGroupApi }) {
  const live = useMemo(
    () => ({
      ...api,
      pauseGroup: vi.fn(),
      resumeGroup: vi.fn(),
      currentGroups: async () => ((group) => (group ? [group] : []))(await api.snapshot()),
    }),
    [api],
  );
  const [barSlot, setBarSlot] = useState<HTMLElement | null>(null);
  return (
    <>
      <nav aria-label="Breadcrumb" ref={setBarSlot} />
      <LiveWorkbench {...props} api={live} barSlot={barSlot} />
    </>
  );
}

function Workbench({
  api,
}: {
  api: Pick<WorkGroupsApi, 'onInvalidated' | 'stopGroup' | 'pauseAssignment'> & { snapshot: Snapshot };
}) {
  const complete = useMemo(() => {
    const observed = { latest: group };
    return {
      ...api,
      ...inspection(group),
      snapshot: async () => {
        const value = await api.snapshot();
        if (value) observed.latest = value;
        return value;
      },
      inspectAssignment: vi.fn(async () => ({
        group_id: observed.latest.id,
        revision: observed.latest.revision,
        offset: 0,
        total: observed.latest.assignment!.conversation.length,
        assignment: observed.latest.assignment!,
      })),
    };
  }, [api]);
  return <RuntimeWorkbench api={complete} />;
}

function inspection(snapshot: GroupSnapshot) {
  return {
    resumeAssignment: vi.fn().mockResolvedValue(snapshot),
    retainedResults: vi.fn().mockResolvedValue([]),
    inspectRetainedWork: vi.fn(),
    workGroupQueue: vi.fn(),
    continueRetainedWork: vi.fn(),
    dismissResult: vi.fn(),
    authorizeAttempt: vi.fn().mockResolvedValue(snapshot),
    chooseOutcome: vi.fn().mockResolvedValue(snapshot),
    sendMessage: vi.fn().mockResolvedValue(snapshot),
    inspectAssignment: vi.fn<(request: InspectAssignment) => Promise<AssignmentPage>>(async () => ({
      group_id: snapshot.id,
      revision: snapshot.revision,
      offset: 0,
      total: snapshot.assignment!.conversation.length,
      assignment: snapshot.assignment!,
    })),
    assignmentChanges: vi.fn().mockRejectedValue(new Error('No exact candidate comparison observed yet.')),
  };
}

const group = {
  workflow_name: 'Standard',
  workflow_lanes: [],
  startup_activity: 'Checking prepared launch',
  assignments: [
    {
      id: 'agent-1',
      ticket_ref: 'FG-2',
      label: 'implementer',
      root: 'owned',
      activity: 'streaming',
      attention: [],
    },
  ],
  integration_slot: null,
  integrated: [],
  id: 'group-1',
  revision: 3,
  preparation_id: 'prep-1',
  status: 'running',
  scope: {
    parent: { ref: 'FG-1', title: 'Parent' },
    included: [{ ref: 'FG-2', title: 'Child' }],
    prerequisites: [],
    starting_point: { commit: 'abc' },
  },
  native: { settings_revision: 'frozen-1' },
  feature: { reference: 'feature/test', path: '/retained/feature', commit: 'abc' },
  assignment: {
    input_revision: 0,
    steering_messages: [],
    id: 'agent-1',
    ticket_ref: 'FG-2',
    profile: {
      label: 'implementer',
      model: 'native/frozen-model',
      reasoning: 'medium',
      configured: { runtime: 'pi', model: null, reasoning: null },
    },
    context: 'Full untruncated context',
    report_history: [],
    result: null,
    activity: 'streaming',
    input: 'accepted',
    settled: false,
    root: 'owned',
    input_open: true,
    clear_queue_acknowledged: false,
    abort_acknowledged: false,
    conversation: [conversationFixture('message-1', 'assistant', 'Initial conversation')],
    attention: [],
    warnings: [],
    workspace: { reference: 'child/test', path: '/retained/child', commit: 'abc' },
  },
  attention: [],
  warnings: [],
  native_cleanup_pending: false,
} as unknown as GroupSnapshot;

/** Lets every answered read reach the screen. */
const settle = () => act(async () => void (await new Promise((resolve) => setTimeout(resolve))));
const statusChip = (name: string) =>
  within(screen.getByRole('navigation', { name: 'Breadcrumb' })).findByText(name, { selector: '.chip' });
const openDetails = () => {
  fireEvent.click(screen.getByRole('button', { name: /^Details/ }));
  return screen.getByRole('dialog', { name: 'Details' });
};
/** One fact in a region of the open Details dialog. */
const fact = (region: string, term: string) =>
  within(within(screen.getByRole('dialog', { name: 'Details' })).getByRole('region', { name: region })).getByText(
    term,
    {
      selector: 'dt',
    },
  ).nextElementSibling;
const runs = () => within(screen.getByRole('navigation', { name: 'Runs' }));
const chooseRun = (name: RegExp | string) => fireEvent.click(runs().getByRole('button', { name }));
/** The answer box's one short status. */
const pausing = () => screen.getByText('Pausing', { selector: '[role="status"]' });
const openRun = () => runs().getByRole('button', { current: true });
/** The base group's scope with a second, independent ticket. */
const twoTickets = {
  ...group.scope,
  included: [...group.scope.included, { ref: 'FG-3', title: 'Other child' }],
} as GroupSnapshot['scope'];

test('startup shows the current step before an assignment exists and clears it when work begins', async () => {
  const starting = {
    ...group,
    revision: 1,
    status: 'starting' as const,
    startup_activity: 'Checking agent runtime installation',
    feature: null,
    assignment: null,
    assignments: [],
  };
  const api = {
    ...inspection(group),
    snapshot: vi.fn().mockResolvedValue(starting),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  render(<RuntimeWorkbench api={api} />);
  expect(await screen.findByRole('status', { name: 'Startup progress' })).toHaveTextContent(
    'Checking agent runtime installation',
  );
  expect(screen.getByRole('status', { name: 'Startup progress' })).toBeVisible();
  expect(screen.queryByRole('heading', { level: 2, name: 'implementer' })).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Stop group' })).toBeEnabled();
  api.snapshot.mockResolvedValue({ ...starting, revision: 2, startup_activity: 'Creating feature workspace' });
  fireEvent.focus(window);
  await waitFor(() =>
    expect(screen.getByRole('status', { name: 'Startup progress' })).toHaveTextContent('Creating feature workspace'),
  );
  api.snapshot.mockResolvedValue(group);
  fireEvent.focus(window);
  expect(await screen.findByText('Initial conversation')).toBeVisible();
  expect(screen.queryByRole('status', { name: 'Startup progress' })).not.toBeInTheDocument();
});

test.each([
  ['pending', 'Starting agent'],
  ['owned', 'Checking agent in its workspace'],
] as const)('startup remains visible while the %s agent initializes, but not after failure', async (root, activity) => {
  const starting = {
    ...group,
    status: 'starting' as const,
    assignment: {
      ...group.assignment!,
      root,
      activity,
      input: 'not_submitted' as const,
      input_open: false,
      conversation: [],
    },
    assignments: [{ ...group.assignments[0], root, activity }],
  };
  const api = {
    ...inspection(starting),
    snapshot: vi.fn().mockResolvedValue(starting),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  render(<RuntimeWorkbench api={api} />);
  expect(await screen.findByRole('status', { name: 'Startup progress' })).toHaveTextContent(activity);
  expect(screen.getByRole('button', { name: 'Pause' })).toBeDisabled();
  expect(screen.getByRole('textbox', { name: 'Message' })).toBeDisabled();
  api.snapshot.mockResolvedValue({
    ...starting,
    revision: 4,
    status: 'attention',
    assignment: { ...starting.assignment, attention: ['Worktree trust requires attention'] },
  });
  fireEvent.focus(window);
  expect(await screen.findByText('Worktree trust requires attention')).toBeVisible();
  expect(screen.queryByRole('status', { name: 'Startup progress' })).not.toBeInTheDocument();
});

test.each(['stopping', 'stopped', 'rejected', 'attention'] as const)(
  'startup does not keep spinning after the group becomes %s',
  async (status) => {
    const starting = { ...group, status: 'starting' as const, assignment: null, assignments: [] };
    const api = {
      ...inspection(group),
      snapshot: vi.fn().mockResolvedValue(starting),
      onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
      stopGroup: vi.fn(),
      pauseAssignment: vi.fn(),
    };
    render(<RuntimeWorkbench api={api} />);
    await screen.findByRole('status', { name: 'Startup progress' });
    api.snapshot.mockResolvedValue({ ...starting, revision: 4, status });
    fireEvent.focus(window);
    await waitFor(() => expect(screen.queryByRole('status', { name: 'Startup progress' })).not.toBeInTheDocument());
  },
);

test('startup stops claiming progress when its current snapshot is unavailable', async () => {
  const api = {
    ...inspection(group),
    snapshot: vi.fn().mockResolvedValue({ ...group, status: 'starting', assignment: null, assignments: [] }),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  render(<RuntimeWorkbench api={api} />);
  await screen.findByRole('status', { name: 'Startup progress' });
  api.snapshot.mockRejectedValue(new Error('Runtime observation unavailable'));
  fireEvent.focus(window);
  expect(await screen.findByRole('alert')).toHaveTextContent('Runtime observation unavailable');
  expect(screen.queryByRole('status', { name: 'Startup progress' })).not.toBeInTheDocument();
});

test('retained results remain accessible independently of the current group and discovery', async () => {
  const prior = {
    ...group,
    id: 'prior',
    status: 'completed' as const,
    assignment: null,
    assignments: [],
    scope: { ...group.scope, parent: { ...group.scope.parent, ref: 'FG-99', title: 'Retained result' } },
  };
  const api = {
    ...inspection(group),
    retainedResults: vi.fn().mockResolvedValue([prior]),
    snapshot: vi.fn().mockResolvedValue(group),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  render(<RuntimeWorkbench groupId="prior" api={api} visible />);
  expect(await screen.findByTitle('FG-99 · Retained result')).toHaveAttribute('aria-current', 'page');
  expect(screen.queryByText('Initial conversation')).not.toBeInTheDocument();
  expect(screen.queryByRole('textbox', { name: 'Message' })).not.toBeInTheDocument();
  expect(within(screen.getByRole('region', { name: 'Selected run' })).getByText('No runs yet')).toBeVisible();
  expect(screen.queryByRole('button', { name: 'Stop group' })).not.toBeInTheDocument();
  expect(api.sendMessage).not.toHaveBeenCalled();
});

test('switching from a result with runs to one without shows no other result’s run', async () => {
  const ended = { ...group, status: 'stopped' as const };
  const empty = { ...ended, id: 'empty', assignment: null, assignments: [] };
  const api = {
    ...inspection(ended),
    retainedResults: vi.fn().mockResolvedValue([ended, empty]),
    snapshot: vi.fn().mockResolvedValue(null),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  const view = render(<RuntimeWorkbench groupId="group-1" api={api} />);
  expect(await screen.findByText('Initial conversation')).toBeVisible();
  view.rerender(<RuntimeWorkbench groupId="empty" api={api} />);
  expect(await screen.findByText('No runs yet')).toBeVisible();
  expect(screen.queryByText('Initial conversation')).not.toBeInTheDocument();
  expect(screen.queryByRole('status', { name: 'Loading conversation' })).not.toBeInTheDocument();
});

test('hiding the group retains the inspector tab, draft and subscription without input replay', async () => {
  const api = {
    ...inspection(group),
    snapshot: vi.fn().mockResolvedValue(group),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  const view = render(<RuntimeWorkbench api={api} />);
  const field = await screen.findByRole('textbox', { name: 'Message' });
  fireEvent.change(field, { target: { value: 'Unsent guidance' } });
  fireEvent.click(screen.getByRole('tab', { name: 'Changes' }));
  view.rerender(<RuntimeWorkbench api={api} visible={false} />);
  expect(screen.queryByRole('region', { name: 'Live Workbench' })).not.toBeInTheDocument();
  view.rerender(<RuntimeWorkbench api={api} visible />);
  expect(screen.getByRole('tab', { name: 'Changes' })).toHaveAttribute('aria-selected', 'true');
  expect(screen.getByRole('textbox', { name: 'Message' })).toHaveValue('Unsent guidance');
  expect(api.onInvalidated).toHaveBeenCalledTimes(1);
  expect(api.sendMessage).not.toHaveBeenCalled();
  expect(api.stopGroup).not.toHaveBeenCalled();
});

test('the run list stands beside the conversation without a Scope toggle or explanations', async () => {
  const api = {
    ...inspection(group),
    snapshot: vi.fn().mockResolvedValue(group),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  render(<RuntimeWorkbench api={api} />);
  const field = await screen.findByRole('textbox', { name: 'Message' });
  expect(field).toBeVisible();
  expect(screen.getByRole('region', { name: 'Conversation' })).toBeVisible();
  expect(screen.getByRole('heading', { level: 2, name: 'implementer' })).toBeVisible();
  expect(screen.getByText('FG-2 · Child')).toBeVisible();
  expect(screen.queryByText('Named prerequisites')).not.toBeInTheDocument();
  expect(screen.queryByText('Beginning of retained history')).not.toBeInTheDocument();
  expect(document.querySelector('.live-workbench details')).toBeNull();
  expect(screen.getByRole('navigation', { name: 'Runs' })).toBeVisible();
  expect(screen.queryByRole('button', { name: 'Scope' })).not.toBeInTheDocument();
  expect(api.sendMessage).not.toHaveBeenCalled();
});

test('a released session offers its copyable resume command only when the runtime supplies one', async () => {
  const command = "cd '/retained/child' && '/usr/local/bin/claude' --resume 'session-1'";
  const snapshot: GroupSnapshot = {
    ...group,
    status: 'stopped',
    assignment: { ...group.assignment!, root: 'exited', input_open: false, resume_command: command },
  };
  const writeText = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn<Snapshot>().mockResolvedValue(snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  const { unmount } = render(<RuntimeWorkbench api={api} />);
  const resume = await screen.findByRole('group', { name: 'Continue in a terminal' });
  expect(resume).toHaveTextContent(command);
  fireEvent.click(within(resume).getByRole('button', { name: 'Copy command' }));
  await waitFor(() => expect(writeText).toHaveBeenCalledWith(command));
  unmount();

  render(
    <Workbench
      api={{
        snapshot: vi.fn().mockResolvedValue(group),
        onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
        stopGroup: vi.fn(),
        pauseAssignment: vi.fn(),
      }}
    />,
  );
  await screen.findByText('Initial conversation');
  expect(screen.queryByRole('group', { name: 'Continue in a terminal' })).not.toBeInTheDocument();
});

test('dismissal forgets the inspected prior pass only after an authoritative empty snapshot', async () => {
  const snapshot: GroupSnapshot = {
    ...group,
    status: 'completed',
    assignment: { ...group.assignment!, root: 'exited', input_open: false },
  };
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn<Snapshot>().mockResolvedValue(snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
    dismissResult: vi.fn(async () => {
      api.snapshot.mockResolvedValue(null);
    }),
  };
  render(<RuntimeWorkbench api={api} />);
  await screen.findByText('Initial conversation');
  fireEvent.click(screen.getByRole('button', { name: 'Dismiss' }));
  await waitFor(() => expect(api.dismissResult).toHaveBeenCalledWith({ group_id: group.id }));
  await waitFor(() => expect(screen.queryByRole('region', { name: 'Live Workbench' })).not.toBeInTheDocument());
  expect(screen.queryByText('Initial conversation')).not.toBeInTheDocument();
});

test('active and stopping groups cannot dismiss, and a lost dismissal response refreshes without replay', async () => {
  const api = {
    ...inspection(group),
    snapshot: vi.fn().mockResolvedValue(group),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
    dismissResult: vi.fn().mockRejectedValue(new Error('lost response')),
  };
  render(<RuntimeWorkbench api={api} />);
  await statusChip('Running');
  expect(screen.queryByRole('button', { name: 'Dismiss' })).not.toBeInTheDocument();
  api.snapshot.mockResolvedValue({ ...group, revision: 4, status: 'stopping' });
  fireEvent.focus(window);
  await statusChip('Stopping');
  expect(screen.queryByRole('button', { name: 'Dismiss' })).not.toBeInTheDocument();
  api.snapshot.mockResolvedValue({ ...group, revision: 5, status: 'stopped' });
  fireEvent.focus(window);
  fireEvent.click(await screen.findByRole('button', { name: 'Dismiss' }));
  expect(await screen.findByText(/Dismiss not confirmed/)).toBeInTheDocument();
  expect(screen.getByText('Initial conversation')).toBeInTheDocument();
  fireEvent.focus(window);
  expect(api.dismissResult).toHaveBeenCalledTimes(1);
});

test('Run again targets the inspected pass once and refresh never resends uncertain authorization', async () => {
  const snapshot: GroupSnapshot = {
    ...group,
    status: 'attention',
    assignment: {
      ...group.assignment!,
      input_revision: 4,
      settled: true,
      input: 'accounted',
      input_open: false,
      attention: ['Required evaluation unavailable'],
    },
  };
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn().mockResolvedValue(snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  api.authorizeAttempt.mockRejectedValue(new Error('lost response'));
  const view = render(<RuntimeWorkbench api={api} />);
  const button = await screen.findByRole('button', { name: 'Run again' });
  fireEvent.click(button);
  await waitFor(() =>
    expect(api.authorizeAttempt).toHaveBeenCalledWith({
      target: { group_id: group.id, assignment_id: 'agent-1' },
      expected_input_revision: 4,
    }),
  );
  expect(await screen.findByRole('alert')).toHaveTextContent('not confirmed');
  fireEvent.focus(window);
  expect(api.authorizeAttempt).toHaveBeenCalledTimes(1);
  view.unmount();
  render(<RuntimeWorkbench api={api} />);
  await screen.findByRole('button', { name: 'Run again' });
  expect(api.authorizeAttempt).toHaveBeenCalledTimes(1);
});

test.each(['uncertain', 'pending'] as const)('unsettled %s ownership keeps Run again disabled', async (root) => {
  const snapshot: GroupSnapshot = {
    ...group,
    status: 'attention',
    assignment: { ...group.assignment!, root, input_open: false, attention: ['Previous root exit is unconfirmed'] },
  };
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn().mockResolvedValue(snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  render(<RuntimeWorkbench api={api} />);
  expect(await screen.findByRole('button', { name: 'Run again' })).toBeDisabled();
  expect(api.authorizeAttempt).not.toHaveBeenCalled();
});

test.each(['stopped', 'rejected', 'completed'] as const)('ended %s groups cannot run a step again', async (status) => {
  const snapshot: GroupSnapshot = {
    ...group,
    status,
    assignment: { ...group.assignment!, root: 'exited', attention: ['Previous failure'] },
  };
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn().mockResolvedValue(snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  render(<RuntimeWorkbench api={api} />);
  await screen.findByText('Previous failure');
  expect(screen.queryByRole('button', { name: 'Run again' })).not.toBeInTheDocument();
});

test('reviewed completion shows stage warnings separately and remains read-only with retained Git identity', async () => {
  const snapshot: GroupSnapshot = {
    ...group,
    status: 'completed',
    warnings: ['Completion warning: stage synchronization failed for FG-2'],
    assignment: { ...group.assignment!, root: 'exited', input_open: false, attention: ['Historical failure'] },
  };
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn().mockResolvedValue(snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  render(<RuntimeWorkbench api={api} />);
  await statusChip('Completed');
  expect(within(openDetails()).getByRole('region', { name: 'Warnings' })).toHaveTextContent(
    'stage synchronization failed for FG-2',
  );
  expect(fact('Work group', 'Feature branch')).toHaveTextContent('feature/test');
  expect(fact('Work group', 'Worktree')).toHaveTextContent('/retained/feature');
  fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' });
  expect(screen.queryByRole('button', { name: 'Stop group' })).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Run again' })).not.toBeInTheDocument();
});

test.each([true, false])(
  'progress counts integrated outcomes only, not one being integrated (publishing=%s)',
  async (publishing) => {
    const snapshot: GroupSnapshot = {
      ...group,
      scope: twoTickets,
      integrated: [{ ticket_ref: 'FG-2', assignment_id: 'merge-1', base: 'abc', head: 'def', no_change: false }],
      integration_slot: { assignment_id: 'merge-2', ticket_ref: 'FG-3', publishing },
    };
    const api = {
      ...inspection(snapshot),
      snapshot: vi.fn().mockResolvedValue(snapshot),
      onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
      stopGroup: vi.fn(),
      pauseAssignment: vi.fn(),
    };
    render(<RuntimeWorkbench api={api} />);
    expect(await screen.findByRole('group', { name: 'Integrated progress' })).toHaveTextContent('1 of 2 integrated');
    expect(runs().getByRole('button', { name: /^Done Child/ })).toBeVisible();
    expect(runs().getByText('Other child').closest('li')).toContainElement(
      screen.getAllByRole('img', { name: 'Waiting' })[0],
    );
    expect(screen.queryByRole('group', { name: 'Integration slot' })).not.toBeInTheDocument();
    expect(api.sendMessage).not.toHaveBeenCalled();
  },
);

test('composer submits once, shows uncertain delivery, and never resends on refresh or remount', async () => {
  const snapshot = { ...group, assignment: { ...group.assignment!, input_revision: 0 } };
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn().mockResolvedValue(snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  api.sendMessage.mockRejectedValue(new Error('response lost'));
  const view = render(<RuntimeWorkbench api={api} />);
  const composer = await screen.findByRole('textbox', { name: 'Message' });
  fireEvent.change(composer, { target: { value: 'Check the edge case' } });
  fireEvent.click(screen.getByRole('button', { name: 'Send' }));
  await waitFor(() =>
    expect(api.sendMessage).toHaveBeenCalledWith({
      target: { group_id: 'group-1', assignment_id: 'agent-1' },
      expected_input_revision: 0,
      message: 'Check the edge case',
    }),
  );
  expect(await screen.findByText(/Delivery uncertain/)).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Send' })).toBeDisabled();
  fireEvent.focus(window);
  await waitFor(() => expect(api.snapshot).toHaveBeenCalledTimes(3));
  expect(api.sendMessage).toHaveBeenCalledTimes(1);
  view.unmount();
  render(<RuntimeWorkbench api={api} />);
  await screen.findByRole('textbox', { name: 'Message' });
  expect(api.sendMessage).toHaveBeenCalledTimes(1);
});

test('consecutive steering stays available before consumption and a late admission preserves newer typing', async () => {
  let snapshot: GroupSnapshot = {
    ...group,
    assignment: { ...group.assignment!, input_revision: 0, steering_messages: [] },
  };
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn(async () => snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  api.inspectAssignment.mockImplementation(async () => ({
    group_id: snapshot.id,
    revision: snapshot.revision,
    offset: 0,
    total: 0,
    assignment: snapshot.assignment!,
  }));
  let admit!: () => void;
  api.sendMessage.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        admit = () => {
          snapshot = {
            ...snapshot,
            revision: 4,
            assignment: {
              ...snapshot.assignment!,
              input_revision: 1,
              input: 'submitted',
              steering_messages: [
                { id: 'first-input', revision: 1, text: 'First instruction', state: 'submitted', consumed: false },
              ],
            },
          };
          resolve(snapshot);
        };
      }),
  );
  render(<RuntimeWorkbench api={api} />);
  const field = await screen.findByRole('textbox', { name: 'Message' });
  fireEvent.change(field, { target: { value: 'First instruction' } });
  fireEvent.click(screen.getByRole('button', { name: 'Send' }));
  expect(field).toBeEnabled();
  fireEvent.change(field, { target: { value: 'Second instruction' } });
  await act(async () => admit());
  await waitFor(() => expect(screen.getByRole('button', { name: 'Send' })).toBeEnabled());
  expect(field).toHaveValue('Second instruction');
  expect(within(screen.getByRole('form', { name: 'Answer box' })).queryByRole('list')).not.toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Send' }));
  await waitFor(() =>
    expect(api.sendMessage).toHaveBeenLastCalledWith({
      target: { group_id: 'group-1', assignment_id: 'agent-1' },
      expected_input_revision: 1,
      message: 'Second instruction',
    }),
  );
  expect(api.sendMessage).toHaveBeenCalledTimes(2);
});

test('pause revision does not confirm a rejected steering draft', async () => {
  let snapshot: GroupSnapshot = {
    ...group,
    assignment: { ...group.assignment!, input_revision: 0, steering_messages: [] },
  };
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn(async () => snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  let finishPause!: () => void;
  api.pauseAssignment.mockImplementation(
    () =>
      new Promise((resolve) => {
        finishPause = () => {
          snapshot = {
            ...snapshot,
            revision: 4,
            assignment: { ...snapshot.assignment!, input_revision: 1, pause: 'pausing', input_open: false },
          };
          resolve(snapshot);
        };
      }),
  );
  api.sendMessage.mockRejectedValue(new Error('stale input revision'));
  render(<RuntimeWorkbench api={api} />);
  const field = await screen.findByRole('textbox', { name: 'Message' });
  fireEvent.change(field, { target: { value: 'Never admitted instruction' } });
  fireEvent.click(screen.getByRole('button', { name: 'Pause' }));
  fireEvent.click(screen.getByRole('button', { name: 'Send' }));
  await screen.findByText(/Delivery uncertain/);
  await act(async () => finishPause());
  await settle();
  expect(field).toHaveValue('Never admitted instruction');
  expect(screen.queryByText(/Message admission confirmed/)).not.toBeInTheDocument();
  expect(api.sendMessage).toHaveBeenCalledTimes(1);
});

test('Send then stale Pause reconciles without sticking or resending either action', async () => {
  let snapshot: GroupSnapshot = group;
  let finishSend!: () => void;
  const api = {
    ...inspection(group),
    snapshot: vi.fn(async () => snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn().mockRejectedValue(new Error('Pause is stale or input admission is unresolved.')),
  };
  api.sendMessage.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finishSend = () => {
          snapshot = {
            ...group,
            revision: 4,
            assignment: {
              ...group.assignment!,
              input_revision: 1,
              steering_messages: [{ id: 'sent', revision: 1, text: 'Guidance', state: 'accepted', consumed: false }],
            },
          };
          resolve(snapshot);
        };
      }),
  );
  render(<RuntimeWorkbench api={api} />);
  const field = await screen.findByRole('textbox', { name: 'Message' });
  fireEvent.change(field, { target: { value: 'Guidance' } });
  fireEvent.click(screen.getByRole('button', { name: 'Send' }));
  fireEvent.click(screen.getByRole('button', { name: 'Pause' }));
  await screen.findByText(/Pause not confirmed/);
  // An unchanged snapshot cannot disprove an uncertain request.
  expect(pausing()).toBeVisible();
  expect(screen.queryByRole('button', { name: 'Pause' })).not.toBeInTheDocument();
  await act(async () => finishSend());
  await waitFor(() => expect(screen.getByRole('button', { name: 'Pause' })).toBeEnabled());
  expect(api.pauseAssignment).toHaveBeenCalledExactlyOnceWith({
    target: { group_id: group.id, assignment_id: 'agent-1' },
    expected_input_revision: 0,
  });
  expect(api.sendMessage).toHaveBeenCalledTimes(1);
  fireEvent.click(screen.getByRole('button', { name: 'Pause' }));
  await waitFor(() =>
    expect(api.pauseAssignment).toHaveBeenLastCalledWith({
      target: { group_id: group.id, assignment_id: 'agent-1' },
      expected_input_revision: 1,
    }),
  );
});

test('lost Pause response stays guarded until authoritative pause state arrives', async () => {
  const api = {
    ...inspection(group),
    snapshot: vi.fn().mockResolvedValue(group),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn().mockRejectedValue(new Error('response lost')),
  };
  render(<RuntimeWorkbench api={api} />);
  await screen.findByRole('textbox', { name: 'Message' });
  fireEvent.click(screen.getByRole('button', { name: 'Pause' }));
  await screen.findByText(/Pause not confirmed/);
  const readsBeforeRefresh = api.snapshot.mock.calls.length;
  fireEvent.focus(window);
  await waitFor(() => expect(api.snapshot.mock.calls.length).toBeGreaterThan(readsBeforeRefresh));
  expect(pausing()).toBeVisible();
  expect(screen.queryByRole('button', { name: 'Pause' })).not.toBeInTheDocument();
  api.snapshot.mockResolvedValue({
    ...group,
    revision: 4,
    assignment: { ...group.assignment!, input_revision: 1, pause: 'pausing' },
  });
  fireEvent.focus(window);
  await waitFor(() => expect(screen.queryByText(/Pause not confirmed/)).not.toBeInTheDocument());
  expect(pausing()).toBeVisible();
  expect(screen.queryByRole('button', { name: 'Pause' })).not.toBeInTheDocument();
  expect(api.pauseAssignment).toHaveBeenCalledTimes(1);
});

test('a Pause Forge refuses says why and can be asked for again', async () => {
  const refusal = 'Pause is stale or input admission is unresolved.';
  const api = {
    ...inspection(group),
    snapshot: vi.fn().mockResolvedValue(group),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn().mockRejectedValue({ code: 'invalid_input', message: refusal }),
  };
  render(<RuntimeWorkbench api={api} />);
  await screen.findByRole('textbox', { name: 'Message' });
  fireEvent.click(screen.getByRole('button', { name: 'Pause' }));
  expect((await screen.findByRole('alert')).textContent).toBe(refusal);
  expect(screen.queryByText('Pausing')).not.toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Pause' }));
  await waitFor(() => expect(api.pauseAssignment).toHaveBeenCalledTimes(2));
});

test('lost response reconciles an advanced input generation without leaving a duplicate draft', async () => {
  const snapshot = { ...group, assignment: { ...group.assignment!, input_revision: 0 } };
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn().mockResolvedValue(snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  api.sendMessage.mockRejectedValue(new Error('response lost'));
  render(<RuntimeWorkbench api={api} />);
  const field = await screen.findByRole('textbox', { name: 'Message' });
  fireEvent.change(field, { target: { value: 'Already delivered clarification' } });
  fireEvent.click(screen.getByRole('button', { name: 'Send' }));
  await screen.findByText(/Delivery uncertain/);
  api.snapshot.mockResolvedValue({
    ...snapshot,
    revision: 4,
    status: 'attention',
    assignment: {
      ...snapshot.assignment,
      input_revision: 1,
      input: 'accounted',
      input_open: true,
      settled: true,
      steering_messages: [
        {
          id: 'admitted-input',
          revision: 1,
          text: 'Already delivered clarification',
          state: 'accepted',
          consumed: true,
        },
      ],
    },
  });
  fireEvent.focus(window);
  await settle();
  await waitFor(() => expect(field).toHaveValue(''));
  expect(screen.queryByText(/Delivery uncertain/)).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Send' })).toBeDisabled();
  expect(api.sendMessage).toHaveBeenCalledTimes(1);
});

test.each([
  ['submitted', false, false, 'running'],
  ['uncertain', false, false, 'attention'],
  ['accounted', true, false, 'attention'],
  ['accounted', true, false, 'running'],
  ['accepted', false, true, 'stopping'],
] as const)(
  'composer reflects native %s, settled=%s, input_open=%s, group=%s',
  async (input, settled, input_open, status) => {
    const snapshot = {
      ...group,
      status,
      assignment: { ...group.assignment!, input_revision: 2, input, settled, input_open },
    };
    const api = {
      ...inspection(snapshot),
      snapshot: vi.fn().mockResolvedValue(snapshot),
      onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
      stopGroup: vi.fn(),
      pauseAssignment: vi.fn(),
    };
    render(<RuntimeWorkbench api={api} />);
    const field = await screen.findByRole('textbox', { name: 'Message' });
    expect(field).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Send' })).toBeDisabled();
    if (input === 'submitted') expect(screen.getByRole('button', { name: 'Pause' })).toBeEnabled();
    expect(api.sendMessage).not.toHaveBeenCalled();
  },
);

test.each([
  [undefined, true],
  [
    'Pause is unavailable: this Claude Code installation lacks the interrupt_cancel_queued_v1 interrupt capability.',
    false,
  ],
] as const)(
  'Claude Code agents steer like Pi agents; Pause explains when the installation cannot interrupt (%s)',
  async (pause_unavailable, pausable) => {
    const assignment = group.assignment!;
    const snapshot = {
      ...group,
      status: 'running' as const,
      assignment: {
        ...assignment,
        input_revision: 2,
        input: 'submitted' as const,
        input_open: true,
        pause_unavailable,
        profile: {
          ...assignment.profile,
          configured: { ...assignment.profile.configured, runtime: 'claude_code' as const },
        },
      },
    };
    const api = {
      ...inspection(snapshot),
      snapshot: vi.fn().mockResolvedValue(snapshot),
      onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
      stopGroup: vi.fn(),
      pauseAssignment: vi.fn(),
    };
    render(<RuntimeWorkbench api={api} />);
    const field = await screen.findByRole('textbox', { name: 'Message' });
    expect(field).toBeEnabled();
    const pause = screen.getByRole('button', { name: 'Pause' });
    if (pausable) expect(pause).toBeEnabled();
    else {
      expect(pause).toBeDisabled();
      expect(pause).toHaveAttribute('title', pause_unavailable);
    }
    expect(screen.queryByText(/not available for Claude Code agents yet/)).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Stop group' })).toBeEnabled();
  },
);

test('eligible awaiting-input session continues through the same composer without restarting an assignment', async () => {
  const snapshot = {
    ...group,
    status: 'attention' as const,
    assignment: {
      ...group.assignment!,
      input_revision: 2,
      input: 'accounted' as const,
      settled: true,
      input_open: true,
    },
  };
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn().mockResolvedValue(snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  render(<RuntimeWorkbench api={api} />);
  const field = await screen.findByRole('textbox', { name: 'Message' });
  fireEvent.change(field, { target: { value: 'Clarification' } });
  field.focus();
  await userEvent.tab();
  expect(screen.getByRole('button', { name: 'Pause' })).toHaveFocus();
  await userEvent.tab();
  await userEvent.keyboard('{Enter}');
  await waitFor(() =>
    expect(api.sendMessage).toHaveBeenCalledWith(
      expect.objectContaining({ expected_input_revision: 2, message: 'Clarification' }),
    ),
  );
  expect(screen.getByRole('button', { name: 'Send' })).toBeDisabled();
});

test.each(['reopened', 'trashed'])(
  'shows concurrent execution and named waiting prerequisites separately from stages, and controls the selected live session (%s)',
  async (state) => {
    const other = {
      ...group.assignment!,
      input_revision: 0,
      id: 'agent-2',
      ticket_ref: 'FG-3',
      conversation: [conversationFixture('message-2', 'assistant', 'Other conversation')],
    };
    const summary = (a: typeof other) => ({
      id: a.id,
      ticket_ref: a.ticket_ref,
      label: a.profile.label,
      root: a.root,
      activity: a.activity,
      attention: a.attention,
    });
    const snapshot = {
      ...group,
      scope: {
        ...group.scope,
        included: [
          { ...group.scope.included[0], stage: 'to-do' as const },
          { ...group.scope.included[0], ref: 'FG-3', title: 'Independent child', stage: 'backlog' as const },
          { ...group.scope.included[0], ref: 'FG-4', title: 'Waiting child', stage: 'to-do' as const },
        ],
        prerequisites: [
          { ticket: { ...group.scope.included[0], title: 'Named outcome' }, dependent_refs: ['FG-4'], external: false },
          {
            ticket: {
              ...group.scope.included[0],
              ref: 'FG-9',
              title: 'Reopened external',
              stage: state === 'trashed' ? 'done' : 'to-do',
              trashed_at: state === 'trashed' ? '2026-01-01' : null,
            },
            dependent_refs: ['FG-4'],
            external: true,
          },
        ],
      },
      assignments: [summary(group.assignment!), summary(other)],
    } as GroupSnapshot;
    const api = {
      ...inspection(snapshot),
      snapshot: vi.fn().mockResolvedValue(snapshot),
      onInvalidated: vi.fn(async () => vi.fn()),
      stopGroup: vi.fn(),
      pauseAssignment: vi.fn(),
      sendMessage: vi.fn(),
    };
    api.inspectAssignment.mockImplementation(async (request) => ({
      group_id: snapshot.id,
      revision: snapshot.revision,
      offset: 0,
      total: 1,
      assignment: request.target.assignment_id === other.id ? other : snapshot.assignment!,
    }));
    render(<RuntimeWorkbench api={api} />);
    expect((await screen.findByText('Waiting child')).closest('li')).toHaveTextContent('FG-4 · after FG-2, FG-9');
    expect(screen.queryByText(/Layer/)).not.toBeInTheDocument();
    chooseRun(/Independent child/);
    expect(await screen.findByText('Other conversation')).toBeInTheDocument();
    const composer = screen.getByRole('textbox', { name: 'Message' });
    expect(composer).toBeEnabled();
    fireEvent.change(composer, { target: { value: 'Only the selected session' } });
    fireEvent.click(screen.getByRole('button', { name: 'Send' }));
    await waitFor(() =>
      expect(api.sendMessage).toHaveBeenCalledWith(
        expect.objectContaining({ target: { group_id: 'group-1', assignment_id: 'agent-2' } }),
      ),
    );
    fireEvent.click(screen.getByRole('button', { name: 'Pause' }));
    await waitFor(() =>
      expect(api.pauseAssignment).toHaveBeenCalledWith({
        target: { group_id: 'group-1', assignment_id: 'agent-2' },
        expected_input_revision: 0,
      }),
    );
    expect(api.stopGroup).not.toHaveBeenCalled();
  },
);

test.each([false, true])(
  'second assignment lifecycle controls accept newer inspection during revision churn (paused=%s)',
  async (paused) => {
    const other = {
      ...group.assignment!,
      id: 'agent-2',
      ticket_ref: 'FG-3',
      input_revision: 4,
      pause: paused ? ('paused' as const) : undefined,
      input_open: !paused,
      conversation: [conversationFixture('second-agent', 'assistant', 'Second agent conversation')],
    };
    let revision = 20;
    let pageRevision = 21;
    let release!: () => void;
    const firstRead = new Promise<void>((resolve) => {
      release = resolve;
    });
    const snapshot = () => ({
      ...group,
      revision,
      scope: twoTickets,
      // The group opens on its latest working run, so the second ticket's comes first.
      assignments: [
        { ...group.assignments[0], id: other.id, ticket_ref: other.ticket_ref, pause: other.pause },
        ...group.assignments,
      ],
    });
    const api = {
      ...inspection(group),
      snapshot: vi.fn(async () => snapshot()),
      onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
      stopGroup: vi.fn(),
      pauseAssignment: vi.fn().mockResolvedValue(group),
    };
    api.inspectAssignment.mockImplementation(async (request) => {
      if (request.target.assignment_id !== other.id)
        return { group_id: group.id, revision, offset: 0, total: 1, assignment: group.assignment! };
      await firstRead;
      return { group_id: group.id, revision: pageRevision, offset: 0, total: 1, assignment: other };
    });
    render(<RuntimeWorkbench api={api} />);
    await screen.findByText('Initial conversation');
    chooseRun(/Other child/);
    await waitFor(() =>
      expect(api.inspectAssignment).toHaveBeenCalledWith(
        expect.objectContaining({ target: { group_id: group.id, assignment_id: other.id } }),
      ),
    );
    // No matching inspection yet: neither lifecycle action may be available.
    expect(screen.queryByRole('button', { name: paused ? 'Resume' : 'Pause' })).not.toBeInTheDocument();
    await act(async () => release());
    await screen.findByText('Second agent conversation');
    const action = () => screen.getByRole('button', { name: paused ? 'Resume' : 'Pause' });
    expect(action()).toBeEnabled();
    for (let turn = 0; turn < 2; turn++) {
      revision += 2;
      pageRevision += 2;
      fireEvent.focus(window);
      await settle();
      await waitFor(() => expect(action()).toBeEnabled());
    }
    // A re-read that fails behind the group revision must block both controls.
    revision += 2;
    fireEvent.focus(window);
    await screen.findByText(/Inspection is older than the current snapshot/);
    expect(action()).toBeDisabled();
    expect(api.pauseAssignment).not.toHaveBeenCalled();
    expect(api.resumeAssignment).not.toHaveBeenCalled();
    pageRevision = revision + 1;
    fireEvent.click(screen.getByRole('button', { name: 'Retry history' }));
    await waitFor(() => expect(action()).toBeEnabled());
    fireEvent.click(action());
    await waitFor(() =>
      expect(paused ? api.resumeAssignment : api.pauseAssignment).toHaveBeenCalledWith({
        target: { group_id: group.id, assignment_id: other.id },
        expected_input_revision: 4,
        ...(paused ? { message: '' } : {}),
      }),
    );
    expect(api.stopGroup).not.toHaveBeenCalled();
  },
);

test('second assignment keeps report and composer usable while a same-assignment re-read is pending', async () => {
  const secondReport = {
    tool_call_id: 'native-report-2',
    assignment_id: 'agent-2',
    input_revision: 4,
    work_generation: 1,
    received_valid: true,
    invalidated: null,
    report: { outcome: 'done', summary: 'Second report' },
  };
  const other = {
    ...group.assignment!,
    id: 'agent-2',
    ticket_ref: 'FG-3',
    input_revision: 4,
    report_history: [secondReport],
    conversation: [
      conversationFixture('second-agent', 'assistant', 'Second agent conversation'),
      reportFixture(secondReport),
    ],
  };
  let revision = 20;
  let pending = false;
  const snapshot = () => ({
    ...group,
    revision,
    scope: twoTickets,
    assignments: [{ ...group.assignments[0], id: other.id, ticket_ref: other.ticket_ref }, ...group.assignments],
  });
  const api = {
    ...inspection(group),
    snapshot: vi.fn(async () => snapshot()),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
    sendMessage: vi.fn().mockResolvedValue(group),
  };
  api.inspectAssignment.mockImplementation(async (request) => {
    if (request.target.assignment_id !== other.id)
      return { group_id: group.id, revision, offset: 0, total: 1, assignment: group.assignment! };
    const seen = revision;
    if (pending) await new Promise<void>(() => {});
    return { group_id: group.id, revision: seen, offset: 0, total: 1, assignment: other };
  });
  render(<RuntimeWorkbench api={api} />);
  await screen.findByText('Initial conversation');
  chooseRun(/Other child/);
  await screen.findByText('Second agent conversation');
  const textarea = screen.getByRole('textbox', { name: 'Message' });
  await waitFor(() => expect(textarea).toBeEnabled());
  textarea.focus();
  fireEvent.change(textarea, { target: { value: 'draft' } });
  const report = () => screen.queryByRole('region', { name: 'Report' });
  expect(report()).toBeInTheDocument();
  pending = true;
  const calls = api.inspectAssignment.mock.calls.length;
  revision += 2;
  fireEvent.focus(window);
  await waitFor(() => expect(api.inspectAssignment.mock.calls.length).toBeGreaterThan(calls));
  expect(textarea).toBeEnabled();
  expect(textarea).toHaveFocus();
  expect(textarea).toHaveValue('draft');
  expect(report()).toBeInTheDocument();
  const send = screen.getByRole('button', { name: 'Send' });
  expect(send).toBeEnabled();
  fireEvent.click(send);
  await waitFor(() =>
    expect(api.sendMessage).toHaveBeenCalledWith(
      expect.objectContaining({
        target: { group_id: group.id, assignment_id: other.id },
        expected_input_revision: 4,
      }),
    ),
  );
});

test.each([false, true])(
  'second assignment keeps Pause and Resume usable while a same-assignment re-read is pending (paused=%s)',
  async (paused) => {
    const other = {
      ...group.assignment!,
      id: 'agent-2',
      ticket_ref: 'FG-3',
      input_revision: 4,
      pause: paused ? ('paused' as const) : undefined,
      input_open: !paused,
      conversation: [conversationFixture('second-agent', 'assistant', 'Second agent conversation')],
    };
    let revision = 20;
    let pending = false;
    const snapshot = () => ({
      ...group,
      revision,
      scope: twoTickets,
      // The group opens on its latest working run, so the second ticket's comes first.
      assignments: [
        { ...group.assignments[0], id: other.id, ticket_ref: other.ticket_ref, pause: other.pause },
        ...group.assignments,
      ],
    });
    const api = {
      ...inspection(group),
      snapshot: vi.fn(async () => snapshot()),
      onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
      stopGroup: vi.fn(),
      pauseAssignment: vi.fn().mockResolvedValue(group),
    };
    api.inspectAssignment.mockImplementation(async (request) => {
      if (request.target.assignment_id !== other.id)
        return { group_id: group.id, revision, offset: 0, total: 1, assignment: group.assignment! };
      const seen = revision;
      if (pending) await new Promise<void>(() => {});
      return { group_id: group.id, revision: seen, offset: 0, total: 1, assignment: other };
    });
    render(<RuntimeWorkbench api={api} />);
    await screen.findByText('Initial conversation');
    chooseRun(/Other child/);
    await screen.findByText('Second agent conversation');
    const action = () => screen.getByRole('button', { name: paused ? 'Resume' : 'Pause' });
    await waitFor(() => expect(action()).toBeEnabled());
    pending = true;
    const calls = api.inspectAssignment.mock.calls.length;
    revision += 2;
    fireEvent.focus(window);
    await settle();
    await waitFor(() => expect(api.inspectAssignment.mock.calls.length).toBeGreaterThan(calls));
    expect(action()).toBeEnabled();
    expect(screen.queryByText(/Resume unavailable/)).not.toBeInTheDocument();
    fireEvent.click(action());
    await waitFor(() =>
      expect(paused ? api.resumeAssignment : api.pauseAssignment).toHaveBeenCalledWith({
        target: { group_id: group.id, assignment_id: other.id },
        expected_input_revision: 4,
        ...(paused ? { message: '' } : {}),
      }),
    );
  },
);

test('retains selected prior pass and view while work changes, pages conversations, and ignores obsolete inspection reads', async () => {
  let hint!: () => void;
  const old = {
    ...group.assignment!,
    id: 'prior-pass',
    input_open: false,
    root: 'exited' as const,
    conversation: [conversationFixture('earlier', 'assistant', 'Earlier conversation')],
  };
  const snapshot = {
    ...group,
    assignments: [
      {
        id: old.id,
        ticket_ref: old.ticket_ref,
        label: 'implementer',
        root: old.root,
        activity: old.activity,
        attention: [],
      },
      {
        id: group.assignment!.id,
        ticket_ref: 'FG-2',
        label: 'implementer',
        root: group.assignment!.root,
        activity: group.assignment!.activity,
        attention: [],
      },
    ],
  };
  let finishOldRead!: (value: AssignmentPage) => void;
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn().mockResolvedValue(snapshot),
    onInvalidated: vi.fn(async (listener: () => void) => {
      hint = listener;
      return vi.fn();
    }),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  api.inspectAssignment.mockImplementation(async (request) => ({
    group_id: snapshot.id,
    revision: 3,
    offset: 0,
    total: 1,
    assignment: request.target.assignment_id === old.id ? old : snapshot.assignment!,
  }));
  const view = render(<RuntimeWorkbench api={api} />);
  await screen.findByText('Initial conversation');
  chooseRun('implementer');
  await settle();
  openDetails();
  expect(fact('implementer', 'Identifier')).toHaveTextContent('prior-pass');
  fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' });
  expect(screen.queryByRole('form', { name: 'Answer box' })).not.toBeInTheDocument();
  expect(await screen.findByText('Earlier conversation')).toBeInTheDocument();
  fireEvent.click(screen.getByRole('tab', { name: 'Changes' }));
  api.inspectAssignment.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finishOldRead = resolve;
      }),
  );
  act(() => hint());
  await waitFor(() => expect(api.snapshot).toHaveBeenCalledTimes(2));
  api.snapshot.mockResolvedValue({ ...snapshot, revision: 4, assignment: { ...snapshot.assignment!, id: 'new-pass' } });
  fireEvent.focus(window);
  api.inspectAssignment.mockResolvedValue({ group_id: snapshot.id, revision: 4, offset: 0, total: 1, assignment: old });
  await settle();
  await act(async () =>
    finishOldRead({
      group_id: snapshot.id,
      revision: 3,
      offset: 0,
      total: 1,
      assignment: { ...old, conversation: [conversationFixture('obsolete', 'assistant', 'obsolete conversation')] },
    }),
  );
  expect(screen.getByRole('tab', { name: 'Changes' })).toHaveAttribute('aria-selected', 'true');
  fireEvent.click(screen.getByRole('tab', { name: 'Conversation' }));
  expect(screen.getByText('Earlier conversation')).toBeInTheDocument();
  expect(screen.queryByText('obsolete conversation')).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Next entries' })).not.toBeInTheDocument();
  view.unmount();
});

test('listens before fresh read, ignores older revision and stops exact identities without starting on remount', async () => {
  let hint!: () => void;
  const order: string[] = [];
  const api = {
    onInvalidated: vi.fn(async (listener: () => void) => {
      order.push('listen');
      hint = listener;
      return vi.fn();
    }),
    snapshot: vi.fn(async () => {
      order.push('snapshot');
      return group;
    }),
    stopGroup: vi.fn().mockResolvedValue(group),
    pauseAssignment: vi.fn().mockResolvedValue(group),
  };
  const view = render(<Workbench api={api} />);
  expect(await screen.findByText('Initial conversation')).toBeInTheDocument();
  expect(order.slice(0, 2)).toEqual(['listen', 'snapshot']);
  openDetails();
  expect(fact('implementer', 'Model and reasoning')).toHaveTextContent('native/frozen-model · medium');
  expect(fact('implementer', 'Session')).toHaveTextContent('Open, working');
  fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' });
  api.snapshot.mockResolvedValueOnce({ ...group, revision: 2, status: 'stopped' });
  await act(async () => hint());
  await waitFor(() => expect(api.snapshot).toHaveBeenCalledTimes(2));
  await settle();
  expect(await statusChip('Running')).toBeVisible();
  fireEvent.click(screen.getByRole('button', { name: 'Pause' }));
  await waitFor(() =>
    expect(api.pauseAssignment).toHaveBeenCalledWith({
      target: { group_id: 'group-1', assignment_id: 'agent-1' },
      expected_input_revision: 0,
    }),
  );
  await waitFor(() => expect(screen.getByRole('button', { name: 'Stop group' })).not.toBeDisabled());
  fireEvent.click(screen.getByRole('button', { name: 'Stop group' }));
  await waitFor(() => expect(api.stopGroup).toHaveBeenCalledWith({ group_id: 'group-1' }));
  view.unmount();
  render(<Workbench api={api} />);
  expect(await screen.findByText('Initial conversation')).toBeInTheDocument();
});

test('pages long real-shaped content with keyboard controls and exposes logs and the exact patch', async () => {
  const entries = Array.from({ length: 125 }, (_, index) =>
    conversationFixture(`entry-${index}`, index === 0 ? 'tool_ended' : 'assistant', `Retained entry ${index}`),
  );
  const snapshot = {
    ...group,
    assignment: {
      ...group.assignment!,
      conversation: entries,
    },
  };
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn().mockResolvedValue(snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
    assignmentChanges: vi.fn().mockResolvedValue({
      group_id: 'group-1',
      assignment_id: 'agent-1',
      revision: 3,
      base: 'exact-base',
      head: 'exact-head',
      patch: 'diff --git a/exact.md b/exact.md\n--- a/exact.md\n+++ b/exact.md\n@@ -0,0 +1 @@\n+exact patch\n',
    }),
  };
  api.inspectAssignment.mockImplementation(async (request) => {
    const offset = request.offset ?? entries.length - request.limit;
    return {
      group_id: 'group-1',
      revision: 3,
      offset,
      total: entries.length,
      assignment: { ...snapshot.assignment, conversation: entries.slice(offset, offset + request.limit) },
    };
  });
  render(<RuntimeWorkbench api={api} />);
  await screen.findByText('Retained entry 124');
  expect(screen.queryByText('Retained entry 74')).not.toBeInTheDocument();
  const details = within(openDetails());
  expect(await details.findByText('Retained entry 0')).toBeInTheDocument();
  expect(details.queryByText('Retained entry 1')).not.toBeInTheDocument();
  expect(details.getByText('Entries 1–50 of 125')).toBeVisible();
  const next = details.getByRole('button', { name: 'Next entries' });
  expect(details.getByRole('button', { name: 'Previous entries' })).toHaveAttribute('aria-disabled', 'true');
  next.focus();
  fireEvent.click(next);
  expect(await details.findByText('Entries 51–100 of 125')).toBeVisible();
  expect(details.queryByText('Retained entry 0')).not.toBeInTheDocument();
  fireEvent.click(next);
  expect(await details.findByText('Entries 101–125 of 125')).toBeVisible();
  expect(next).toHaveAttribute('aria-disabled', 'true');
  expect(next).toHaveFocus();
  fireEvent.keyDown(next, { key: 'Escape' });
  // The conversation behind the dialog kept its place.
  expect(screen.getByText('Retained entry 124')).toBeVisible();
  expect(screen.queryByRole('tab', { name: 'Context' })).not.toBeInTheDocument();
  fireEvent.click(screen.getByRole('tab', { name: 'Changes' }));
  expect(await screen.findByText('exact-head')).toBeInTheDocument();
  expect(screen.getByRole('region', { name: 'Changed exact.md' })).toHaveTextContent('+exact patch');
});

/** The open Changes view of a run that committed `first-head`; `advance` moves the group on, with `head` recorded. */
async function openChanges(patch = '') {
  const committed = (revision: number, head: string): GroupSnapshot => ({
    ...group,
    revision,
    assignment: {
      ...group.assignment!,
      result: {
        final_prose: null,
        observed_git: { base: 'exact-base', head, reference: 'child/test', path: '/retained/child' },
        problems: [],
        missing_report: false,
        candidate_ready: true,
      },
    },
  });
  const comparison = (head: string) => ({
    group_id: 'group-1',
    assignment_id: 'agent-1',
    revision: 3,
    base: 'exact-base',
    head,
    patch,
  });
  let invalidate = () => {};
  const first = committed(3, 'first-head');
  const api = {
    ...inspection(first),
    snapshot: vi.fn().mockResolvedValue(first),
    onInvalidated: vi.fn(async (callback: () => void) => {
      invalidate = callback;
      return () => {};
    }),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  api.assignmentChanges.mockResolvedValue(comparison('first-head'));
  render(<RuntimeWorkbench api={api} />);
  await screen.findByText('Initial conversation');
  fireEvent.click(screen.getByRole('tab', { name: 'Changes' }));
  expect(await screen.findByText('first-head')).toBeInTheDocument();
  const advance = (revision: number, head: string) => {
    const next = committed(revision, head);
    api.snapshot.mockResolvedValue(next);
    api.inspectAssignment.mockResolvedValue({
      group_id: next.id,
      revision,
      offset: 0,
      total: 1,
      assignment: next.assignment!,
    });
    act(() => invalidate());
  };
  return { api, advance, comparison };
}

test('a newly recorded head shows Loading exact changes, never the previous head’s patch', async () => {
  const { api, advance, comparison } = await openChanges();
  let answer: (value: ReturnType<typeof comparison>) => void = () => {};
  api.assignmentChanges.mockReturnValue(new Promise((resolve) => (answer = resolve)));
  advance(4, 'second-head');
  expect(await screen.findByRole('status', { name: 'Loading exact changes' })).toBeInTheDocument();
  expect(screen.queryByText('first-head')).not.toBeInTheDocument();
  await act(async () => answer(comparison('second-head')));
  expect(await screen.findByText('second-head')).toBeInTheDocument();
});

test('a new group revision with the same commits keeps the changes, their focus and their one read', async () => {
  const lines = Array.from({ length: 60 }, (_, i) => `+line ${i}\n`).join('');
  const { api, advance } = await openChanges(
    `diff --git a/exact.md b/exact.md\n--- a/exact.md\n+++ b/exact.md\n@@ -0,0 +1,60 @@\n${lines}`,
  );
  const more = screen.getByRole('button', { name: /more lines/ });
  more.focus();
  // A read that never answers leaves a view that asked again blank.
  api.assignmentChanges.mockReturnValue(new Promise(() => {}));
  const inspected = api.inspectAssignment.mock.calls.length;
  advance(4, 'first-head');
  await waitFor(() => expect(api.inspectAssignment.mock.calls.length).toBeGreaterThan(inspected));
  await settle();
  expect(more).toHaveFocus();
  expect(api.assignmentChanges).toHaveBeenCalledTimes(1);
});

test('opens newest bounded history, loads older automatically and preserves content on retry', async () => {
  const entries = Array.from({ length: 125 }, (_, i) => conversationFixture(`entry-${i}`, 'assistant', `History ${i}`));
  const api = {
    ...inspection(group),
    snapshot: vi.fn().mockResolvedValue(group),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  let failOlder = true;
  api.inspectAssignment.mockImplementation(async (request) => {
    const offset = request.offset ?? Math.max(0, entries.length - request.limit);
    if (offset === 25 && failOlder) throw new Error('Older read failed');
    return {
      group_id: group.id,
      revision: group.revision,
      offset,
      total: entries.length,
      assignment: { ...group.assignment!, conversation: entries.slice(offset, offset + request.limit) },
    };
  });
  render(<RuntimeWorkbench api={api} />);
  await screen.findByText('History 124');
  expect(screen.queryByText('History 74')).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Next entries' })).not.toBeInTheDocument();
  const panel = screen.getByRole('region', { name: 'Conversation' });
  Object.defineProperties(panel, {
    scrollHeight: { configurable: true, value: 1000 },
    clientHeight: { configurable: true, value: 200 },
  });
  fireEvent.scroll(panel, { target: { scrollTop: 500 } });
  fireEvent.scroll(panel, { target: { scrollTop: 10 } });
  await screen.findByText('Older read failed');
  expect(screen.getByRole('textbox', { name: 'Message' })).toBeEnabled();
  expect(screen.getByText('History 124')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Pause' })).not.toBeDisabled();
  failOlder = false;
  fireEvent.click(screen.getByRole('button', { name: 'Retry history' }));
  await screen.findByText('History 25');
  fireEvent.scroll(panel, { target: { scrollTop: 0 } });
  await screen.findByText('History 0');
  expect(screen.getAllByRole('article', { name: 'Assistant message' })).toHaveLength(125);
  expect(screen.queryByText('Beginning of retained history')).not.toBeInTheDocument();
  const jump = screen.getByRole('button', { name: 'Jump to latest' });
  jump.focus();
  await userEvent.keyboard('{Enter}');
  expect(panel.scrollTop).toBe(1000);
  expect(jump).not.toBeInTheDocument();
  expect(panel).toHaveFocus();
});

test('inspection failure does not block stopping the authoritative current assignment', async () => {
  const api = {
    ...inspection(group),
    snapshot: vi.fn().mockResolvedValue(group),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn().mockResolvedValue(group),
  };
  api.inspectAssignment.mockRejectedValue(new Error('conversation IPC unavailable'));
  render(<RuntimeWorkbench api={api} />);
  expect(await screen.findByRole('alert')).toHaveTextContent('conversation IPC unavailable');
  expect(screen.queryByText(/Interrupted · Incomplete response/)).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Pause' })).toBeEnabled();
  fireEvent.click(screen.getByRole('button', { name: 'Pause' }));
  await waitFor(() =>
    expect(api.pauseAssignment).toHaveBeenCalledWith({
      target: { group_id: 'group-1', assignment_id: 'agent-1' },
      expected_input_revision: 0,
    }),
  );
  expect(api.stopGroup).not.toHaveBeenCalled();
});

test('focus reconciles a missed notification without launching or sending work', async () => {
  const api = {
    ...inspection(group),
    snapshot: vi
      .fn()
      .mockResolvedValueOnce(group)
      .mockResolvedValue({ ...group, revision: 4, status: 'stopped' }),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  render(<RuntimeWorkbench api={api} />);
  await screen.findByText('Initial conversation');
  fireEvent(window, new Event('focus'));
  expect(await statusChip('Stopped')).toBeVisible();
  expect(api.stopGroup).not.toHaveBeenCalled();
  expect(api.pauseAssignment).not.toHaveBeenCalled();
});

test('shows snapshot errors and recovers with Try again', async () => {
  const api = {
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    snapshot: vi
      .fn()
      .mockRejectedValueOnce(new Error('read failed'))
      .mockResolvedValue({ ...group, status: 'stopped' }),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  render(<Workbench api={api} />);
  expect(await screen.findByRole('alert')).toHaveTextContent('read failed');
  const bar = screen.getByRole('navigation', { name: 'Breadcrumb' });
  expect(within(bar).getByText('Unavailable')).toHaveAttribute('aria-current', 'page');
  expect(within(bar).getByText('Unavailable')).toHaveClass('muted');
  expect(within(screen.getByRole('region', { name: 'Live Workbench' })).getByRole('alert')).toBeVisible();
  fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
  expect(await statusChip('Stopped')).toBeVisible();
  expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Stop group' })).not.toBeInTheDocument();
});

test('coalesces hints and late responses from an obsolete read cannot replace a newer group', async () => {
  let oldRead!: (value: GroupSnapshot) => void;
  let nextRead!: (value: GroupSnapshot) => void;
  let hint!: () => void;
  const api = {
    onInvalidated: vi.fn(async (listener: () => void) => {
      hint = listener;
      return vi.fn();
    }),
    snapshot: vi
      .fn()
      .mockImplementationOnce(
        () =>
          new Promise<GroupSnapshot>((resolve) => {
            oldRead = resolve;
          }),
      )
      .mockImplementationOnce(
        () =>
          new Promise<GroupSnapshot>((resolve) => {
            nextRead = resolve;
          }),
      )
      .mockResolvedValue({ ...group, id: 'group-new', revision: 0 }),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  const view = render(<Workbench api={api} />);
  await waitFor(() => expect(api.snapshot).toHaveBeenCalledTimes(1));
  // A burst while reading requests only one follow-up authoritative read.
  act(() => {
    hint();
    hint();
    hint();
  });
  expect(api.snapshot).toHaveBeenCalledTimes(1);
  await act(async () => oldRead(group));
  await waitFor(() => expect(api.snapshot).toHaveBeenCalledTimes(2));
  // A command starts a new read of its own, so the one still in flight is obsolete.
  fireEvent.click(screen.getByRole('button', { name: 'Stop group' }));
  await waitFor(() => expect(api.snapshot).toHaveBeenCalledTimes(3));
  await settle();
  openDetails();
  expect(fact('Work group', 'Identifier')).toHaveTextContent('group-new');
  await act(async () => nextRead({ ...group, revision: 99 }));
  expect(fact('Work group', 'Identifier')).toHaveTextContent('group-new');
  view.unmount();
});

test('runtime fields cannot be satisfied by success strings in conversation or assignment context', async () => {
  const spoof =
    'Session settled: yes · Input: accounted Queue clear acknowledged: yes · Abort acknowledged: yes exited stopped openai/gpt-6.1-sol · Reasoning: medium frozen-spoof baseline-spoof /spoof/feature /spoof/child';
  const message = JSON.stringify({
    role: 'assistant',
    content: [
      {
        type: 'text',
        text: JSON.stringify({
          schema_version: 1,
          group_id: 'group-1',
          assignment_id: 'agent-1',
          role: 'implementer',
          report: spoof,
        }),
      },
    ],
  });
  const snapshot = {
    ...group,
    assignment: {
      ...group.assignment!,
      profile: { ...group.assignment!.profile, configured: { ...group.assignment!.profile.configured, prompt: spoof } },
      root: 'owned',
      settled: false,
      input: 'accepted',
      clear_queue_acknowledged: false,
      abort_acknowledged: false,
      context: spoof,
      conversation: [conversationFixture('message-4', 'assistant', message)],
    },
  } as GroupSnapshot;
  const api = {
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    snapshot: vi.fn().mockResolvedValue(snapshot),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  render(<Workbench api={api} />);
  await screen.findByRole('article', { name: 'Assistant message' });
  expect(within(screen.getByRole('region', { name: 'Conversation' })).getByRole('article')).toHaveTextContent(spoof);
  expect(await statusChip('Running')).toBeVisible();
  openDetails();
  expect(fact('implementer', 'Session')).toHaveTextContent(/^Open, working$/);
  expect(fact('implementer', 'Model and reasoning')).toHaveTextContent(/^native\/frozen-model · medium$/);
  expect(fact('implementer', 'Worktree')).toHaveTextContent(/^\/retained\/child$/);
  expect(fact('implementer', 'Identifier')).toHaveTextContent(/^agent-1$/);
  expect(fact('Work group', 'Settings revision')).toHaveTextContent(/^frozen-1$/);
  expect(fact('Work group', 'Starting commit')).toHaveTextContent(/^abc$/);
  expect(fact('Work group', 'Worktree')).toHaveTextContent(/^\/retained\/feature$/);
  expect(fact('Work group', 'Identifier')).toHaveTextContent(/^group-1$/);
  expect(screen.getByRole('article', { name: 'Assistant message' })).toHaveTextContent(spoof);
});

test.each(['TDD implementation', 'conflict reconciliation', 'stopping'])(
  'shows %s without ticket review or repair budgets and preserves interrupted-work attention',
  async (activity) => {
    const prior = { ...group.assignment!, input_open: false };
    const attempt = {
      ...group.assignment!,
      id: 'attempt',
      input_open: false,
      activity,
      attention: activity === 'stopping' ? ['Interrupted; work preserved.'] : [],
    };
    const summary = (a: typeof attempt) => ({
      id: a.id,
      ticket_ref: a.ticket_ref,
      label: a.profile.label,
      root: a.root,
      activity: a.activity,
      attention: a.attention,
    });
    const snapshot = { ...group, assignment: prior, assignments: [summary(prior), summary(attempt)] };
    const api = {
      ...inspection(snapshot),
      snapshot: vi.fn().mockResolvedValue(snapshot),
      onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
      stopGroup: vi.fn(),
      pauseAssignment: vi.fn(),
    };
    api.inspectAssignment.mockImplementation(async (request) => ({
      group_id: snapshot.id,
      revision: snapshot.revision,
      offset: 0,
      total: 0,
      assignment: request.target.assignment_id === attempt.id ? attempt : prior,
    }));
    render(<RuntimeWorkbench api={api} />);
    await screen.findByRole('region', { name: 'Conversation' });
    expect(screen.queryByRole('group', { name: 'FG-2 repair allowance' })).not.toBeInTheDocument();
    chooseRun(/^implementer, run 2/);
    await settle();
    openDetails();
    expect(fact('implementer, run 2', 'Identifier')).toHaveTextContent('attempt');
    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' });
    expect(screen.queryByRole('group', { name: 'Repair allowance' })).not.toBeInTheDocument();
    expect(screen.queryByText(/Quick Spec review/)).not.toBeInTheDocument();
    if (activity !== 'stopping') expect(screen.getByRole('textbox', { name: 'Message' })).toBeDisabled();
    else {
      // Its session takes no message and a run without outcomes has no use for a note.
      expect(screen.queryByRole('textbox', { name: 'Message' })).not.toBeInTheDocument();
      expect(runs().getByRole('button', { name: /^Needs attention Child/ })).toBeVisible();
      expect(screen.getByRole('region', { name: 'Needs attention' })).toHaveTextContent('Interrupted; work preserved.');
    }
    expect(api.sendMessage).not.toHaveBeenCalled();
  },
);

test('a received report claims no acceptance', async () => {
  const receipt = {
    tool_call_id: 'native-report-1',
    assignment_id: 'agent-1',
    input_revision: 0,
    work_generation: 1,
    received_valid: true,
    invalidated: null,
    report: { outcome: 'done', summary: 'Implemented the requirement' },
  };
  renderRun({ report_history: [receipt], conversation: [reportFixture(receipt)] });
  const report = await screen.findByRole('region', { name: 'Report' });
  expect(report.textContent).toBe('DoneImplemented the requirement');
});

test('assignment inspection updates one readable safe Markdown message in place without a new logical entry', async () => {
  const entry = (text: string, completed: boolean) => ({
    id: 'assistant-stable',
    kind: 'assistant',
    origin: null,
    text,
    blocks: [{ type: 'text' as const, text }],
    completed,
    outcome: null,
  });
  const snapshot = {
    ...group,
    assignment: {
      ...group.assignment!,
      conversation: [
        {
          id: 'user-stable',
          kind: 'submitted_input',
          origin: 'operator' as const,
          text: 'Please explain 猫',
          blocks: [{ type: 'text' as const, text: 'Please explain 猫' }],
          completed: true,
          outcome: null,
        },
        entry('Developing 猫', false),
      ],
    },
  };
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn().mockResolvedValue(snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  const markdownApi = { openExternalUrl: vi.fn().mockResolvedValue(undefined) };
  render(<RuntimeWorkbench api={api} markdownApi={markdownApi} />);
  expect(await screen.findByRole('article', { name: 'Your message' })).toHaveTextContent('Please explain 猫');
  const assistant = screen.getByRole('article', { name: 'Assistant message' });
  expect(assistant).toHaveTextContent('Developing 猫');
  const panel = screen.getByRole('region', { name: 'Conversation' });
  panel.focus();
  const final =
    '# Corrected answer\n\n- first\n- second 猫\n\n```ts\nconst cat = "猫";\n  keepIndent();\n```\n\n[docs](https://example.com/reference)\n\n[unsafe](javascript:alert(1))\n\n<img src=x onerror=alert(1)>\n<script>alert(1)</script>';
  const updated = {
    ...snapshot,
    revision: 4,
    assignment: { ...snapshot.assignment!, conversation: [snapshot.assignment!.conversation[0], entry(final, true)] },
  };
  api.snapshot.mockResolvedValue(updated);
  api.inspectAssignment.mockResolvedValue({
    group_id: group.id,
    revision: 4,
    offset: 0,
    total: 2,
    assignment: updated.assignment,
  });
  fireEvent.focus(window);
  expect(await screen.findByRole('heading', { name: 'Corrected answer' })).toBeVisible();
  expect(screen.getByRole('article', { name: 'Assistant message' })).toBe(assistant);
  expect(screen.getAllByRole('article')).toHaveLength(2);
  expect(within(assistant).getAllByRole('listitem')).toHaveLength(2);
  expect(assistant.querySelector('pre code')!.textContent).toBe('const cat = "猫";\n  keepIndent();\n');
  expect(assistant.querySelector('script, img, a[href^="javascript:"]')).toBeNull();
  expect(panel).toHaveFocus();
  await userEvent.click(within(assistant).getByRole('link', { name: 'docs' }));
  expect(markdownApi.openExternalUrl).toHaveBeenCalledWith('https://example.com/reference');
  expect(screen.queryByText('Developing 猫')).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Next entries' })).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Stop group' })).toBeEnabled();
});

test('the conversation tells the operator’s messages from the ones Forge sent', async () => {
  const snapshot = {
    ...group,
    assignment: {
      ...group.assignment!,
      conversation: [
        conversationFixture('instructions', 'submitted_input', 'Step: Implement', true, 'forge'),
        conversationFixture('answer', 'assistant', 'On it.'),
        conversationFixture('sent', 'submitted_input', 'Use the new helper.'),
        conversationFixture('echoed', 'user', 'Continue the interrupted work.', true, 'forge'),
      ],
    },
  };
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn().mockResolvedValue(snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  render(<RuntimeWorkbench api={api} />);
  await screen.findByText('Use the new helper.');
  expect(
    screen
      .getAllByRole('article')
      .map((message) => [
        message.getAttribute('aria-label'),
        within(message).getByRole('heading', { level: 4 }).textContent,
      ]),
  ).toEqual([
    ['Instructions', 'Instructions'],
    ['Assistant message', 'Assistant'],
    ['Your message', 'You'],
    ['Forge message', 'Forge'],
  ]);
});

/** The base group with its run's fields replaced, served by a fake API. */
function renderRun(fields: Partial<NonNullable<GroupSnapshot['assignment']>>, page: Partial<AssignmentPage> = {}) {
  const snapshot = { ...group, assignment: { ...group.assignment!, ...fields } };
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn().mockResolvedValue(snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  api.inspectAssignment.mockResolvedValue({
    group_id: snapshot.id,
    revision: snapshot.revision,
    offset: 0,
    total: snapshot.assignment.conversation.length,
    assignment: snapshot.assignment,
    ...page,
  });
  return render(<RuntimeWorkbench api={api} />);
}

const toolCall = (id: string, name: string, args: object, status: ToolStatus = 'success') => ({
  type: 'toolCall' as const,
  id,
  name,
  arguments: JSON.stringify(args),
  status,
  output: '',
  error: null,
});

test('messages are plain text; only the agent’s prose is Markdown', async () => {
  renderRun({
    conversation: [
      conversationFixture('sent', 'submitted_input', 'Keep **this**\nas typed'),
      conversationFixture('answer', 'assistant', 'Now **bold**'),
      conversationFixture('forge', 'submitted_input', 'Report *again*', true, 'forge'),
    ],
  });
  expect(await screen.findByText('bold', { selector: 'strong' })).toBeVisible();
  expect(screen.getByRole('article', { name: 'Your message' })).toHaveTextContent('Keep **this** as typed');
  expect(screen.getByRole('article', { name: 'Forge message' })).toHaveTextContent('Report *again*');
});

test('Forge’s first message is Instructions only at the start of the conversation', async () => {
  renderRun(
    { conversation: [conversationFixture('later', 'submitted_input', 'Continue the step', true, 'forge')] },
    { offset: 4, total: 5 },
  );
  expect(await screen.findByRole('article', { name: 'Forge message' })).toHaveTextContent('Continue the step');
  expect(screen.queryByRole('article', { name: 'Instructions' })).not.toBeInTheDocument();
});

test('a report call Forge did not accept stays a tool call', async () => {
  const entry = conversationFixture('refused', 'assistant', '');
  entry.blocks = [toolCall('refused-call', 'forge_report_result', { outcome: 'maybe' }, 'error')];
  renderRun({ conversation: [entry] });
  expect(await screen.findByRole('button', { name: 'Used forge_report_result · 1 failed' })).toBeVisible();
  expect(screen.queryByRole('region', { name: 'Report' })).not.toBeInTheDocument();
});

test('a choice without a note shows no note', async () => {
  const report = { outcome: 'changes_required', summary: 'The operator chose “changes_required”.' };
  renderRun({ operator_choice: { input_revision: 0, report } });
  expect((await screen.findByRole('article', { name: 'Your choice' })).textContent).toBe('You chose Changes required');
});

test('a choice stays where it was made when later work goes to the same session', async () => {
  const sent = (id: string, revision: number) => ({
    id,
    revision,
    text: id,
    state: 'accepted' as const,
    consumed: true,
  });
  const conversation = [
    conversationFixture('before', 'submitted_input', 'before'),
    conversationFixture('question', 'assistant', 'Which one?'),
    conversationFixture('sent back', 'submitted_input', 'sent back', true, 'forge'),
    conversationFixture('later', 'assistant', 'Fixing it'),
    conversationFixture('again', 'submitted_input', 'again', true, 'forge'),
  ];
  const run = {
    input_revision: 3,
    operator_choice: { input_revision: 1, report: { outcome: 'done', summary: 'Take the first.' } },
    steering_messages: [sent('before', 1), sent('sent back', 2), sent('again', 3)],
    conversation,
  };
  const view = renderRun(run);
  const choice = await screen.findByRole('article', { name: 'Your choice' });
  expect(choice).toHaveTextContent('You chose DoneTake the first.');
  expect(choice.previousElementSibling).toHaveTextContent('Which one?');
  expect(choice.nextElementSibling).toHaveTextContent('sent back');
  view.unmount();
  // Made before the oldest loaded message, it waits for the older ones.
  const loaded = { ...group.assignment!, ...run, conversation: conversation.slice(3) };
  renderRun(run, { offset: 3, total: 5, assignment: loaded });
  expect(await screen.findByText('Fixing it')).toBeVisible();
  expect(screen.queryByRole('article', { name: 'Your choice' })).not.toBeInTheDocument();
});

test.each([
  ['a running call', [toolCall('c', 'Edit', { file_path: 'src/a.ts' }, 'running')], 'Editing src/a.ts'],
  ['a call whose arguments still stream', [toolCall('c', 'bash', {}, 'running')], 'Running a command'],
  ['a skill', [toolCall('c', 'Skill', { skill: 'tdd' }, 'running')], 'Loading skill tdd'],
  ['a skill whose name still streams', [toolCall('c', 'Skill', {}, 'running')], 'Loading a skill'],
  ['an unknown tool', [toolCall('c', 'WebFetch', {}, 'running')], 'Using WebFetch'],
  ['thinking', [{ type: 'thinking' as const, thinking: 'Hm' }], 'Thinking'],
  ['nothing it can name', [toolCall('c', 'bash', { command: 'ls' })], 'Working'],
])('the current activity names %s, never a protocol label', async (_, blocks, expected) => {
  const entry = conversationFixture('now', 'assistant', '', false);
  entry.blocks = blocks;
  renderRun({ conversation: [entry], activity: 'tool_started' });
  expect((await screen.findByRole('group', { name: 'Current activity' })).textContent).toBe(expected);
});

test('a settled run waiting on Forge says what Forge waits for', async () => {
  renderRun({ settled: true, activity: 'target settled; waiting for the other targets' });
  expect(await screen.findByRole('group', { name: 'Current activity' })).toHaveTextContent(
    'Target settled; waiting for the other targets',
  );
});

test('until a run has been read its activity line shows what Forge says about it', async () => {
  const snapshot = {
    ...group,
    assignment: { ...group.assignment!, activity: 'Waiting for agent response', conversation: [] },
  };
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn().mockResolvedValue(snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  api.inspectAssignment.mockReturnValue(new Promise(() => {}));
  render(<RuntimeWorkbench api={api} />);
  expect(await screen.findByRole('group', { name: 'Current activity' })).toHaveTextContent(
    'Waiting for agent response',
  );
});

test('a message the agent runtime rejected says it was not delivered', async () => {
  renderRun({
    conversation: [conversationFixture('sent', 'submitted_input', 'Rejected guidance')],
    steering_messages: [{ id: 'sent', revision: 1, text: 'Rejected guidance', state: 'rejected', consumed: false }],
  });
  const message = await screen.findByRole('article', { name: 'Your message' });
  expect(within(message).getByRole('status')).toHaveTextContent('Not delivered');
});

test('steering cancelled by pause before the agent received it is shown as not delivered', async () => {
  const snapshot = {
    ...group,
    assignment: {
      ...group.assignment!,
      pause: 'paused' as const,
      conversation: [
        conversationFixture('received', 'submitted_input', 'Received guidance'),
        conversationFixture('cancelled', 'submitted_input', 'Cancelled guidance'),
      ],
      steering_messages: [
        { id: 'received', revision: 1, text: 'Received guidance', state: 'accepted' as const, consumed: true },
        { id: 'cancelled', revision: 2, text: 'Cancelled guidance', state: 'cleared' as const, consumed: false },
      ],
    },
  };
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn().mockResolvedValue(snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  render(<RuntimeWorkbench api={api} />);
  await screen.findByText('Cancelled guidance');
  const [received, cancelled] = screen.getAllByRole('article', { name: 'Your message' });
  expect(within(cancelled).getByRole('status')).toHaveTextContent('Not delivered');
  expect(within(received).queryByRole('status')).not.toBeInTheDocument();
});

test('a started assistant text block waits for content without a description placeholder', async () => {
  const entry = conversationFixture('starting-message', 'assistant', '', false);
  const snapshot = { ...group, assignment: { ...group.assignment!, conversation: [entry] } };
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn().mockResolvedValue(snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  render(<RuntimeWorkbench api={api} />);
  const message = await screen.findByRole('article', { name: 'Assistant message' });
  expect(message).not.toHaveTextContent('No description.');
  expect(screen.getByRole('button', { name: 'Stop group' })).toBeEnabled();
});

test.each(['stopped', 'interrupted'] as const)(
  'native %s content updates in place without claiming acceptance or root exit',
  async (outcome) => {
    const developing = conversationFixture('partial', 'assistant', 'Retained useful output 猫', false);
    const finished = conversationFixture('finished', 'assistant', 'Previously completed answer');
    const snapshot = { ...group, assignment: { ...group.assignment!, conversation: [finished, developing] } };
    const api = {
      ...inspection(snapshot),
      snapshot: vi.fn().mockResolvedValue(snapshot),
      onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
      stopGroup: vi.fn(),
      pauseAssignment: vi.fn(),
    };
    render(<RuntimeWorkbench api={api} />);
    await screen.findByText('Retained useful output 猫');
    const message = screen.getAllByRole('article', { name: 'Assistant message' })[1];
    expect(within(message).queryByRole('status')).not.toBeInTheDocument();
    const updated = {
      ...snapshot,
      revision: 4,
      assignment: { ...snapshot.assignment, conversation: [finished, { ...developing, outcome }] },
    };
    api.snapshot.mockResolvedValue(updated);
    api.inspectAssignment.mockResolvedValue({
      group_id: group.id,
      revision: 4,
      offset: 0,
      total: 2,
      assignment: updated.assignment,
    });
    fireEvent.focus(window);
    expect(await within(message).findByRole('status')).toHaveTextContent(
      outcome === 'stopped' ? 'Stopped' : 'Interrupted',
    );
    expect(screen.getAllByRole('article', { name: 'Assistant message' })[1]).toBe(message);
    expect(message).toHaveTextContent('Retained useful output 猫');
    expect(screen.getAllByRole('article', { name: 'Assistant message' })).toHaveLength(2);
    expect(
      within(screen.getAllByRole('article', { name: 'Assistant message' })[0]).queryByRole('status'),
    ).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Stop group' })).toBeEnabled();
    expect(screen.queryByText('Accepted assignment report')).not.toBeInTheDocument();
  },
);

/** A page whose run made these calls, and a way to serve the next state of the same run. */
function renderCalls(blocks: ConversationBlock[], fields: Partial<NonNullable<GroupSnapshot['assignment']>> = {}) {
  let snapshot = group as GroupSnapshot;
  const serve = (next: ConversationBlock[]) => {
    const entry = { ...conversationFixture('calls', 'assistant', ''), blocks: next };
    snapshot = {
      ...group,
      revision: snapshot.revision + 1,
      assignment: { ...group.assignment!, conversation: [entry], ...fields },
    };
  };
  serve(blocks);
  const api = {
    ...inspection(group),
    snapshot: vi.fn(async () => snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  api.inspectAssignment.mockImplementation(async () => ({
    group_id: snapshot.id,
    revision: snapshot.revision,
    offset: 0,
    total: snapshot.assignment!.conversation.length,
    assignment: snapshot.assignment!,
  }));
  const view = render(<RuntimeWorkbench api={api} />);
  return {
    ...view,
    update: (next: ConversationBlock[]) => {
      serve(next);
      fireEvent.focus(window);
    },
  };
}
const numbered = (count: number) => Array.from({ length: count }, (_, i) => `line ${i + 1}`).join('\n');
const shownDiff = (block: HTMLElement) =>
  [...within(block).getByRole('group', { name: 'Diff' }).children].map((line) => line.textContent);
const shownOutput = (block: HTMLElement) => within(block).getByRole('group', { name: 'Output' }).textContent;

test.each([
  ['bash', { command: 'npm test' }],
  ['Bash', { command: 'npm test', description: 'Run tests' }],
])('a %s command shows the end of its output and expands above it', async (name, args) => {
  renderCalls([{ ...toolCall('run', name, args), output: numbered(17) + '\n' }]);
  const block = await screen.findByRole('region', { name: 'Ran npm test' });
  expect(shownOutput(block)).toBe('line 12\nline 13\nline 14\nline 15\nline 16\nline 17');
  expect(within(block).queryByText('Failed')).not.toBeInTheDocument();
  const more = within(block).getByRole('button', { name: 'Show 11 earlier lines' });
  const output = within(block).getByRole('group', { name: 'Output' });
  expect(more.compareDocumentPosition(output)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
  await userEvent.click(more);
  expect(shownOutput(block)).toBe(numbered(17));
  await userEvent.click(within(block).getByRole('button', { name: 'Show less' }));
  expect(more).toHaveTextContent('Show 11 earlier lines');
});

test('JSON a command printed shows as printed; only a result Pi wrapped is unpacked', async () => {
  const content = [{ type: 'paragraph' }, { type: 'text', text: 'hi' }];
  const printed = JSON.stringify({ id: 7, title: 'Home', content });
  const wrapped = { content: [{ type: 'text', text: 'done' }], details: {}, usage: {}, isError: false };
  renderCalls([
    { ...toolCall('json', 'Bash', { command: 'cat page.json' }), output: printed },
    { type: 'text', text: 'Next' },
    { ...toolCall('pi', 'bash', { command: 'make' }), output: JSON.stringify(wrapped) },
  ]);
  expect(shownOutput(await screen.findByRole('region', { name: 'Ran cat page.json' }))).toBe(printed);
  expect(shownOutput(screen.getByRole('region', { name: 'Ran make' }))).toBe('done');
});

test('a failed command says so, shows more of its output and why it failed', async () => {
  renderCalls([
    { ...toolCall('run', 'Bash', { command: 'npm test' }, 'error'), output: numbered(21), error: 'Exit 1' },
  ]);
  const block = await screen.findByRole('region', { name: 'Ran npm test' });
  expect(within(block).getByText('Failed')).toBeVisible();
  expect(shownOutput(block)).toMatch(/^line 3\n[^]*line 21\nExit 1$/);
  expect(within(block).getByRole('button', { name: 'Show 2 earlier lines' })).toBeVisible();
});

test('a running command says that it runs, shows its output so far and stays expanded with focus until it ends', async () => {
  const running = { ...toolCall('run', 'bash', { command: 'npm test' }, 'running'), output: numbered(7) };
  const { update } = renderCalls([running]);
  const block = await screen.findByRole('region', { name: 'Ran npm test' });
  expect(within(block).getByText('Running')).toBeVisible();
  const more = within(block).getByRole('button', { name: 'Show 1 earlier line' });
  more.focus();
  await userEvent.keyboard('{Enter}');
  update([{ ...running, output: numbered(9), status: 'success' }]);
  await waitFor(() => expect(shownOutput(block)).toBe(numbered(9)));
  expect(within(block).queryByText('Running')).not.toBeInTheDocument();
  expect(more).toHaveFocus();
  expect(more).toHaveAttribute('aria-expanded', 'true');
  // A corrected result can leave nothing to expand; the focus stays in the block.
  update([{ ...running, output: 'Corrected', status: 'success' }]);
  await waitFor(() => expect(shownOutput(block)).toBe('Corrected'));
  expect(within(block).queryByRole('button')).not.toBeInTheDocument();
  expect(within(block).getByRole('group', { name: 'Output' })).toHaveFocus();
});

test('long output lines and command lines of several lines are cut until expanded', async () => {
  const command = 'cat <<END\nbody\nEND';
  renderCalls([{ ...toolCall('run', 'Bash', { command }), output: '<b>' + '長'.repeat(400) }]);
  const block = await screen.findByRole('region', { name: 'Ran cat <<END' });
  expect(shownOutput(block)).toBe('<b>' + '長'.repeat(297) + '…');
  expect(within(block).queryByText(/body/)).not.toBeInTheDocument();
  await userEvent.click(within(block).getByRole('button', { name: 'Show all' }));
  expect(shownOutput(block)).toBe('<b>' + '長'.repeat(400));
  expect(within(block).getByRole('heading')).toHaveTextContent('cat <<END body END');
  expect(block.querySelector('b')).toBeNull();
});

test('a long diff starts two lines above its first change and says below it how many lines are left', async () => {
  const before = numbered(50);
  const after = before.replace('line 20\n', 'line twenty\n');
  renderCalls([toolCall('edit', 'Edit', { file_path: 'src/a.ts', old_string: before, new_string: after })]);
  const block = await screen.findByRole('region', { name: 'Edited src/a.ts' });
  expect(block).toHaveTextContent('+1');
  expect(block).toHaveTextContent('−1');
  const lines = shownDiff(block);
  expect(lines).toHaveLength(14);
  expect(lines.slice(0, 5)).toEqual([' line 18', ' line 19', '-line 20', '+line twenty', ' line 21']);
  const more = within(block).getByRole('button', { name: 'Show 37 more lines' });
  const diff = within(block).getByRole('group', { name: 'Diff' });
  expect(more.compareDocumentPosition(diff)).toBe(Node.DOCUMENT_POSITION_PRECEDING);
  await userEvent.click(more);
  expect(shownDiff(block)).toHaveLength(51);
  expect(more).toHaveTextContent('Show less');
});

const pair = { oldText: 'one', newText: 'two' };
test.each<[string, object, string, string, string[]]>([
  ['write', { path: 'a.md', content: 'a\nb\n' }, '', 'Wrote a.md', ['+a', '+b']],
  ['Write', { file_path: 'a.md', content: 'a' }, 'File created', 'Wrote a.md', ['+a']],
  ['edit', { path: 'a.md', ...pair }, '', 'Edited a.md', ['-one', '+two']],
  ['edit', { path: 'a.md', edits: [pair, pair] }, '', 'Edited a.md', ['-one', '+two', ' ...', '-one', '+two']],
  ['edit', { path: 'a.md', edits: JSON.stringify([pair]) }, '', 'Edited a.md', ['-one', '+two']],
  [
    'edit',
    { path: 'a.md', edits: [pair] },
    JSON.stringify({ content: [], details: { diff: '-1 old\n+1 new' } }),
    'Edited a.md',
    ['-1 old', '+1 new'],
  ],
  [
    'MultiEdit',
    { file_path: 'a.md', edits: [{ old_string: 'one', new_string: 'two' }, null] },
    '',
    'Edited a.md',
    ['-one', '+two'],
  ],
  ['Edit', { file_path: 'a.md', old_string: 'gone\n', new_string: '' }, 'Updated', 'Edited a.md', ['-gone']],
])('%s shows its file and diff straight away (%j)', async (name, args, output, title, diff) => {
  renderCalls([{ ...toolCall('change', name, args), output }]);
  const block = await screen.findByRole('region', { name: title });
  expect(shownDiff(block)).toEqual(diff);
  expect(within(block).queryByRole('button')).not.toBeInTheDocument();
});

test('a failed edit is marked and shows the error', async () => {
  const args = { file_path: 'a.md', old_string: 'one', new_string: 'two' };
  renderCalls([{ ...toolCall('edit', 'Edit', args, 'error'), output: 'String not found', error: 'String not found' }]);
  const block = await screen.findByRole('region', { name: 'Edited a.md' });
  expect(within(block).getByText('Failed')).toBeVisible();
  expect(shownOutput(block)).toBe('String not found');
});

test('calls whose arguments still stream show without breaking', async () => {
  renderCalls([
    { ...toolCall('one', 'Bash', {}, 'running'), arguments: '{"command": "touch touched.' },
    { ...toolCall('two', 'Edit', {}, 'running'), arguments: '{"file_path":"a.md","edits":{"old_string":7}}' },
    { ...toolCall('three', 'Read', {}, 'running'), arguments: '{"file_' },
  ]);
  expect(await screen.findByRole('region', { name: 'Ran a command' })).toHaveTextContent('Running');
  expect(screen.getByRole('region', { name: 'Edited a.md' })).toHaveTextContent('Running');
  expect(screen.getByRole('button', { name: 'Read a file' })).toBeVisible();
});

test('a call left running by a run that ended does not claim to run', async () => {
  renderCalls([toolCall('run', 'Bash', { command: 'npm test' }, 'running')], { root: 'exited' });
  const block = await screen.findByRole('region', { name: 'Ran npm test' });
  expect(within(block).getByText('Stopped')).toBeVisible();
  expect(within(block).queryByText('Running')).not.toBeInTheDocument();
});

test('consecutive reads and searches fold into one line across messages, and a thought shows between lines', async () => {
  const message = (id: string, ...blocks: ConversationBlock[]) => ({
    ...conversationFixture(id, 'assistant', ''),
    blocks,
  });
  renderRun({
    conversation: [
      message('one', { type: 'thinking', thinking: 'Where is it?' }, toolCall('a', 'Read', { file_path: 'src/a.ts' })),
      message('two', toolCall('b', 'read', { path: 'src/b.ts' }), toolCall('again', 'read', { path: 'src/b.ts' })),
      message('three', toolCall('c', 'Grep', { pattern: 'TODO', path: 'src', glob: '*.ts' }), {
        type: 'text',
        text: 'Found it.',
      }),
      message('four', toolCall('d', 'Read', { file_path: 'src/c.ts' }, 'error')),
      message('five', toolCall('e', 'Bash', { command: 'ls' })),
      message('six', { type: 'thinking', thinking: 'Done' }),
    ],
  });
  await screen.findByText('Found it.');
  const conversation = screen.getByRole('region', { name: 'Conversation' });
  expect(
    within(conversation)
      .getAllByRole('button', { expanded: false })
      .map((line) => line.textContent),
  ).toEqual(['Read 2 files, searched the code', 'Read c.ts · 1 failed']);
  expect(within(conversation).getByText('Where is it?')).toBeVisible();
  expect(within(conversation).getByText('Done')).toBeVisible();
  const [first] = within(conversation).getAllByRole('button', { expanded: false });
  await userEvent.click(first);
  const calls = within(within(conversation).getByRole('list', { name: 'Read 2 files, searched the code' }));
  expect(calls.getAllByRole('button').map((call) => call.textContent)).toEqual([
    'Read src/a.ts',
    'Read src/b.ts',
    'Read src/b.ts',
    'Searched for TODO in src *.ts',
  ]);
});

const ran = (id: string, status?: 'success' | 'error' | 'running') => ({
  ...toolCall(id, 'Bash', { command: `step ${id}` }, status),
  output: numbered(9),
});
const linesAndBlocks = () =>
  [
    ...screen
      .getByRole('region', { name: 'Conversation' })
      .querySelectorAll('.tool-fold > .quiet-action, .tool-block, .chat-thought .markdown-preview'),
  ].map((shown) => shown.getAttribute('aria-label') ?? shown.textContent);

const thought = (thinking: string): ConversationBlock => ({ type: 'thinking', thinking });

test('successful commands in a row fold; a thought parts them, and one alone, failed or running stays', async () => {
  renderCalls([
    ran('a'),
    thought('Next'),
    ran('b'),
    thought(' '),
    ran('b2'),
    ran('c', 'error'),
    ran('d'),
    thought('Look'),
    toolCall('read', 'Read', { file_path: 'a.ts' }),
    ran('e'),
    ran('f'),
    ran('g', 'running'),
  ]);
  await screen.findByRole('button', { name: 'Read a.ts' });
  expect(linesAndBlocks()).toEqual([
    'Ran step a',
    'Next',
    'Ran 2 commands',
    'Ran step c',
    'Ran step d',
    'Look',
    'Read a.ts',
    'Ran 2 commands',
    'Ran step g',
  ]);
});

test('a thought grows as it streams and stays when calls follow it and succeed', async () => {
  const { update } = renderCalls([ran('a'), thought('Now')]);
  const shown = await screen.findByRole('group', { name: 'Thought' });
  update([ran('a'), thought('Now the tests'), ran('b', 'running')]);
  expect(await within(shown).findByText('Now the tests')).toBeVisible();
  update([ran('a'), thought('Now the tests'), ran('b')]);
  const command = screen.getByRole('region', { name: 'Ran step b' });
  await waitFor(() => expect(within(command).queryByText('Running')).not.toBeInTheDocument());
  expect(linesAndBlocks()).toEqual(['Ran step a', 'Now the tests', 'Ran step b']);
  expect(shown).toBeVisible();
});

test('only a thought with hidden text can be expanded, and it stays expanded while the agent works', async () => {
  // jsdom lays nothing out, so a long thought says it is taller than its box.
  const height = vi.spyOn(HTMLElement.prototype, 'scrollHeight', 'get').mockImplementation(function (
    this: HTMLElement,
  ) {
    return this.textContent.startsWith('Long') ? 300 : 0;
  });
  try {
    const { update } = renderCalls([thought('Short')]);
    const [shown] = await screen.findAllByRole('group', { name: 'Thought' });
    expect(within(shown).queryByRole('button')).not.toBeInTheDocument();
    update([thought('Long thought')]);
    const more = await within(shown).findByRole('button', { name: 'Show more' });
    expect(more).toHaveAttribute('aria-expanded', 'false');
    await userEvent.click(more);
    expect(more).toHaveTextContent('Show less');
    update([thought('Long thought, and more'), ran('a', 'running')]);
    await screen.findByRole('region', { name: 'Ran step a' });
    expect(within(shown).getByRole('button', { name: 'Show less' })).toHaveFocus();
    await userEvent.click(more);
    expect(more).toHaveTextContent('Show more');
  } finally {
    height.mockRestore();
  }
});

test('collapsing a long thought brings it back into view', async () => {
  const height = vi.spyOn(HTMLElement.prototype, 'scrollHeight', 'get').mockReturnValue(300);
  const scrolled = vi.fn();
  try {
    renderCalls([thought('Long thought')]);
    const more = await screen.findByRole('button', { name: 'Show more' });
    const text = screen.getByText('Long thought').closest<HTMLElement>('[data-cut]')!;
    // jsdom has no scrollIntoView. The thought must already be cut off when it scrolls.
    text.scrollIntoView = () => scrolled(text.dataset.cut);
    await userEvent.click(more);
    expect(scrolled).not.toHaveBeenCalled();
    await userEvent.click(more);
    expect(scrolled.mock.calls).toEqual([['true']]);
  } finally {
    height.mockRestore();
  }
});

test('an expanded thought keeps the focus on its button when collapsed after a look at the changes', async () => {
  const height = vi.spyOn(HTMLElement.prototype, 'scrollHeight', 'get').mockReturnValue(300);
  try {
    renderCalls([thought('Long thought')]);
    await userEvent.click(await screen.findByRole('button', { name: 'Show more' }));
    await userEvent.click(screen.getByRole('tab', { name: 'Changes' }));
    await userEvent.click(screen.getByRole('tab', { name: 'Conversation' }));
    screen.getByRole('button', { name: 'Show less' }).focus();
    await userEvent.keyboard('{Enter}');
    expect(screen.getByRole('button', { name: 'Show more' })).toHaveFocus();
  } finally {
    height.mockRestore();
  }
});

test('a cut off thought expands when the keyboard reaches a link in it', async () => {
  const height = vi.spyOn(HTMLElement.prototype, 'scrollHeight', 'get').mockReturnValue(300);
  try {
    renderCalls([thought('Long thought with a [link](https://example.com)')]);
    const more = await screen.findByRole('button', { name: 'Show more' });
    const link = screen.getByRole('link', { name: 'link' });
    act(() => link.focus());
    expect(more).toHaveTextContent('Show less');
    expect(link).toHaveFocus();
    await userEvent.click(more);
    expect(more).toHaveTextContent('Show more');
  } finally {
    height.mockRestore();
  }
});

test('a thought is Markdown as safe as the agent’s prose', async () => {
  renderCalls([thought('**Bold** <script>bad()</script> [bad](javascript:alert(1)) [good](https://example.com)')]);
  const shown = await screen.findByRole('group', { name: 'Thought' });
  expect(within(shown).getByText('Bold', { selector: 'strong' })).toBeVisible();
  expect(within(shown).getAllByRole('link')).toHaveLength(1);
  expect(shown.querySelector('script')).toBeNull();
});

test('a command the operator expanded stays expanded and focused when later ones fold with it', async () => {
  const { update } = renderCalls([ran('a'), ran('b', 'running')]);
  await userEvent.click(
    within(await screen.findByRole('region', { name: 'Ran step a' })).getByRole('button', {
      name: 'Show 3 earlier lines',
    }),
  );
  update([ran('a'), ran('b')]);
  const line = await screen.findByRole('button', { name: 'Ran 2 commands' });
  expect(line).toHaveAttribute('aria-expanded', 'true');
  const less = screen.getByRole('button', { name: 'Show less' });
  expect(less).toHaveFocus();
  await userEvent.click(line);
  expect(linesAndBlocks()).toEqual(['Ran 2 commands']);
});

test('a running command keeps the focus when it succeeds and folds with the one before it', async () => {
  const { update } = renderCalls([ran('a'), ran('b', 'running')]);
  const more = async (name: string) =>
    within(await screen.findByRole('region', { name })).getByRole('button', { name: 'Show 3 earlier lines' });
  await userEvent.click(await more('Ran step b'));
  update([ran('a'), ran('b')]);
  expect(await screen.findByRole('button', { name: 'Ran 2 commands' })).toHaveAttribute('aria-expanded', 'true');
  const less = within(screen.getByRole('region', { name: 'Ran step b' })).getByRole('button', { name: 'Show less' });
  expect(less).toHaveFocus();
});

test('a focused command nobody expanded leaves the focus on the line it folds into', async () => {
  const { update } = renderCalls([ran('a'), ran('b', 'running')]);
  const running = await screen.findByRole('region', { name: 'Ran step b' });
  within(running).getByRole('button', { name: 'Show 3 earlier lines' }).focus();
  update([ran('a'), ran('b')]);
  expect(await screen.findByRole('button', { name: 'Ran 2 commands' })).toHaveFocus();
});

test('a folded call opens to its full output, and an unknown tool to its arguments too', async () => {
  const args = '{\n  "query": "猫"\n}';
  const read = { ...toolCall('a', 'Read', { file_path: 'a.ts', offset: 8, limit: 20 }), output: numbered(40) };
  const lookup = { ...toolCall('b', 'mcp__docs__lookup', {}), arguments: args, output: '<script>bad()</script>' };
  const { update } = renderCalls([read, lookup]);
  const line = await screen.findByRole('button', { name: 'Read a.ts, used mcp__docs__lookup' });
  await userEvent.click(line);
  const call = screen.getByRole('button', { name: 'Read a.ts · offset 8 · limit 20' });
  await userEvent.click(call);
  expect(screen.getByRole('group', { name: 'Output' })).toHaveTextContent(/^line 1 .*line 40$/);
  // More calls join the line while it is open.
  update([read, lookup, toolCall('c', 'Read', { file_path: 'c.ts' }, 'error')]);
  expect(await screen.findByRole('button', { name: 'Read 2 files, used mcp__docs__lookup · 1 failed' })).toBe(line);
  expect(line).toHaveAttribute('aria-expanded', 'true');
  expect(call).toHaveFocus();
  expect(screen.getByRole('button', { name: 'Read c.ts Failed' })).toBeVisible();
  await userEvent.click(call);
  await userEvent.click(screen.getByRole('button', { name: 'Used mcp__docs__lookup' }));
  expect(screen.getByRole('group', { name: 'Arguments' }).textContent).toBe(args);
  expect(screen.getByRole('group', { name: 'Output' }).textContent).toBe('<script>bad()</script>');
  expect(document.querySelector('script')).toBeNull();
});

test.each([
  ['the Skill tool', [toolCall('s', 'Skill', { skill: 'tdd' })], 'Loaded skill tdd'],
  ['a read of its SKILL.md', [toolCall('s', 'read', { path: '/skills/tdd/SKILL.md' })], 'Loaded skill tdd'],
  ['a name that still streams', [{ ...toolCall('s', 'Skill', {}), arguments: '{"ski' }], 'Loaded a skill'],
  ['a failed load', [toolCall('s', 'Skill', { skill: 'tdd' }, 'error')], 'Loaded skill tdd · 1 failed'],
  [
    'several skills beside reads',
    [
      toolCall('a', 'Read', { file_path: 'a.ts' }),
      toolCall('s', 'Skill', { skill: 'tdd' }),
      toolCall('b', 'Read', { file_path: 'b.ts' }),
      toolCall('p', 'read', { path: 'skills/code-review/SKILL.md' }),
    ],
    'Read 2 files, loaded skills tdd, code-review',
  ],
])('a folded line names the skill loaded by %s', async (_, blocks, expected) => {
  renderCalls(blocks);
  expect(await screen.findByRole('button', { name: expected })).toBeVisible();
});

test.each<[string, string, object, string, string | null, string[]]>([
  [
    'read',
    'Read',
    { file_path: 'src/a.ts', offset: 8, limit: 20 },
    'Read a.ts',
    'Read src/a.ts · offset 8 · limit 20',
    [],
  ],
  ['search', 'Grep', { pattern: 'TODO', path: 'src' }, 'Searched the code', 'Searched for TODO in src', []],
  ['skill', 'Skill', { skill: 'tdd', args: 'x' }, 'Loaded skill tdd', null, ['{"skill":"tdd","args":"x"}']],
  ['unknown tool', 'WebFetch', { url: 'u' }, 'Used WebFetch', null, ['{"url":"u"}']],
])('a line with one %s opens straight to its details', async (_, name, args, line, title, recorded) => {
  renderCalls([{ ...toolCall('one', name, args), output: 'All of it' }]);
  const button = await screen.findByRole('button', { name: line });
  await userEvent.click(button);
  const list = within(screen.getByRole('list', { name: line }));
  expect(list.queryByRole('button')).not.toBeInTheDocument();
  expect(list.getByRole('group', { name: 'Output' })).toHaveTextContent('All of it');
  expect(list.queryAllByRole('group', { name: 'Arguments' }).map((shown) => shown.textContent)).toEqual(recorded);
  if (title) expect(list.getByText(title)).toBeVisible();
  await userEvent.click(button);
  expect(screen.queryByRole('group', { name: 'Output' })).not.toBeInTheDocument();
});

test('a line with one failed call opens straight to its error', async () => {
  renderCalls([{ ...toolCall('one', 'Skill', { skill: 'tdd' }, 'error'), error: 'Unknown skill' }]);
  await userEvent.click(await screen.findByRole('button', { name: 'Loaded skill tdd · 1 failed' }));
  expect(screen.getByRole('group', { name: 'Output' })).toHaveTextContent('Unknown skill');
});

test.each(['line', 'output'])('when a second call joins an open line its %s keeps the focus', async (where) => {
  const read = { ...toolCall('a', 'Read', { file_path: 'a.ts' }), output: 'All of a' };
  const { update } = renderCalls([read]);
  const line = await screen.findByRole('button', { name: 'Read a.ts' });
  await userEvent.click(line);
  const output = screen.getByRole('group', { name: 'Output' });
  const focused = where === 'line' ? line : output;
  focused.focus();
  update([read, toolCall('b', 'Read', { file_path: 'b.ts' })]);
  await screen.findByRole('button', { name: 'Read 2 files' });
  expect(focused).toHaveFocus();
  expect(output).toBeVisible();
  const first = screen.getByRole('button', { name: 'Read a.ts' });
  expect(first).toHaveAttribute('aria-expanded', 'true');
  await userEvent.click(first);
  expect(output).not.toBeInTheDocument();
  expect(line).toHaveAttribute('aria-expanded', 'true');
});

test('an open line stays open when older messages join it and when Changes was open in between', async () => {
  const entries = [...'abc'].map((name) => ({
    ...conversationFixture(name, 'assistant', ''),
    blocks: [toolCall(name, 'Read', { file_path: `${name}.ts` })],
  }));
  const snapshot = { ...group, assignment: { ...group.assignment!, conversation: entries } };
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn().mockResolvedValue(snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  api.inspectAssignment.mockImplementation(async (request) => ({
    group_id: snapshot.id,
    revision: snapshot.revision,
    offset: request.offset ?? 1,
    total: 3,
    assignment: { ...snapshot.assignment, conversation: entries.slice(request.offset ?? 1) },
  }));
  render(<RuntimeWorkbench api={api} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Read 2 files' }));
  const panel = screen.getByRole('region', { name: 'Conversation' });
  fireEvent.scroll(panel, { target: { scrollTop: 50 } });
  fireEvent.scroll(panel, { target: { scrollTop: 10 } });
  expect(await screen.findByRole('button', { name: 'Read 3 files' })).toHaveAttribute('aria-expanded', 'true');
  await userEvent.click(screen.getByRole('tab', { name: 'Changes' }));
  await userEvent.click(screen.getByRole('tab', { name: 'Conversation' }));
  expect(screen.getByRole('button', { name: 'Read 3 files' })).toHaveAttribute('aria-expanded', 'true');
});

test('earlier messages load without scrolling when the newest ones fold into one line', async () => {
  const entries = [
    conversationFixture('plan', 'assistant', 'The plan'),
    ...Array.from({ length: 60 }, (_, i) => ({
      ...conversationFixture(`command-${i}`, 'assistant', ''),
      blocks: [toolCall(`call-${i}`, 'Bash', { command: `step ${i}` })],
    })),
  ];
  const snapshot = { ...group, assignment: { ...group.assignment!, conversation: entries } };
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn().mockResolvedValue(snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  api.inspectAssignment.mockImplementation(async (request) => {
    const offset = request.offset ?? entries.length - request.limit;
    return {
      group_id: snapshot.id,
      revision: snapshot.revision,
      offset,
      total: entries.length,
      assignment: { ...snapshot.assignment, conversation: entries.slice(offset, offset + request.limit) },
    };
  });
  render(<RuntimeWorkbench api={api} />);
  await screen.findByRole('button', { name: 'Ran 50 commands' });
  const earlier = screen.getByRole('button', { name: 'Show earlier messages' });
  await userEvent.click(earlier);
  expect(await screen.findByText('The plan')).toBeVisible();
  expect(screen.getByRole('button', { name: 'Ran 60 commands' })).toBeVisible();
  expect(earlier).not.toBeInTheDocument();
  expect(screen.getByRole('region', { name: 'Conversation' })).toHaveFocus();
});

test('Changes shows each file as a diff, and says when nothing was committed', async () => {
  const patch = `diff --git a/src/a.ts b/src/a.ts
index 1..2 100644
--- a/src/a.ts
+++ b/src/a.ts
@@ -1,2 +1,2 @@
 same
-old
+new
diff --git a/logo.png b/logo.png
index 1..2 100644
Binary files a/logo.png and b/logo.png differ
`;
  const answer = (value: string) => ({
    ...inspection(group),
    snapshot: vi.fn().mockResolvedValue(group),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
    assignmentChanges: vi.fn().mockResolvedValue({
      group_id: 'group-1',
      assignment_id: 'agent-1',
      revision: 3,
      base: 'exact-base',
      head: 'exact-head',
      patch: value,
    }),
  });
  const view = render(<RuntimeWorkbench api={answer(patch)} />);
  await userEvent.click(await screen.findByRole('tab', { name: 'Changes' }));
  const file = await screen.findByRole('region', { name: 'Changed src/a.ts' });
  expect(shownDiff(file)).toEqual(['@@ -1,2 +1,2 @@', ' same', '-old', '+new']);
  expect(screen.getByRole('region', { name: 'Changed logo.png' })).toHaveTextContent('Binary file');
  view.unmount();
  render(<RuntimeWorkbench api={answer('')} />);
  await userEvent.click(await screen.findByRole('tab', { name: 'Changes' }));
  expect(await screen.findByText('No committed changes')).toBeVisible();
});

test('ordered calls stay in place between the agent’s words, and raw events stay in Details', async () => {
  const entry = {
    ...conversationFixture('mixed-message', 'assistant', ''),
    blocks: [
      { type: 'text' as const, text: 'Before' },
      toolCall('a', 'Bash', { command: 'ls' }),
      { type: 'text' as const, text: 'Between' },
      toolCall('b', 'Edit', { file_path: 'a.ts', old_string: 'one', new_string: 'two' }),
      toolCall('c', 'Read', { file_path: 'b.ts' }),
      { type: 'text' as const, text: 'After' },
    ],
  };
  renderRun({ conversation: [entry, conversationFixture('raw', 'tool_ended', 'raw lifecycle diagnostic')] });
  const message = await screen.findByRole('article', { name: 'Assistant message' });
  expect(message.textContent).toMatch(/Before.*ls.*Between.*a\.ts.*Read b\.ts.*After/s);
  expect(screen.queryByText('raw lifecycle diagnostic')).not.toBeInTheDocument();
  openDetails();
  expect(await screen.findByText('raw lifecycle diagnostic')).toBeVisible();
});

test('serializes older reads with live revisions and reconciles stable messages without duplicates', async () => {
  let snapshot = {
    ...group,
    assignment: {
      ...group.assignment!,
      conversation: Array.from({ length: 101 }, (_, i) => conversationFixture(`live-${i}`, 'assistant', `Before ${i}`)),
    },
  };
  let finishOlder!: (page: AssignmentPage) => void;
  let hold = true;
  const api = {
    ...inspection(group),
    snapshot: vi.fn(async () => snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  api.inspectAssignment.mockImplementation(async (request) => {
    const offset = request.offset ?? 51;
    const page = {
      group_id: group.id,
      revision: snapshot.revision,
      offset,
      total: 101,
      assignment: {
        ...snapshot.assignment,
        conversation: snapshot.assignment.conversation.slice(offset, offset + request.limit),
      },
    };
    if (offset === 1 && hold)
      return new Promise((resolve) => {
        finishOlder = resolve;
      });
    return page;
  });
  render(<RuntimeWorkbench api={api} />);
  await screen.findByText('Before 100');
  const stable = screen.getByText('Before 100').closest('article');
  const panel = screen.getByRole('region', { name: 'Conversation' });
  Object.defineProperties(panel, {
    scrollHeight: { configurable: true, value: 1000 },
    clientHeight: { configurable: true, value: 200 },
  });
  fireEvent.scroll(panel, { target: { scrollTop: 500 } });
  fireEvent.scroll(panel, { target: { scrollTop: 10 } });
  await waitFor(() => expect(finishOlder).toBeDefined());
  const requests = api.inspectAssignment.mock.calls.length;
  fireEvent.scroll(panel, { target: { scrollTop: 5 } });
  expect(api.inspectAssignment.mock.calls.length).toBe(requests);
  snapshot = {
    ...snapshot,
    revision: 4,
    assignment: {
      ...snapshot.assignment,
      conversation: snapshot.assignment.conversation.map((entry, i) =>
        i === 100 ? conversationFixture(entry.id, 'assistant', 'Authoritative revised tail') : entry,
      ),
    },
  };
  fireEvent.focus(window);
  await settle();
  hold = false;
  await act(async () =>
    finishOlder({
      group_id: group.id,
      revision: 3,
      offset: 1,
      total: 101,
      assignment: {
        ...snapshot.assignment,
        conversation: [conversationFixture('obsolete', 'assistant', 'Obsolete older response')],
      },
    }),
  );
  await screen.findByText('Before 1');
  expect(await screen.findByText('Authoritative revised tail')).toBeInTheDocument();
  expect(screen.queryByText('Obsolete older response')).not.toBeInTheDocument();
  expect(screen.getAllByRole('article', { name: 'Assistant message' })).toHaveLength(100);
  expect(screen.getByText('Authoritative revised tail').closest('article')).toBe(stable);
  expect(panel.scrollTop).toBe(5);
  expect(screen.getByRole('button', { name: 'Jump to latest' })).toBeVisible();
});

test('sustained revision churn still refreshes the loaded conversation and live tail', async () => {
  const messages = Array.from({ length: 110 }, (_, i) =>
    conversationFixture(`churn-${i}`, 'assistant', `Retained ${i}`),
  );
  let revision = 3;
  let streaming = false;
  const api = {
    ...inspection(group),
    snapshot: vi.fn(async () => ({ ...group, revision })),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  api.inspectAssignment.mockImplementation(async (request) => {
    if (streaming) revision++;
    const offset = request.offset ?? 60;
    const conversation = messages
      .slice(offset, offset + request.limit)
      .map((entry) =>
        streaming && entry.id === 'churn-109'
          ? conversationFixture(entry.id, 'assistant', `Streaming revision ${revision}`)
          : entry,
      );
    return {
      group_id: group.id,
      revision,
      offset,
      total: messages.length,
      assignment: { ...group.assignment!, conversation },
    };
  });
  render(<RuntimeWorkbench api={api} />);
  await screen.findByText('Retained 109');
  const panel = screen.getByRole('region', { name: 'Conversation' });
  Object.defineProperties(panel, {
    scrollHeight: { configurable: true, value: 1000 },
    clientHeight: { configurable: true, value: 200 },
  });
  fireEvent.scroll(panel, { target: { scrollTop: 500 } });
  fireEvent.scroll(panel, { target: { scrollTop: 10 } });
  await screen.findByText('Retained 10');
  streaming = true;
  for (let turn = 0; turn < 3; turn++) {
    const before = screen.queryByText(/Streaming revision/)?.textContent;
    revision++;
    fireEvent.focus(window);
    await waitFor(() => expect(screen.getByText(/Streaming revision/).textContent).not.toBe(before));
    await waitFor(() => expect(screen.queryByRole('status', { name: 'Loading conversation' })).not.toBeInTheDocument());
    expect(screen.queryByText(/Inspection is older/)).not.toBeInTheDocument();
  }
  expect(screen.getByText('Retained 10')).toBeInTheDocument();
  expect(screen.getAllByRole('article', { name: 'Assistant message' })).toHaveLength(100);
});

test('Jump supersedes residual scrolling until fresh scroll intent', async () => {
  const api = {
    ...inspection(group),
    snapshot: vi.fn().mockResolvedValue(group),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  render(<RuntimeWorkbench api={api} />);
  await screen.findByText('Initial conversation');
  const panel = screen.getByRole('region', { name: 'Conversation' });
  Object.defineProperties(panel, {
    scrollHeight: { configurable: true, value: 1000 },
    clientHeight: { configurable: true, value: 200 },
  });
  fireEvent.keyDown(panel, { key: 'Home' });
  fireEvent.scroll(panel, { target: { scrollTop: 500 } });
  fireEvent.click(screen.getByRole('button', { name: 'Jump to latest' }));
  fireEvent.scroll(panel, { target: { scrollTop: 300 } });
  expect(screen.queryByRole('button', { name: 'Jump to latest' })).not.toBeInTheDocument();
  expect(panel.scrollTop).toBe(1000);
  fireEvent.keyDown(panel, { key: 'PageUp' });
  fireEvent.scroll(panel, { target: { scrollTop: 400 } });
  expect(screen.getByRole('button', { name: 'Jump to latest' })).toBeVisible();
  expect(panel.scrollTop).toBe(400);
});

test('the conversation keeps following when what it shows grows after it scrolled to the end', async () => {
  renderCalls([thought('Long thought')]);
  await screen.findByRole('group', { name: 'Thought' });
  const panel = screen.getByRole('region', { name: 'Conversation' });
  Object.defineProperties(panel, {
    scrollHeight: { configurable: true, value: 1000 },
    clientHeight: { configurable: true, value: 200 },
  });
  fireEvent.scroll(panel, { target: { scrollTop: 800 } });
  // A thought's "Show more" button joins before the browser reports Forge's own scroll.
  Object.defineProperty(panel, 'scrollHeight', { configurable: true, value: 1027 });
  fireEvent.scroll(panel);
  expect(screen.queryByRole('button', { name: 'Jump to latest' })).not.toBeInTheDocument();
});

test('the conversation follows again when it gets shorter and leaves the operator at its end', async () => {
  renderCalls([thought('Long thought')]);
  await screen.findByRole('group', { name: 'Thought' });
  const panel = screen.getByRole('region', { name: 'Conversation' });
  Object.defineProperties(panel, {
    scrollHeight: { configurable: true, value: 1000 },
    clientHeight: { configurable: true, value: 200 },
  });
  fireEvent.scroll(panel, { target: { scrollTop: 740 } });
  expect(screen.getByRole('button', { name: 'Jump to latest' })).toBeVisible();
  // A command that succeeded folds away, so the end comes to the operator.
  Object.defineProperty(panel, 'scrollHeight', { configurable: true, value: 940 });
  fireEvent.scroll(panel);
  expect(screen.queryByRole('button', { name: 'Jump to latest' })).not.toBeInTheDocument();
});

test('an operator who scrolled up keeps their place when content above grows before a late scroll event', async () => {
  const resized: (() => void)[] = [];
  vi.stubGlobal(
    'ResizeObserver',
    class {
      constructor(callback: () => void) {
        resized.push(callback);
      }
      observe() {}
      disconnect() {}
    },
  );
  let above = 300;
  const rect = vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    const panel = this.closest('.inspector-content');
    const top = !panel || panel === this ? 0 : above - panel.scrollTop;
    return { top, bottom: top + 400 } as DOMRect;
  });
  try {
    renderCalls([thought('Long thought')]);
    await screen.findByRole('group', { name: 'Thought' });
    const panel = screen.getByRole('region', { name: 'Conversation' });
    Object.defineProperties(panel, {
      scrollHeight: { configurable: true, value: 1000 },
      clientHeight: { configurable: true, value: 200 },
    });
    fireEvent.scroll(panel, { target: { scrollTop: 400 } });
    // Thoughts above get their "Show more" buttons before the browser reports Forge's own scroll.
    above += 27;
    fireEvent.scroll(panel);
    act(() => resized.forEach((callback) => callback()));
    expect(panel.scrollTop).toBe(427);
  } finally {
    rect.mockRestore();
    vi.unstubAllGlobals();
  }
});

test('a failed refresh across a multi-batch append preserves positions for retry', async () => {
  let messages = Array.from({ length: 60 }, (_, i) => conversationFixture(`burst-${i}`, 'assistant', `Burst ${i}`));
  let revision = 3;
  let fail = false;
  const api = {
    ...inspection(group),
    snapshot: vi.fn(async () => ({ ...group, revision })),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  api.inspectAssignment.mockImplementation(async (request) => {
    if (fail && request.offset !== null) throw new Error('Older burst temporarily unavailable');
    const offset = request.offset ?? messages.length - 50;
    return {
      group_id: group.id,
      revision,
      offset,
      total: messages.length,
      assignment: { ...group.assignment!, conversation: messages.slice(offset, offset + request.limit) },
    };
  });
  render(<RuntimeWorkbench api={api} />);
  await screen.findByText('Burst 59');
  messages = Array.from({ length: 180 }, (_, i) => conversationFixture(`burst-${i}`, 'assistant', `Burst ${i}`));
  revision++;
  fail = true;
  fireEvent.focus(window);
  await screen.findByText('Older burst temporarily unavailable');
  expect(screen.getByText('Burst 179')).toBeInTheDocument();
  expect(screen.getByText('Burst 10')).toBeInTheDocument();
  fail = false;
  fireEvent.click(screen.getByRole('button', { name: 'Retry history' }));
  await screen.findByText('Burst 80');
  await waitFor(() => expect(screen.getAllByRole('article', { name: 'Assistant message' })).toHaveLength(170));
  expect(
    new Set(screen.getAllByRole('article', { name: 'Assistant message' }).map((node) => node.dataset.messageId)).size,
  ).toBe(170);
  expect(screen.getByText('Burst 179')).toBeInTheDocument();
});

test.each([false, true])(
  'focus navigation after Jump releases residual-scroll protection (reverse=%s)',
  async (reverse) => {
    const message = conversationFixture('focus-navigation', 'assistant', 'Retained response');
    message.blocks.push(toolCall('earlier', 'Read', { file_path: 'a.ts' }));
    const snapshot = { ...group, assignment: { ...group.assignment!, conversation: [message], input_revision: 1 } };
    const api = {
      ...inspection(snapshot),
      snapshot: vi.fn().mockResolvedValue(snapshot),
      onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
      stopGroup: vi.fn(),
      pauseAssignment: vi.fn(),
    };
    render(<RuntimeWorkbench api={api} />);
    const earlier = await screen.findByRole('button', { name: 'Read a.ts' });
    const panel = screen.getByRole('region', { name: 'Conversation' });
    Object.defineProperties(panel, {
      scrollHeight: { configurable: true, value: 1000 },
      clientHeight: { configurable: true, value: 200 },
    });
    fireEvent.scroll(panel, { target: { scrollTop: 500 } });
    fireEvent.scroll(panel, { target: { scrollTop: 400 } });
    screen.getByRole('button', { name: 'Jump to latest' }).focus();
    await userEvent.keyboard('{Enter}');
    if (reverse) {
      screen.getByRole('textbox', { name: 'Message' }).focus();
      await userEvent.tab({ shift: true });
    } else {
      expect(panel).toHaveFocus();
      await userEvent.tab();
    }
    expect(earlier).toHaveFocus();
    // jsdom has no focus-driven scrolling; the browser regression checks actual focused-control geometry.
    fireEvent.scroll(panel, { target: { scrollTop: 300 } });
    expect(panel.scrollTop).toBe(300);
    expect(screen.getByRole('button', { name: 'Jump to latest' })).toBeVisible();
  },
);

test('attention belongs to the current work row and routes to the affected merger, not an older pass', async () => {
  const prior = {
    ...group.assignment!,
    id: 'old-merger',
    profile: { ...group.assignment!.profile, label: 'Merger' },
    root: 'exited' as const,
    attention: ['Historical merger problem'],
  };
  const merger = {
    ...prior,
    id: 'new-merger',
    root: 'exited' as const,
    attention: ['Current merger needs exact-head evidence'],
  };
  const summary = (a: NonNullable<GroupSnapshot['assignment']>) => ({
    id: a.id,
    ticket_ref: a.ticket_ref,
    label: a.profile.label,
    root: a.root,
    activity: a.activity,
    attention: a.attention,
  });
  const snapshot = {
    ...group,
    assignments: [group.assignments[0], summary(prior), summary(merger)],
    attention: [...prior.attention, ...merger.attention, 'Feature branch moved outside Forge'],
  };
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn().mockResolvedValue(snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  api.inspectAssignment.mockImplementation(async (request) => ({
    group_id: snapshot.id,
    revision: snapshot.revision,
    offset: 0,
    total: 0,
    assignment: request.target.assignment_id === merger.id ? merger : group.assignment!,
  }));
  render(<RuntimeWorkbench api={api} />);
  const row = await screen.findByRole('button', { name: /^Needs attention Child/ });
  expect(runs().queryByText('Current merger needs exact-head evidence')).not.toBeInTheDocument();
  chooseRun(/^implementer/);
  await userEvent.click(row);
  expect(openRun()).toHaveAccessibleName('Merger, run 2 Needs attention');
  expect(runs().getByRole('button', { name: 'Merger' })).toBeVisible();
  expect(await screen.findByText('Current merger needs exact-head evidence')).toBeVisible();
  expect(row).toHaveAttribute('aria-expanded', 'true');
  expect(screen.getByRole('button', { name: 'Run again' })).toBeEnabled();
  // The group's own notice, then the run's reason on its answer box.
  expect(screen.getAllByRole('region', { name: 'Needs attention' }).map((region) => region.textContent)).toEqual([
    'Needs attentionFeature branch moved outside Forge',
    'Needs attentionCurrent merger needs exact-head evidence',
  ]);
  expect(screen.queryByText('Historical merger problem')).not.toBeInTheDocument();
  api.snapshot.mockResolvedValue({
    ...snapshot,
    revision: 4,
    assignments: [group.assignments[0], summary(prior), { ...summary(merger), attention: [] }],
    attention: [],
  });
  fireEvent.focus(window);
  await waitFor(() => expect(row).toHaveAccessibleName(/^Working Child/));
  expect(screen.queryByText('Feature branch moved outside Forge')).not.toBeInTheDocument();
  expect(openRun()).toHaveAccessibleName('Merger, run 2');
});

test('authoritative attention updates keep the active inspector, conversation and draft', async () => {
  const api = {
    ...inspection(group),
    snapshot: vi.fn().mockResolvedValue(group),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  render(<RuntimeWorkbench api={api} />);
  const draft = await screen.findByRole('textbox', { name: 'Message' });
  fireEvent.change(draft, { target: { value: 'Keep my guidance' } });
  await userEvent.click(screen.getByRole('tab', { name: 'Changes' }));
  for (const attention of [['Need current evidence'], []]) {
    api.snapshot.mockResolvedValue({
      ...group,
      revision: attention.length ? 4 : 5,
      assignments: [{ ...group.assignments[0], attention }],
      assignment: { ...group.assignment!, attention },
    });
    fireEvent.focus(window);
    await waitFor(() =>
      expect(runs().getByRole('button', { name: /Child/ })).toHaveAccessibleName(
        attention.length > 0 ? /^Needs attention/ : /^Working/,
      ),
    );
    expect(screen.getByRole('tab', { name: 'Changes' })).toHaveAttribute('aria-selected', 'true');
    expect(draft).toHaveValue('Keep my guidance');
    expect(openRun()).toHaveAccessibleName(/^implementer/);
  }
  await userEvent.click(screen.getByRole('tab', { name: 'Conversation' }));
  expect(await screen.findByText('Initial conversation')).toBeVisible();
  expect(api.sendMessage).not.toHaveBeenCalled();
});

test('paused conversation offers optional Resume without losing newer typing or repeating a turn', async () => {
  const snapshot: GroupSnapshot = {
    ...group,
    assignment: { ...group.assignment!, pause: 'paused', activity: 'paused', input_open: false, input_revision: 4 },
  };
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn().mockResolvedValue(snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
    resumeAssignment: vi.fn(),
  };
  let admit!: () => void;
  api.resumeAssignment.mockImplementation(
    () =>
      new Promise((resolve) => {
        admit = () => resolve(snapshot);
      }),
  );
  render(<RuntimeWorkbench api={api} />);
  const field = await screen.findByRole('textbox', { name: 'Message' });
  expect(field).toBeEnabled();
  expect(screen.getByRole('button', { name: 'Resume' })).toBeEnabled();
  fireEvent.change(field, { target: { value: 'C' } });
  fireEvent.click(screen.getByRole('button', { name: 'Resume' }));
  expect(api.resumeAssignment).toHaveBeenCalledWith({
    target: { group_id: 'group-1', assignment_id: 'agent-1' },
    expected_input_revision: 4,
    message: 'C',
  });
  fireEvent.change(field, { target: { value: 'newer draft' } });
  fireEvent.submit(screen.getByRole('form', { name: 'Answer box' }));
  expect(api.resumeAssignment).toHaveBeenCalledTimes(1);
  await act(async () => admit());
  expect(field).toHaveValue('newer draft');
  expect(api.sendMessage).not.toHaveBeenCalled();
});

test.each([
  ['pausing', 'Pausing'],
  ['resuming', 'Resuming'],
  ['uncertain', 'Forge cannot confirm the pause'],
] as const)('authoritative %s blocks continuation and shows one short status', async (pause, status) => {
  const snapshot: GroupSnapshot = { ...group, assignment: { ...group.assignment!, pause, input_open: false } };
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn().mockResolvedValue(snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  render(<RuntimeWorkbench api={api} />);
  const box = await screen.findByRole('form', { name: 'Answer box' });
  expect(within(box).getByRole('status')).toHaveTextContent(status);
  expect(within(box).queryByRole('button')).not.toBeInTheDocument();
  expect(within(box).getByRole('textbox', { name: 'Message' })).toBeDisabled();
  expect(screen.getByRole('button', { name: 'Stop group' })).toBeEnabled();
  fireEvent.submit(box);
  expect(api.resumeAssignment).not.toHaveBeenCalled();
});

test('empty keyboard Resume admits one action and lost receipt survives refresh without replay', async () => {
  const snapshot: GroupSnapshot = {
    ...group,
    assignment: { ...group.assignment!, pause: 'paused', input_open: false, input_revision: 4 },
  };
  const api = {
    ...inspection(snapshot),
    snapshot: vi.fn().mockResolvedValue(snapshot),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  api.resumeAssignment.mockRejectedValue(new Error('lost receipt'));
  const user = userEvent.setup();
  const view = render(<RuntimeWorkbench api={api} />);
  const button = await screen.findByRole('button', { name: 'Resume' });
  button.focus();
  await user.keyboard('{Enter}');
  expect(api.resumeAssignment).toHaveBeenCalledWith({
    target: { group_id: 'group-1', assignment_id: 'agent-1' },
    expected_input_revision: 4,
    message: '',
  });
  expect(await screen.findByText(/Delivery uncertain/)).toBeVisible();
  fireEvent.focus(window);
  fireEvent.submit(screen.getByRole('form', { name: 'Answer box' }));
  expect(api.resumeAssignment).toHaveBeenCalledTimes(1);
  view.unmount();
  render(<RuntimeWorkbench api={api} />);
  await screen.findByRole('button', { name: 'Resume' });
  expect(api.resumeAssignment).toHaveBeenCalledTimes(1);
});

test('a lost Stop response says so until the group is seen stopping, and is never sent twice', async () => {
  const api = {
    ...inspection(group),
    snapshot: vi.fn().mockResolvedValue(group),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn().mockRejectedValue(new Error('response lost')),
    pauseAssignment: vi.fn(),
  };
  render(<RuntimeWorkbench api={api} />);
  await screen.findByText('Initial conversation');
  fireEvent.click(screen.getByRole('button', { name: 'Stop group' }));
  expect(await screen.findByRole('alert')).toHaveTextContent('Stop not confirmedresponse lost');
  api.snapshot.mockResolvedValue({ ...group, revision: 4, status: 'stopping' });
  fireEvent.focus(window);
  await waitFor(() => expect(screen.queryByRole('alert')).not.toBeInTheDocument());
  expect(api.stopGroup).toHaveBeenCalledTimes(1);
});

test('Details keeps the shown logs when a read fails, and Try again reads them', async () => {
  const log = { ...conversationFixture('log-1', 'assistant', ''), kind: 'lifecycle', text: 'Session opened' };
  const api = {
    ...inspection(group),
    snapshot: vi.fn().mockResolvedValue(group),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  const page = { group_id: group.id, revision: 3, offset: 0, total: 1 };
  let fail = true;
  api.inspectAssignment.mockImplementation(async (request) => {
    if (request.conversation_only) return { ...page, assignment: group.assignment! };
    if (fail) throw new Error('logs unavailable');
    return { ...page, assignment: { ...group.assignment!, conversation: [log] } };
  });
  render(<RuntimeWorkbench api={api} />);
  await screen.findByText('Initial conversation');
  const details = within(openDetails());
  expect(await details.findByRole('alert')).toHaveTextContent('logs unavailable');
  fail = false;
  fireEvent.click(details.getByRole('button', { name: 'Try again' }));
  expect(await details.findByText('Session opened')).toBeVisible();
  expect(details.queryByRole('alert')).not.toBeInTheDocument();
  fail = true;
  api.snapshot.mockResolvedValue({ ...group, revision: 4 });
  fireEvent.focus(window);
  expect(await details.findByRole('alert')).toBeVisible();
  expect(details.getByText('Session opened')).toBeVisible();
});

/** A run whose conversation the test changes; `update` tells the Workbench, as the runtime does. */
function longConversation(length: number) {
  const messages = Array.from({ length }, (_, i) => conversationFixture(`long-${i}`, 'assistant', `Message ${i}`));
  let revision = 3;
  const { inspectAssignment, ...commands } = inspection(group);
  inspectAssignment.mockImplementation(async (request) => {
    const { group_id } = request.target;
    // The other group has a conversation of its own.
    if (group_id !== group.id) return { group_id, revision, offset: 0, total: 1, assignment: group.assignment! };
    const offset = request.offset ?? Math.max(0, messages.length - request.limit);
    return {
      group_id,
      revision,
      offset,
      total: messages.length,
      assignment: { ...group.assignment!, conversation: messages.slice(offset, offset + request.limit) },
    };
  });
  const other = { ...group, id: 'group-2', scope: { ...group.scope, parent: { ref: 'FG-9', title: 'Other' } } };
  const api = {
    ...commands,
    inspectAssignment,
    currentGroups: vi.fn(async () => [{ ...group, revision }, other] as GroupSnapshot[]),
    onInvalidated: vi.fn().mockResolvedValue(vi.fn()),
    stopGroup: vi.fn(),
    pauseGroup: vi.fn(),
    resumeGroup: vi.fn(),
    pauseAssignment: vi.fn(),
  };
  return {
    api,
    messages,
    /** The offsets read of the long conversation; `null` is its newest page. */
    reads: () =>
      inspectAssignment.mock.calls
        .filter(([{ target }]) => target.group_id === group.id)
        .map(([{ offset }]) => offset ?? null),
    async update() {
      revision++;
      const seen = api.currentGroups.mock.calls.length;
      fireEvent.focus(window);
      await waitFor(() => expect(api.currentGroups.mock.calls.length).toBeGreaterThan(seen));
      await settle();
    },
  };
}
const shownMessages = () => screen.getAllByText(/^Message \d+$/).map((node) => node.textContent);
const messagesUpTo = (length: number) => Array.from({ length }, (_, i) => `Message ${i}`);
async function loadEverything() {
  for (let earlier; (earlier = screen.queryByRole('button', { name: 'Show earlier messages' }));) {
    fireEvent.click(earlier);
    await settle();
  }
}

test('a new message in a long, finished conversation reads only its newest page', async () => {
  const { api, messages, reads, update } = longConversation(500);
  render(<LiveWorkbench api={api} groupId={group.id} />);
  await screen.findByText('Message 499');
  await loadEverything();
  expect(shownMessages()).toEqual(messagesUpTo(500));
  const before = reads().length;
  messages.push(conversationFixture('long-500', 'assistant', 'Message 500'));
  await update();
  expect(shownMessages()).toEqual(messagesUpTo(501));
  expect(reads().slice(before)).toEqual([null]);
});

test('messages and tools that finish above the newest page end in their final state, and only their pages are read', async () => {
  const { api, messages, reads, update } = longConversation(300);
  const command = (status: ToolStatus, output: string) => ({
    ...conversationFixture('long-120', 'assistant', ''),
    blocks: [{ ...toolCall('slow', 'Bash', { command: 'npm test' }), status, output }],
  });
  messages[20] = conversationFixture('long-20', 'assistant', 'Half a sent', false);
  messages[120] = command('running', '');
  render(<LiveWorkbench api={api} groupId={group.id} />);
  await screen.findByText('Message 299');
  await loadEverything();
  expect(screen.getByText('Half a sent')).toBeInTheDocument();
  let before = reads().length;
  messages[20] = conversationFixture('long-20', 'assistant', 'Half a sentence, finished');
  messages[120] = command('error', 'Two tests failed');
  await update();
  expect(screen.getByText('Half a sentence, finished')).toBeInTheDocument();
  expect(screen.getByText('Two tests failed')).toBeInTheDocument();
  expect(screen.queryByText('Half a sent')).not.toBeInTheDocument();
  expect(reads().slice(before)).toEqual([null, 20, 120]);
  before = reads().length;
  await update();
  expect(reads().slice(before)).toEqual([null]);
});

test.each(['group', 'module'])(
  'a conversation hidden behind another %s reads nothing and is complete when shown again',
  async (cover) => {
    const { api, messages, reads, update } = longConversation(60);
    messages[59] = conversationFixture('long-59', 'assistant', 'Half a sent', false);
    const shown = <LiveWorkbench api={api} groupId={group.id} />;
    const view = render(shown);
    await screen.findByText('Half a sent');
    view.rerender(
      cover === 'group' ? (
        <LiveWorkbench api={api} groupId="group-2" />
      ) : (
        <LiveWorkbench api={api} groupId={group.id} visible={false} />
      ),
    );
    await settle();
    const before = reads().length;
    messages[59] = conversationFixture('long-59', 'assistant', 'Message 59');
    for (let i = 60; i < 240; i++) {
      messages.push(conversationFixture(`long-${i}`, 'assistant', `Message ${i}`));
      if (i % 60 === 0) await update();
    }
    expect(reads()).toHaveLength(before);
    view.rerender(shown);
    await screen.findByText('Message 239');
    await waitFor(() => expect(shownMessages()).toEqual(messagesUpTo(240).slice(10)));
    expect(screen.queryByText('Half a sent')).not.toBeInTheDocument();
  },
);
