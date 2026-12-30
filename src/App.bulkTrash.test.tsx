import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, vi } from 'vitest';
import { App } from './App';
import { UncertainOutcome, type ForgeApi } from './api';
import type { BulkTrashPreview, TicketListItem } from './generated/contracts';
import { invoke } from '@tauri-apps/api/core';
import { atlas, makeApi, ticket } from './test/attachmentFixtures';
import { deferred } from './test/deferred';

vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

beforeEach(() => {
  vi.mocked(invoke).mockImplementation(async (command) => (command === 'discover_work_group_parents' ? [] : undefined));
  localStorage.clear();
});

const second: TicketListItem = { ...ticket, ref: 'AT-2', title: 'Chart the coast', revision: 'ticket-revision-2' };
const selection = [
  { ref: 'AT-1', expected_revision: 'ticket-revision-1' },
  { ref: 'AT-2', expected_revision: 'ticket-revision-2' },
];
const preview = (affected: string[]): BulkTrashPreview => ({
  scope: { affected_refs: affected, removed_links: [{ blocker_ref: 'AT-2', dependent_ref: 'AT-9' }] },
  selected_count: 2,
  subticket_count: affected.length - 2,
  removed_link_count: 1,
});

async function setup(labels: Awaited<ReturnType<ForgeApi['listLabels']>> = []) {
  const mockApi = makeApi([atlas], [ticket, second]);
  vi.mocked(mockApi.listLabels).mockResolvedValue(labels);
  let current = [ticket, second];
  vi.mocked(mockApi.listTickets).mockImplementation(async () => ({ tickets: current, next_cursor: null }));
  vi.mocked(mockApi.previewTrashTickets).mockResolvedValue(preview(['AT-1', 'AT-2', 'AT-3']));
  render(<App api={mockApi} />);
  for (const [reference, title] of [
    ['AT-1', 'Map the terrain'],
    ['AT-2', 'Chart the coast'],
  ])
    await userEvent.click(await screen.findByRole('checkbox', { name: `Select ${reference} ${title}` }));
  return { mockApi, empty: () => (current = []) };
}

test('Trash confirms the combined scope in place and trashes it in one change', async () => {
  const { mockApi, empty } = await setup();
  vi.mocked(mockApi.trashTickets).mockImplementation(async (request) => {
    empty();
    return { ...preview(request.expected_scope.affected_refs), replayed: false };
  });

  await userEvent.click(screen.getByRole('button', { name: 'Trash ⌘⌫' }));

  expect(mockApi.previewTrashTickets).toHaveBeenCalledExactlyOnceWith(selection);
  expect(await screen.findByText('Trash 2 selected tickets and 1 subticket?')).toBeVisible();
  expect(screen.getByText('1 blocking relationship will be removed.')).toBeVisible();
  const confirm = screen.getByRole('button', { name: 'Trash 3 tickets' });
  expect(confirm).toHaveFocus();
  await userEvent.click(confirm);

  expect(mockApi.trashTickets).toHaveBeenCalledExactlyOnceWith({
    request_key: expect.any(String),
    tickets: selection,
    expected_scope: preview(['AT-1', 'AT-2', 'AT-3']).scope,
  });
  expect(await screen.findByText('Trashed 3 tickets. Restore them from Trash.')).toBeVisible();
  expect(screen.queryByText('2 selected')).not.toBeInTheDocument();
  expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
});

test('Cancel returns focus to Trash and keeps the selection', async () => {
  await setup();
  const trash = screen.getByRole('button', { name: 'Trash ⌘⌫' });
  await userEvent.click(trash);
  await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
  expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
  expect(trash).toHaveFocus();
  expect(screen.getByText('2 selected')).toBeVisible();
});

test('Escape closes the confirmation and keeps the selection', async () => {
  await setup();
  await userEvent.click(screen.getByRole('button', { name: 'Trash ⌘⌫' }));
  await screen.findByText('Trash 2 selected tickets and 1 subticket?');
  await userEvent.keyboard('{Escape}');
  expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
  expect(screen.getByText('2 selected')).toBeVisible();
});

test('⌘⌫ opens the confirmation and a changed scope shows the new preview', async () => {
  const { mockApi } = await setup();
  vi.mocked(mockApi.trashTickets).mockRejectedValueOnce({
    code: 'revision_conflict',
    message: 'The trash scope changed since it was previewed.',
    details: { current: preview(['AT-1', 'AT-2', 'AT-3', 'AT-4']) },
  });

  await userEvent.keyboard('{Meta>}{Backspace}{/Meta}');
  await userEvent.click(await screen.findByRole('button', { name: 'Trash 3 tickets' }));

  expect(await screen.findByText('Trash 2 selected tickets and 2 subtickets?')).toBeVisible();
  expect(screen.getByRole('button', { name: 'Trash 4 tickets' })).toBeEnabled();
  expect(screen.getByText('2 selected')).toBeVisible();
});

test('a ticket conflict changes nothing, names the tickets and refreshes', async () => {
  const { mockApi } = await setup();
  vi.mocked(mockApi.listTickets).mockClear();
  vi.mocked(mockApi.trashTickets).mockRejectedValue({
    code: 'revision_conflict',
    message: 'Some selected tickets changed since they were loaded.',
    details: { conflicting_refs: ['AT-2'] },
  });

  await userEvent.click(screen.getByRole('button', { name: 'Trash ⌘⌫' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Trash 3 tickets' }));

  expect(await screen.findByText(/Nothing trashed: AT-2 changed since loaded/)).toBeVisible();
  await waitFor(() => expect(mockApi.listTickets).toHaveBeenCalled());
  expect(screen.getByText('2 selected')).toBeVisible();
});

test('an uncertain trash retries the identical request', async () => {
  const { mockApi } = await setup();
  const retry = deferred<Awaited<ReturnType<ForgeApi['trashTickets']>>>();
  vi.mocked(mockApi.trashTickets).mockRejectedValueOnce(new UncertainOutcome()).mockReturnValueOnce(retry.promise);

  await userEvent.click(screen.getByRole('button', { name: 'Trash ⌘⌫' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Trash 3 tickets' }));
  expect(await screen.findByText(/Trashing 3 tickets: outcome not confirmed/)).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: 'Retry same request' }));
  await act(async () => retry.resolve({ ...preview(['AT-1', 'AT-2', 'AT-3']), replayed: true }));

  const calls = vi.mocked(mockApi.trashTickets).mock.calls;
  expect(calls).toHaveLength(2);
  expect(calls[1][0]).toBe(calls[0][0]);
  expect(await screen.findByText('Trashed 3 tickets. Restore them from Trash.')).toBeVisible();
});

test('changing the selection closes the trash confirmation', async () => {
  await setup();
  await userEvent.click(screen.getByRole('button', { name: 'Trash ⌘⌫' }));
  expect(await screen.findByText('Trash 2 selected tickets and 1 subticket?')).toBeVisible();
  await userEvent.click(screen.getAllByRole('button', { name: /Clear/ })[0]);
  await userEvent.click(screen.getByRole('checkbox', { name: 'Select AT-2 Chart the coast' }));
  expect(screen.getByText('1 selected')).toBeVisible();
  expect(screen.queryByText(/Trash 2 selected tickets/)).not.toBeInTheDocument();
});

test('a label change while the confirmation is open trashes the current revisions', async () => {
  const urgent = { id: 'urgent', project_prefix: 'AT', name: 'urgent', revision: 'l1', created_at: '', updated_at: '' };
  const { mockApi } = await setup([urgent]);
  const labelled = [ticket, second].map((item) => ({
    ...item,
    labels: [{ id: 'urgent', name: 'urgent' }],
    revision: `${item.ref}-x`,
  }));
  vi.mocked(mockApi.listTickets).mockResolvedValue({ tickets: labelled, next_cursor: null });
  vi.mocked(mockApi.bulkChangeTickets).mockResolvedValue({
    tickets: labelled,
    changed_refs: ['AT-1', 'AT-2'],
    replayed: false,
  });
  vi.mocked(mockApi.trashTickets).mockResolvedValue({ ...preview(['AT-1', 'AT-2', 'AT-3']), replayed: false });

  await userEvent.click(screen.getByRole('button', { name: 'Trash ⌘⌫' }));
  await screen.findByRole('button', { name: 'Trash 3 tickets' });
  await userEvent.click(screen.getByRole('button', { name: 'Labels L' }));
  await userEvent.click(await screen.findByRole('menuitemcheckbox', { name: /urgent/ }));
  expect(await screen.findByText('Added urgent to 2 tickets.')).toBeVisible();
  await userEvent.keyboard('{Escape}');
  await userEvent.click(screen.getByRole('button', { name: 'Trash 3 tickets' }));

  expect(mockApi.trashTickets).toHaveBeenCalledWith(
    expect.objectContaining({
      tickets: [
        { ref: 'AT-1', expected_revision: 'AT-1-x' },
        { ref: 'AT-2', expected_revision: 'AT-2-x' },
      ],
    }),
  );
});
