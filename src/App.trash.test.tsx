import { ticketsCrumb } from './test/appFixtures';
import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, vi } from 'vitest';
import { App } from './App';
import { type ForgeApi, type RefreshEvent, UncertainOutcome } from './api';
import type { Project, TicketListItem } from './generated/contracts';
import { invoke } from '@tauri-apps/api/core';
import { DraftGuardProvider } from './DraftGuard';
import { deferred } from './test/deferred';
import { atlas, beta, ticket, ticketDetails, lastDraftState, api, openLabels } from './test/appFixtures';
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

beforeEach(() => {
  vi.unstubAllGlobals();
  vi.mocked(invoke).mockImplementation(async (command) => (command === 'discover_work_group_parents' ? [] : undefined));
  localStorage.clear();
  document.documentElement.style.removeProperty('--interface-scale');
});

test('trash is separately previewed with exact scope and preserves the field draft', async () => {
  const mockApi = api([atlas], [ticket]);
  vi.mocked(mockApi.previewTrashTicket).mockResolvedValue({
    root: ticket,
    scope: {
      affected_refs: ['AT-1', 'AT-2'],
      removed_links: [{ blocker_ref: 'AT-9', dependent_ref: 'AT-1' }],
    },
    subtree_count: 2,
    removed_link_count: 1,
  });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1/ }));
  vi.mocked(mockApi.listTickets).mockResolvedValue({ tickets: [], next_cursor: null });
  const title = await screen.findByLabelText('Title');
  await userEvent.clear(title);
  await userEvent.type(title, 'My retained draft');
  await userEvent.click(screen.getByRole('button', { name: 'Move to trash' }));

  expect(await screen.findByText('2 tickets will move to trash.')).toBeVisible();
  expect(screen.getByText('1 dependency link will be permanently removed and is not restored later.')).toBeVisible();
  expect(screen.getByText('AT-9 → AT-1')).toBeVisible();
  expect(title).toHaveValue('My retained draft');

  await userEvent.click(screen.getByRole('button', { name: 'Confirm trash' }));
  await waitFor(() => expect(mockApi.trashTicket).toHaveBeenCalledTimes(1));
  const request = vi.mocked(mockApi.trashTicket).mock.calls[0][0];
  expect(request.expected_scope?.affected_refs).toEqual(['AT-1', 'AT-2']);
  expect(request.expected_scope?.removed_links).toEqual([{ blocker_ref: 'AT-9', dependent_ref: 'AT-1' }]);
  expect(request.request_key).toBeTruthy();
  expect(await screen.findByText('This ticket is in trash and cannot be edited.')).toBeVisible();
  expect(screen.queryByRole('button', { name: 'Save changes' })).not.toBeInTheDocument();
});

test('an external Trash transition keeps the open draft read-only and restoration requires conflict review', async () => {
  const mockApi = api([atlas], [ticket]);
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  const title = await screen.findByLabelText('Title');
  await userEvent.clear(title);
  await userEvent.type(title, 'Retained draft');
  vi.mocked(mockApi.getTicket).mockImplementation(async (_ref, includeTrash) => {
    if (!includeTrash) throw { code: 'ticket_trashed' };
    return { ...ticketDetails, trashed_at: '2026-09-21T00:00:00Z', revision: '2' };
  });
  act(() => notify({ status: 'invalidated', code: null, message: null }));
  expect(await screen.findByText('This ticket is in trash and cannot be edited.')).toBeVisible();
  expect(screen.queryByRole('button', { name: 'Save changes' })).not.toBeInTheDocument();
  vi.mocked(mockApi.getTicket).mockResolvedValue({ ...ticketDetails, revision: '3', title: 'Restored by CLI' });
  act(() => notify({ status: 'invalidated', code: null, message: null }));
  expect(await screen.findByText('Review refreshed ticket')).toBeVisible();
  expect(screen.getByLabelText('Title')).toHaveValue('Retained draft');
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
});

test('project settings does not expose Trash restoration', async () => {
  const mockApi = api([atlas], [ticket]);
  vi.mocked(mockApi.listTrashedTickets).mockResolvedValue({ tickets: [ticket], next_cursor: null });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Trash' }));
  await screen.findByRole('button', { name: /Map the terrain/ });
  await userEvent.click(screen.getByRole('button', { name: 'Project settings' }));
  expect(within(screen.getByRole('navigation', { name: 'Breadcrumb' })).getByText('Project settings')).toHaveAttribute(
    'aria-current',
    'page',
  );
  expect(screen.queryByRole('button', { name: 'Restore' })).not.toBeInTheDocument();
});

test('trash view is explicit and explains why trashed tickets cannot be edited', async () => {
  const trashed = { ...ticket, trashed_at: '2026-09-21T00:00:00Z', ready: false };
  const trashedDetails = { ...ticketDetails, ...trashed };
  const mockApi = api([atlas], []);
  vi.mocked(mockApi.listTrashedTickets).mockResolvedValue({ tickets: [trashed], next_cursor: null });
  vi.mocked(mockApi.getTicket).mockResolvedValue(trashedDetails);
  render(<App api={mockApi} />);

  await userEvent.click(await screen.findByRole('button', { name: 'Trash' }));
  expect(await screen.findByRole('button', { name: /AT-1/ })).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: /AT-1/ }));
  expect(await screen.findByText('This ticket is in trash and cannot be edited.')).toBeVisible();
  expect(screen.queryByRole('button', { name: 'Save changes' })).not.toBeInTheDocument();
  expect(mockApi.getTicket).toHaveBeenCalledWith('AT-1', true);
  // A read-only ticket has no editable title, so its page takes focus; the bar names it and returns to Trash.
  await waitFor(() => expect(screen.getByRole('article')).toHaveFocus());
  const bar = screen.getByRole('navigation', { name: 'Breadcrumb' });
  expect(within(bar).getByText('AT-1')).toHaveAttribute('aria-current', 'page');
  expect(within(bar).getByText('Trash', { selector: '.chip' })).toBeVisible();
  await userEvent.click(within(bar).getByRole('button', { name: 'Trash' }));
  await waitFor(() => expect(screen.getByRole('button', { name: /AT-1/ })).toHaveFocus());
});

test('a trashed ticket keeps its read-only fields and attachments in the sidebar, description and comments beside it', async () => {
  const trashed = { ...ticket, trashed_at: '2026-09-21T00:00:00Z', ready: false };
  const mockApi = api([atlas], []);
  vi.mocked(mockApi.listTrashedTickets).mockResolvedValue({ tickets: [trashed], next_cursor: null });
  vi.mocked(mockApi.getTicket).mockResolvedValue({ ...ticketDetails, ...trashed, description: 'Trashed body' });
  render(<App api={mockApi} />);

  await userEvent.click(await screen.findByRole('button', { name: 'Trash' }));
  await userEvent.click(await screen.findByRole('button', { name: /AT-1/ }));
  const sidebar = await screen.findByRole('complementary', { name: 'Ticket properties' });
  for (const term of ['Stage', 'Parent', 'Trashed', 'Labels']) expect(within(sidebar).getByText(term)).toBeVisible();
  expect(await within(sidebar).findByRole('region', { name: 'Attachments' })).toBe(sidebar.lastElementChild);
  const body = screen.getByText('Trashed body');
  expect(sidebar).not.toContainElement(body);
  expect(sidebar).not.toContainElement(screen.getByRole('region', { name: 'Comments' }));
  expect(
    screen.getByRole('heading', { level: 2 }).compareDocumentPosition(sidebar) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  expect(sidebar.compareDocumentPosition(body) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
});

test('changed trash membership rejects confirmation and presents refreshed exact scope', async () => {
  const mockApi = api([atlas], [ticket]);
  const first = {
    root: ticket,
    scope: { affected_refs: ['AT-1', 'AT-2'], removed_links: [] },
    subtree_count: 2,
    removed_link_count: 0,
  };
  const refreshed = {
    root: ticket,
    scope: { affected_refs: ['AT-1', 'AT-3'], removed_links: [] },
    subtree_count: 2,
    removed_link_count: 0,
  };
  vi.mocked(mockApi.previewTrashTicket).mockResolvedValueOnce(first).mockResolvedValueOnce(refreshed);
  vi.mocked(mockApi.trashTicket).mockRejectedValueOnce({
    code: 'revision_conflict',
    details: { current_revision: ticket.revision },
    message: 'The trash scope changed since it was previewed.',
  });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1/ }));
  await userEvent.click(await screen.findByRole('button', { name: 'Move to trash' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Confirm trash' }));

  expect(
    await screen.findByText(
      'The affected tickets or links changed. Review the refreshed scope before confirming again.',
    ),
  ).toBeVisible();
  expect(screen.getByText('Affected: AT-1, AT-3')).toBeVisible();
  expect(mockApi.trashTicket).toHaveBeenCalledTimes(1);
});

test('switching to trash clears active rows and disables active-only shortcuts while loading', async () => {
  const mockApi = api([atlas], [ticket]);
  const trashReads: Array<(page: { tickets: TicketListItem[]; next_cursor: null }) => void> = [];
  const resolveTrash = (page: { tickets: TicketListItem[]; next_cursor: null }) =>
    trashReads.forEach((resolve) => resolve(page));
  vi.mocked(mockApi.listTrashedTickets).mockImplementation(
    () =>
      new Promise((resolve) => {
        trashReads.push(resolve);
      }),
  );
  render(<App api={mockApi} />);
  expect(await screen.findByRole('button', { name: /AT-1/ })).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: 'Trash' }));
  expect(screen.queryByRole('button', { name: /AT-1/ })).not.toBeInTheDocument();
  await userEvent.keyboard('n');
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  resolveTrash({ tickets: [], next_cursor: null });
  expect(await screen.findByText('Trash is empty.')).toBeVisible();
});

test('restore reports missing ancestors and retains the explicit trash selection after failure', async () => {
  const parent = {
    ...ticket,
    ref: 'AT-1',
    title: 'Authentication',
    stage: 'done' as const,
    trashed_at: '2026-09-21T00:00:00Z',
    ready: false,
  };
  const child = {
    ...ticket,
    ref: 'AT-2',
    title: 'Password reset',
    parent_ref: 'AT-1',
    parent_title: 'Authentication',
    revision: 'revision-2',
    trashed_at: '2026-09-21T00:00:00Z',
    ready: false,
  };
  const leaf = {
    ...ticket,
    ref: 'AT-3',
    title: 'Email template',
    parent_ref: 'AT-2',
    parent_title: 'Password reset',
    revision: 'revision-3',
    trashed_at: '2026-09-21T00:00:00Z',
    ready: false,
  };
  const mockApi = api([atlas], []);
  vi.mocked(mockApi.listTrashedTickets).mockResolvedValue({ tickets: [parent, child, leaf], next_cursor: null });
  vi.mocked(mockApi.restoreTickets).mockRejectedValueOnce({
    code: 'domain_restriction',
    message: 'Restore the missing ancestors in the same selection.',
    details: {
      missing_ancestors: [
        { ref: 'AT-1', title: 'Authentication' },
        { ref: 'AT-2', title: 'Password reset' },
      ],
    },
  });
  render(<App api={mockApi} />);

  await userEvent.click(await screen.findByRole('button', { name: 'Trash' }));
  const leafSelection = await screen.findByRole('checkbox', { name: 'Select AT-3 Email template' });
  leafSelection.focus();
  await userEvent.keyboard(' ');
  const restore = screen.getByRole('button', { name: 'Restore' });
  restore.focus();
  await userEvent.keyboard('{Enter}');

  expect(await screen.findByText('AT-1 — Authentication')).toBeVisible();
  expect(screen.getByText('AT-2 — Password reset')).toBeVisible();
  expect(leafSelection).toBeChecked();
  expect(screen.getByRole('checkbox', { name: 'Select AT-2 Password reset' })).not.toBeChecked();
  expect(screen.getByRole('button', { name: 'Restore' })).toBeEnabled();
});

test('an omitted Trash row leaves the selected count and restore action available', async () => {
  const trashed = { ...ticket, trashed_at: '2026-09-21T00:00:00Z', ready: false };
  const mockApi = api([atlas], []);
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  let inTrash = [trashed];
  vi.mocked(mockApi.listTrashedTickets).mockImplementation(async () => ({ tickets: inTrash, next_cursor: null }));
  render(<App api={mockApi} />);

  await userEvent.click(await screen.findByRole('button', { name: 'Trash' }));
  await userEvent.click(await screen.findByRole('checkbox', { name: 'Select AT-1 Map the terrain' }));
  inTrash = [];
  act(() => notify({ status: 'invalidated', code: null, message: null }));
  await screen.findByText('Trash is empty.');
  await userEvent.click(screen.getByRole('button', { name: 'Restore' }));

  expect(await screen.findByText('Selected: AT-1')).toBeVisible();
  expect(screen.getByText('Affected: AT-1')).toBeVisible();
  expect(screen.queryByRole('button', { name: 'Restore' })).not.toBeInTheDocument();
});

test('uncertain restoration survives sections and Projects, protects native exit, and reconciles on explicit retry', async () => {
  const trashed = { ...ticket, trashed_at: '2026-09-21T00:00:00Z', ready: false };
  const restored = { ...ticket, revision: 'restored-revision' };
  const betaTrash = { ...trashed, ref: 'BT-1', project_prefix: 'BT', title: 'Beta ticket' };
  const mockApi = api([atlas, beta], []);
  let committed = false;
  vi.mocked(mockApi.listTrashedTickets).mockImplementation(async (prefix) => ({
    tickets: prefix === 'AT' ? (committed ? [] : [trashed]) : [betaTrash],
    next_cursor: null,
  }));
  vi.mocked(mockApi.listTickets).mockImplementation(async (prefix) => ({
    tickets: prefix === 'AT' && committed ? [restored] : [],
    next_cursor: null,
  }));
  vi.mocked(mockApi.restoreTickets)
    .mockRejectedValueOnce(new UncertainOutcome())
    .mockImplementationOnce(async () => {
      committed = true;
      return { tickets: [restored], selected_refs: ['AT-1'], affected_refs: ['AT-1'], changed: true, replayed: true };
    });
  render(
    <DraftGuardProvider>
      <App api={mockApi} />
    </DraftGuardProvider>,
  );

  await userEvent.click(await screen.findByRole('button', { name: 'Trash' }));
  const selection = await screen.findByRole('checkbox', { name: 'Select AT-1 Map the terrain' });
  expect(screen.queryByRole('button', { name: 'Restore' })).not.toBeInTheDocument();
  await userEvent.click(selection);
  await waitFor(() =>
    expect(lastDraftState()).toEqual({
      request: { hasDraft: false, uncertain: false, generation: expect.any(Number) },
    }),
  );
  await userEvent.click(screen.getByRole('button', { name: 'Restore' }));
  await screen.findByRole('button', { name: 'Retry same request' });
  expect(selection).toBeDisabled();
  await waitFor(() =>
    expect(lastDraftState()).toEqual({
      request: { hasDraft: false, uncertain: true, generation: expect.any(Number) },
    }),
  );
  await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
  await openLabels();
  await userEvent.click(screen.getByRole('button', { name: /Beta \(BT\)/ }));
  await userEvent.click(screen.getByRole('button', { name: 'Trash' }));
  const betaSelection = await screen.findByRole('checkbox', { name: 'Select BT-1 Beta ticket' });
  expect(betaSelection).toBeEnabled();
  expect(betaSelection).not.toBeChecked();
  await userEvent.click(betaSelection);
  expect(screen.queryByRole('button', { name: 'Retry same request' })).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: /Atlas \(AT\)/ }));
  await userEvent.click(screen.getByRole('button', { name: 'Trash' }));
  expect(await screen.findByRole('checkbox', { name: 'Select AT-1 Map the terrain' })).toBeChecked();
  expect(mockApi.restoreTickets).toHaveBeenCalledTimes(1);
  await userEvent.click(screen.getByRole('button', { name: 'Retry same request' }));
  expect(await screen.findByText('Selected: AT-1')).toBeVisible();
  expect(screen.getByText('Affected: AT-1')).toBeVisible();
  await screen.findByText('Trash is empty.');
  await waitFor(() =>
    expect(lastDraftState()).toEqual({
      request: { hasDraft: false, uncertain: false, generation: expect.any(Number) },
    }),
  );
  await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
  expect(await screen.findByRole('button', { name: /AT-1 Map the terrain/ })).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: /Beta \(BT\)/ }));
  expect(await screen.findByRole('checkbox', { name: 'Select BT-1 Beta ticket' })).toBeChecked();
});

test('hidden restoration completion leaves another Project draft and focus alone', async () => {
  const betaTicket = { ...ticket, ref: 'BT-1', project_prefix: 'BT', title: 'Beta ticket' };
  const trashed = { ...ticket, trashed_at: '2026-09-21T00:00:00Z', ready: false };
  const mockApi = api([atlas, beta]);
  let complete!: (value: Awaited<ReturnType<ForgeApi['restoreTickets']>>) => void;
  let committed = false;
  vi.mocked(mockApi.listTickets).mockImplementation(async (prefix) => ({
    tickets: prefix === 'BT' ? [betaTicket] : committed ? [ticket] : [],
    next_cursor: null,
  }));
  vi.mocked(mockApi.listTrashedTickets).mockImplementation(async () => ({
    tickets: committed ? [] : [trashed],
    next_cursor: null,
  }));
  vi.mocked(mockApi.getTicket).mockResolvedValue({ ...ticketDetails, ...betaTicket });
  vi.mocked(mockApi.restoreTickets).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        complete = resolve;
      }),
  );
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Trash' }));
  await userEvent.click(await screen.findByRole('checkbox', { name: 'Select AT-1 Map the terrain' }));
  await userEvent.click(screen.getByRole('button', { name: 'Restore' }));
  expect(screen.getByRole('button', { name: 'Restoring' })).toBeDisabled();
  await userEvent.click(screen.getByRole('button', { name: /Beta \(BT\)/ }));
  await userEvent.click(await screen.findByRole('button', { name: /BT-1 Beta ticket/ }));
  const title = await screen.findByRole('textbox', { name: 'Title' });
  await userEvent.type(title, ' draft');
  await act(async () => {
    committed = true;
    complete({ tickets: [ticket], selected_refs: ['AT-1'], affected_refs: ['AT-1'], changed: true, replayed: false });
  });
  expect(title).toHaveValue('Beta ticket draft');
  expect(title).toHaveFocus();
  expect(screen.getByRole('button', { name: 'Save changes' })).toBeEnabled();
  expect(screen.getByText('Restore completed.')).not.toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: /Atlas \(AT\)/ }));
  expect(await screen.findByText('Selected: AT-1')).toBeVisible();
  expect(screen.queryByRole('button', { name: 'Restore' })).not.toBeInTheDocument();
  await screen.findByText('Trash is empty.');
  await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
  expect(await screen.findByRole('button', { name: /AT-1 Map the terrain/ })).toBeVisible();
  expect(mockApi.restoreTickets).toHaveBeenCalledTimes(1);
});

test('archived Project Trash disables selection and hides restoration controls', async () => {
  const mockApi = api([{ ...atlas, archived: true }]);
  vi.mocked(mockApi.listTrashedTickets).mockResolvedValue({
    tickets: [{ ...ticket, trashed_at: '2026-09-21T00:00:00Z' }],
    next_cursor: null,
  });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Archived projects (1)' }));
  await userEvent.click(await screen.findByRole('button', { name: /Atlas \(AT\)/ }));
  await userEvent.click(await screen.findByRole('button', { name: 'Trash' }));
  expect(await screen.findByRole('checkbox', { name: 'Select AT-1 Map the terrain' })).toBeDisabled();
  expect(screen.queryByRole('button', { name: 'Restore' })).not.toBeInTheDocument();
  expect(mockApi.restoreTickets).not.toHaveBeenCalled();
});

test('uncertain Trash survives sections, another Ticket and Project, and native protection persists through read-only retry', async () => {
  const second = { ...ticket, ref: 'AT-2', title: 'Other ticket' };
  const betaTicket = { ...ticket, ref: 'BT-1', project_prefix: 'BT', title: 'Beta ticket' };
  const mockApi = api([atlas, beta], [ticket, second]);
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  vi.mocked(mockApi.listTickets).mockImplementation(async (prefix) => ({
    tickets: prefix === 'BT' ? [betaTicket] : [ticket, second],
    next_cursor: null,
  }));
  vi.mocked(mockApi.getTicket).mockImplementation(async (reference) => ({
    ...ticketDetails,
    ...(reference === 'BT-1' ? betaTicket : reference === 'AT-2' ? second : ticket),
  }));
  vi.mocked(mockApi.trashTicket).mockRejectedValueOnce(new UncertainOutcome());
  render(
    <DraftGuardProvider>
      <App api={mockApi} />
    </DraftGuardProvider>,
  );
  await userEvent.click(await screen.findByRole('button', { name: /AT-1/ }));
  await userEvent.click(await screen.findByRole('button', { name: 'Move to trash' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Confirm trash' }));

  expect(await screen.findByRole('button', { name: 'Retry same request' })).toBeVisible();
  await waitFor(() =>
    expect(lastDraftState()).toEqual({
      request: { hasDraft: false, uncertain: true, generation: expect.any(Number) },
    }),
  );
  expect(screen.getByRole('button', { name: 'Cancel' })).toBeDisabled();
  expect(ticketsCrumb()).toBeEnabled();
  const first = vi.mocked(mockApi.trashTicket).mock.calls[0][0];
  await userEvent.click(ticketsCrumb());
  await openLabels();
  expect(mockApi.trashTicket).toHaveBeenCalledTimes(1);
  await userEvent.click(screen.getByRole('button', { name: 'Project settings' }));
  await userEvent.click(screen.getByRole('button', { name: 'Trash' }));
  await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
  await userEvent.click(await screen.findByRole('button', { name: /AT-2 Other ticket/ }));
  await screen.findByRole('textbox', { name: 'Title' });
  expect(screen.queryByRole('button', { name: 'Retry same request' })).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: /Beta \(BT\)/ }));
  await userEvent.click(await screen.findByRole('button', { name: /BT-1 Beta ticket/ }));
  await userEvent.type(await screen.findByRole('textbox', { name: 'Title' }), ' draft');
  await waitFor(() =>
    expect(lastDraftState()).toEqual({
      request: { hasDraft: true, uncertain: true, generation: expect.any(Number) },
    }),
  );
  vi.mocked(mockApi.listProjects).mockResolvedValue([{ ...atlas, archived: true }, beta]);
  await act(async () => notify({ status: 'invalidated', code: null, message: null }));
  await userEvent.click(screen.getByRole('button', { name: 'Archived projects (1)' }));
  await userEvent.click(await screen.findByRole('button', { name: /Atlas \(AT\)/ }));
  await userEvent.click(ticketsCrumb());
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  expect(await screen.findByRole('button', { name: 'Retry same request' })).toBeEnabled();
  expect(screen.getByRole('textbox', { name: 'Title' })).toBeDisabled();
  expect(screen.queryByRole('button', { name: 'Save changes' })).not.toBeInTheDocument();
  expect(mockApi.trashTicket).toHaveBeenCalledOnce();
  let complete!: (value: Awaited<ReturnType<ForgeApi['trashTicket']>>) => void;
  vi.mocked(mockApi.trashTicket).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        complete = resolve;
      }),
  );
  await userEvent.click(screen.getByRole('button', { name: 'Retry same request' }));
  expect(screen.getByRole('button', { name: 'Moving to trash' })).toBeDisabled();
  await waitFor(() =>
    expect(lastDraftState()).toEqual({
      request: { hasDraft: true, uncertain: true, generation: expect.any(Number) },
    }),
  );
  expect(vi.mocked(mockApi.trashTicket).mock.calls[1][0]).toBe(first);
  await userEvent.click(screen.getByRole('button', { name: 'Active projects' }));
  await userEvent.click(screen.getByRole('button', { name: /Beta \(BT\)/ }));
  const title = await screen.findByRole('textbox', { name: 'Title' });
  title.focus();
  await act(async () =>
    complete({
      root: { ...ticket, trashed_at: '2026-09-21T00:00:00Z' },
      scope: first.expected_scope!,
      subtree_count: 1,
      removed_link_count: 0,
      changed: true,
      replayed: true,
    }),
  );
  expect(title).toHaveValue('Beta ticket draft');
  expect(title).toHaveFocus();
  await waitFor(() =>
    expect(lastDraftState()).toEqual({
      request: { hasDraft: true, uncertain: false, generation: expect.any(Number) },
    }),
  );
  expect(mockApi.trashTicket).toHaveBeenCalledTimes(2);
}, 30_000);

test('external Ticket Trash retains native uncertainty and retry from Trash resolves before read-only refresh recovery', async () => {
  const mockApi = api([atlas], [ticket]);
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  vi.mocked(mockApi.trashTicket).mockRejectedValueOnce(new UncertainOutcome());
  render(
    <DraftGuardProvider>
      <App api={mockApi} />
    </DraftGuardProvider>,
  );
  await userEvent.click(await screen.findByRole('button', { name: /AT-1/ }));
  await userEvent.type(await screen.findByRole('textbox', { name: 'Title' }), ' draft');
  await userEvent.click(screen.getByRole('button', { name: 'Move to trash' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Confirm trash' }));
  await screen.findByRole('button', { name: 'Retry same request' });
  const original = structuredClone(vi.mocked(mockApi.trashTicket).mock.calls[0][0]);
  const trashed = { ...ticket, trashed_at: '2026-09-21T00:00:00Z', revision: '2' };
  vi.mocked(mockApi.getTicket).mockResolvedValue({ ...ticketDetails, ...trashed });
  vi.mocked(mockApi.listTickets).mockResolvedValue({ tickets: [], next_cursor: null });
  vi.mocked(mockApi.listTrashedTickets).mockResolvedValue({ tickets: [trashed], next_cursor: null });
  await act(async () => notify({ status: 'invalidated', code: null, message: null }));
  expect(await screen.findByText('This ticket is in trash and cannot be edited.')).toBeVisible();
  expect(screen.getByRole('button', { name: 'Retry same request' })).toBeEnabled();
  await userEvent.click(
    within(screen.getByRole('navigation', { name: 'Atlas navigation' })).getByRole('button', { name: 'Trash' }),
  );
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  expect(await screen.findByRole('button', { name: 'Retry same request' })).toBeEnabled();
  await waitFor(() =>
    expect(lastDraftState()).toEqual({
      request: { hasDraft: true, uncertain: true, generation: expect.any(Number) },
    }),
  );
  vi.mocked(mockApi.listTrashedTickets).mockRejectedValueOnce(new Error('Read unavailable'));
  vi.mocked(mockApi.trashTicket).mockResolvedValueOnce({
    root: trashed,
    scope: original.expected_scope!,
    subtree_count: 1,
    removed_link_count: 0,
    changed: true,
    replayed: true,
  });
  await userEvent.click(screen.getByRole('button', { name: 'Retry same request' }));
  expect(await screen.findByText('This ticket view may be out of date.')).toBeVisible();
  await waitFor(() =>
    expect(lastDraftState()).toEqual({
      request: { hasDraft: true, uncertain: false, generation: expect.any(Number) },
    }),
  );
  expect(screen.queryByRole('button', { name: 'Retry same request' })).not.toBeInTheDocument();
  expect(vi.mocked(mockApi.trashTicket).mock.calls[1][0]).toEqual(original);
  await userEvent.click(screen.getByRole('button', { name: 'Retry refresh' }));
  await waitFor(() => expect(screen.queryByText('This ticket view may be out of date.')).not.toBeInTheDocument());
  expect(mockApi.trashTicket).toHaveBeenCalledTimes(2);
  vi.mocked(mockApi.getTicket).mockResolvedValue({ ...ticketDetails, revision: '3' });
  await act(async () => notify({ status: 'invalidated', code: null, message: null }));
  expect(await screen.findByText('Review refreshed ticket')).toBeVisible();
  expect(screen.getByRole('textbox', { name: 'Title' })).toHaveValue('Map the terrain draft');
  expect(screen.queryByRole('button', { name: 'Confirm trash' })).not.toBeInTheDocument();
});

test('archive recovery and native protection survive archived presentation replacement during the initial send', async () => {
  const mockApi = api([atlas, beta]);
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  let reject!: (error: unknown) => void;
  vi.mocked(mockApi.archiveProject).mockImplementationOnce(
    () =>
      new Promise((_, no) => {
        reject = no;
      }),
  );
  render(
    <DraftGuardProvider>
      <App api={mockApi} />
    </DraftGuardProvider>,
  );
  await userEvent.click(await screen.findByRole('button', { name: 'Project settings' }));
  await userEvent.click(screen.getByRole('button', { name: 'Archive' }));
  await userEvent.click(screen.getByRole('button', { name: 'Archive project' }));
  await userEvent.click(screen.getByRole('button', { name: 'Confirm archive' }));
  await waitFor(() =>
    expect(lastDraftState()).toEqual({
      request: { hasDraft: false, uncertain: true, generation: expect.any(Number) },
    }),
  );
  const original = vi.mocked(mockApi.archiveProject).mock.calls[0][0];
  vi.mocked(mockApi.listProjects).mockResolvedValue([{ ...atlas, archived: true, revision: 'external' }, beta]);
  await act(async () => notify({ status: 'invalidated', code: null, message: null }));
  expect(await screen.findByText('Read-only archived project')).toBeVisible();
  expect(screen.getByRole('button', { name: 'Restore project' })).toBeDisabled();
  await act(async () => reject(new UncertainOutcome()));
  expect(await screen.findByText(/Archive request:/)).toBeVisible();
  expect(lastDraftState()).toEqual({
    request: { hasDraft: false, uncertain: true, generation: expect.any(Number) },
  });
  await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
  await userEvent.click(screen.getByRole('button', { name: 'Project settings' }));
  await userEvent.click(screen.getByRole('button', { name: 'Retry same request' }));
  expect(vi.mocked(mockApi.archiveProject).mock.calls[1][0]).toEqual(original);
  expect(mockApi.restoreProject).not.toHaveBeenCalled();
  await waitFor(() =>
    expect(lastDraftState()).toEqual({
      request: { hasDraft: false, uncertain: false, generation: expect.any(Number) },
    }),
  );
});

test.each([
  { kind: 'archive', replaceWhileSending: false },
  { kind: 'restore', replaceWhileSending: true },
  { kind: 'restore', replaceWhileSending: false },
] as const)(
  '$kind recovery survives opposite presentation while sending=$replaceWhileSending, navigation and hidden confirmation preserve another Project draft and focus',
  async ({ kind, replaceWhileSending }) => {
    const initial = { ...atlas, archived: kind === 'restore' };
    const external = { ...atlas, archived: kind === 'archive', revision: 'external' };
    const mockApi = api([initial, beta]);
    const betaTicket = { ...ticket, ref: 'BT-1', project_prefix: 'BT', title: 'Beta work' };
    vi.mocked(mockApi.listTickets).mockImplementation(async (prefix) => ({
      tickets: prefix === 'BT' ? [betaTicket] : [],
      next_cursor: null,
    }));
    vi.mocked(mockApi.getTicket).mockResolvedValue({ ...ticketDetails, ...betaTicket });
    let notify!: (event: RefreshEvent) => void;
    vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
      notify = listener;
      return () => {};
    });
    const mutation = vi.mocked(kind === 'archive' ? mockApi.archiveProject : mockApi.restoreProject);
    const first = deferred<Awaited<ReturnType<ForgeApi['archiveProject']>>>();
    const retry = deferred<Awaited<ReturnType<ForgeApi['archiveProject']>>>();
    mutation.mockImplementationOnce(() => first.promise).mockImplementationOnce(() => retry.promise);
    render(
      <DraftGuardProvider>
        <App api={mockApi} />
      </DraftGuardProvider>,
    );
    await screen.findByRole('button', { name: 'Project settings' });
    if (kind === 'restore') {
      await userEvent.click(screen.getByRole('button', { name: 'Archived projects (1)' }));
      await userEvent.click(screen.getByRole('button', { name: /Atlas \(AT\)/ }));
      await userEvent.click(screen.getByRole('button', { name: 'Restore project' }));
    } else {
      await userEvent.click(screen.getByRole('button', { name: 'Project settings' }));
      await userEvent.click(screen.getByRole('button', { name: 'Archive' }));
      await userEvent.click(screen.getByRole('button', { name: 'Archive project' }));
      await userEvent.click(screen.getByRole('button', { name: 'Confirm archive' }));
    }
    const original = mutation.mock.calls[0][0];
    if (!replaceWhileSending) await act(async () => first.reject(new UncertainOutcome()));
    vi.mocked(mockApi.listProjects).mockResolvedValue([external, beta]);
    await act(async () => notify({ status: 'invalidated', code: null, message: null }));
    if (replaceWhileSending) await act(async () => first.reject(new UncertainOutcome()));
    await userEvent.click(screen.getByRole('button', { name: 'Project settings' }));
    await userEvent.click(screen.getByRole('button', { name: 'Archive' }));
    expect(await screen.findByText(kind === 'archive' ? /Archive request:/ : /Restore request:/)).toBeVisible();
    expect(
      screen.getByRole('button', { name: kind === 'archive' ? 'Restore project' : 'Archive project' }),
    ).toBeDisabled();
    for (let i = 0; i < 2; i++) {
      await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
      await openLabels();
      await userEvent.click(screen.getByRole('button', { name: 'Archive' }));
    }
    if (screen.queryByRole('button', { name: 'Active projects' }))
      await userEvent.click(screen.getByRole('button', { name: 'Active projects' }));
    await userEvent.click(screen.getByRole('button', { name: /Beta \(BT\)/ }));
    await userEvent.click(await screen.findByRole('button', { name: /BT-1 Beta work/ }));
    const title = await screen.findByRole('textbox', { name: 'Title' });
    await userEvent.type(title, ' retained');
    expect(title).toHaveFocus();
    expect(mutation).toHaveBeenCalledTimes(1);
    await waitFor(() =>
      expect(lastDraftState()).toEqual({
        request: { hasDraft: true, uncertain: true, generation: expect.any(Number) },
      }),
    );
    await userEvent.click(
      screen.getByRole('button', {
        name: external.archived ? 'Archived projects (1)' : 'Atlas (AT), 0 unfinished tickets',
      }),
    );
    if (external.archived) await userEvent.click(screen.getByRole('button', { name: /Atlas \(AT\)/ }));
    await userEvent.click(screen.getByRole('button', { name: 'Project settings' }));
    await userEvent.click(screen.getByRole('button', { name: 'Retry same request' }));
    expect(mutation.mock.calls[1][0]).toEqual(original);
    if (screen.queryByRole('button', { name: 'Active projects' }))
      await userEvent.click(screen.getByRole('button', { name: 'Active projects' }));
    await userEvent.click(screen.getByRole('button', { name: /Beta \(BT\)/ }));
    await userEvent.click(title);
    await act(async () => retry.resolve({ project: initial, changed: true }));
    expect(title).toHaveValue('Beta work retained');
    expect(title).toHaveFocus();
    expect(screen.getByRole('textbox', { name: 'Title' })).toBe(title);
    expect(screen.getByRole('button', { name: /Beta \(BT\)/ })).toHaveAttribute('aria-current', 'true');
    await waitFor(() =>
      expect(lastDraftState()).toEqual({
        request: { hasDraft: true, uncertain: false, generation: expect.any(Number) },
      }),
    );
    expect(mutation).toHaveBeenCalledTimes(2);
  },
);

test('confirmed archive with unavailable current state retains the view, releases native protection, and Retry refresh never writes', async () => {
  const mockApi = api([atlas, beta]);
  const read = deferred<Project[]>();
  vi.mocked(mockApi.listProjects)
    .mockResolvedValueOnce([atlas, beta])
    .mockImplementationOnce(() => read.promise)
    .mockRejectedValueOnce(new Error('Still unavailable.'))
    .mockResolvedValue([{ ...atlas, archived: true, revision: 'current' }, beta]);
  render(
    <DraftGuardProvider>
      <App api={mockApi} />
    </DraftGuardProvider>,
  );
  await userEvent.click(await screen.findByRole('button', { name: 'Project settings' }));
  await userEvent.click(screen.getByRole('button', { name: 'Archive' }));
  await userEvent.click(screen.getByRole('button', { name: 'Archive project' }));
  await userEvent.click(screen.getByRole('button', { name: 'Confirm archive' }));
  expect(await screen.findByText(/Archive confirmed/)).toBeVisible();
  expect(screen.getByRole('button', { name: 'Archive project' })).toBeDisabled();
  expect(screen.queryByText('Read-only archived project')).not.toBeInTheDocument();
  await act(async () => read.reject(new Error('Unavailable.')));
  const settings = screen.getByRole('button', { name: 'Archive project' }).closest('section')!;
  expect(within(settings).getByText(/current project state is unavailable/)).toBeVisible();
  expect(screen.queryByRole('button', { name: 'Retry same request' })).not.toBeInTheDocument();
  await waitFor(() =>
    expect(lastDraftState()).toEqual({
      request: { hasDraft: false, uncertain: false, generation: expect.any(Number) },
    }),
  );
  await userEvent.click(within(settings).getByRole('button', { name: 'Retry refresh' }));
  expect(within(settings).getByText(/current project state is unavailable/)).toBeVisible();
  expect(screen.getByRole('button', { name: 'Archive project' })).toBeDisabled();
  await userEvent.click(screen.getByRole('button', { name: /Beta \(BT\)/ }));
  await userEvent.click(screen.getByRole('button', { name: /Atlas \(AT\)/ }));
  await userEvent.click(screen.getByRole('button', { name: 'Project settings' }));
  await userEvent.click(screen.getByRole('button', { name: 'Archive' }));
  await userEvent.click(within(settings).getByRole('button', { name: 'Retry refresh' }));
  expect(await screen.findByText('Read-only archived project')).toBeVisible();
  expect(screen.getByRole('button', { name: 'Restore project' })).toBeEnabled();
  expect(mockApi.archiveProject).toHaveBeenCalledTimes(1);
  expect(mockApi.restoreProject).not.toHaveBeenCalled();
});

test('Trash has no title; selecting a ticket shows Restore and Clear in the Breadcrumb bar', async () => {
  const trashed = { ...ticket, trashed_at: '2026-09-21T00:00:00Z', ready: false };
  const mockApi = api([atlas], []);
  vi.mocked(mockApi.listTrashedTickets).mockResolvedValue({ tickets: [trashed], next_cursor: null });
  render(<App api={mockApi} />);

  await userEvent.click(await screen.findByRole('button', { name: 'Trash' }));
  await userEvent.click(await screen.findByRole('checkbox', { name: 'Select AT-1 Map the terrain' }));
  const bar = screen.getByRole('navigation', { name: 'Breadcrumb' });
  expect(within(bar).getByText('Trash')).toHaveAttribute('aria-current', 'page');
  expect(screen.queryByRole('heading', { name: 'Trash' })).toBeNull();
  expect(within(bar).getByText('1 selected')).toBeVisible();
  expect(within(bar).getByRole('button', { name: 'Restore' })).toBeVisible();
  expect(within(bar).getByRole('button', { name: /Clear/ })).toBeVisible();
});

test('trashing the open ticket switches its trail to Trash without ancestors', async () => {
  const child = ticket;
  const mockApi = api([atlas], [child]);
  vi.mocked(mockApi.getTicket).mockResolvedValue({ ...ticketDetails, parent_ref: 'AT-9', ancestor_refs: ['AT-9'] });
  vi.mocked(mockApi.previewTrashTicket).mockResolvedValue({
    root: child,
    scope: { affected_refs: ['AT-1'], removed_links: [] },
    subtree_count: 1,
    removed_link_count: 0,
  });
  vi.mocked(mockApi.trashTicket).mockResolvedValue({
    root: { ...child, trashed_at: '2026-09-21T00:00:00Z' },
    scope: { affected_refs: ['AT-1'], removed_links: [] },
  } as never);
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1/ }));
  const bar = screen.getByRole('navigation', { name: 'Breadcrumb' });
  expect(await within(bar).findByRole('button', { name: 'AT-9' })).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: 'Move to trash' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Confirm trash' }));
  expect(await screen.findByText('This ticket is in trash and cannot be edited.')).toBeVisible();
  expect(within(bar).getByRole('button', { name: 'Trash' })).toBeVisible();
  expect(within(bar).getByText('Trash', { selector: '.chip' })).toBeVisible();
  expect(within(bar).queryByRole('button', { name: 'AT-9' })).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: /^Back/ })).not.toBeInTheDocument();

  await userEvent.keyboard('{Escape}');
  expect(within(bar).getByText('Tickets')).toHaveAttribute('aria-current', 'page');
});

test('the Trash crumb of a ticket trashed while open opens the Trash list', async () => {
  const mockApi = api([atlas], [ticket]);
  vi.mocked(mockApi.previewTrashTicket).mockResolvedValue({
    root: ticket,
    scope: { affected_refs: ['AT-1'], removed_links: [] },
    subtree_count: 1,
    removed_link_count: 0,
  });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1/ }));
  await userEvent.click(await screen.findByRole('button', { name: 'Move to trash' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Confirm trash' }));
  await screen.findByText('This ticket is in trash and cannot be edited.');
  const bar = screen.getByRole('navigation', { name: 'Breadcrumb' });
  await userEvent.click(within(bar).getByRole('button', { name: 'Trash' }));
  expect(within(bar).getByText('Trash')).toHaveAttribute('aria-current', 'page');
  expect(screen.getByText('This ticket is in trash and cannot be edited.')).not.toBeVisible();
});
