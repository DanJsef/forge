import { StrictMode } from 'react';
import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, test } from 'vitest';
import { Preview } from './Preview';
import { openWorkGroup } from '../test/openWorkGroup';
import { unsharedControls } from '../test/sharedControls';

async function open(scenario: string) {
  render(
    <StrictMode>
      <Preview scenario={scenario} />
    </StrictMode>,
  );
  await openWorkGroup();
  const runs = await screen.findByRole('navigation', { name: 'Runs' });
  return {
    runs,
    lanes: () => [...within(runs).getAllByRole('list')[0].children].map((lane) => lane.firstElementChild!),
  };
}
const states = (lanes: Element[]) =>
  lanes.map((lane) => lane.querySelector('[role="img"]')!.getAttribute('aria-label'));

test('a working five-ticket group opens on the agent that asks and shows where every ticket is', async () => {
  const { runs, lanes } = await open('work-group-tickets');
  expect(within(runs).getByRole('group', { name: 'Integrated progress' })).toHaveTextContent('1 of 5 integrated');
  expect(states(lanes())).toEqual(['Done', 'Done', 'Needs attention', 'Working', 'Waiting', 'Working', 'Waiting']);
  expect(lanes()[4]).toHaveTextContent('PV-16 · after PV-15');
  const conversation = screen.getByRole('region', { name: 'Selected run' });
  expect(within(conversation).getByRole('heading', { level: 2 })).toHaveTextContent('Review · Spec');
  expect(within(conversation).getByText('PV-14 · Show cached tiles without a network')).toBeVisible();
  expect(await within(conversation).findByText(/The offline path matches the ticket/)).toBeVisible();
  expect(screen.queryByRole('button', { name: 'Scope' })).not.toBeInTheDocument();
  expect(screen.queryByRole('combobox', { name: 'Assignment / pass' })).not.toBeInTheDocument();
  expect(unsharedControls(document.querySelector('.workbench-host:not([hidden])')!)).toEqual([]);
});

test('one target asks while the other target of its step works', async () => {
  const { runs } = await open('work-group-tickets');
  const list = within(within(runs).getByRole('list', { name: 'Show cached tiles without a network runs' }));
  const mark = (name: RegExp) => within(list.getByRole('button', { name })).getByRole('img').getAttribute('aria-label');
  expect(mark(/Review · Standards/)).toBe('Working');
  expect(mark(/Review · Spec/)).toBe('Needs attention');
});

test('an earlier review of a ticket opens from its numbered runs', async () => {
  const { runs } = await open('work-group-tickets');
  await userEvent.click(within(runs).getByRole('button', { name: /Store map tiles on disk/ }));
  const list = within(within(runs).getByRole('list', { name: 'Store map tiles on disk runs' }));
  expect(list.getAllByRole('button').map((run) => run.firstElementChild!.textContent)).toEqual([
    'Implement',
    'Review · Standards',
    'Implement, run 2',
    'Review · Standards, run 2',
    'Review · Spec',
  ]);
  await userEvent.click(list.getByRole('button', { name: 'Review · Standards' }));
  expect(await screen.findByRole('region', { name: 'Report' })).toHaveTextContent('Changes required');
  expect(screen.getByRole('heading', { level: 2, name: 'Review · Standards' })).toBeVisible();
});

test.each([
  ['stopped', ['Done', 'Done', 'Stopped', 'Stopped', 'Stopped', 'Stopped', 'Stopped']],
  ['completed', ['Done', 'Done', 'Done', 'Done', 'Done', 'Done', 'Done']],
])('a %s five-ticket group keeps its runs readable', async (scene, expected) => {
  const { runs, lanes } = await open(`work-group-tickets-${scene}`);
  expect(states(lanes())).toEqual(expected);
  await userEvent.click(within(runs).getByRole('button', { name: /Show cached tiles/ }));
  expect((await screen.findAllByRole('article', { name: 'Assistant message' }))[0]).toBeVisible();
});

test('a run reads as a chat: instructions, messages, reports where they were made and the operator’s choice', async () => {
  const { runs } = await open('work-group-tickets');
  await userEvent.click(within(runs).getByRole('button', { name: /Store map tiles on disk/ }));
  const conversation = await screen.findByRole('region', { name: 'Conversation' });
  await within(conversation).findByText('Tiles must survive a restart, not an update.');
  const reports = within(conversation).getAllByRole('region', { name: /report$/i });
  expect(reports.map((report) => report.getAttribute('aria-label'))).toEqual(['Superseded report', 'Report']);
  expect(reports[0]).toHaveTextContent(/Changes required.*Superseded/);
  expect(reports[1]).toHaveTextContent('Needs attention');
  expect(within(conversation).queryByText(/forge_report_result$/)).not.toBeInTheDocument();
  expect(
    within(conversation)
      .getAllByRole('article')
      .map((entry) => entry.getAttribute('aria-label')),
  ).toEqual([
    'Instructions',
    'Assistant message',
    'Assistant message',
    'Your message',
    'Assistant message',
    'Forge message',
    'Assistant message',
    'Your choice',
  ]);
  const choice = within(conversation).getByRole('article', { name: 'Your choice' });
  expect(choice).toHaveTextContent('You chose ApprovedAn update may fetch them again.');
  // The report stands where it was made: before the message that superseded it.
  expect(
    reports[0].compareDocumentPosition(within(conversation).getByRole('article', { name: 'Your message' })) &
      Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  const instructions = within(conversation).getByRole('article', { name: 'Instructions' });
  expect(within(instructions).getByText(/^Step: Review · Spec/)).not.toBeVisible();
  await userEvent.click(within(instructions).getByText('Instructions'));
  expect(within(instructions).getByText(/^Step: Review · Spec/)).toBeVisible();
});

test('a working run ends with what its agent is doing; a run that asks does not', async () => {
  const { runs } = await open('work-group-tickets');
  await screen.findByText(/The offline path matches the ticket/);
  expect(screen.queryByRole('group', { name: 'Current activity' })).not.toBeInTheDocument();
  await userEvent.click(within(runs).getByRole('button', { name: /Download a region/ }));
  expect(await screen.findByRole('group', { name: 'Current activity' })).toHaveTextContent(
    'Running npx vitest run src/tiles',
  );
});

test('an Implementer whose ticket is in review has no mark, no activity and no box', async () => {
  const { runs } = await open('work-group-tickets');
  const list = within(within(runs).getByRole('list', { name: 'Show cached tiles without a network runs' }));
  const implement = list.getByRole('button', { name: 'Implement' });
  expect(within(implement).queryByRole('img')).not.toBeInTheDocument();
  await userEvent.click(implement);
  expect(await screen.findByRole('region', { name: 'Report' })).toHaveTextContent('Cached tiles render');
  expect(screen.queryByRole('group', { name: 'Current activity' })).not.toBeInTheDocument();
  expect(screen.queryByRole('form', { name: 'Answer box' })).not.toBeInTheDocument();
});

test('an agent’s edits and commands show where it made them, and its reads fold', async () => {
  const { runs } = await open('work-group-tickets');
  await userEvent.click(within(runs).getByRole('button', { name: /Download a region/ }));
  const conversation = within(await screen.findByRole('region', { name: 'Conversation' }));
  const file = within(await conversation.findByRole('region', { name: 'Wrote src/tiles/downloadQueue.ts' }));
  await userEvent.click(file.getByRole('button', { name: 'Show 36 more lines' }));
  expect(file.getByRole('group', { name: 'Diff' }).children).toHaveLength(50);
  const commands = conversation.getAllByRole('region', { name: 'Ran npx vitest run src/tiles' });
  expect(commands[0]).toHaveTextContent('Failed');
  expect(commands[0]).toHaveTextContent('1 failed | 29 passed');
  expect(commands[1]).toHaveTextContent('Running');
  expect(conversation.getByRole('button', { name: 'Read 2 files, searched the code' })).toBeVisible();
  expect(unsharedControls(document.querySelector('.workbench-host:not([hidden])')!)).toEqual([]);
});

test('a run of thirty commands folds those that succeeded around its one failure', async () => {
  const { runs } = await open('work-group-tickets-many-commands');
  await userEvent.click(within(runs).getByRole('button', { name: /Download a region for later/ }));
  await screen.findByText(/run each file alone/);
  const [failed, ...rest] = screen.getAllByRole('region', { name: /^Ran / });
  expect(rest.map((alone) => alone.getAttribute('aria-label'))).toEqual(['Ran git grep -n openCache -- src/tiles']);
  expect(failed).toHaveTextContent('Failed');
  expect(failed).toHaveTextContent("expected 'running' to be 'finished'");
  await userEvent.click(screen.getByRole('button', { name: 'Ran 19 commands' }));
  expect(screen.getByRole('button', { name: 'Ran 10 commands' })).toBeVisible();
  const list = within(screen.getByRole('list', { name: 'Ran 19 commands' }));
  expect(list.getAllByRole('region', { name: /^Ran / })).toHaveLength(19);
  expect(list.getByRole('region', { name: 'Ran npx vitest run src/tiles/cache.test.ts' })).toHaveTextContent(
    '6 passed',
  );
});

test("a run's header switches its views, and no machine wording stands above the conversation", async () => {
  await open('work-group-tickets');
  const run = within(screen.getByRole('region', { name: 'Selected run' }));
  await run.findByText(/The offline path matches the ticket/);
  const header = run.getByRole('heading', { level: 2 }).parentElement!;
  expect(within(header).getByRole('tab', { name: 'Conversation' })).toHaveAttribute('aria-selected', 'true');
  expect(run.queryByText('step needs attention')).not.toBeInTheDocument();
  await userEvent.click(within(header).getByRole('tab', { name: 'Changes' }));
  expect(await run.findByRole('region', { name: 'Changed terrain.md' })).toBeVisible();
});

test.each(['stopped', 'completed'])('a %s group shows no machine wording above the conversation', async (scene) => {
  await open(`work-group-tickets-${scene}`);
  const run = within(screen.getByRole('region', { name: 'Selected run' }));
  await run.findByText('Instructions');
  expect(run.queryByText(/Read-only/)).not.toBeInTheDocument();
});

test('a paused run no longer runs the command it was at', async () => {
  const { runs } = await open('work-group-tickets');
  await userEvent.click(within(runs).getByRole('button', { name: /Download a region for later/ }));
  const run = within(screen.getByRole('region', { name: 'Selected run' }));
  await userEvent.click(await run.findByRole('button', { name: 'Pause' }));
  expect(await run.findByRole('button', { name: 'Resume' })).toBeVisible();
  expect(run.queryByText('Running')).not.toBeInTheDocument();
});
