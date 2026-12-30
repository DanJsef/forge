import { ticketsCrumb } from './test/appFixtures';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, vi } from 'vitest';
import { App } from './App';
import { type RefreshEvent } from './api';
import type { TicketListItem } from './generated/contracts';
import { invoke } from '@tauri-apps/api/core';
import { DraftGuardProvider } from './DraftGuard';
import { preferencesStorageKey } from './preferences';
import { atlas, ticket, ticketDetails, backendLabel, lastDraftState, api } from './test/appFixtures';
import { stageTotals } from './stageTotals';
import { revealListEnds } from './test/intersection';
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

beforeEach(() => {
  vi.unstubAllGlobals();
  vi.mocked(invoke).mockImplementation(async (command) => (command === 'discover_work_group_parents' ? [] : undefined));
  localStorage.clear();
  document.documentElement.style.removeProperty('--interface-scale');
});

test('Execution settings retain drafts across navigation and protect normal quit', async () => {
  const mockApi = api([atlas], [ticket]);
  const selections = { runtime: 'pi' as const, model: null, reasoning: null };
  vi.mocked(mockApi.projectWorkflows).mockResolvedValue([
    {
      id: 'workflow-1',
      name: 'Standard',
      is_default: true,
      revision: 'workflow-v1',
      workflow: {
        preparation: [],
        ticket: [
          {
            name: 'Implement',
            role: 'implementer',
            targets: [{ name: '', target: 'Implement the ticket.' }],
            ...selections,
            max_runs: 3,
            outcomes: [{ name: 'done', hint: 'Committed.', next: null, session: 'continue' }],
          },
        ],
        combined: [],
        merger: { target: 'Resolve the conflicts.', ...selections },
      },
    },
  ]);
  render(
    <DraftGuardProvider>
      <App api={mockApi} />
    </DraftGuardProvider>,
  );
  await userEvent.click(await screen.findByRole('button', { name: 'Project settings' }));
  await userEvent.click(screen.getByRole('button', { name: 'Workflow' }));
  await userEvent.click(
    within(await screen.findByRole('region', { name: 'Workflow spine' })).getByRole('button', {
      name: /^ImplementImplementer/,
    }),
  );
  const prompt = await screen.findByLabelText('Instructions');
  fireEvent.change(prompt, { target: { value: 'Unsaved role instructions' } });
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith('set_draft_state', {
      request: { hasDraft: true, uncertain: false, generation: expect.any(Number) },
    }),
  );
  await userEvent.click(screen.getByRole('button', { name: 'Agent runtimes' }));
  expect(prompt).not.toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: 'Agent runtimes' }));
  expect(prompt).toBeVisible();
  expect(prompt).toHaveValue('Unsaved role instructions');
  expect(mockApi.updateProjectExecutionSettings).not.toHaveBeenCalled();
  expect(lastDraftState()).toEqual({ request: { hasDraft: true, uncertain: false, generation: expect.any(Number) } });
});

test('native quit freeze prevents newer edits and new draft shortcuts in the actual retained ticket editor', async () => {
  const events = await import('@tauri-apps/api/event');
  let request!: (event: { payload: { attempt: number; check: number; action: string } }) => void;
  const listening = vi.mocked(events.listen).mockImplementation(async (event, handler) => {
    if (event === 'forge://quit-drafts') request = handler as typeof request;
    return () => {};
  });
  try {
    render(
      <DraftGuardProvider>
        <App api={api([atlas], [ticket])} />
      </DraftGuardProvider>,
    );
    await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
    const title = (await screen.findByRole('textbox', { name: 'Title' })) as HTMLInputElement;
    await userEvent.type(title, ' before quit');
    const confirmed = title.value;
    title.setSelectionRange(4, 4);
    await act(async () => request({ payload: { attempt: 1, check: 1, action: 'freeze' } }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        'acknowledge_quit_drafts',
        expect.objectContaining({ request: expect.objectContaining({ attempt: 1, check: 1, frozen: true }) }),
      ),
    );
    await userEvent.type(title, ' after approval');
    fireEvent.keyDown(window, { key: 'n' });
    await userEvent.click(screen.getByRole('button', { name: 'Create project', hidden: true }));
    expect(title).toHaveValue(confirmed);
    expect(screen.queryByRole('dialog', { name: 'New ticket', hidden: true })).not.toBeInTheDocument();
    expect(screen.queryByRole('dialog', { name: 'Create project', hidden: true })).not.toBeInTheDocument();
    await act(async () => request({ payload: { attempt: 1, check: 2, action: 'release' } }));
    expect(title).toHaveFocus();
    expect(title.selectionStart).toBe(4);
    await userEvent.type(title, ' after keep-open');
    expect(title.value).toContain(' after keep-open');
  } finally {
    listening.mockResolvedValue(() => {});
  }
});

test('same-stage family shows a matching parent name only once', async () => {
  const parent = { ...ticket, title: 'Unique parent', direct_subticket_count: 1 };
  const child = { ...ticket, ref: 'AT-2', title: 'Child', parent_ref: parent.ref, parent_title: parent.title };
  render(<App api={api([atlas], [parent, child])} />);
  const childRow = await screen.findByRole('button', { name: /AT-2 Child/ });
  expect(childRow).toBeVisible();
  expect(childRow).not.toHaveTextContent('Unique parent');
  expect(screen.getAllByText('Unique parent')).toHaveLength(1);
});

test('a deep filtered match requires complete committed ancestry, retries honestly, and retains its family and independent draft across a failed reparenting refresh', async () => {
  const root = {
    ...ticket,
    ref: 'AT-10',
    title: 'Completed root',
    stage: 'done' as const,
    ready: false,
    direct_subticket_count: 1,
  };
  const parent = { ...root, ref: 'AT-11', title: 'Nonmatching parent', parent_ref: root.ref, parent_title: root.title };
  const branch = {
    ...parent,
    ref: 'AT-12',
    title: 'Nonmatching branch',
    parent_ref: parent.ref,
    parent_title: parent.title,
    direct_subticket_count: 2,
  };
  const leaf = {
    ...ticket,
    ref: 'AT-13',
    title: 'Deep match',
    parent_ref: branch.ref,
    parent_title: branch.title,
    labels: [backendLabel],
  };
  const sibling = { ...leaf, ref: 'AT-14', title: 'Unrelated sibling' };
  const other = { ...root, ref: 'AT-20', title: 'Relationship candidate' };
  let records = [root, parent, branch, leaf, sibling, other];
  const mockApi = api([atlas], records);
  localStorage.setItem(
    preferencesStorageKey,
    JSON.stringify({
      version: 1,
      selectedProjectId: atlas.id,
      showArchived: false,
      projects: {
        [atlas.id]: {
          view: 'active',
          search: 'Deep',
          labelId: '',
          ticketFilter: 'all',
          sort: 'created_at',
          direction: 'desc',
          collapsed: ['done', 'canceled'],
          ticketOpen: false,
        },
      },
    }),
  );
  vi.mocked(mockApi.listTickets).mockImplementation(async (_prefix, _cursor, query) => ({
    tickets: query?.search ? [leaf] : records,
    next_cursor: null,
  }));
  vi.mocked(mockApi.getTicket).mockResolvedValue({
    ...ticketDetails,
    ...leaf,
    ancestor_refs: [root.ref, parent.ref, branch.ref],
  });
  let fail!: (error: unknown) => void;
  vi.mocked(mockApi.ticketAncestors)
    .mockImplementationOnce(
      () =>
        new Promise((_resolve, reject) => {
          fail = reject;
        }),
    )
    .mockResolvedValueOnce([branch])
    .mockResolvedValue([root, parent, branch]);
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  render(<App api={mockApi} />);
  expect((await screen.findAllByRole('status', { name: 'Loading tickets' }))[0]).toBeVisible();
  expect(mockApi.ticketAncestors).toHaveBeenCalledWith({ project_prefix: 'AT', ticket_refs: ['AT-13'] });
  expect(screen.queryByRole('button', { name: /AT-13 Deep match/ })).not.toBeInTheDocument();
  expect(screen.queryByLabelText(/Context ancestor/)).not.toBeInTheDocument();
  await act(async () => fail(new Error('Ancestors unavailable')));
  expect(await screen.findByText('Ticket ancestry: Ancestors unavailable')).toBeVisible();
  expect(screen.queryByText('No tickets match these filters.')).not.toBeInTheDocument();
  expect(screen.queryByLabelText(/Context ancestor/)).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Retry refresh' }));
  expect(await screen.findByText(/Ticket ancestry: Ticket ancestry is incomplete/)).toBeVisible();
  expect(screen.queryByLabelText(/Context ancestor/)).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: /AT-13 Deep match/ })).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Retry refresh' }));
  const row = await screen.findByRole('button', { name: /AT-13 Deep match.*Backend.*Ready/ });
  expect(row).toBeVisible();
  expect(screen.getByRole('button', { name: /To-do 1/ })).toBeVisible();
  for (const ancestor of [root, parent, branch]) {
    expect(screen.getByLabelText(`Context ancestor ${ancestor.ref} ${ancestor.title}`)).toBeVisible();
    expect(
      screen.queryByRole('button', { name: new RegExp(`${ancestor.ref} ${ancestor.title}`) }),
    ).not.toBeInTheDocument();
  }
  expect(screen.queryByText(sibling.title)).not.toBeInTheDocument();
  expect(screen.queryByText(other.title)).not.toBeInTheDocument();
  expect(vi.mocked(mockApi.listTickets).mock.calls.every((call) => call[2]?.search === 'Deep')).toBe(true);
  await userEvent.click(row);
  const title = await screen.findByRole('textbox', { name: 'Title' });
  await userEvent.type(title, ' draft');
  expect(await screen.findByRole('option', { name: 'AT-20 · Relationship candidate' })).toBeInTheDocument();
  expect(screen.getByRole('region', { name: 'Subtickets 0' })).toBeVisible();
  const replacement = { ...other, title: 'Replacement root', revision: '2' };
  const movedBranch = { ...branch, parent_ref: replacement.ref, parent_title: replacement.title, revision: '2' };
  records = [root, parent, movedBranch, leaf, sibling, replacement];
  vi.mocked(mockApi.getTicket).mockResolvedValue({
    ...ticketDetails,
    ...leaf,
    ancestor_refs: [replacement.ref, branch.ref],
  });
  vi.mocked(mockApi.ticketAncestors).mockRejectedValue(new Error('Refresh ancestry unavailable'));
  await act(async () => notify({ status: 'invalidated', code: null, message: null }));
  expect(await screen.findByText('Ticket ancestry: Refresh ancestry unavailable')).toBeVisible();
  expect(title).toHaveValue('Deep match draft');
  expect(title).toHaveFocus();
  await userEvent.click(ticketsCrumb());
  expect(screen.getByLabelText('Context ancestor AT-10 Completed root')).toBeVisible();
  expect(screen.getByLabelText('Context ancestor AT-11 Nonmatching parent')).toBeVisible();
  expect(screen.queryByLabelText('Context ancestor AT-20 Replacement root')).not.toBeInTheDocument();
  vi.mocked(mockApi.ticketAncestors).mockResolvedValue([replacement, movedBranch]);
  await userEvent.click(screen.getByRole('button', { name: 'Retry refresh' }));
  expect(await screen.findByLabelText('Context ancestor AT-20 Replacement root')).toBeVisible();
  expect(screen.queryByLabelText('Context ancestor AT-10 Completed root')).not.toBeInTheDocument();
  expect(screen.queryByLabelText('Context ancestor AT-11 Nonmatching parent')).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: /To-do 1/ })).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: /AT-13 Deep match/ }));
  expect(screen.getByRole('textbox', { name: 'Title' })).toHaveValue('Deep match draft');
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
  expect(mockApi.addDependency).not.toHaveBeenCalled();
  expect(mockApi.trashTicket).not.toHaveBeenCalled();
});

test('failed search ancestry retains the last family without an obsolete Load more action, and retry publishes the new cursor', async () => {
  const root = { ...ticket, ref: 'AT-10', title: 'Original root', stage: 'done' as const };
  const child = { ...ticket, parent_ref: root.ref, parent_title: root.title };
  const replacementRoot = { ...root, ref: 'AT-20', title: 'Replacement root' };
  const replacement = {
    ...child,
    ref: 'AT-21',
    title: 'Replacement child',
    parent_ref: replacementRoot.ref,
    parent_title: replacementRoot.title,
  };
  const later = { ...replacement, ref: 'AT-22', title: 'Replacement sibling' };
  const mockApi = api([atlas], [root, child, replacementRoot, replacement, later]);
  vi.mocked(mockApi.listTickets).mockImplementation(async (_prefix, cursor, query) =>
    query?.stages?.[0] !== 'to-do'
      ? { tickets: [], next_cursor: null }
      : !query.search
        ? { tickets: [child], next_cursor: 'old-cursor' }
        : cursor
          ? { tickets: [later], next_cursor: null }
          : { tickets: [replacement], next_cursor: 'replacement-cursor' },
  );
  vi.mocked(mockApi.countTicketsByStage).mockImplementation(async (_prefix, query) =>
    stageTotals(query.search ? [replacement, later] : [child]),
  );
  render(<App api={mockApi} />);
  expect(await screen.findByLabelText('Context ancestor AT-10 Original root')).toBeVisible();
  vi.mocked(mockApi.ticketAncestors)
    .mockRejectedValueOnce(new Error('Replacement ancestry unavailable'))
    .mockResolvedValue([replacementRoot]);
  await userEvent.type(screen.getByRole('textbox', { name: 'Search tickets' }), 'Replacement');
  expect(await screen.findByText('Ticket ancestry: Replacement ancestry unavailable')).toBeVisible();
  expect(screen.getByRole('button', { name: /^AT-1 Map the terrain/ })).toBeVisible();
  expect(screen.getByLabelText('Context ancestor AT-10 Original root')).toBeVisible();
  await revealListEnds();
  expect(screen.queryByRole('button', { name: /^AT-21 Replacement child/ })).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Retry refresh' }));
  expect(await screen.findByRole('button', { name: /^AT-21 Replacement child/ })).toBeVisible();
  expect(screen.getByLabelText('Context ancestor AT-20 Replacement root')).toBeVisible();
  expect(screen.queryByLabelText('Context ancestor AT-10 Original root')).not.toBeInTheDocument();
  await revealListEnds();
  expect(mockApi.listTickets).toHaveBeenLastCalledWith(
    'AT',
    'replacement-cursor',
    expect.objectContaining({ search: 'Replacement', stages: ['to-do'] }),
    50,
  );
  expect(await screen.findByRole('button', { name: /^AT-22 Replacement sibling/ })).toBeVisible();
  expect(screen.getByRole('button', { name: 'To-do 2' })).toBeVisible();
  expect(vi.mocked(mockApi.listTickets).mock.calls.some((call) => call[1] === 'old-cursor')).toBe(false);
});

test('successful pagination keeps the invalidation warning until Retry refresh replaces stale matching metadata', async () => {
  const later = { ...ticket, ref: 'AT-201', title: 'Later match' };
  const refreshed = {
    ...ticket,
    title: 'Updated match',
    stage: 'in-progress' as const,
    ready: false,
    blocked: true,
    labels: [backendLabel],
    direct_subticket_count: 2,
    revision: 'ticket-revision-2',
  };
  const mockApi = api([atlas], [ticket, later]);
  vi.mocked(mockApi.listTickets).mockImplementation(async (_prefix, _cursor, query) =>
    query?.stages?.[0] === 'to-do'
      ? { tickets: [ticket], next_cursor: 'second-page' }
      : { tickets: [], next_cursor: null },
  );
  vi.mocked(mockApi.countTicketsByStage).mockResolvedValue(stageTotals([ticket, later]));
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  render(<App api={mockApi} />);
  expect(await screen.findByRole('button', { name: /^AT-1 Map the terrain.*Ready/ })).toBeVisible();
  vi.mocked(mockApi.listTickets)
    .mockRejectedValueOnce(new Error('List unavailable'))
    .mockImplementation(async (_prefix, cursor, query) =>
      query?.stages?.[0] === 'in-progress'
        ? { tickets: [refreshed], next_cursor: null }
        : query?.stages?.[0] !== 'to-do'
          ? { tickets: [], next_cursor: null }
          : cursor
            ? { tickets: [later], next_cursor: null }
            : { tickets: [], next_cursor: 'second-page' },
    );
  vi.mocked(mockApi.ticketBlockerCounts).mockResolvedValue({ [ticket.ref]: 2 });
  vi.mocked(mockApi.countTicketsByStage).mockResolvedValue(stageTotals([refreshed, later]));
  await act(async () => notify({ status: 'invalidated', code: null, message: null }));
  expect(await screen.findByText('Ticket list: List unavailable')).toBeVisible();
  await revealListEnds();
  expect(await screen.findByRole('button', { name: /^AT-201 Later match/ })).toBeVisible();
  expect(screen.getByRole('button', { name: /^AT-1 Map the terrain.*Ready/ })).toBeVisible();
  expect(screen.getByRole('button', { name: 'To-do 2' })).toBeVisible();
  expect(screen.getByText('Ticket list: List unavailable')).toBeVisible();
  expect(screen.queryByRole('button', { name: /^AT-1 Updated match/ })).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Retry refresh' }));
  expect(
    await screen.findByRole('button', { name: /^AT-1 Updated match.*2 subtickets.*Backend.*Blocked by 2/ }),
  ).toBeVisible();
  expect(screen.getByRole('button', { name: 'In-progress 1' })).toBeVisible();
  expect(screen.queryByRole('button', { name: /^AT-1 Map the terrain/ })).not.toBeInTheDocument();
  expect(screen.queryByText('Ticket list: List unavailable')).not.toBeInTheDocument();
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
});

test('capture opened before the initial page resolves includes parents from later pages without resetting its draft', async () => {
  const parent = { ...ticket, ref: 'AT-201', title: 'Later parent candidate' };
  const mockApi = api([atlas], [ticket, parent]);
  let resolveInitial!: (value: { tickets: TicketListItem[]; next_cursor: string }) => void;
  vi.mocked(mockApi.listTickets)
    .mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveInitial = resolve;
        }),
    )
    .mockImplementation(async (_prefix, cursor) =>
      cursor ? { tickets: [parent], next_cursor: null } : { tickets: [ticket], next_cursor: 'second-page' },
    );
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'New ticket' }));
  const dialog = screen.getByRole('dialog', { name: 'New ticket' });
  await userEvent.type(within(dialog).getByLabelText('Title'), 'Early capture draft');
  await userEvent.selectOptions(within(dialog).getByLabelText('Stage'), 'in-progress');
  await userEvent.click(within(dialog).getByText('More options'));
  expect(within(dialog).queryByRole('option', { name: 'AT-201 — Later parent candidate' })).not.toBeInTheDocument();
  await act(async () => resolveInitial({ tickets: [ticket], next_cursor: 'second-page' }));
  expect(await within(dialog).findByRole('option', { name: 'AT-201 — Later parent candidate' })).toBeInTheDocument();
  await userEvent.selectOptions(within(dialog).getByRole('combobox', { name: 'Parent ticket' }), parent.ref);
  expect(within(dialog).getByLabelText('Title')).toHaveValue('Early capture draft');
  expect(within(dialog).getByLabelText('Stage')).toHaveValue('in-progress');
  expect(within(dialog).getByRole('combobox', { name: 'Parent ticket' })).toHaveValue('AT-201');
  expect(mockApi.listTickets).toHaveBeenCalledWith('AT', 'second-page');
  expect(mockApi.createTicket).not.toHaveBeenCalled();
});

test('capture parent choices merge every page in first-seen order without duplicate references', async () => {
  const parent = { ...ticket, ref: 'AT-201', title: 'Later parent candidate' };
  const last = { ...ticket, ref: 'AT-3', title: 'Last parent candidate' };
  const repeatedParent = { ...parent, title: 'Repeated parent candidate' };
  const mockApi = api([atlas], [ticket, parent, last]);
  vi.mocked(mockApi.listTickets).mockImplementation(async (_prefix, cursor) => {
    if (cursor === 'second-page') return { tickets: [parent, ticket, repeatedParent], next_cursor: 'third-page' };
    if (cursor === 'third-page') return { tickets: [repeatedParent, last, ticket], next_cursor: null };
    return { tickets: [ticket], next_cursor: 'second-page' };
  });
  render(<App api={mockApi} />);
  await screen.findByRole('button', { name: /AT-1 Map the terrain/ });
  await userEvent.click(screen.getByRole('button', { name: 'New ticket' }));
  const dialog = screen.getByRole('dialog', { name: 'New ticket' });
  await userEvent.click(within(dialog).getByText('More options'));
  const choices = within(dialog).getByRole('combobox', { name: 'Parent ticket' });
  await within(choices).findByRole('option', { name: 'AT-3 — Last parent candidate' });
  expect(
    within(choices)
      .getAllByRole('option')
      .map((option) => option.textContent),
  ).toEqual([
    'Top-level ticket',
    'AT-1 — Map the terrain',
    'AT-201 — Later parent candidate',
    'AT-3 — Last parent candidate',
  ]);
  expect(mockApi.listTickets).toHaveBeenCalledWith('AT', 'second-page');
  expect(mockApi.listTickets).toHaveBeenCalledWith('AT', 'third-page');
  expect(mockApi.createTicket).not.toHaveBeenCalled();
});

test('capture shows a later-page parent-choice failure and retries inside the dialog without resetting its draft', async () => {
  const parent = { ...ticket, ref: 'AT-201', title: 'Later parent candidate' };
  const mockApi = api([atlas], [ticket, parent]);
  let failLaterPage = true;
  vi.mocked(mockApi.listTickets).mockImplementation(async (_prefix, cursor, query) => {
    if (query?.stages) return { tickets: query.stages[0] === 'to-do' ? [ticket] : [], next_cursor: null };
    if (!cursor) return { tickets: [ticket], next_cursor: 'second-page' };
    if (failLaterPage) throw new Error('Parent page unavailable');
    return { tickets: [parent], next_cursor: null };
  });
  render(<App api={mockApi} />);
  await screen.findByRole('button', { name: /AT-1 Map the terrain/ });
  await userEvent.click(screen.getByRole('button', { name: 'New ticket' }));
  const dialog = screen.getByRole('dialog', { name: 'New ticket' });
  await userEvent.type(within(dialog).getByLabelText('Title'), 'Retained capture draft');
  await userEvent.selectOptions(within(dialog).getByLabelText('Stage'), 'in-progress');
  await userEvent.click(within(dialog).getByText('More options'));
  const parentChoices = within(dialog).getByRole('combobox', { name: 'Parent ticket' });
  await userEvent.selectOptions(parentChoices, ticket.ref);
  expect(await within(dialog).findByRole('alert')).toHaveTextContent('Parent page unavailable');
  expect(within(dialog).queryByRole('option', { name: 'AT-201 — Later parent candidate' })).not.toBeInTheDocument();
  failLaterPage = false;
  await userEvent.click(within(dialog).getByRole('button', { name: 'Retry parent choices' }));
  expect(await within(dialog).findByRole('option', { name: 'AT-201 — Later parent candidate' })).toBeInTheDocument();
  expect(within(dialog).queryByRole('alert')).not.toBeInTheDocument();
  expect(parentChoices).toHaveValue(ticket.ref);
  expect(within(dialog).getByLabelText('Title')).toHaveValue('Retained capture draft');
  expect(within(dialog).getByLabelText('Stage')).toHaveValue('in-progress');
  await userEvent.selectOptions(parentChoices, parent.ref);
  expect(parentChoices).toHaveValue('AT-201');
  expect(vi.mocked(mockApi.listTickets).mock.calls.filter((call) => call[1] === 'second-page')).toHaveLength(2);
  expect(mockApi.createTicket).not.toHaveBeenCalled();
});

test.each(['list', 'ancestry'] as const)(
  'capture recovers from initial %s failure and retries parent choices without losing its draft',
  async (failure) => {
    const parent = { ...ticket, ref: 'AT-10', title: 'Available parent', stage: 'done' as const };
    const child = { ...ticket, parent_ref: parent.ref, parent_title: parent.title };
    const mockApi = api([atlas], [parent, child]);
    let rejectInitial!: (error: Error) => void;
    const initial = new Promise<never>((_resolve, reject) => {
      rejectInitial = reject;
    });
    let rejectScan!: (error: Error) => void;
    const scan = new Promise<never>((_resolve, reject) => {
      rejectScan = reject;
    });
    // Stage group reads fail first (list failure); the first project-wide read is the parent scan.
    let relationshipReads = 0;
    vi.mocked(mockApi.listTickets).mockImplementation((_prefix, _cursor, query) =>
      query?.stages
        ? failure === 'list' && relationshipReads === 0
          ? initial
          : Promise.resolve({ tickets: [child], next_cursor: null })
        : ++relationshipReads === 1
          ? scan
          : Promise.resolve({ tickets: [parent, child], next_cursor: null }),
    );
    if (failure === 'ancestry') vi.mocked(mockApi.ticketAncestors).mockImplementationOnce(() => initial);
    render(<App api={mockApi} />);
    await userEvent.click(await screen.findByRole('button', { name: 'New ticket' }));
    const dialog = screen.getByRole('dialog', { name: 'New ticket' });
    await userEvent.type(within(dialog).getByLabelText('Title'), 'Initial failure draft');
    await userEvent.selectOptions(within(dialog).getByLabelText('Stage'), 'in-progress');
    await userEvent.click(within(dialog).getByText('More options'));
    await act(async () => rejectInitial(new Error('Initial read unavailable')));
    expect(await within(dialog).findByRole('status', { name: 'Loading parent choices' })).toBeInTheDocument();
    await act(async () => rejectScan(new Error('Parent scan unavailable')));
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('Parent scan unavailable');
    const choices = within(dialog).getByRole('combobox', { name: 'Parent ticket' });
    expect(choices).toHaveValue('');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Retry parent choices' }));
    expect(await within(dialog).findByRole('option', { name: 'AT-10 — Available parent' })).toBeInTheDocument();
    expect(within(dialog).queryByRole('alert')).not.toBeInTheDocument();
    await userEvent.selectOptions(choices, parent.ref);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Hide capture' }));
    vi.mocked(mockApi.listTickets).mockRejectedValueOnce(new Error('Parent rescan unavailable'));
    await userEvent.click(screen.getByRole('button', { name: 'New ticket' }));
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('Parent rescan unavailable');
    let finishRetry!: (page: { tickets: TicketListItem[]; next_cursor: null }) => void;
    vi.mocked(mockApi.listTickets).mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          finishRetry = resolve;
        }),
    );
    await userEvent.click(within(dialog).getByRole('button', { name: 'Retry parent choices' }));
    expect(within(dialog).getByRole('status', { name: 'Loading parent choices' })).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: 'Retry parent choices' })).toBeDisabled();
    expect(choices).toHaveValue(parent.ref);
    expect(within(dialog).getByLabelText('Title')).toHaveValue('Initial failure draft');
    expect(within(dialog).getByLabelText('Stage')).toHaveValue('in-progress');
    await act(async () => finishRetry({ tickets: [parent, child], next_cursor: null }));
    expect(within(dialog).queryByRole('alert')).not.toBeInTheDocument();
    expect(within(dialog).queryByRole('status', { name: 'Loading parent choices' })).not.toBeInTheDocument();
    expect(choices).toHaveValue(parent.ref);
    expect(within(dialog).getByLabelText('Title')).toHaveValue('Initial failure draft');
    expect(within(dialog).getByLabelText('Stage')).toHaveValue('in-progress');
    expect(mockApi.createTicket).not.toHaveBeenCalled();
  },
);

test('a match eight ancestors deep keeps its complete context, own stage, metadata and normal ticket action', async () => {
  const ancestors: TicketListItem[] = Array.from({ length: 8 }, (_, index) => ({
    ...ticket,
    ref: `AT-${100 + index}`,
    title: `Ancestor ${index + 1} ${'unbroken'.repeat(20)}`,
    stage: 'done',
    ready: false,
    direct_subticket_count: 1,
    parent_ref: index ? `AT-${99 + index}` : null,
    parent_title: index ? `Ancestor ${index} ${'unbroken'.repeat(20)}` : null,
  }));
  const leaf = {
    ...ticket,
    ref: 'AT-108',
    title: 'Deep actionable leaf',
    parent_ref: 'AT-107',
    parent_title: ancestors[7].title,
    labels: [backendLabel],
    ready: false,
    blocked: true,
    direct_subticket_count: 2,
  };
  const unrelated = { ...ticket, ref: 'AT-200', title: 'Unrelated root' };
  const mockApi = api([atlas], [...ancestors, leaf, unrelated]);
  vi.mocked(mockApi.listTickets).mockResolvedValue({ tickets: [leaf, unrelated], next_cursor: null });
  vi.mocked(mockApi.ticketBlockerCounts).mockResolvedValue({ [leaf.ref]: 7 });
  vi.mocked(mockApi.getTicket).mockResolvedValue({
    ...ticketDetails,
    ...leaf,
    ancestor_refs: ancestors.map((item) => item.ref),
  });
  render(<App api={mockApi} />);
  const row = await screen.findByRole('button', {
    name: /^AT-108 Deep actionable leaf.*2 subtickets.*Backend.*Blocked by 7/,
  });
  expect(row).toBeVisible();
  expect(screen.getByRole('button', { name: 'To-do 2' })).toBeVisible();
  expect(screen.getByRole('button', { name: 'Done 0' })).toBeVisible();
  for (const ancestor of ancestors) {
    expect(screen.getByLabelText(`Context ancestor ${ancestor.ref} ${ancestor.title}`)).toBeVisible();
    expect(screen.queryByRole('button', { name: new RegExp(`^${ancestor.ref} `) })).not.toBeInTheDocument();
  }
  expect(screen.getAllByRole('button', { name: /^AT-108 / })).toHaveLength(1);
  expect(screen.getByRole('button', { name: /^AT-200 Unrelated root/ })).toBeVisible();
  await userEvent.click(row);
  expect(await screen.findByRole('textbox', { name: 'Title' })).toHaveValue('Deep actionable leaf');
  await userEvent.click(ticketsCrumb());
  expect(row).toHaveFocus();
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
  expect(mockApi.createTicket).not.toHaveBeenCalled();
});

test('filtered capture keeps broader parent choices separate from list ancestry', async () => {
  const root = { ...ticket, ref: 'AT-9', title: 'Context root', ready: false };
  const child = { ...ticket, title: 'Matching child', parent_ref: root.ref, parent_title: root.title };
  const unrelated = { ...ticket, ref: 'AT-8', title: 'Other parent candidate' };
  const mockApi = api([atlas], [root, child, unrelated]);
  vi.mocked(mockApi.listTickets).mockImplementation(async (_prefix, _cursor, query) => ({
    tickets: query?.search ? [child] : [root, child, unrelated],
    next_cursor: null,
  }));
  render(<App api={mockApi} />);
  await userEvent.type(await screen.findByRole('textbox', { name: 'Search tickets' }), 'Matching');
  await waitFor(() =>
    expect(screen.queryByRole('button', { name: /AT-8 Other parent candidate/ })).not.toBeInTheDocument(),
  );
  await userEvent.click(screen.getByRole('button', { name: 'New ticket' }));
  const dialog = screen.getByRole('dialog', { name: 'New ticket' });
  await userEvent.click(within(dialog).getByText('More options'));
  expect(await within(dialog).findByRole('option', { name: 'AT-8 — Other parent candidate' })).toBeInTheDocument();
  expect(mockApi.ticketAncestors).not.toHaveBeenCalled();
  expect(mockApi.createTicket).not.toHaveBeenCalled();
});

test('paging a group whose new rows need ancestry shows only the group end skeleton', async () => {
  const root = { ...ticket, ref: 'AT-10', title: 'Far root', stage: 'done' as const };
  const later = { ...ticket, ref: 'AT-22', title: 'Later child', parent_ref: root.ref, parent_title: root.title };
  const mockApi = api([atlas], [ticket, root, later]);
  vi.mocked(mockApi.listTickets).mockImplementation(async (_prefix, cursor, query) =>
    query?.stages?.[0] !== 'to-do'
      ? { tickets: [], next_cursor: null }
      : cursor
        ? { tickets: [later], next_cursor: null }
        : { tickets: [ticket], next_cursor: 'next' },
  );
  vi.mocked(mockApi.countTicketsByStage).mockResolvedValue(stageTotals([ticket, later]));
  render(<App api={mockApi} />);
  expect(await screen.findByRole('button', { name: /^AT-1 Map the terrain/ })).toBeVisible();
  vi.mocked(mockApi.ticketAncestors).mockReturnValue(new Promise(() => {}));
  await revealListEnds();
  await waitFor(() => expect(mockApi.ticketAncestors).toHaveBeenCalled());
  expect(screen.getAllByRole('status', { name: 'Loading tickets' })).toHaveLength(1);
});
