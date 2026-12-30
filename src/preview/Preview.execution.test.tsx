import { ticketsCrumb } from '../test/appFixtures';
import { StrictMode } from 'react';
import { render, screen, fireEvent, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { Preview } from './Preview';
import { App } from '../App';
import { DraftGuardProvider } from '../DraftGuard';
import { createPreviewScenario } from './scenarios';
import { unsharedControls } from '../test/sharedControls';
import { openWorkGroup } from '../test/openWorkGroup';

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
});

async function openTicketResult() {
  await userEvent.click(await screen.findByRole('button', { name: /PV-1 Map the terrain/ }));
  await userEvent.click(await screen.findByRole('button', { name: 'View work group result' }));
}

const runs = () => within(screen.getByRole('navigation', { name: 'Runs' }));
const chooseRun = async (name: RegExp | string) => userEvent.click(runs().getByRole('button', { name }));
const bar = () => screen.getByRole('navigation', { name: 'Breadcrumb' });

async function open(scenario = 'work-group-active') {
  render(
    <StrictMode>
      <Preview scenario={scenario} />
    </StrictMode>,
  );
  await openWorkGroup();
  await screen.findByRole('region', { name: 'Live Workbench' });
}

test('the Workbench follows the Quiet style guide: status chip, Quiet conversation, tabs and one primary action', async () => {
  await open();
  const workbench = screen.getByRole('region', { name: 'Live Workbench' });
  expect(workbench.querySelector('.chip')).toBeNull();
  expect(within(bar()).getByText('Running')).toHaveClass('chip');
  const run = screen.getByRole('region', { name: 'Selected run' });
  expect(run).not.toHaveClass('dense');
  expect(within(run).getByRole('heading', { level: 2, name: 'Implement' })).toBeVisible();
  expect(within(run).getByText('PV-1 · Map the terrain')).toBeVisible();
  expect(screen.getByRole('tab', { name: 'Conversation' })).toHaveAttribute('aria-selected', 'true');
  expect(screen.getByRole('button', { name: 'Send' })).toHaveClass('primary-button');
  expect(screen.getByRole('button', { name: 'Stop group' })).toHaveClass('secondary-button');
  for (const row of runs().getAllByRole('button')) expect(row).toHaveClass('list-row');
  expect(workbench.querySelector('.text-button')).toBeNull();
});

test('an open work group starts with the shared breadcrumb bar', async () => {
  await open();
  const [palette] = screen.getAllByRole('button', { name: 'Open command palette' });
  expect(screen.getAllByRole('button', { name: 'Open command palette' })).toHaveLength(1);
  expect(palette.querySelector('kbd')).toHaveTextContent('⌘ K');
  const bar = palette.parentElement!;
  expect(bar).toHaveClass('workspace-topbar');
  expect(within(bar).getByRole('button', { name: 'Switch project' })).toHaveTextContent('Preview Atlas');
  expect(within(bar).getByRole('button', { name: 'Work groups' })).toBeVisible();
  expect(bar.querySelector('[aria-current="page"]')).toHaveTextContent('PV-1 · Map the terrain');
  expect(
    within(screen.getByRole('region', { name: 'Live Workbench' })).queryByRole('heading', { level: 1 }),
  ).toBeNull();
  expect(screen.queryByRole('button', { name: /^Back/ })).toBeNull();
});

test('a group in its combined workflow shows the parent lane at the current step', async () => {
  await open('work-group-review');
  expect(runs().getByRole('button', { name: 'Working Combined workflow' })).toHaveAttribute('aria-expanded', 'true');
  expect(screen.getByRole('heading', { level: 2, name: 'Ponytail' })).toBeVisible();
  expect(screen.getByRole('group', { name: 'Integrated progress' })).toHaveTextContent('1 of 1 integrated');
});

test('starting fixture shows progress without an agent and Stop clears it without native effects', async () => {
  await open('work-group-starting');
  expect(screen.getByRole('status', { name: 'Startup progress' })).toHaveTextContent(
    'Checking agent runtime installation',
  );
  expect(screen.queryByRole('textbox', { name: 'Message' })).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Stop group' }));
  expect(await screen.findByRole('button', { name: 'Dismiss' })).toBeEnabled();
  expect(screen.queryByRole('status', { name: 'Startup progress' })).not.toBeInTheDocument();
});

test('active fixture opens production inspector, retains tab and unsent draft through Tickets/settings, sends once and resets', async () => {
  await open();
  expect(bar().querySelector('[aria-current="page"]')).toHaveTextContent('PV-1 · Map the terrain');
  const message = screen.getByRole('textbox', { name: 'Message' });
  fireEvent.change(message, { target: { value: 'Retained guidance' } });
  await userEvent.click(screen.getByRole('tab', { name: 'Changes' }));
  await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
  await userEvent.click(screen.getByRole('button', { name: /^Work groups/ }));
  await userEvent.click(screen.getByRole('button', { name: 'Agent runtimes' }));
  await screen.findByRole('heading', { name: 'Native runtime' });
  await openWorkGroup();
  expect(screen.getByRole('tab', { name: 'Changes' })).toHaveAttribute('aria-selected', 'true');
  expect(message).toHaveValue('Retained guidance');
  await userEvent.click(screen.getByRole('button', { name: 'Send' }));
  await waitFor(() => expect(message).toHaveValue(''));
  await userEvent.click(screen.getByRole('tab', { name: 'Conversation' }));
  expect(await screen.findByText('Retained guidance')).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: /^Details/ }));
  expect(await screen.findByText(/Fixture log: inspected/)).toBeVisible();
  await userEvent.keyboard('{Escape}');
  await userEvent.click(screen.getByRole('tab', { name: 'Changes' }));
  expect(await screen.findByText(/\+Mapped the preview terrain/)).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: 'Reset preview' }));
  await openWorkGroup();
  expect(screen.queryByText('Retained guidance')).not.toBeInTheDocument();
  expect(screen.getByRole('textbox', { name: 'Message' })).toHaveValue('');
});

test('Stop is a disposable presentation, result remains readable from its ticket, dismissal and reset', async () => {
  await open();
  await userEvent.click(screen.getByRole('button', { name: 'Stop group' }));
  expect(await screen.findByRole('button', { name: 'Dismiss' })).toBeEnabled();
  expect(screen.queryByRole('button', { name: 'Stop group' })).not.toBeInTheDocument();
  expect(screen.queryByRole('textbox', { name: 'Message' })).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Details · 1 warning' }));
  expect(screen.getByText(/SIMULATION ONLY/)).toBeVisible();
  await userEvent.keyboard('{Escape}');
  await userEvent.click(within(bar()).getByRole('button', { name: 'Work groups' }));
  expect(await screen.findByText(/No work group is running\./)).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
  await openTicketResult();
  expect(screen.getByRole('region', { name: 'Live Workbench' })).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: 'Dismiss' }));
  await waitFor(() => expect(screen.queryByRole('region', { name: 'Live Workbench' })).not.toBeInTheDocument());
  await userEvent.click(screen.getByRole('button', { name: 'Reset preview' }));
  expect(await screen.findByRole('button', { name: /^Work groups/ })).toBeVisible();
});

test.each([
  ['work-group-attention', 'The turn ended without a valid forge_report_result report'],
  ['work-group-stopping', 'Forge cannot confirm that an agent has exited.'],
  ['work-group-review', 'Combined'],
])('%s is explicit and repeatable', async (scenario, text) => {
  await open(scenario);
  expect(screen.getAllByText(new RegExp(text)).length).toBeGreaterThan(0);
  if (scenario === 'work-group-stopping') {
    expect(screen.getByRole('button', { name: 'Stop group' })).toBeDisabled();
    expect(screen.getByRole('textbox', { name: 'Message' })).toBeDisabled();
  }
  if (scenario === 'work-group-review') {
    await chooseRun(/Map the terrain/);
    expect(await screen.findByRole('region', { name: 'Report' })).toHaveTextContent('Done');
    await chooseRun(/Combined workflow/);
    await chooseRun('Review · Standards');
    expect(await screen.findByText(/Review · Standards fixture conversation/)).toBeVisible();
    expect(screen.queryByRole('textbox', { name: 'Message' })).not.toBeInTheDocument();
  }
  await userEvent.click(screen.getByRole('button', { name: 'Reset preview' }));
  await openWorkGroup();
  expect(screen.getAllByText(new RegExp(text)).length).toBeGreaterThan(0);
});

test.each(['work-group-stopped', 'work-group-completed', 'work-group-retained'])(
  '%s exposes a read-only dismissible result',
  async (scenario) => {
    render(
      <StrictMode>
        <Preview scenario={scenario} />
      </StrictMode>,
    );
    await openTicketResult();
    expect(screen.getByRole('button', { name: 'Dismiss' })).toBeEnabled();
    expect(screen.queryByRole('textbox', { name: 'Message' })).not.toBeInTheDocument();
    if (scenario !== 'work-group-stopped') {
      expect(within(bar()).getByText('Completed')).toBeVisible();
      await userEvent.click(screen.getByRole('button', { name: /^Details · / }));
      expect(screen.getByRole('region', { name: 'Warnings' })).toHaveTextContent('stage synchronization failed');
      await userEvent.keyboard('{Escape}');
      expect(screen.getByRole('group', { name: 'Integrated progress' })).toHaveTextContent('1 of 1 integrated');
    }
    await userEvent.click(screen.getByRole('button', { name: 'Dismiss' }));
    await waitFor(() => expect(screen.queryByRole('region', { name: 'Live Workbench' })).not.toBeInTheDocument());
  },
);

test('message error preserves draft, does not replay on navigation/refresh, and reset restores baseline', async () => {
  await open('work-group-message-error');
  fireEvent.change(screen.getByRole('textbox', { name: 'Message' }), { target: { value: 'Uncertain guidance' } });
  await userEvent.click(screen.getByRole('button', { name: 'Send' }));
  expect(await screen.findByText(/Fixture message unavailable/)).toBeVisible();
  expect(screen.getByRole('textbox', { name: 'Message' })).toHaveValue('Uncertain guidance');
  fireEvent.focus(window);
  await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
  await openWorkGroup();
  expect(screen.getByRole('textbox', { name: 'Message' })).toHaveValue('Uncertain guidance');
  expect(screen.getByRole('button', { name: 'Send' })).toBeDisabled();
  expect(
    within(screen.getByRole('region', { name: 'Conversation' })).queryByText('Uncertain guidance'),
  ).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Reset preview' }));
  await openWorkGroup();
  expect(screen.getByRole('textbox', { name: 'Message' })).toHaveValue('');
});

test('a work group needing attention shows the glossary term in its status chip', async () => {
  await open('work-group-attention');
  expect(within(bar()).getByText('Needs attention', { selector: '.chip' })).toHaveClass('warning');
});

test('pending review keeps released combined steps readable beside the running Ponytail', async () => {
  await open('work-group-review');
  await chooseRun('Review · Spec');
  const reports = await screen.findByRole('region', { name: 'Report' });
  expect(within(reports).getByText('Approved')).toBeVisible();
  await chooseRun(/Combined workflow/);
  expect(await screen.findByText(/Ponytail fixture conversation/)).toBeVisible();
  expect(
    within(screen.getByRole('region', { name: 'Live Workbench' })).getByText('Reviewing the combined result'),
  ).toBeVisible();
  expect(screen.queryByRole('region', { name: 'Report' })).not.toBeInTheDocument();
  expect(screen.getByRole('textbox', { name: 'Message' })).toBeEnabled();
  await userEvent.click(screen.getByRole('button', { name: /^Details/ }));
  expect(screen.getByText('Session', { selector: 'dt' }).nextElementSibling).toHaveTextContent(/^Open/);
  await userEvent.keyboard('{Escape}');
  expect(screen.queryByRole('region', { name: 'Needs attention' })).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Stop group' }));
  await waitFor(() => expect(screen.queryByRole('textbox', { name: 'Message' })).not.toBeInTheDocument());
});

test('streaming fixture revises the same production message and reconciles authoritative final Markdown', async () => {
  await open('work-group-streaming');
  const message = await screen.findByRole('article', { name: 'Assistant message' });
  expect(message).toHaveTextContent('Developing 猫');
  expect(screen.getByRole('article', { name: 'Instructions' })).toHaveTextContent('Explain the safe route');
  await userEvent.click(screen.getByRole('button', { name: 'Advance fixture stream' }));
  expect(await screen.findByRole('heading', { name: 'Draft route' })).toBeVisible();
  expect(screen.getByRole('article', { name: 'Assistant message' })).toBe(message);
  await userEvent.click(screen.getByRole('button', { name: 'Advance fixture stream' }));
  expect(await screen.findByRole('heading', { name: 'Corrected route' })).toBeVisible();
  expect(screen.getByRole('article', { name: 'Assistant message' })).toBe(message);
  expect(screen.getAllByRole('article')).toHaveLength(2);
  expect(screen.queryByRole('heading', { name: 'Draft route' })).not.toBeInTheDocument();
  expect(message.querySelector('pre code')).toHaveTextContent('const route = "猫";');
  expect(screen.getByRole('button', { name: 'Stop group' })).toBeEnabled();
});

test.each([
  ['work-group-stopped', 'Stopped'],
  ['work-group-interrupted', 'Interrupted'],
])('%s retains partial output beside an unlabelled completed response', async (scenario, label) => {
  render(
    <StrictMode>
      <Preview scenario={scenario} />
    </StrictMode>,
  );
  if (scenario === 'work-group-stopped') await openTicketResult();
  else await openWorkGroup();
  const partial = await screen.findByText('Partial route: preserve the valley notes 猫');
  expect(partial.closest('article')).toHaveTextContent(`${label} · Incomplete response`);
  expect(screen.getByText('Completed route summary.').closest('article')).not.toHaveTextContent('Incomplete response');
  expect(screen.queryByRole('textbox', { name: 'Message' })).not.toBeInTheDocument();
  if (scenario === 'work-group-interrupted') expect(screen.getByRole('button', { name: 'Stop group' })).toBeEnabled();
});

test('streaming fixture shows thinking above one line of reads, whose opened calls follow their progress', async () => {
  await open('work-group-streaming');
  const message = await screen.findByRole('article', { name: 'Assistant message' });
  await userEvent.click(within(message).getByRole('button', { name: 'Read 2 files' }));
  const calls = within(within(message).getByRole('list', { name: 'Read 2 files' }));
  const thought = within(message).getByRole('group', { name: 'Thought' });
  expect(within(thought).getByText('Fixture supplied thinking: compare both paths 猫.')).toBeVisible();
  const ridge = calls.getByRole('button', { name: 'Read ridge.md Running' });
  await userEvent.click(ridge);
  expect(calls.getByRole('group', { name: 'Output' })).toHaveTextContent('No output yet');
  await userEvent.click(screen.getByRole('button', { name: 'Advance fixture stream' }));
  expect(await calls.findByText('Reading ridge 猫…')).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: 'Advance fixture stream' }));
  expect(await calls.findByText('Ridge inspected; fixture only.')).toBeVisible();
  expect(ridge).toHaveAccessibleName('Read ridge.md');
  expect(within(message).getByRole('button', { name: 'Read 2 files · 1 failed' })).toBeVisible();
  await userEvent.click(calls.getByRole('button', { name: 'Read valley.md Failed' }));
  expect(calls.getAllByRole('group', { name: 'Output' })[1]).toHaveTextContent(
    /untrusted content.*Final retained line/,
  );
  expect(message.querySelector('script')).toBeNull();
  expect(within(thought).getByText('Fixture supplied thinking: compare both paths 猫.')).toBeVisible();
});

test('history fixture opens the newest bounded batch and updates the same message before appending', async () => {
  await open('work-group-history');
  await screen.findByText(/History message 134/);
  expect(screen.queryByText(/History message 84\b/)).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Next entries' })).not.toBeInTheDocument();
  const last = screen.getByText(/History message 134/).closest('article');
  await userEvent.click(screen.getByRole('button', { name: 'Advance fixture stream' }));
  await screen.findByText(/Live height update 1/);
  expect(screen.getByText(/History message 134/).closest('article')).toBe(last);
  await userEvent.click(screen.getByRole('button', { name: 'Advance fixture stream' }));
  expect(await screen.findByText('Live appended message 2')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Pause' })).toBeEnabled();
});

test('attention layout fixture routes the current step needing attention, with the group’s own problem above it', async () => {
  await open('work-group-attention-layout');
  await chooseRun(/Map the terrain/);
  await chooseRun('Needs attention Combined workflow');
  expect(
    await within(screen.getByRole('region', { name: 'Live Workbench' })).findByText(
      /Ponytail needs attention: Should the legacy route stay supported\?/,
    ),
  ).toBeVisible();
  expect(runs().getByRole('button', { current: true })).toHaveAccessibleName('Ponytail Needs attention');
  // The group's own notice, then the run's reason on its answer box.
  expect(screen.getAllByRole('region', { name: 'Needs attention' }).map((region) => region.textContent)).toEqual([
    'Needs attentionFixture feature branch changed outside Forge.',
    'Needs attentionPV-1 · Ponytail needs attention: Should the legacy route stay supported?',
  ]);
});

test('production preview pauses held A/B and resumes with optional C in the same conversation', async () => {
  await open('work-group-active');
  const user = userEvent.setup();
  const field = await screen.findByRole('textbox', { name: 'Message' });
  for (const text of ['A', 'B']) {
    await user.type(field, text);
    await user.click(screen.getByRole('button', { name: 'Send' }));
    await waitFor(() => expect(field).toHaveValue(''));
  }
  const identity = async () => {
    await user.click(screen.getByRole('button', { name: /^Details/ }));
    const run = within(screen.getByRole('region', { name: 'Implement' }));
    const { textContent } = run.getByText('Identifier', { selector: 'dt' }).nextElementSibling!;
    await user.keyboard('{Escape}');
    return textContent;
  };
  const assignment = await identity();
  await user.click(screen.getByRole('button', { name: 'Pause' }));
  await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
  await openWorkGroup();
  expect(await screen.findByRole('button', { name: 'Resume' })).toBeEnabled();
  const conversation = within(screen.getByRole('region', { name: 'Conversation' }));
  expect(conversation.getByText('B')).toBeVisible();
  await user.type(field, 'C');
  await user.click(screen.getByRole('button', { name: 'Resume' }));
  await screen.findByRole('button', { name: 'Send' });
  expect(field).toBeEnabled();
  expect(await identity()).toBe(assignment);
  await conversation.findByText('C');
  expect(conversation.getAllByText(/^[ABC]$/).map((node) => node.textContent)).toEqual(['A', 'B', 'C']);
  expect(screen.queryByText('Needs attention', { ignore: '.chip' })).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Pause' })).toBeEnabled();
});

test('reparented ticket reopens its stopped workbench and loses the action after dismissal', async () => {
  localStorage.clear();
  const { api, groupsApi } = createPreviewScenario('work-group-active');
  render(<App api={api} groupsApi={groupsApi} />);
  await openWorkGroup();
  const root = await api.getTicket('PV-1');
  vi.spyOn(api, 'getTicket').mockResolvedValue({ ...root, parent_ref: 'PV-2' });
  await userEvent.click(screen.getByRole('button', { name: 'Stop group' }));
  await screen.findByRole('button', { name: 'Dismiss' });
  await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
  await userEvent.click(await screen.findByRole('button', { name: /PV-1 Map the terrain/ }));
  await userEvent.click(await screen.findByRole('button', { name: 'View work group result' }));
  await userEvent.click(screen.getByRole('button', { name: 'Dismiss' }));
  await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
  await waitFor(() => expect(screen.queryByRole('button', { name: 'View work group result' })).not.toBeInTheDocument());
});

test('a delayed dismissal leaves the newly selected retained result open', async () => {
  localStorage.clear();
  const { api, groupsApi } = createPreviewScenario('work-group-multiple-results');
  const dismiss = groupsApi.dismissResult;
  let release!: () => void;
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  vi.spyOn(groupsApi, 'dismissResult').mockImplementation(async (target) => {
    await gate;
    return dismiss(target);
  });
  render(<App api={api} groupsApi={groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /PV-1 Map the terrain/ }));
  await userEvent.click(await screen.findByRole('button', { name: 'View work group result' }));
  const chooser = screen.getByRole('combobox', { name: 'Work group result' });
  await userEvent.click(screen.getByRole('button', { name: 'Dismiss' }));
  await userEvent.selectOptions(chooser, within(chooser).getAllByRole('option')[1]);
  release();
  await waitFor(() => expect(screen.queryByRole('combobox', { name: 'Work group result' })).not.toBeInTheDocument());
  expect(screen.getByRole('button', { name: 'Dismiss' })).toBeEnabled();
});

test('ticket opens newest result, offers dated outcomes, and retains older runs after dismissal', async () => {
  render(<Preview scenario="work-group-multiple-results" />);
  await userEvent.click(await screen.findByRole('button', { name: /PV-10 Prepare the expedition/ }));
  expect(await screen.findByRole('textbox', { name: 'Title' })).toBeVisible();
  expect(screen.queryByRole('button', { name: 'View work group result' })).not.toBeInTheDocument();
  await userEvent.click(ticketsCrumb());
  await userEvent.click(screen.getByRole('button', { name: /PV-1 Map the terrain/ }));
  await userEvent.click(await screen.findByRole('button', { name: 'View work group result' }));
  expect(within(bar()).getByText('Completed')).toBeVisible();
  expect(unsharedControls(document.querySelector('.workbench-host:not([hidden])')!)).toEqual([]);
  const chooser = within(bar()).getByRole('combobox', { name: 'Work group result' });
  const options = within(chooser).getAllByRole('option');
  expect(options.map((option) => option.textContent)).toEqual([
    expect.stringMatching(/2026.*completed/),
    expect.stringMatching(/2026.*stopped/),
  ]);
  await userEvent.selectOptions(chooser, options[1]);
  expect(within(bar()).getByText('Stopped')).toBeVisible();
  await userEvent.selectOptions(chooser, options[0]);
  await userEvent.click(screen.getByRole('button', { name: 'Dismiss' }));
  await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
  await userEvent.click(await screen.findByRole('button', { name: 'View work group result' }));
  expect(screen.queryByRole('combobox', { name: 'Work group result' })).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Dismiss' })).toBeEnabled();
  expect(within(bar()).getByText('Stopped')).toBeVisible();
});

test('project navigation keeps another project’s running group out of the current view and leaves its Start free', async () => {
  render(<Preview scenario="work-group-active" />);
  await userEvent.click(await screen.findByRole('button', { name: /Preview Beacon \(BC\)/ }));
  const nav = screen.getByRole('navigation', { name: 'Preview Beacon navigation' });
  expect(
    within(nav)
      .getAllByRole('button')
      .map((b) => b.textContent),
  ).toEqual(['Tickets', 'Work groups', 'Git', 'Trash', 'Project settings']);
  await userEvent.click(within(nav).getByRole('button', { name: /^Work groups/ }));
  expect(await screen.findByText(/No work group is running\./)).toBeVisible();
  expect(screen.queryByRole('region', { name: 'Live Workbench' })).toBeNull();
  await userEvent.click(within(nav).getByRole('button', { name: 'Tickets' }));
  await userEvent.click(screen.getByRole('button', { name: 'Queue work group' }));
  const dialog = within(await screen.findByRole('dialog', { name: 'Queue work group' }));
  expect(dialog.queryByText(/already owns/)).not.toBeInTheDocument();
  expect(dialog.queryByRole('button', { name: 'Open running group' })).not.toBeInTheDocument();
});

test.each([false, true])(
  'inspecting an older ticket result keeps the live message and its guard (uncertain=%s)',
  async (uncertain) => {
    localStorage.clear();
    const { api, groupsApi, draftTransport } = createPreviewScenario(
      uncertain ? 'work-group-retained' : 'work-group-multiple-results',
    );
    const guard = vi.spyOn(draftTransport, 'setDraftState');
    const send = vi.spyOn(groupsApi, 'sendMessage').mockRejectedValue(new Error('reply unavailable'));
    const dismiss = groupsApi.dismissResult;
    const lostDismissal = vi.spyOn(groupsApi, 'dismissResult').mockImplementation(async (request) => {
      await dismiss(request);
      throw new Error('Dismissal response lost');
    });
    // The stopped result keeps its place in the limit.
    await groupsApi.setWorkGroupLimit('PV', 2);
    render(
      <DraftGuardProvider transport={draftTransport}>
        <App api={api} groupsApi={groupsApi} />
      </DraftGuardProvider>,
    );
    await userEvent.click(await screen.findByRole('button', { name: 'Queue work group' }));
    await userEvent.click(await screen.findByRole('option', { name: /PV-10 ·/ }));
    await userEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
    const message = await screen.findByRole('textbox', { name: 'Message' });
    await userEvent.type(message, 'Live-only draft');
    if (uncertain) {
      await userEvent.click(screen.getByRole('button', { name: 'Send' }));
      await screen.findByText(/Delivery uncertain.*reply unavailable/);
    }
    await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
    await openTicketResult();
    expect(await within(bar()).findByText('Completed')).toBeVisible();
    expect(screen.queryByRole('textbox', { name: 'Message' })).not.toBeInTheDocument();
    expect(guard.mock.calls.at(-1)?.[0]).toMatchObject({ hasDraft: true, uncertain });
    // Dismissing the open result returns to the overview, like any other way out of a group.
    if (uncertain) await userEvent.click(screen.getByRole('button', { name: 'Dismiss' }));
    await openWorkGroup();
    await waitFor(() => expect(screen.getByRole('textbox', { name: 'Message' })).toHaveValue('Live-only draft'));
    expect(lostDismissal).toHaveBeenCalledTimes(uncertain ? 1 : 0);
    expect(guard.mock.calls.at(-1)?.[0]).toMatchObject({ hasDraft: true, uncertain });
    expect(send).toHaveBeenCalledTimes(uncertain ? 1 : 0);
    if (uncertain) expect(screen.getByRole('button', { name: 'Send' })).toBeDisabled();
  },
);

test('a stopped result is accessible from its trashed root without restoration', async () => {
  localStorage.clear();
  const { api, groupsApi } = createPreviewScenario('work-group-active');
  render(<App api={api} groupsApi={groupsApi} />);
  await openWorkGroup();
  await userEvent.click(await screen.findByRole('button', { name: 'Stop group' }));
  await screen.findByRole('button', { name: 'Dismiss' });
  const root = { ...(await api.getTicket('PV-1')), parent_ref: 'PV-2', trashed_at: new Date().toISOString() };
  vi.spyOn(api, 'listTrashedTickets').mockResolvedValue({ tickets: [root], next_cursor: null });
  vi.spyOn(api, 'getTicket').mockResolvedValue(root);
  await userEvent.click(screen.getByRole('button', { name: 'Trash' }));
  await userEvent.click(await screen.findByRole('button', { name: /PV-1 Map the terrain/ }));
  expect(await screen.findByText('This ticket is in trash and cannot be edited.')).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: 'View work group result' }));
  expect(await screen.findByRole('region', { name: 'Live Workbench' })).toBeVisible();
  expect(screen.getByRole('button', { name: 'Dismiss' })).toBeEnabled();
});

test('accepted cleanup disables dismissal and directs competing Start to wait, not an absent running group', async () => {
  localStorage.clear();
  const { api, groupsApi } = createPreviewScenario('work-group-completed');
  const done = (await groupsApi.currentGroups())[0]!;
  vi.spyOn(groupsApi, 'currentGroups').mockResolvedValue([{ ...done, finishing_cleanup: true }]);
  const ref = done.scope.parent.ref;
  const discover = groupsApi.discoverParents.bind(groupsApi);
  vi.spyOn(groupsApi, 'discoverParents').mockImplementation(async (...args) => {
    const [first, ...rest] = await discover(...args);
    return [{ ...first, ref }, ...rest];
  });
  render(<App api={api} groupsApi={groupsApi} />);
  await openTicketResult();
  expect(screen.getByRole('button', { name: 'Dismiss' })).toBeDisabled();
  expect(screen.getByRole('button', { name: 'Dismiss' })).toHaveAttribute('title', 'Finishing cleanup');
  await userEvent.click(
    within(await screen.findByRole('navigation', { name: /^Preview .* navigation$/ })).getByRole('button', {
      name: 'Tickets',
    }),
  );
  await userEvent.click(ticketsCrumb());
  await userEvent.click(screen.getByRole('button', { name: 'Queue work group' }));
  await userEvent.click(await screen.findByRole('option', { name: new RegExp(`${ref} ·`) }));
  const dialog = within(screen.getByRole('dialog', { name: 'Queue work group' }));
  expect(
    dialog.getByText(`${ref} is finishing cleanup. Wait for cleanup before starting another group.`),
  ).toBeVisible();
  expect(dialog.queryByRole('button', { name: 'Open running group' })).not.toBeInTheDocument();
});

test.each(['work-group-stopped', 'work-group-multiple-results'])(
  'Continue work starts a new group from %s and leaves the old conversation stopped',
  async (scenario) => {
    render(
      <StrictMode>
        <Preview scenario={scenario} />
      </StrictMode>,
    );
    await openTicketResult();
    if (scenario === 'work-group-multiple-results') {
      const chooser = screen.getByRole('combobox', { name: 'Work group result' });
      await userEvent.selectOptions(chooser, within(chooser).getAllByRole('option')[1]);
    }
    expect(screen.queryByRole('button', { name: /resume/i })).not.toBeInTheDocument();
    await userEvent.click(within(bar()).getByRole('button', { name: 'Continue work' }));
    const dialog = within(await screen.findByRole('dialog', { name: 'Continue PV-1' }));
    expect(dialog.getByRole('list', { name: 'Picked up again' })).toHaveTextContent('PV-');
    await userEvent.click(dialog.getByRole('button', { name: 'Continue work' }));
    expect(await within(bar()).findByText('Running')).toBeVisible();
    expect(screen.getByRole('textbox', { name: 'Message' })).toBeEnabled();
  },
);

test('a workflow-engine group lists its runs by step and shows step reports', async () => {
  await open('work-group-workflow');
  expect(
    within(runs().getByRole('list', { name: 'Map the terrain runs' }))
      .getAllByRole('button')
      .map((run) => run.firstElementChild!.textContent),
  ).toEqual(['Implement', 'Review · Standards', 'Review · Spec']);
  expect(runs().getByRole('button', { name: 'Done Preparation' })).toBeVisible();
  expect(runs().getByRole('button', { name: 'Working Map the terrain PV-1' })).toBeVisible();
  await chooseRun('Review · Standards');
  const reports = await screen.findByRole('region', { name: 'Report' });
  expect(within(reports).getByText('Changes required')).toBeVisible();
  expect(within(reports).getByText('Two', { selector: 'strong' })).toBeVisible();
});

test('a workflow-engine group shows its combined workflow once its ticket is integrated', async () => {
  await open('work-group-workflow-combined');
  expect(runs().getByRole('button', { name: 'Working Combined workflow' })).toHaveAttribute('aria-expanded', 'true');
  expect(runs().getByRole('button', { name: 'Done Map the terrain PV-1' })).toBeVisible();
});

test('Project settings draws the preview workflow as a spine', async () => {
  render(<Preview scenario="work-group-preparation" />);
  await userEvent.click(await screen.findByRole('button', { name: 'Project settings' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Workflow' }));
  const spine = await screen.findByRole('region', { name: 'Workflow spine' });
  expect(within(spine).getAllByRole('list').length).toBeGreaterThan(0);
  expect(within(spine).getByRole('button', { name: /^Merger/ })).toBeVisible();
});
