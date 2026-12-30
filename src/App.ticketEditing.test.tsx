import { ticketsCrumb } from './test/appFixtures';
import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, vi } from 'vitest';
import { App } from './App';
import { UncertainOutcome } from './api';
import type { DependencyMutation, Project, TicketDetails, TicketListItem } from './generated/contracts';
import { invoke } from '@tauri-apps/api/core';
import { DraftGuardProvider } from './DraftGuard';
import { atlas, ticket, ticketDetails, lastDraftState, api, linkBlocker } from './test/appFixtures';
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

beforeEach(() => {
  vi.unstubAllGlobals();
  vi.mocked(invoke).mockImplementation(async (command) => (command === 'discover_work_group_parents' ? [] : undefined));
  localStorage.clear();
  document.documentElement.style.removeProperty('--interface-scale');
});

test('ticket capture renders the committed ticket in the list', async () => {
  const mockApi = api([atlas]);
  render(<App api={mockApi} />);
  await screen.findByText('No tickets yet.');
  vi.mocked(mockApi.listTickets).mockResolvedValue({ tickets: [ticket], next_cursor: null });
  await userEvent.keyboard('n');
  const dialog = screen.getByRole('dialog', { name: 'New ticket' });
  await userEvent.type(within(dialog).getByLabelText('Title'), 'Map the terrain');
  await userEvent.selectOptions(within(dialog).getByLabelText('Stage'), 'to-do');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Create ticket' }));

  await waitFor(() => expect(mockApi.createTicket).toHaveBeenCalledTimes(1));
  expect(await screen.findByRole('button', { name: /Map the terrain/ })).toBeVisible();
});

test('ticket capture can commit an optional Markdown description atomically', async () => {
  const mockApi = api([atlas]);
  render(<App api={mockApi} />);
  await screen.findByText('No tickets yet.');
  await userEvent.keyboard('n');
  const dialog = screen.getByRole('dialog', { name: 'New ticket' });
  await userEvent.type(within(dialog).getByLabelText('Title'), 'Document the route');
  await userEvent.click(within(dialog).getByText('More options'));
  await userEvent.type(within(dialog).getByLabelText('Description Markdown'), 'Steps\n\n- one\n- two');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Create ticket' }));

  expect(mockApi.createTicket).toHaveBeenCalledWith(expect.objectContaining({ description: 'Steps\n\n- one\n- two' }));
});

test('Shift+N captures a subticket beneath the selected ticket', async () => {
  const mockApi = api([atlas], [ticket]);
  render(<App api={mockApi} />);
  const row = await screen.findByRole('button', { name: /Map the terrain/ });
  row.focus();
  await userEvent.keyboard('{Shift>}n{/Shift}');
  const dialog = screen.getByRole('dialog', { name: 'New ticket' });
  expect(within(dialog).getByLabelText('Parent ticket')).toHaveValue('AT-1');
  await userEvent.type(within(dialog).getByLabelText('Title'), 'Survey the ridge');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Create ticket' }));
  expect(mockApi.createTicket).toHaveBeenCalledWith(expect.objectContaining({ parent_ref: 'AT-1' }));
});

test('parent selection is saved atomically with other ticket fields', async () => {
  const parent = { ...ticket, ref: 'AT-2', title: 'Parent candidate' };
  const mockApi = api([atlas], [ticket, parent]);
  const moved = {
    ...ticket,
    title: 'Moved child',
    parent_ref: 'AT-2',
    parent_title: parent.title,
    revision: 'ticket-revision-2',
  };
  vi.mocked(mockApi.updateTicket).mockResolvedValue({
    ticket: moved,
    description: null,
    changed: true,
    replayed: false,
  });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  vi.mocked(mockApi.listTickets).mockResolvedValue({
    tickets: [moved, { ...parent, direct_subticket_count: 1 }],
    next_cursor: null,
  });
  await userEvent.clear(await screen.findByLabelText('Title'));
  await userEvent.type(screen.getByLabelText('Title'), 'Moved child');
  await userEvent.selectOptions(screen.getByLabelText('Parent ticket'), 'AT-2');
  await userEvent.click(screen.getByRole('button', { name: 'Save changes' }));
  await userEvent.click(await waitFor(() => ticketsCrumb()));
  expect(screen.getByRole('button', { name: /Parent candidate.*1 subticket/ })).toBeVisible();
  expect(screen.getByRole('button', { name: /Moved child.*Parent candidate/ })).toBeVisible();
});

test('subticket links expose their stage and numeric unmet-blocker signal', async () => {
  const child = {
    ...ticket,
    ref: 'AT-2',
    title: 'Waiting child',
    stage: 'in-progress' as const,
    parent_ref: ticket.ref,
    parent_title: ticket.title,
    blocked: true,
    ready: false,
  };
  const mockApi = api([atlas], [ticket, child]);
  vi.mocked(mockApi.getTicket).mockResolvedValue({ ...ticketDetails, direct_subticket_count: 1 });
  vi.mocked(mockApi.ticketBlockerCounts).mockResolvedValue({ 'AT-2': 2 });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /^AT-1 Map the terrain/ }));
  const link = screen.getByRole('button', { name: 'AT-2 Waiting child · In-progress · Blocked by 2' });
  expect(within(link).getByText('Blocked · 2')).toHaveClass('chip', 'warning');
});

test('breadcrumbs navigate ancestors and nested subtickets sort siblings without flattening them', async () => {
  const root = { ...ticket, ref: 'AT-1', title: 'Root', stage: 'done' as const, direct_subticket_count: 3 };
  const beta = {
    ...ticket,
    ref: 'AT-2',
    title: 'alpha',
    stage: 'in-progress' as const,
    parent_ref: 'AT-1',
    parent_title: 'Root',
    created_at: '2026-09-20T01:00:00Z',
    updated_at: '2026-09-20T03:00:00Z',
  };
  const alpha = {
    ...ticket,
    ref: 'AT-3',
    title: 'Beta',
    stage: 'backlog' as const,
    parent_ref: 'AT-1',
    parent_title: 'Root',
    direct_subticket_count: 1,
    created_at: '2026-09-20T02:00:00Z',
    updated_at: '2026-09-20T02:00:00Z',
  };
  const nested = { ...ticket, ref: 'AT-4', title: 'Nested', parent_ref: 'AT-3', parent_title: 'Beta' };
  const gamma = {
    ...ticket,
    ref: 'AT-15',
    title: 'bETA',
    stage: 'backlog' as const,
    parent_ref: 'AT-1',
    parent_title: 'Root',
    created_at: alpha.created_at,
    updated_at: alpha.updated_at,
  };
  const mockApi = api([atlas], [root, beta, alpha, nested, gamma]);
  vi.mocked(mockApi.getTicket).mockImplementation(async (reference) => ({
    ...ticketDetails,
    ...({ 'AT-1': root, 'AT-2': beta, 'AT-3': alpha, 'AT-4': nested, 'AT-15': gamma }[reference] ?? root),
    ancestor_refs: reference === 'AT-4' ? ['AT-1', 'AT-3'] : [],
  }));
  render(<App api={mockApi} />);

  expect(await screen.findByRole('button', { name: /alpha/ })).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: /^Done 1$/ }));
  await userEvent.click(screen.getByRole('button', { name: /^AT-1 Root/ }));
  const defaultTree = document.querySelector('.subticket-tree')!;
  expect(
    within(defaultTree as HTMLElement)
      .getAllByRole('button')
      .map((button) => button.getAttribute('aria-label')),
  ).toEqual([
    expect.stringMatching(/^AT-15 bETA/),
    expect.stringMatching(/^AT-3 Beta/),
    expect.stringMatching(/^AT-4 Nested/),
    expect.stringMatching(/^AT-2 alpha/),
  ]);
  const topLevelRefs = () =>
    Array.from(document.querySelector('.subticket-tree')!.children).map(
      (item) => item.querySelector(':scope > button')?.getAttribute('aria-label')?.split(' ')[0],
    );
  const sortCases: Array<[string, string, string[]]> = [
    ['created', 'asc', ['AT-2', 'AT-3', 'AT-15']],
    ['created', 'desc', ['AT-15', 'AT-3', 'AT-2']],
    ['updated', 'asc', ['AT-3', 'AT-15', 'AT-2']],
    ['updated', 'desc', ['AT-2', 'AT-15', 'AT-3']],
    ['title', 'asc', ['AT-2', 'AT-3', 'AT-15']],
    ['title', 'desc', ['AT-15', 'AT-3', 'AT-2']],
    ['stage', 'asc', ['AT-3', 'AT-15', 'AT-2']],
    ['stage', 'desc', ['AT-2', 'AT-15', 'AT-3']],
  ];
  await userEvent.click(screen.getByLabelText('Subticket sorting'));
  for (const [field, direction, expected] of sortCases) {
    await userEvent.selectOptions(screen.getByLabelText('Sort subtickets by'), field);
    await userEvent.selectOptions(screen.getByLabelText('Sort direction'), direction);
    expect(topLevelRefs()).toEqual(expected);
  }
  const tree = document.querySelector('.subticket-tree')!;
  expect(within(tree as HTMLElement).getByRole('button', { name: /Nested/ })).toBeVisible();

  await userEvent.click(within(tree as HTMLElement).getByRole('button', { name: /Nested/ }));
  const bar = await screen.findByRole('navigation', { name: 'Breadcrumb' });
  await waitFor(() => expect(within(bar).getByText('AT-4')).toHaveAttribute('aria-current', 'page'));
  expect(within(bar).getByRole('button', { name: /^AT-3 Beta/ })).toBeVisible();
  expect(within(bar).getByRole('button', { name: 'Tickets' })).toBeVisible();
  for (const name of ['Back to tickets', 'Close ticket', 'New subticket'])
    expect(screen.queryByRole('button', { name })).not.toBeInTheDocument();
  expect(screen.queryByRole('heading', { name: 'All tickets' })).not.toBeInTheDocument();
  expect(screen.queryByRole('textbox', { name: 'Search tickets' })).not.toBeInTheDocument();
  await userEvent.click(within(bar).getByRole('button', { name: /^AT-1/ }));
  expect(mockApi.getTicket).toHaveBeenLastCalledWith('AT-1');
});

test('replayed subticket capture refreshes authoritative counts without double incrementing', async () => {
  const parent = { ...ticket, title: 'Parent', direct_subticket_count: 0 };
  const child = { ...ticket, ref: 'AT-2', title: 'Child', parent_ref: 'AT-1', parent_title: 'Parent' };
  const refreshedParent = { ...parent, direct_subticket_count: 1 };
  const mockApi = api([atlas], [parent]);
  vi.mocked(mockApi.createTicket)
    .mockRejectedValueOnce(new UncertainOutcome())
    .mockResolvedValueOnce({ ticket: child, replayed: true });
  render(<App api={mockApi} />);
  await screen.findByRole('button', { name: /Parent/ });
  vi.mocked(mockApi.listTickets).mockResolvedValue({ tickets: [child, refreshedParent], next_cursor: null });
  await userEvent.keyboard('n');
  const dialog = screen.getByRole('dialog', { name: 'New ticket' });
  await userEvent.type(within(dialog).getByLabelText('Title'), 'Child');
  await userEvent.click(within(dialog).getByText('More options'));
  await userEvent.selectOptions(within(dialog).getByLabelText('Parent ticket'), 'AT-1');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Create ticket' }));
  await within(dialog).findByText('Outcome not confirmed');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Retry same request' }));

  await waitFor(() => expect(screen.getByRole('button', { name: /Parent.*1 subticket/ })).toBeVisible());
  expect(screen.queryByRole('button', { name: /Parent.*2 subtickets/ })).not.toBeInTheDocument();
});

test('ticket rows support arrow navigation, Enter read, and Escape focus return', async () => {
  const second = { ...ticket, ref: 'AT-2', title: 'Second ticket', created_at: '2026-09-19T00:00:00Z' };
  const mockApi = api([atlas], [ticket, second]);
  vi.mocked(mockApi.getTicket).mockResolvedValue({ ...ticketDetails, ...second });
  render(<App api={mockApi} />);
  const first = await screen.findByRole('button', { name: /Map the terrain/ });
  first.focus();
  await userEvent.keyboard('{ArrowDown}{Enter}');

  expect(await screen.findByRole('heading', { name: 'Second ticket' })).toBeVisible();
  expect(mockApi.getTicket).toHaveBeenCalledWith('AT-2');
  await userEvent.keyboard('{Escape}');
  await waitFor(() => expect(screen.getByRole('button', { name: /Second ticket/ })).toHaveFocus());
});

test('Ticket drafts survive Back and the keyboard Save command is wired', async () => {
  const mockApi = api([atlas], [ticket]);
  const saved = { ...ticket, title: 'Chart the terrain', revision: 'ticket-revision-2' };
  vi.mocked(mockApi.updateTicket).mockResolvedValue({
    ticket: saved,
    description: null,
    changed: true,
    replayed: false,
  });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  const title = await screen.findByLabelText('Title');
  await userEvent.clear(title);
  await userEvent.type(title, 'Chart the terrain');
  expect(screen.getByText('Unsaved changes')).toBeVisible();
  expect(mockApi.updateTicket).not.toHaveBeenCalled();

  await userEvent.click(ticketsCrumb());
  await userEvent.click(screen.getByRole('button', { name: /Map the terrain/ }));
  expect(await screen.findByLabelText('Title')).toHaveValue('Chart the terrain');
  await userEvent.keyboard('{Meta>}{Enter}{/Meta}');

  await waitFor(() => expect(mockApi.updateTicket).toHaveBeenCalledTimes(1));
  expect(await screen.findByText('Saved')).toBeVisible();
});

test('conflict review renders current context and wires Keep my edited fields', async () => {
  const mockApi = api([atlas], [ticket]);
  const current = {
    ...ticket,
    title: 'Someone else title',
    stage: 'in-progress' as const,
    parent_ref: 'AT-2',
    parent_title: 'Current parent',
    revision: 'ticket-revision-2',
  };
  vi.mocked(mockApi.updateTicket).mockRejectedValueOnce({
    code: 'revision_conflict',
    message: 'The ticket changed since it was loaded.',
    details: { current_revision: current.revision, current },
  });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  await userEvent.clear(await screen.findByLabelText('Title'));
  await userEvent.type(screen.getByLabelText('Title'), 'My title');
  await userEvent.click(screen.getByRole('button', { name: 'Save changes' }));

  const conflictReview = (await screen.findByText('Review current ticket')).closest('.conflict-review') as HTMLElement;
  expect(within(conflictReview).getByText('Someone else title')).toBeVisible();
  expect(within(conflictReview).getByText('AT-2')).toBeVisible();
  expect(screen.getByRole('button', { name: 'Save changes' })).toBeDisabled();
  await userEvent.click(screen.getByRole('button', { name: 'Keep my edited fields' }));
  expect(screen.getByLabelText('Stage')).toHaveValue('in-progress');
  expect(screen.queryByText('Review current ticket')).not.toBeInTheDocument();
});

test('discarding a conflict adopts the latest ticket in the list', async () => {
  const mockApi = api([atlas], [ticket]);
  const current = { ...ticket, title: 'Current title', stage: 'in-progress' as const, revision: 'ticket-revision-2' };
  vi.mocked(mockApi.updateTicket).mockRejectedValue({
    code: 'revision_conflict',
    message: 'stale',
    details: { current_revision: current.revision, current },
  });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  vi.mocked(mockApi.listTickets).mockResolvedValue({ tickets: [current], next_cursor: null });
  await userEvent.clear(await screen.findByLabelText('Title'));
  await userEvent.type(screen.getByLabelText('Title'), 'My title');
  await userEvent.click(screen.getByRole('button', { name: 'Save changes' }));
  await screen.findByText('Review current ticket');
  await userEvent.click(screen.getByRole('button', { name: 'Discard' }));
  await userEvent.click(ticketsCrumb());
  expect(screen.getByRole('button', { name: /Current title/ })).toBeVisible();
});

test('adding a blocker preserves a field draft and requires review before Save', async () => {
  const blocker: TicketListItem = {
    ...ticket,
    ref: 'AT-2',
    title: 'Required first',
    stage: 'in-progress',
    ready: false,
    revision: 'blocker-revision-1',
  };
  const dependentAfter = { ...ticket, blocked: true, ready: false, revision: 'ticket-revision-2' };
  const blockerAfter = { ...blocker, revision: 'blocker-revision-2' };
  const latest: TicketDetails = {
    ...ticketDetails,
    ...dependentAfter,
    blocker_refs: ['AT-2'],
    unmet_blocker_refs: ['AT-2'],
  };
  const mockApi = api([atlas], [ticket, blocker]);
  vi.mocked(mockApi.getTicket).mockResolvedValueOnce(ticketDetails).mockResolvedValueOnce(latest);
  vi.mocked(mockApi.addDependency).mockResolvedValue({
    blocker: blockerAfter,
    dependent: dependentAfter,
    changed: true,
    replayed: false,
  });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  const title = await screen.findByLabelText('Title');
  await userEvent.clear(title);
  await userEvent.type(title, 'Draft title');
  await linkBlocker('AT-2');

  expect(mockApi.addDependency).toHaveBeenCalledWith({
    request_key: expect.any(String),
    blocker_ref: 'AT-2',
    dependent_ref: 'AT-1',
    expected_blocker_revision: 'blocker-revision-1',
    expected_dependent_revision: 'ticket-revision-1',
  });
  expect(await screen.findByText('Review refreshed ticket')).toBeVisible();
  expect(title).toHaveValue('Draft title');
  expect(screen.getByRole('button', { name: 'Save changes' })).toBeDisabled();
  expect(screen.getByRole('button', { name: /AT-2.*Required first/ })).toBeVisible();

  await userEvent.click(screen.getByRole('button', { name: 'Keep my edited fields' }));
  expect(screen.queryByText('Review refreshed ticket')).not.toBeInTheDocument();
});

test('ticket header opens contextual capture and cancellation returns to its action without losing the draft', async () => {
  render(<App api={api([atlas], [ticket])} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Title' }), ' draft');
  const add = screen.getByRole('button', { name: 'Add subticket' });
  await userEvent.click(add);
  const dialog = screen.getByRole('dialog');
  expect(within(dialog).getByRole('combobox', { name: 'Parent ticket' })).toHaveValue('AT-1');
  expect(within(dialog).getByRole('textbox', { name: 'Title' })).toHaveFocus();
  await userEvent.keyboard('{Escape}');
  expect(add).toHaveFocus();
  expect(screen.getByRole('textbox', { name: 'Title' })).toHaveValue('Map the terrain draft');
});

test('relationship pickers open on demand, dismiss to their trigger, and leave the ticket draft untouched', async () => {
  render(<App api={api([atlas], [ticket])} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Title' }), ' draft');
  expect(screen.queryByRole('combobox', { name: 'Add blocker' })).not.toBeInTheDocument();
  const add = screen.getByRole('button', { name: 'Add blocker' });
  await userEvent.click(add);
  expect(screen.getByRole('combobox', { name: 'Add blocker' })).toHaveFocus();
  await userEvent.keyboard('{Escape}');
  expect(screen.queryByRole('combobox', { name: 'Add blocker' })).not.toBeInTheDocument();
  expect(add).toHaveFocus();
  expect(screen.getByRole('textbox', { name: 'Title' })).toHaveValue('Map the terrain draft');
});

test.each(['writing', 'uncertain', 'refreshing'] as const)(
  'relationship changes survive switching Projects while %s without locking or selecting another Ticket',
  async (phase) => {
    const beta: Project = { ...atlas, id: 'project-2', name: 'Beta', prefix: 'BT' };
    const betaTicket: TicketListItem = { ...ticket, ref: 'BT-1', project_prefix: 'BT', title: 'Beta ticket' };
    const blocker: TicketListItem = { ...ticket, ref: 'AT-2', title: 'Required first', revision: 'blocker-1' };
    const dependentAfter = { ...ticket, blocked: true, ready: false, revision: 'ticket-2' };
    const latest: TicketDetails = {
      ...ticketDetails,
      ...dependentAfter,
      blocker_refs: ['AT-2'],
      unmet_blocker_refs: ['AT-2'],
    };
    const mutation = {
      blocker: { ...blocker, revision: 'blocker-2' },
      dependent: dependentAfter,
      changed: true,
      replayed: false,
    };
    const mockApi = api([atlas, beta]);
    let resolveWrite!: (result: DependencyMutation) => void;
    let resolveRead!: (result: TicketDetails) => void;
    let saved = false;
    vi.mocked(mockApi.listTickets).mockImplementation(async (prefix) => ({
      tickets: prefix === 'AT' ? [saved ? dependentAfter : ticket, blocker] : [betaTicket],
      next_cursor: null,
    }));
    vi.mocked(mockApi.getTicket).mockImplementation(async (reference) => {
      if (reference === betaTicket.ref) return { ...ticketDetails, ...betaTicket };
      if (saved && phase === 'refreshing')
        return new Promise((resolve) => {
          resolveRead = resolve;
        });
      return saved ? latest : ticketDetails;
    });
    if (phase === 'writing')
      vi.mocked(mockApi.addDependency).mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveWrite = resolve;
          }),
      );
    else if (phase === 'uncertain') vi.mocked(mockApi.addDependency).mockRejectedValueOnce(new UncertainOutcome());
    else
      vi.mocked(mockApi.addDependency).mockImplementationOnce(async () => {
        saved = true;
        return mutation;
      });
    render(
      <DraftGuardProvider>
        <App api={mockApi} />
      </DraftGuardProvider>,
    );
    await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
    await userEvent.type(screen.getByRole('textbox', { name: 'Title' }), ' draft');
    await linkBlocker('AT-2');
    if (phase === 'uncertain') {
      expect(await screen.findByText('Dependency outcome not confirmed')).toBeVisible();
      await waitFor(() =>
        expect(lastDraftState()).toEqual({
          request: { hasDraft: true, uncertain: true, generation: expect.any(Number) },
        }),
      );
    }
    const submitted = vi.mocked(mockApi.addDependency).mock.calls[0][0];
    await userEvent.click(screen.getByRole('button', { name: /Beta \(BT\)/ }));
    await userEvent.click(await screen.findByRole('button', { name: /BT-1 Beta ticket/ }));
    expect(screen.getByRole('button', { name: 'Add blocker' })).toBeEnabled();
    expect(screen.getByRole('button', { name: 'Add dependent' })).toBeEnabled();
    expect(screen.queryByRole('button', { name: 'Retry same request' })).not.toBeInTheDocument();
    if (phase === 'writing')
      await act(async () => {
        saved = true;
        resolveWrite(mutation);
      });
    if (phase === 'refreshing') await act(async () => resolveRead(latest));
    expect(screen.getByRole('textbox', { name: 'Title' })).toHaveValue('Beta ticket');
    expect(screen.queryByRole('button', { name: 'Keep my edited fields' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: /Atlas \(AT\)/ }));
    expect(screen.getByRole('textbox', { name: 'Title' })).toHaveValue('Map the terrain draft');
    if (phase === 'uncertain') {
      expect(screen.getByRole('button', { name: 'Add dependent' })).toBeDisabled();
      vi.mocked(mockApi.addDependency).mockImplementationOnce(async () => {
        saved = true;
        return { ...mutation, replayed: true };
      });
      await userEvent.click(screen.getByRole('button', { name: 'Retry same request' }));
      expect(vi.mocked(mockApi.addDependency).mock.calls[1][0]).toEqual(submitted);
    }
    expect(await screen.findByText('Review refreshed ticket')).toBeVisible();
    expect(screen.getByRole('textbox', { name: 'Title' })).toHaveValue('Map the terrain draft');
    expect(mockApi.updateTicket).not.toHaveBeenCalled();
    await waitFor(() =>
      expect(lastDraftState()).toEqual({
        request: { hasDraft: true, uncertain: false, generation: expect.any(Number) },
      }),
    );
  },
);

test('Back during a relationship write retains refresh-only recovery on return and does not hijack another Ticket', async () => {
  const blocker: TicketListItem = { ...ticket, ref: 'AT-2', title: 'Required first' };
  const dependentAfter = { ...ticket, blocked: true, ready: false, revision: 'ticket-2' };
  const latest: TicketDetails = {
    ...ticketDetails,
    ...dependentAfter,
    blocker_refs: ['AT-2'],
    unmet_blocker_refs: ['AT-2'],
  };
  const mockApi = api([atlas], [ticket, blocker]);
  let resolveWrite!: (result: DependencyMutation) => void;
  let saved = false;
  vi.mocked(mockApi.addDependency).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        resolveWrite = resolve;
      }),
  );
  vi.mocked(mockApi.getTicket).mockImplementation(async (ref) =>
    ref === 'AT-2' ? { ...ticketDetails, ...blocker } : saved ? latest : ticketDetails,
  );
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  await linkBlocker('AT-2');
  await userEvent.click(ticketsCrumb());
  await userEvent.click(screen.getByRole('button', { name: /AT-2 Required first/ }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Title' }), ' another draft');
  await act(async () => {
    saved = true;
    resolveWrite({ blocker, dependent: dependentAfter, changed: true, replayed: false });
  });
  expect(screen.getByRole('textbox', { name: 'Title' })).toHaveValue('Required first another draft');
  expect(screen.getByRole('button', { name: 'Save changes' })).toBeEnabled();
  expect(screen.queryByRole('button', { name: 'Retry refresh' })).not.toBeInTheDocument();
  await userEvent.click(ticketsCrumb());
  await userEvent.click(screen.getByRole('button', { name: /AT-1 Map the terrain/ }));
  expect(await screen.findByText('Dependency refresh needed')).toBeVisible();
  expect(screen.getByRole('button', { name: 'Add dependent' })).toBeDisabled();
  await userEvent.click(screen.getByRole('button', { name: 'Retry refresh' }));
  expect(await screen.findByText('Dependency updated.')).toBeVisible();
  expect(mockApi.addDependency).toHaveBeenCalledTimes(1);
});

test('an uncertain dependency action retries the immutable request and gates other mutations', async () => {
  const blocker: TicketListItem = { ...ticket, ref: 'AT-2', title: 'Required first', revision: 'blocker-revision-1' };
  const dependentAfter = { ...ticket, blocked: true, ready: false, revision: 'ticket-revision-2' };
  const latest: TicketDetails = {
    ...ticketDetails,
    ...dependentAfter,
    blocker_refs: ['AT-2'],
    unmet_blocker_refs: ['AT-2'],
  };
  const mockApi = api([atlas], [ticket, blocker]);
  vi.mocked(mockApi.getTicket).mockResolvedValueOnce(ticketDetails).mockResolvedValueOnce(latest);
  vi.mocked(mockApi.addDependency)
    .mockRejectedValueOnce(new UncertainOutcome())
    .mockResolvedValueOnce({
      blocker: { ...blocker, revision: 'blocker-revision-2' },
      dependent: dependentAfter,
      changed: true,
      replayed: true,
    });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  await linkBlocker('AT-2');
  expect(await screen.findByText('Dependency outcome not confirmed')).toBeVisible();
  const submitted = vi.mocked(mockApi.addDependency).mock.calls[0][0];
  expect(screen.getByRole('button', { name: 'Save changes' })).toBeDisabled();
  expect(screen.getByRole('button', { name: 'Add dependent' })).toBeDisabled();

  await userEvent.click(screen.getByRole('button', { name: 'Retry same request' }));
  await waitFor(() => expect(mockApi.addDependency).toHaveBeenCalledTimes(2));
  expect(vi.mocked(mockApi.addDependency).mock.calls[1][0]).toEqual(submitted);
  expect(await screen.findByText('Dependency updated.')).toBeVisible();
});

test('a committed dependency with a failed detail refresh stays gated and retries only the refresh', async () => {
  const blocker: TicketListItem = { ...ticket, ref: 'AT-2', title: 'Required first', revision: 'blocker-revision-1' };
  const dependentAfter = { ...ticket, blocked: true, ready: false, revision: 'ticket-revision-2' };
  const latest: TicketDetails = {
    ...ticketDetails,
    ...dependentAfter,
    blocker_refs: ['AT-2'],
    unmet_blocker_refs: ['AT-2'],
  };
  const mockApi = api([atlas], [ticket, blocker]);
  vi.mocked(mockApi.getTicket)
    .mockResolvedValueOnce(ticketDetails)
    .mockRejectedValueOnce({ code: 'storage', message: 'Refresh unavailable' })
    .mockResolvedValueOnce(latest);
  vi.mocked(mockApi.addDependency).mockResolvedValue({
    blocker: { ...blocker, revision: 'blocker-revision-2' },
    dependent: dependentAfter,
    changed: true,
    replayed: false,
  });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  await linkBlocker('AT-2');

  expect(await screen.findByText('Dependency refresh needed')).toBeVisible();
  expect(screen.getByText(/dependency committed/i)).toBeVisible();
  expect(screen.getByRole('button', { name: 'Add dependent' })).toBeDisabled();
  await userEvent.click(screen.getByRole('button', { name: 'Retry refresh' }));
  expect(await screen.findByText('Dependency updated.')).toBeVisible();
  expect(mockApi.addDependency).toHaveBeenCalledTimes(1);
  expect(mockApi.getTicket).toHaveBeenCalledTimes(3);
});

test('a late dependency result retains newer typing and requires review', async () => {
  const blocker: TicketListItem = { ...ticket, ref: 'AT-2', title: 'Required first', revision: 'blocker-revision-1' };
  const dependentAfter = { ...ticket, blocked: true, ready: false, revision: 'ticket-revision-2' };
  const latest: TicketDetails = {
    ...ticketDetails,
    ...dependentAfter,
    blocker_refs: ['AT-2'],
    unmet_blocker_refs: ['AT-2'],
  };
  const mockApi = api([atlas], [ticket, blocker]);
  let resolveDependency!: (value: {
    blocker: TicketListItem;
    dependent: TicketListItem;
    changed: boolean;
    replayed: boolean;
  }) => void;
  vi.mocked(mockApi.addDependency).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        resolveDependency = resolve;
      }),
  );
  vi.mocked(mockApi.getTicket).mockResolvedValueOnce(ticketDetails).mockResolvedValueOnce(latest);
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  await linkBlocker('AT-2');
  const title = screen.getByLabelText('Title');
  await userEvent.clear(title);
  await userEvent.type(title, 'Typed while linking');
  await act(async () =>
    resolveDependency({
      blocker: { ...blocker, revision: 'blocker-revision-2' },
      dependent: dependentAfter,
      changed: true,
      replayed: false,
    }),
  );

  expect(await screen.findByText('Review refreshed ticket')).toBeVisible();
  expect(title).toHaveValue('Typed while linking');
  expect(screen.getByRole('button', { name: /AT-2.*Required first/ })).toBeVisible();
});

test('a stale second dependency endpoint fails without saving or discarding a draft', async () => {
  const blocker: TicketListItem = { ...ticket, ref: 'AT-2', title: 'Required first', revision: 'blocker-revision-1' };
  const mockApi = api([atlas], [ticket, blocker]);
  vi.mocked(mockApi.addDependency).mockRejectedValue({
    code: 'revision_conflict',
    message: 'A dependency endpoint changed.',
    details: { ref: 'AT-1' },
  });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  const title = await screen.findByLabelText('Title');
  await userEvent.clear(title);
  await userEvent.type(title, 'Still my draft');
  await linkBlocker('AT-2');

  expect(await screen.findByText('A dependency endpoint changed.')).toBeVisible();
  expect(title).toHaveValue('Still my draft');
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
});

test('an open ticket keeps keyboard focus below the pinned breadcrumb bar', async () => {
  vi.stubGlobal(
    'ResizeObserver',
    class {
      observe() {}
      disconnect() {}
    },
  );
  vi.spyOn(HTMLElement.prototype, 'offsetHeight', 'get').mockReturnValue(52);
  const mockApi = api([atlas], [ticket]);
  render(<App api={mockApi} />);
  (await screen.findByRole('button', { name: /Map the terrain/ })).focus();
  await userEvent.keyboard('{Enter}');
  expect(await screen.findByRole('heading', { name: 'Map the terrain' })).toBeVisible();
  await waitFor(() => expect(document.documentElement.style.scrollPaddingTop).toBe('52px'));
  vi.restoreAllMocks();
});

test('the Work groups overview keeps keyboard focus below the pinned breadcrumb bar', async () => {
  vi.stubGlobal(
    'ResizeObserver',
    class {
      observe() {}
      disconnect() {}
    },
  );
  vi.spyOn(HTMLElement.prototype, 'offsetHeight', 'get').mockReturnValue(52);
  render(<App api={api([atlas], [ticket])} />);
  await userEvent.click(await screen.findByRole('button', { name: /^Work groups/ }));
  await waitFor(() => expect(document.documentElement.style.scrollPaddingTop).toBe('52px'));
  vi.restoreAllMocks();
});
