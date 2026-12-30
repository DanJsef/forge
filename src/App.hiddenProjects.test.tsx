import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, test, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { App } from './App';
import { type RefreshEvent, UncertainOutcome } from './api';
import { DraftGuardProvider } from './DraftGuard';
import type { Project, TicketDetails } from './generated/contracts';
import { api, atlas, backendLabel, beta, lastDraftState, ticketDetails } from './test/appFixtures';
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

beforeEach(() => {
  vi.mocked(invoke).mockImplementation(async (command) => (command === 'discover_work_group_parents' ? [] : undefined));
  localStorage.clear();
});

const gamma: Project = { ...atlas, id: 'project-3', name: 'Gamma', prefix: 'GM' };
const projects = [atlas, beta, gamma];
const projectReads = [
  'listTickets',
  'countTicketsByStage',
  'ticketBlockerCounts',
  'ticketSummary',
  'listLabels',
  'getTicket',
  'listComments',
  'listAttachments',
] as const;

/** The app over three projects with one stored ticket each, all visited with their ticket open; Gamma is shown. */
async function visitAll() {
  const mockApi = api(projects);
  const stored: Record<string, TicketDetails> = Object.fromEntries(
    projects.map(({ prefix, name }) => [
      `${prefix}-1`,
      { ...ticketDetails, ref: `${prefix}-1`, project_prefix: prefix, title: `${name} ticket` },
    ]),
  );
  vi.mocked(mockApi.listTickets).mockImplementation(async (prefix) => ({
    tickets: Object.values(stored).filter((ticket) => ticket.project_prefix === prefix),
    next_cursor: null,
  }));
  vi.mocked(mockApi.getTicket).mockImplementation(async (reference) => stored[reference]);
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
  for (const { name, prefix } of projects) {
    await show(name);
    await userEvent.click(await screen.findByRole('button', { name: new RegExp(`^${prefix}-1 `) }));
    await waitFor(() => expect(ticketPage(prefix).getByRole('textbox', { name: 'Title' })).toBeVisible());
  }
  return {
    mockApi,
    stored,
    refresh: () => act(async () => notify({ status: 'invalidated', code: null, message: null })),
    /** Which projects each kind of read asked about since the last `clear`. */
    readsByProject: () =>
      Object.fromEntries(
        projectReads.map((read) => [
          read,
          [
            ...new Set(
              vi
                .mocked(mockApi[read])
                .mock.calls.map(([scope]) => (typeof scope === 'string' ? scope : scope.ticket_ref).slice(0, 2)),
            ),
          ],
        ]),
      ),
    clear: () => projectReads.forEach((read) => vi.mocked(mockApi[read]).mockClear()),
  };
}

const show = async (name: string) =>
  userEvent.click(await screen.findByRole('button', { name: new RegExp(`^${name} \\(`) }));
// Tickets of visited projects stay mounted while hidden.
const ticketPage = (prefix: string) => within(document.getElementById(`ticket-presentation-${prefix}-1`)!);

test('a database change is read by the shown project only', async () => {
  const { readsByProject, refresh, clear } = await visitAll();
  clear();
  await refresh();

  expect(readsByProject()).toEqual(Object.fromEntries(projectReads.map((read) => [read, ['GM']])));
});

test('a project shown again catches up once with everything that changed', async () => {
  const { mockApi, stored, readsByProject, refresh, clear } = await visitAll();
  stored['AT-1'] = { ...stored['AT-1'], title: 'Agent title', revision: 'ticket-revision-2' };
  stored['AT-2'] = { ...stored['AT-1'], ref: 'AT-2', title: 'Agent ticket' };
  vi.mocked(mockApi.listLabels).mockResolvedValue([{ ...backendLabel, name: 'Agent label' }]);
  vi.mocked(mockApi.listComments).mockResolvedValue({
    comments: [
      {
        id: 'comment-1',
        ticket_ref: 'AT-1',
        body: 'Agent comment',
        revision: 'comment-revision-1',
        edited_at: null,
        created_at: '2026-09-21T00:00:00Z',
      },
    ],
    next_cursor: null,
  });
  vi.mocked(mockApi.listAttachments).mockResolvedValue([
    {
      id: 'attachment-1',
      ticket_ref: 'AT-1',
      name: 'agent.txt',
      media_type: 'text/plain',
      size_bytes: 1,
      stored_path: '/agent.txt',
      created_at: '2026-09-21T00:00:00Z',
    } as Awaited<ReturnType<typeof mockApi.listAttachments>>[number],
  ]);
  await refresh();
  await refresh();
  clear();
  await show('Atlas');

  const page = ticketPage('AT');
  await waitFor(() => expect(page.getByRole('textbox', { name: 'Title' })).toHaveValue('Agent title'));
  await page.findByRole('checkbox', { name: 'Agent label' }); // In the closed label menu.
  expect(await page.findByText('Agent comment')).toBeVisible();
  expect((await page.findAllByText('agent.txt'))[0]).toBeVisible();
  expect(readsByProject()).toEqual(Object.fromEntries(projectReads.map((read) => [read, ['AT']])));
  expect(mockApi.ticketSummary).toHaveBeenCalledTimes(1);

  await userEvent.click(
    within(screen.getByRole('navigation', { name: 'Breadcrumb' })).getByRole('button', { name: 'Tickets' }),
  );
  expect(await screen.findByRole('button', { name: /^AT-2 / })).toBeVisible();
  const stage = screen.getByRole('button', { name: /^AT-2 / }).closest('section')!;
  expect(within(stage).getByRole('heading').parentElement).toHaveTextContent('2');

  // Beta catches up once; nothing changes after that, so returning to a project reads nothing.
  clear();
  await show('Beta');
  await show('Atlas');
  await show('Beta');
  expect(mockApi.ticketSummary).toHaveBeenCalledTimes(1);
});

test("a hidden project's draft stays guarded and is reviewed when its ticket changed", async () => {
  const { stored, refresh } = await visitAll();
  await show('Atlas');
  await userEvent.type(ticketPage('AT').getByRole('textbox', { name: 'Title' }), ' mine');
  await show('Gamma');
  stored['AT-1'] = { ...stored['AT-1'], title: 'Agent title', revision: 'ticket-revision-2' };
  await refresh();

  expect(lastDraftState()).toMatchObject({ request: { hasDraft: true } });
  expect(screen.queryByText('Review refreshed ticket')).not.toBeInTheDocument();

  await show('Atlas');
  expect(await ticketPage('AT').findByText('Review refreshed ticket')).toBeVisible();
  expect(ticketPage('AT').getByRole('textbox', { name: 'Title' })).toHaveValue('Atlas ticket mine');
  expect(ticketPage('AT').getByRole('button', { name: 'Save changes' })).toBeDisabled();
});

test("a hidden project's unconfirmed request stays guarded and can be retried", async () => {
  const { mockApi, refresh } = await visitAll();
  await show('Atlas');
  await userEvent.type(ticketPage('AT').getByRole('textbox', { name: 'Title' }), ' mine');
  vi.mocked(mockApi.updateTicket).mockRejectedValueOnce(new UncertainOutcome());
  await userEvent.click(ticketPage('AT').getByRole('button', { name: 'Save changes' }));
  await ticketPage('AT').findByText('Outcome not confirmed');
  const sent = vi.mocked(mockApi.updateTicket).mock.lastCall![0];
  await show('Gamma');
  await refresh();
  expect(lastDraftState()).toMatchObject({ request: { hasDraft: true, uncertain: true } });

  await show('Atlas');
  await userEvent.click(ticketPage('AT').getByRole('button', { name: /retry/i }));
  expect(vi.mocked(mockApi.updateTicket).mock.lastCall![0]).toEqual(sent);
});
