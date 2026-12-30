import { ticketsCrumb } from './test/appFixtures';
import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, vi } from 'vitest';
import { App } from './App';
import { type RefreshEvent } from './api';
import type { TicketListItem } from './generated/contracts';
import { invoke } from '@tauri-apps/api/core';
import { preferencesStorageKey } from './preferences';
import { stageTotals } from './stageTotals';
import { revealListEnds } from './test/intersection';
import {
  atlas,
  ticket,
  ticketDetails,
  backendLabel,
  api,
  openPaletteTicket,
  dragTicket,
  stageSection,
} from './test/appFixtures';
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

beforeEach(() => {
  vi.unstubAllGlobals();
  vi.mocked(invoke).mockImplementation(async (command) => (command === 'discover_work_group_parents' ? [] : undefined));
  localStorage.clear();
  document.documentElement.style.removeProperty('--interface-scale');
});

const parentGroupTickets: TicketListItem[] = [
  {
    ...ticket,
    ref: 'AT-10',
    title: 'Zulu completed root',
    stage: 'done',
    ready: false,
    direct_subticket_count: 3,
    created_at: '2026-01-10T00:00:00Z',
    updated_at: '2026-04-10T00:00:00Z',
  },
  {
    ...ticket,
    ref: 'AT-11',
    title: 'Alpha working branch',
    stage: 'in-progress',
    ready: false,
    parent_ref: 'AT-10',
    parent_title: 'Zulu completed root',
    direct_subticket_count: 1,
    created_at: '2026-01-11T00:00:00Z',
    updated_at: '2026-04-11T00:00:00Z',
  },
  {
    ...ticket,
    ref: 'AT-12',
    title: 'Deep blocked match',
    ready: false,
    blocked: true,
    parent_ref: 'AT-11',
    parent_title: 'Alpha working branch',
    direct_subticket_count: 2,
    labels: [backendLabel],
    created_at: '2026-01-12T00:00:00Z',
    updated_at: '2026-04-12T00:00:00Z',
  },
  {
    ...ticket,
    ref: 'AT-13',
    title: 'Deep ready leaf',
    parent_ref: 'AT-12',
    parent_title: 'Deep blocked match',
    labels: [backendLabel],
    created_at: '2026-01-13T00:00:00Z',
    updated_at: '2026-04-13T00:00:00Z',
  },
  {
    ...ticket,
    ref: 'AT-14',
    title: 'Deep accented Éclair',
    parent_ref: 'AT-10',
    parent_title: 'Zulu completed root',
    created_at: '2026-01-14T00:00:00Z',
    updated_at: '2026-04-14T00:00:00Z',
  },
  {
    ...ticket,
    ref: 'AT-114',
    title: 'Deep accented eCLAIR',
    parent_ref: 'AT-10',
    parent_title: 'Zulu completed root',
    created_at: '2026-01-14T00:00:00Z',
    updated_at: '2026-04-14T00:00:00Z',
  },
  {
    ...ticket,
    ref: 'AT-20',
    title: 'Alpha canceled root',
    stage: 'canceled',
    ready: false,
    direct_subticket_count: 1,
    created_at: '2026-01-20T00:00:00Z',
    updated_at: '2026-04-01T00:00:00Z',
  },
  {
    ...ticket,
    ref: 'AT-21',
    title: 'Deep canceled child',
    parent_ref: 'AT-20',
    parent_title: 'Alpha canceled root',
    created_at: '2026-01-21T00:00:00Z',
    updated_at: '2026-04-02T00:00:00Z',
  },
  {
    ...ticket,
    ref: 'AT-30',
    title: 'Bravo matching parent',
    direct_subticket_count: 3,
    created_at: '2026-01-30T00:00:00Z',
    updated_at: '2026-04-03T00:00:00Z',
  },
  {
    ...ticket,
    ref: 'AT-31',
    title: 'Deep matching child',
    parent_ref: 'AT-30',
    parent_title: 'Bravo matching parent',
    created_at: '2026-01-31T00:00:00Z',
    updated_at: '2026-04-04T00:00:00Z',
  },
  {
    ...ticket,
    ref: 'AT-40',
    title: 'Delta standalone',
    ready: false,
    created_at: '2026-01-25T00:00:00Z',
    updated_at: '2026-04-05T00:00:00Z',
  },
];

test.each([
  ['created_at', 'asc', ['AT-12', 'AT-13', 'AT-14', 'AT-114', 'AT-21', 'AT-40', 'AT-30', 'AT-31']],
  ['created_at', 'desc', ['AT-30', 'AT-31', 'AT-40', 'AT-21', 'AT-114', 'AT-14', 'AT-12', 'AT-13']],
  ['updated_at', 'asc', ['AT-21', 'AT-30', 'AT-31', 'AT-40', 'AT-12', 'AT-13', 'AT-14', 'AT-114']],
  ['updated_at', 'desc', ['AT-114', 'AT-14', 'AT-12', 'AT-13', 'AT-40', 'AT-30', 'AT-31', 'AT-21']],
  ['title', 'asc', ['AT-21', 'AT-30', 'AT-31', 'AT-40', 'AT-12', 'AT-13', 'AT-14', 'AT-114']],
  ['title', 'desc', ['AT-114', 'AT-14', 'AT-12', 'AT-13', 'AT-40', 'AT-30', 'AT-31', 'AT-21']],
  ['stage', 'asc', ['AT-30', 'AT-31', 'AT-40', 'AT-14', 'AT-114', 'AT-12', 'AT-13', 'AT-21']],
  ['stage', 'desc', ['AT-21', 'AT-12', 'AT-13', 'AT-114', 'AT-14', 'AT-40', 'AT-30', 'AT-31']],
] as const)(
  'parent groups sort actual context roots and siblings by %s %s, and keyboard navigation follows real rows',
  async (sort, direction, expected) => {
    localStorage.setItem(
      preferencesStorageKey,
      JSON.stringify({
        version: 1,
        selectedProjectId: atlas.id,
        showArchived: false,
        projects: {
          [atlas.id]: {
            view: 'active',
            search: '',
            labelId: '',
            ticketFilter: 'all',
            sort,
            direction,
            collapsed: ['done', 'canceled'],
            ticketOpen: false,
          },
        },
      }),
    );
    const mockApi = api([atlas], parentGroupTickets);
    const last = parentGroupTickets.find((item) => item.ref === expected.at(-1))!;
    vi.mocked(mockApi.getTicket).mockResolvedValue({ ...ticketDetails, ...last });
    render(<App api={mockApi} />);
    const stage = (await screen.findByRole('button', { name: 'To-do 8' })).closest('section')!;
    const rows = within(stage).getAllByRole('button', { name: /^AT-/ });
    expect(rows.map((row) => row.getAttribute('aria-label')!.split(' ')[0])).toEqual(expected);
    const stageNames = screen
      .getAllByRole('button', { name: /^(Backlog|To-do|In-progress|Done|Canceled) \d+$/ })
      .map((heading) => within(heading).getByRole('heading').textContent);
    expect(stageNames).toEqual(
      sort === 'stage' && direction === 'desc'
        ? ['Canceled', 'Done', 'In-progress', 'To-do', 'Backlog']
        : ['Backlog', 'To-do', 'In-progress', 'Done', 'Canceled'],
    );
    rows[0].focus();
    for (const row of rows.slice(1)) {
      await userEvent.keyboard('{ArrowDown}');
      expect(row).toHaveFocus();
    }
    await userEvent.keyboard('{Enter}');
    expect(await screen.findByRole('textbox', { name: 'Title' })).toHaveValue(last.title);
    await userEvent.keyboard('{Escape}');
    expect(await screen.findByRole('button', { name: new RegExp(`^${last.ref} ${last.title}`) })).toHaveFocus();
    const working = screen.getByRole('button', { name: /^AT-11 Alpha working branch/ });
    const reversedStages = sort === 'stage' && direction === 'desc';
    (reversedStages ? rows[0] : rows.at(-1)!).focus();
    await userEvent.keyboard(reversedStages ? '{ArrowUp}' : '{ArrowDown}');
    expect(working).toHaveFocus();
    await userEvent.keyboard(reversedStages ? '{ArrowDown}' : '{ArrowUp}');
    expect(reversedStages ? rows[0] : rows.at(-1)!).toHaveFocus();
    expect(mockApi.updateTicket).not.toHaveBeenCalled();
  },
);

test('filtered stage reveal and manual controls never persist over unfiltered collapse preferences, including remount', async () => {
  const mockApi = api([atlas], parentGroupTickets);
  vi.mocked(mockApi.listTickets).mockImplementation(async (_prefix, _cursor, query) => ({
    tickets: query?.search ? parentGroupTickets.filter((item) => item.title.includes('root')) : parentGroupTickets,
    next_cursor: null,
  }));
  localStorage.setItem(
    preferencesStorageKey,
    JSON.stringify({
      version: 1,
      selectedProjectId: atlas.id,
      showArchived: false,
      projects: {
        [atlas.id]: {
          view: 'active',
          search: '',
          labelId: '',
          ticketFilter: 'all',
          sort: 'created_at',
          direction: 'desc',
          collapsed: ['backlog', 'to-do', 'canceled'],
          ticketOpen: false,
        },
      },
    }),
  );
  const rendered = render(<App api={mockApi} />);
  expect(await screen.findByRole('button', { name: 'Done 1', expanded: true })).toBeVisible();
  await userEvent.type(screen.getByRole('textbox', { name: 'Search tickets' }), 'root');
  await screen.findByRole('button', { name: 'Canceled 1', expanded: true });
  await waitFor(() => expect(screen.getByRole('button', { name: 'To-do 0', expanded: false })).toBeVisible());
  const savedCollapse = () =>
    JSON.parse(localStorage.getItem(preferencesStorageKey)!).projects[atlas.id].collapsed.sort();
  expect(savedCollapse()).toEqual(['backlog', 'canceled', 'to-do']);
  await userEvent.click(screen.getByRole('button', { name: 'Canceled 1', expanded: true }));
  expect(screen.getByRole('button', { name: 'Canceled 1', expanded: false })).toBeVisible();
  await userEvent.selectOptions(screen.getByRole('combobox', { name: 'Sort tickets' }), 'title');
  await waitFor(() =>
    expect(mockApi.listTickets).toHaveBeenLastCalledWith(
      'AT',
      undefined,
      expect.objectContaining({ sort: 'title', search: 'root' }),
      50,
    ),
  );
  expect(screen.getByRole('button', { name: 'Canceled 1', expanded: false })).toBeVisible();
  expect(savedCollapse()).toEqual(['backlog', 'canceled', 'to-do']);
  await userEvent.type(screen.getByRole('textbox', { name: 'Search tickets' }), 's');
  await screen.findByRole('button', { name: 'Canceled 1', expanded: true });
  expect(savedCollapse()).toEqual(['backlog', 'canceled', 'to-do']);
  rendered.unmount();
  render(<App api={mockApi} />);
  expect(await screen.findByRole('button', { name: 'Canceled 1', expanded: true })).toBeVisible();
  await userEvent.clear(screen.getByRole('textbox', { name: 'Search tickets' }));
  expect(await screen.findByRole('button', { name: 'Canceled 1', expanded: false })).toBeVisible();
  expect(await screen.findByRole('button', { name: 'To-do 8', expanded: false })).toBeVisible();
  expect(screen.getByRole('button', { name: 'Backlog 0', expanded: false })).toBeVisible();
  expect(screen.getByRole('button', { name: 'Done 1', expanded: true })).toBeVisible();
  expect(savedCollapse()).toEqual(['backlog', 'canceled', 'to-do']);
});

test.each([false, true])(
  'cross-stage parent groups retain committed metadata, independent stages and action safety (archived=%s)',
  async (archived) => {
    let records = parentGroupTickets.map((item) => ({ ...item, ready: archived ? false : item.ready }));
    const mockApi = api([{ ...atlas, archived }], records);
    vi.mocked(mockApi.listTickets).mockImplementation(async () => ({ tickets: records, next_cursor: null }));
    vi.mocked(mockApi.ticketBlockerCounts).mockResolvedValue({ 'AT-12': 7 });
    vi.mocked(mockApi.ticketSummary).mockResolvedValue({ ticket_count: 70, ready_count: archived ? 0 : 17 });
    vi.mocked(mockApi.getTicket).mockImplementation(async (reference) => ({
      ...ticketDetails,
      ...records.find((item) => item.ref === reference)!,
    }));
    vi.mocked(mockApi.updateTicket).mockImplementation(async (request) => {
      const saved = {
        ...records.find((item) => item.ref === request.reference)!,
        stage: request.input.stage!,
        ready: false,
        revision: 'stage-move',
      };
      records = records.map((item) => (item.ref === saved.ref ? saved : item));
      return { ticket: saved, description: null, changed: true, replayed: false };
    });
    let notify!: (event: RefreshEvent) => void;
    vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
      notify = listener;
      return () => {};
    });
    render(<App api={mockApi} />);
    await screen.findByRole('button', { name: 'To-do 8' });
    expect(await screen.findByText(`70 tickets · Grouped by stage · ${archived ? 0 : 17} ready`)).toBeVisible();
    const todo = stageSection('To-do');
    const working = stageSection('In-progress');
    expect(within(todo).getByLabelText('Context ancestor AT-10 Zulu completed root')).toBeVisible();
    expect(within(working).getByLabelText('Context ancestor AT-10 Zulu completed root')).toBeVisible();
    expect(within(todo).getByLabelText('Context ancestor AT-11 Alpha working branch')).toBeVisible();
    expect(within(todo).getByLabelText('Context ancestor AT-20 Alpha canceled root')).toBeVisible();
    expect(within(todo).queryByLabelText(/Context ancestor AT-12/)).not.toBeInTheDocument();
    expect(within(todo).queryByLabelText(/Context ancestor AT-30/)).not.toBeInTheDocument();
    expect(within(todo).getAllByText('Bravo matching parent')).toHaveLength(1);
    expect(within(todo).getByRole('button', { name: /^AT-30 Bravo matching parent · 3 subtickets/ })).toBeVisible();
    const blocked = within(todo).getByRole('button', {
      name: /^AT-12 Deep blocked match.*2 subtickets.*Backend.*Blocked by 7/,
    });
    expect(blocked).not.toHaveAccessibleName(/Ready/);
    expect(blocked).toHaveTextContent('Blocked · 7');
    expect(blocked).not.toHaveTextContent('To-do');
    expect(within(todo).getByRole('button', { name: /^AT-13 Deep ready leaf/ })).toHaveAccessibleName(
      archived ? /Backend$/ : /Backend · Ready$/,
    );
    await userEvent.click(screen.getByRole('button', { name: 'Done 1', expanded: false }));
    await userEvent.click(screen.getByRole('button', { name: 'Canceled 1', expanded: false }));
    for (const item of records) {
      expect(
        within(
          stageSection(
            { backlog: 'Backlog', 'to-do': 'To-do', 'in-progress': 'In-progress', done: 'Done', canceled: 'Canceled' }[
              item.stage
            ],
          ),
        ).getByRole('button', { name: new RegExp(`^${item.ref} ${item.title}`) }),
      ).toBeVisible();
      expect(screen.getAllByRole('button', { name: new RegExp(`^${item.ref} ${item.title}`) })).toHaveLength(1);
    }
    const context = within(todo).getByLabelText('Context ancestor AT-10 Zulu completed root');
    await userEvent.click(context);
    dragTicket(context, stageSection('Backlog'));
    expect(screen.queryByRole('textbox', { name: 'Title' })).not.toBeInTheDocument();
    expect(mockApi.updateTicket).not.toHaveBeenCalled();
    expect(screen.queryByRole('tree')).not.toBeInTheDocument();
    records = records.map((item) =>
      item.ref === 'AT-12'
        ? {
            ...item,
            labels: [{ ...backendLabel, name: 'Committed label' }],
            blocked: false,
            ready: !archived,
            direct_subticket_count: 4,
            revision: 'metadata-refresh',
          }
        : item,
    );
    vi.mocked(mockApi.ticketBlockerCounts).mockResolvedValue({});
    await act(async () => notify({ status: 'invalidated', code: null, message: null }));
    const refreshed = await screen.findByRole('button', {
      name: /^AT-12 Deep blocked match.*4 subtickets.*Committed label/,
    });
    expect(refreshed).not.toHaveAccessibleName(/Blocked/);
    expect(refreshed).toHaveAccessibleName(archived ? /Committed label$/ : /Committed label · Ready$/);
    dragTicket(refreshed, stageSection('Backlog'));
    if (archived) {
      expect(mockApi.updateTicket).not.toHaveBeenCalled();
      expect(screen.queryByRole('button', { name: 'New ticket' })).not.toBeInTheDocument();
      expect(screen.queryByRole('button', { name: /Add ticket to/ })).not.toBeInTheDocument();
      await userEvent.click(refreshed);
      expect(await screen.findByRole('textbox', { name: 'Title' })).toBeDisabled();
      expect(screen.queryByRole('button', { name: 'Save changes' })).not.toBeInTheDocument();
    } else {
      await waitFor(() => expect(mockApi.updateTicket).toHaveBeenCalledTimes(1));
      expect(vi.mocked(mockApi.updateTicket).mock.calls[0][0]).toEqual({
        request_key: expect.any(String),
        reference: 'AT-12',
        expected_revision: 'metadata-refresh',
        input: { title: null, stage: 'backlog' },
      });
      expect(
        await within(stageSection('Backlog')).findByRole('button', { name: /^AT-12 Deep blocked match/ }),
      ).toBeVisible();
      expect(within(stageSection('To-do')).getByRole('button', { name: /^AT-13 Deep ready leaf/ })).toBeVisible();
      expect(within(stageSection('To-do')).getByLabelText('Context ancestor AT-12 Deep blocked match')).toBeVisible();
      expect(
        within(stageSection('In-progress')).getByRole('button', { name: /^AT-11 Alpha working branch/ }),
      ).toBeVisible();
      expect(within(stageSection('Done')).getByRole('button', { name: /^AT-10 Zulu completed root/ })).toBeVisible();
    }
    expect(mockApi.trashTicket).not.toHaveBeenCalled();
    expect(mockApi.createTicket).not.toHaveBeenCalled();
    expect(mockApi.addDependency).not.toHaveBeenCalled();
  },
);

test('parent-group filters combine server search, labels and readiness without including descendants or context in counts', async () => {
  const mockApi = api([atlas], parentGroupTickets);
  vi.mocked(mockApi.listLabels).mockResolvedValue([backendLabel]);
  vi.mocked(mockApi.ticketSummary).mockResolvedValue({ ticket_count: 70, ready_count: 17 });
  vi.mocked(mockApi.ticketBlockerCounts).mockResolvedValue({ 'AT-12': 7 });
  vi.mocked(mockApi.listTickets).mockImplementation(async (_prefix, _cursor, query) => ({
    tickets: parentGroupTickets.filter(
      (item) =>
        (!query?.search ||
          (query.search === 'description:needle'
            ? item.ref === 'AT-13'
            : query.search === 'AT-30'
              ? item.ref === 'AT-30'
              : item.title.includes(query.search))) &&
        (!query?.label_ids?.length || item.labels.some((label) => query.label_ids!.includes(label.id))) &&
        (!query?.ready || item.ready) &&
        (!query?.blocked || item.blocked),
    ),
    next_cursor: null,
  }));
  vi.mocked(mockApi.getTicket).mockImplementation(async (reference) => ({
    ...ticketDetails,
    ...parentGroupTickets.find((item) => item.ref === reference)!,
  }));
  render(<App api={mockApi} />);
  const search = await screen.findByRole('textbox', { name: 'Search tickets' });
  await userEvent.type(search, 'description:needle');
  await waitFor(() => expect(screen.getByRole('button', { name: 'To-do 1' })).toBeVisible());
  expect(screen.getByRole('button', { name: /^AT-13 Deep ready leaf/ })).toBeVisible();
  expect(screen.getAllByLabelText(/Context ancestor/)).toHaveLength(3);
  expect(screen.getByRole('button', { name: 'In-progress 0' })).toBeVisible();
  expect(screen.getByRole('button', { name: 'Done 0' })).toBeVisible();
  expect(screen.getByRole('button', { name: 'Canceled 0' })).toBeVisible();
  expect(screen.queryByRole('button', { name: /^AT-14/ })).not.toBeInTheDocument();
  await userEvent.selectOptions(screen.getByRole('combobox', { name: 'Filter by label' }), backendLabel.id);
  await userEvent.click(screen.getByRole('button', { name: 'Ready' }));
  await waitFor(() =>
    expect(mockApi.listTickets).toHaveBeenLastCalledWith(
      'AT',
      undefined,
      expect.objectContaining({ search: 'description:needle', label_ids: [backendLabel.id], ready: true }),
      50,
    ),
  );
  expect(screen.getByRole('button', { name: /^AT-13 Deep ready leaf.*Backend.*Ready/ })).toBeVisible();
  await openPaletteTicket('Deep blocked match');
  await userEvent.click(await waitFor(() => ticketsCrumb()));
  expect(search).toHaveFocus();
  expect(screen.getByLabelText('Context ancestor AT-12 Deep blocked match')).toBeVisible();
  expect(screen.queryByRole('button', { name: /^AT-12 Deep blocked match/ })).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Blocked' }));
  expect(await screen.findByText('No tickets match these filters.')).toBeVisible();
  expect(screen.queryByLabelText(/Context ancestor/)).not.toBeInTheDocument();
  await userEvent.clear(search);
  await userEvent.type(search, 'Deep');
  const blocked = await screen.findByRole('button', {
    name: /^AT-12 Deep blocked match.*2 subtickets.*Backend.*Blocked by 7/,
  });
  expect(blocked).not.toHaveAccessibleName(/Ready/);
  expect(screen.queryByRole('button', { name: /^AT-13/ })).not.toBeInTheDocument();
  expect(screen.getAllByLabelText(/Context ancestor/)).toHaveLength(2);
  expect(screen.getByRole('button', { name: 'To-do 1' })).toBeVisible();
  expect(screen.getByText('70 tickets · Grouped by stage · 17 ready')).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: 'All tickets' }));
  await userEvent.selectOptions(screen.getByRole('combobox', { name: 'Filter by label' }), '');
  await userEvent.clear(search);
  await userEvent.type(search, 'AT-30');
  await waitFor(() => expect(screen.getByRole('button', { name: 'To-do 1' })).toBeVisible());
  expect(screen.getByRole('button', { name: /^AT-30 Bravo matching parent.*3 subtickets/ })).toBeVisible();
  expect(screen.queryByRole('button', { name: /^AT-31/ })).not.toBeInTheDocument();
  expect(screen.queryByLabelText(/Context ancestor/)).not.toBeInTheDocument();
  await openPaletteTicket('Deep ready leaf');
  await userEvent.click(await waitFor(() => ticketsCrumb()));
  expect(search).toHaveFocus();
  expect(search).toHaveValue('AT-30');
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
});

test('Load more requests only unresolved ancestor paths, retains earlier families, and refresh resolves all invalidated paths', async () => {
  const root = { ...ticket, ref: 'AT-10', title: 'First root', stage: 'done' as const };
  const parent = { ...ticket, ref: 'AT-11', title: 'First parent', parent_ref: root.ref, parent_title: root.title };
  const first = { ...ticket, ref: 'AT-12', title: 'First match', parent_ref: parent.ref, parent_title: parent.title };
  const sibling = { ...first, ref: 'AT-13', title: 'Later sibling' };
  const otherRoot = { ...root, ref: 'AT-20', title: 'Second root' };
  const otherParent = {
    ...parent,
    ref: 'AT-21',
    title: 'Second parent',
    parent_ref: otherRoot.ref,
    parent_title: otherRoot.title,
  };
  const later = {
    ...first,
    ref: 'AT-22',
    title: 'Later match',
    parent_ref: otherParent.ref,
    parent_title: otherParent.title,
  };
  const mockApi = api([atlas], [root, parent, first, sibling, otherRoot, otherParent, later]);
  vi.mocked(mockApi.listTickets).mockImplementation(async (_prefix, cursor, query) =>
    query?.stages?.[0] !== 'to-do'
      ? { tickets: [], next_cursor: null }
      : cursor
        ? { tickets: [sibling, later], next_cursor: null }
        : { tickets: [first], next_cursor: 'second-page' },
  );
  vi.mocked(mockApi.countTicketsByStage).mockResolvedValue(stageTotals([first, sibling, later]));
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  render(<App api={mockApi} />);
  expect(await screen.findByRole('button', { name: /^AT-12 First match/ })).toBeVisible();
  expect(mockApi.ticketAncestors).toHaveBeenLastCalledWith({ project_prefix: 'AT', ticket_refs: ['AT-12'] });
  expect(screen.getByRole('button', { name: 'To-do 3' })).toBeVisible();
  await revealListEnds();
  expect(await screen.findByRole('button', { name: /^AT-22 Later match/ })).toBeVisible();
  expect(mockApi.ticketAncestors).toHaveBeenCalledTimes(2);
  expect(mockApi.ticketAncestors).toHaveBeenLastCalledWith({ project_prefix: 'AT', ticket_refs: ['AT-22'] });
  for (const ancestor of [root, parent, otherRoot, otherParent]) {
    expect(screen.getByLabelText(`Context ancestor ${ancestor.ref} ${ancestor.title}`)).toBeVisible();
  }
  for (const match of [first, sibling, later]) {
    expect(screen.getAllByRole('button', { name: new RegExp(`^${match.ref} ${match.title}`) })).toHaveLength(1);
  }
  await act(async () => notify({ status: 'invalidated', code: null, message: null }));
  await waitFor(() => expect(mockApi.ticketAncestors).toHaveBeenCalledTimes(3));
  expect(mockApi.ticketAncestors).toHaveBeenLastCalledWith({
    project_prefix: 'AT',
    ticket_refs: ['AT-12', 'AT-13', 'AT-22'],
  });
  expect(screen.getByRole('button', { name: 'To-do 3' })).toBeVisible();
  expect(screen.getAllByLabelText(/Context ancestor/)).toHaveLength(4);
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
});

test('Load more promotes same-stage parent context and cross-stage ancestors without duplicating matches or losing loaded depth', async () => {
  const mockApi = api([atlas], parentGroupTickets);
  const leaf = parentGroupTickets.find((item) => item.ref === 'AT-13')!;
  const later = parentGroupTickets.filter((item) => item.ref !== 'AT-114');
  // The To-do group's first page holds only the leaf; every other read returns the rest.
  vi.mocked(mockApi.listTickets).mockImplementation(async (_prefix, cursor, query) =>
    query?.stages?.[0] === 'to-do' && !cursor
      ? { tickets: [leaf], next_cursor: 'second-page' }
      : { tickets: later, next_cursor: null },
  );
  vi.mocked(mockApi.countTicketsByStage).mockResolvedValue(stageTotals(later));
  vi.mocked(mockApi.ticketSummary).mockResolvedValue({ ticket_count: 70, ready_count: 17 });
  let notify!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    notify = listener;
    return () => {};
  });
  render(<App api={mockApi} />);
  await screen.findByRole('button', { name: /^AT-13 Deep ready leaf/ });
  expect(screen.getByRole('button', { name: 'To-do 7' })).toBeVisible();
  expect(screen.getByLabelText('Context ancestor AT-12 Deep blocked match')).toBeVisible();
  expect(screen.queryByRole('button', { name: /^AT-12/ })).not.toBeInTheDocument();
  expect(mockApi.ticketAncestors).toHaveBeenCalledWith({
    project_prefix: 'AT',
    ticket_refs: expect.arrayContaining(['AT-13']),
  });
  await revealListEnds();
  expect(await screen.findByRole('button', { name: /^AT-12 Deep blocked match/ })).toBeVisible();
  expect(screen.queryByLabelText('Context ancestor AT-12 Deep blocked match')).not.toBeInTheDocument();
  expect(within(stageSection('To-do')).getByLabelText('Context ancestor AT-11 Alpha working branch')).toBeVisible();
  expect(
    within(stageSection('In-progress')).getByRole('button', { name: /^AT-11 Alpha working branch/ }),
  ).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: 'Done 1', expanded: false }));
  await userEvent.click(screen.getByRole('button', { name: 'Canceled 1', expanded: false }));
  await waitFor(() => {
    for (const item of later)
      expect(screen.getAllByRole('button', { name: new RegExp(`^${item.ref} ${item.title}`) })).toHaveLength(1);
  });
  await act(async () => notify({ status: 'invalidated', code: null, message: null }));
  await waitFor(() => expect(mockApi.listTickets).toHaveBeenCalledWith('AT', 'second-page', { stages: ['to-do'] }, 50));
  expect(screen.getByRole('button', { name: 'To-do 7' })).toBeVisible();
  for (const item of later)
    expect(screen.getAllByRole('button', { name: new RegExp(`^${item.ref} ${item.title}`) })).toHaveLength(1);
  expect(screen.getByText('70 tickets · Grouped by stage · 17 ready')).toBeVisible();
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
});
