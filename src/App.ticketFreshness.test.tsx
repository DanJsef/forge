import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { App } from './App';
import type { ForgeApi, RefreshEvent } from './api';
import { DraftGuardProvider } from './DraftGuard';
import type { TicketDetails, TicketListItem } from './generated/contracts';
import { api, atlas, backendLabel, dragTicket, lastDraftState, ticketDetails, ticketsCrumb } from './test/appFixtures';
import { deferred } from './test/deferred';
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

beforeEach(() => {
  vi.unstubAllGlobals();
  vi.mocked(invoke).mockImplementation(async (command) => (command === 'discover_work_group_parents' ? [] : undefined));
  localStorage.clear();
});

const row = ({ description: _, ...details }: TicketDetails): TicketListItem => details;

/** The app over two stored tickets, AT-1 and AT-2, that an agent can also change. */
function setup() {
  const mockApi = api([atlas]);
  const stored: Record<string, TicketDetails> = {
    'AT-1': { ...ticketDetails, description: 'Old text' },
    'AT-2': { ...ticketDetails, ref: 'AT-2', title: 'Second' },
  };
  let revision = 1;
  function write(reference: string, change: Partial<TicketDetails>) {
    stored[reference] = { ...stored[reference], ...change, revision: `ticket-revision-${++revision}` };
    return row(stored[reference]);
  }
  vi.mocked(mockApi.listTickets).mockImplementation(async () => ({
    tickets: Object.values(stored).map(row),
    next_cursor: null,
  }));
  vi.mocked(mockApi.getTicket).mockImplementation(async (reference) => stored[reference]);
  vi.mocked(mockApi.updateTicket).mockImplementation(async ({ reference, input }) => {
    const { title, stage, description } = input;
    const saved = write(reference, {
      ...(title ? { title } : {}),
      ...(stage ? { stage } : {}),
      ...(description === undefined ? {} : { description }),
    });
    return { ticket: saved, description: stored[reference].description, changed: true, replayed: false };
  });
  vi.mocked(mockApi.bulkChangeTickets).mockImplementation(async ({ tickets }) => ({
    tickets: tickets.map(({ ref }) => write(ref, { stage: 'backlog' })),
    changed_refs: tickets.map(({ ref }) => ref),
    replayed: false,
  }));
  vi.mocked(mockApi.addDependency).mockImplementation(async ({ blocker_ref, dependent_ref }) => ({
    blocker: write(blocker_ref, { dependent_refs: [dependent_ref] }),
    dependent: write(dependent_ref, { blocker_refs: [blocker_ref] }),
    changed: true,
    replayed: false,
  }));
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  render(
    <DraftGuardProvider>
      <App api={mockApi} />
    </DraftGuardProvider>,
  );
  return {
    mockApi,
    stored,
    write,
    refresh: () => act(async () => notify({ status: 'invalidated', code: null, message: null })),
  };
}

const openTicket = async (reference: string) =>
  userEvent.click(await screen.findByRole('button', { name: new RegExp(`^${reference} `) }));
// Tickets opened earlier stay mounted while hidden.
const page = () => within(document.getElementById('ticket-presentation-AT-1')!);
const description = () => page().getByLabelText('Description Markdown');

async function saveTitle(mockApi: ForgeApi, title: string) {
  const field = page().getByRole('textbox', { name: 'Title' });
  await userEvent.clear(field);
  await userEvent.type(field, title);
  await userEvent.click(page().getByRole('button', { name: 'Save changes' }));
  await page().findByText('Saved');
  return vi.mocked(mockApi.updateTicket).mock.lastCall![0];
}

test.each([
  [
    'a stage move',
    async () => {
      dragTicket(screen.getByRole('button', { name: /^AT-1 / }), screen.getByRole('heading', { name: 'Backlog' }));
      await screen.findByText('AT-1 moved to Backlog.');
    },
  ],
  [
    'a bulk change',
    async () => {
      await userEvent.click(screen.getByRole('checkbox', { name: /^Select AT-1 / }));
      await userEvent.click(screen.getByRole('button', { name: /Move to/ }));
      await userEvent.click(
        within(screen.getByRole('menu', { name: 'Move to' })).getByRole('menuitem', { name: 'Backlog' }),
      );
      await screen.findByText('Moved 1 ticket to Backlog.');
    },
  ],
  [
    'a dependency change',
    async () => {
      await openTicket('AT-2');
      await userEvent.click(await screen.findByRole('button', { name: 'Add blocker' }));
      await userEvent.selectOptions(screen.getByRole('combobox', { name: 'Add blocker' }), 'AT-1');
      await userEvent.click(screen.getByRole('button', { name: 'Link ticket' }));
      await screen.findByText('Dependency updated.');
      await userEvent.click(ticketsCrumb());
    },
  ],
])("an agent's description survives %s and a title save", async (_, change) => {
  const { mockApi, stored, write, refresh } = setup();
  await openTicket('AT-1');
  expect(description()).toHaveValue('Old text');
  await userEvent.click(ticketsCrumb());
  write('AT-1', { description: 'Agent text' });
  await refresh();

  await change();
  await openTicket('AT-1');

  await waitFor(() => expect(description()).toHaveValue('Agent text'));
  expect(page().getByText('No changes')).toBeVisible();
  const saved = await saveTitle(mockApi, 'New title');
  expect(saved.input).toEqual({ title: 'New title', stage: null });
  expect(stored['AT-1']).toMatchObject({ title: 'New title', description: 'Agent text' });
});

test.each(['a newer', 'the same'])(
  'fields the operator did not touch follow a late read with %s revision',
  async (revision) => {
    const { mockApi, stored, write, refresh } = setup();
    await openTicket('AT-1');
    const late = deferred<TicketDetails>();
    vi.mocked(mockApi.getTicket).mockReturnValueOnce(late.promise);
    if (revision === 'the same') stored['AT-1'] = { ...stored['AT-1'], description: 'Agent text' };
    else write('AT-1', { description: 'Agent text' });
    await refresh();
    await userEvent.type(page().getByRole('textbox', { name: 'Title' }), ' again');
    await act(async () => late.resolve(stored['AT-1']));

    expect(description()).toHaveValue('Agent text');
    expect(page().getByRole('textbox', { name: 'Title' })).toHaveValue('Map the terrain again');
    const read = stored['AT-1'].revision;
    if (revision === 'a newer') await userEvent.click(page().getByRole('button', { name: 'Keep my edited fields' }));
    await userEvent.click(page().getByRole('button', { name: 'Save changes' }));
    await page().findByText('Saved');
    expect(vi.mocked(mockApi.updateTicket).mock.lastCall![0]).toMatchObject({
      expected_revision: read,
      input: { title: 'Map the terrain again', stage: null },
    });
    expect(vi.mocked(mockApi.updateTicket).mock.lastCall![0].input).not.toHaveProperty('description');
  },
);

test('a field changed on both sides still needs a review', async () => {
  const { write, refresh } = setup();
  await openTicket('AT-1');
  await userEvent.type(page().getByRole('textbox', { name: 'Title' }), ' again');
  write('AT-1', { title: 'Agent title' });
  await refresh();
  expect(await screen.findByText('Review refreshed ticket')).toBeVisible();
  expect(page().getByRole('textbox', { name: 'Title' })).toHaveValue('Map the terrain again');
  expect(page().getByRole('button', { name: 'Save changes' })).toBeDisabled();
});

test('a ticket saved and closed at once counts as saved', async () => {
  const { mockApi, stored, write } = setup();
  await openTicket('AT-1');
  await userEvent.click(screen.getByRole('tab', { name: 'Write' }));
  await userEvent.clear(description());
  await userEvent.type(description(), 'My text');
  const response = deferred<Awaited<ReturnType<ForgeApi['updateTicket']>>>();
  vi.mocked(mockApi.updateTicket).mockReturnValueOnce(response.promise);
  await userEvent.click(page().getByRole('button', { name: 'Save changes' }));
  await userEvent.click(ticketsCrumb());
  const saved = write('AT-1', { description: 'My text' });
  await act(async () => response.resolve({ ticket: saved, description: 'My text', changed: true, replayed: false }));

  await waitFor(() => expect(lastDraftState()).toMatchObject({ request: { hasDraft: false, uncertain: false } }));
  expect(screen.getByRole('checkbox', { name: /^Select AT-1 / })).toBeEnabled();
  dragTicket(screen.getByRole('button', { name: /^AT-1 / }), screen.getByRole('heading', { name: 'Backlog' }));
  expect(await screen.findByText('AT-1 moved to Backlog.')).toBeVisible();
  expect(stored['AT-1'].description).toBe('My text');
});

test('the conflict review shows the current labels that keeping edited labels replaces', async () => {
  const { mockApi, stored, write } = setup();
  vi.mocked(mockApi.listLabels).mockResolvedValue([
    backendLabel,
    { ...backendLabel, id: 'label-mine', name: 'Mine' },
    { ...backendLabel, id: 'label-agent', name: 'Added by agent' },
  ]);
  await openTicket('AT-1');
  await userEvent.click(await screen.findByRole('checkbox', { name: 'Mine' }));
  write('AT-1', {
    labels: [
      { id: 'label-backend', name: 'Backend' },
      { id: 'label-agent', name: 'Added by agent' },
    ],
  });
  vi.mocked(mockApi.updateTicket).mockRejectedValueOnce({
    code: 'revision_conflict',
    message: 'stale',
    details: { current: stored['AT-1'] },
  });
  await userEvent.click(page().getByRole('button', { name: 'Save changes' }));

  expect((await screen.findByText('Current labels')).nextElementSibling).toHaveTextContent('Backend · Added by agent');
  await userEvent.click(screen.getByRole('button', { name: 'Keep my edited fields' }));
  await userEvent.click(page().getByRole('button', { name: 'Save changes' }));
  expect(vi.mocked(mockApi.updateTicket).mock.lastCall![0].input).toEqual({
    title: null,
    stage: null,
    label_ids: ['label-mine'],
  });
});
