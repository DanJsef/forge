import { StrictMode } from 'react';
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, test, vi } from 'vitest';
import { App } from '../App';
import { DraftGuardProvider } from '../DraftGuard';
import { openWorkGroup } from '../test/openWorkGroup';
import { unsharedControls } from '../test/sharedControls';
import { createPreviewScenario } from './scenarios';

async function open(scenario = 'work-group-tickets') {
  localStorage.clear();
  const { api, groupsApi, draftTransport } = createPreviewScenario(scenario);
  const guard = vi.spyOn(draftTransport, 'setDraftState');
  render(
    <StrictMode>
      <DraftGuardProvider transport={draftTransport}>
        <App api={api} groupsApi={groupsApi} />
      </DraftGuardProvider>
    </StrictMode>,
  );
  await openWorkGroup();
  await screen.findByRole('navigation', { name: 'Runs' });
  return { groupsApi, guard };
}
const box = () => screen.findByRole('form', { name: 'Answer box' });
const field = () => screen.findByRole('textbox', { name: 'Message' });
const actions = async () =>
  within(await box())
    .getAllByRole('button')
    .map((button) => button.textContent);
const chooseRun = async (name: RegExp | string) =>
  userEvent.click(within(screen.getByRole('navigation', { name: 'Runs' })).getByRole('button', { name }));

test('an agent that asks shows its full question on the box, with every way to answer beside it', async () => {
  await open();
  const request = await screen.findByRole('region', { name: 'Needs your answer' });
  expect(request).toHaveTextContent('should old traffic tiles be shown or hidden?');
  expect(await box()).toHaveTextContent('Or finish as');
  expect(await actions()).toEqual(['Approved', 'Changes required', 'Run again', 'Answer']);
  expect(unsharedControls(await box())).toEqual([]);
  await userEvent.type(await field(), 'Hide them.{Enter}');
  expect(await screen.findByText('Hide them.')).toBeVisible();
  expect(await actions()).toEqual(['Pause', 'Send']);
  expect(screen.queryByRole('region', { name: 'Needs your answer' })).not.toBeInTheDocument();
});

test('an outcome finishes the step with what was typed as its note, and leaves no box', async () => {
  const { groupsApi } = await open();
  const choose = vi.spyOn(groupsApi, 'chooseOutcome');
  await userEvent.type(await field(), 'Old tiles are fine.');
  await userEvent.click(screen.getByRole('button', { name: 'Approved' }));
  expect(choose).toHaveBeenCalledExactlyOnceWith(
    expect.objectContaining({ outcome: 'approved', note: 'Old tiles are fine.' }),
  );
  await waitFor(() => expect(screen.queryByRole('form', { name: 'Answer box' })).not.toBeInTheDocument());
});

test('Run again starts another run without sending what was typed, and keeps it', async () => {
  const { groupsApi } = await open();
  const send = vi.spyOn(groupsApi, 'sendMessage');
  await userEvent.type(await field(), 'Not sent');
  await userEvent.click(screen.getByRole('button', { name: 'Run again' }));
  await within(screen.getByRole('navigation', { name: 'Runs' })).findByRole('button', {
    name: /^Review · Spec, run 2/,
  });
  expect(send).not.toHaveBeenCalled();
  expect(await field()).toHaveValue('Not sent');
});

test('each run keeps its own unsent text across runs, modules and groups, under the quit warning', async () => {
  const { guard } = await open();
  await userEvent.type(await field(), 'For the reviewer');
  await chooseRun(/Download a region/);
  expect(await actions()).toEqual(['Pause', 'Send']);
  expect(await field()).toHaveValue('');
  expect(guard.mock.lastCall![0]).toMatchObject({ hasDraft: true, uncertain: false });
  await userEvent.type(await field(), 'For the implementer');
  await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
  await openWorkGroup();
  expect(await field()).toHaveValue('For the implementer');
  await chooseRun(/Show cached tiles/);
  expect(await field()).toHaveValue('For the reviewer');
  await userEvent.clear(await field());
  expect(guard.mock.lastCall![0]).toMatchObject({ hasDraft: true });
  await chooseRun(/Download a region/);
  await userEvent.clear(await field());
  await waitFor(() => expect(guard.mock.lastCall![0]).toMatchObject({ hasDraft: false, uncertain: false }));
});

test('a paused agent resumes with or without an instruction', async () => {
  await open('work-group-active');
  await userEvent.click(await screen.findByRole('button', { name: 'Pause' }));
  await screen.findByRole('button', { name: 'Resume' });
  expect(await actions()).toEqual(['Resume']);
  expect(await field()).toHaveAttribute('placeholder', 'Optional instruction');
  await userEvent.click(screen.getByRole('button', { name: 'Resume' }));
  await waitFor(async () => expect(await actions()).toEqual(['Pause', 'Send']));
});

test('a missing report shows Forge’s reason instead of a question', async () => {
  await open('work-group-attention');
  expect(await screen.findByRole('region', { name: 'Needs attention' })).toHaveTextContent(
    'The turn ended without a valid forge_report_result report',
  );
  expect(screen.queryByRole('region', { name: 'Needs your answer' })).not.toBeInTheDocument();
});

test('a finished run offers only the terminal command of its released session', async () => {
  await open('work-group-tickets-stopped');
  await chooseRun(/Show cached tiles/);
  expect(await screen.findByRole('button', { name: 'Copy command' })).toBeVisible();
  expect(screen.queryByRole('form', { name: 'Answer box' })).not.toBeInTheDocument();
});
