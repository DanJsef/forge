import { ticketsCrumb } from './test/appFixtures';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, vi } from 'vitest';
import { App } from './App';
import { type ForgeApi, UncertainOutcome } from './api';
import type { TicketDetails, TicketListItem } from './generated/contracts';
import { invoke } from '@tauri-apps/api/core';
import { DraftGuardProvider } from './DraftGuard';
import {
  atlas,
  ticket,
  ticketDetails,
  backendLabel,
  lastDraftState,
  api,
  openPaletteTicket,
  openLabels,
} from './test/appFixtures';
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

beforeEach(() => {
  vi.unstubAllGlobals();
  vi.mocked(invoke).mockImplementation(async (command) => (command === 'discover_work_group_parents' ? [] : undefined));
  localStorage.clear();
  document.documentElement.style.removeProperty('--interface-scale');
});

test('Cmd+K searches project tickets and exposes management commands without a mouse', async () => {
  const second = { ...ticket, ref: 'AT-2', title: 'Second ticket' };
  const mockApi = api([atlas], [ticket, second]);
  vi.mocked(mockApi.listLabels).mockResolvedValue([backendLabel]);
  vi.mocked(mockApi.getTicket).mockImplementation(async (reference) => ({
    ...ticketDetails,
    ...(reference === 'AT-2' ? second : ticket),
  }));
  render(<App api={mockApi} />);
  const row = await screen.findByRole('button', { name: /Map the terrain/ });
  row.focus();

  await userEvent.keyboard('{Meta>}k{/Meta}');
  const palette = screen.getByRole('dialog', { name: 'Command palette' });
  const search = within(palette).getByRole('textbox', {
    name: 'Search tickets, projects, work groups, modules and actions',
  });
  expect(search).toHaveFocus();
  expect(search).not.toHaveAttribute('placeholder');
  await userEvent.type(search, 'Second ticket');
  await userEvent.keyboard('{Enter}');
  expect(await screen.findByRole('heading', { name: 'Second ticket' })).toBeVisible();

  await userEvent.keyboard('{Meta>}k{/Meta}');
  await userEvent.type(
    screen.getByRole('textbox', { name: 'Search tickets, projects, work groups, modules and actions' }),
    'Labels',
  );
  const actions = screen.getByRole('listbox', { name: /^Actions/ });
  expect(within(actions).getByRole('option', { name: 'Manage labels' })).toBeVisible();
  expect(within(screen.getByRole('listbox', { name: /^Modules/ })).queryByRole('option')).not.toBeInTheDocument();
  await userEvent.keyboard('{Enter}');
  const section = await screen.findByRole('button', { name: 'Labels', current: 'page' });
  await waitFor(() => expect(section).toHaveFocus());
  expect(screen.getByRole('region', { name: 'Project labels' })).toBeVisible();

  await userEvent.keyboard('{Meta>}k{/Meta}');
  await userEvent.type(
    screen.getByRole('textbox', { name: 'Search tickets, projects, work groups, modules and actions' }),
    'Create project',
  );
  await userEvent.keyboard('{Enter}');
  expect(await screen.findByRole('dialog', { name: 'Create project' })).toBeVisible();
  expect(screen.getByLabelText('Project name')).toHaveFocus();
});

test('closing the command palette keeps an underlying ticket open and restores focus', async () => {
  render(<App api={api([atlas], [ticket])} />);
  await userEvent.click(await screen.findByRole('button', { name: /Map the terrain/ }));
  const title = await screen.findByLabelText('Title');
  expect(title).toHaveFocus();

  await userEvent.keyboard('{Meta>}k{/Meta}');
  expect(screen.getByRole('dialog', { name: 'Command palette' })).toBeVisible();
  await userEvent.keyboard('{Escape}');

  expect(screen.getByRole('heading', { name: 'Map the terrain' })).toBeVisible();
  await waitFor(() => expect(title).toHaveFocus());
});

test.each(['body', 'Cancel', 'inert origin'])(
  'navigation next-frame focus respects the current %s destination',
  async (destination) => {
    render(<App api={api([atlas])} />);
    await screen.findByText('No tickets yet.');
    const frames = new Map<number, FrameRequestCallback>();
    let nextFrame = 0;
    const request = vi.spyOn(window, 'requestAnimationFrame').mockImplementation((callback) => {
      frames.set(++nextFrame, callback);
      return nextFrame;
    });
    const cancel = vi.spyOn(window, 'cancelAnimationFrame').mockImplementation((id) => {
      frames.delete(id);
    });
    try {
      const trigger = screen.getByRole('button', { name: 'New ticket' });
      fireEvent.click(trigger);
      const dialog = screen.getByRole('dialog', { name: 'New ticket' });
      const title = within(dialog).getByLabelText('Title');
      expect(title).toHaveFocus();
      const cancelButton = within(dialog).getByRole('button', { name: 'Cancel' });
      if (destination === 'body') title.blur();
      else if (destination === 'inert origin') {
        expect(trigger.closest('[inert]')).not.toBeNull();
        trigger.focus(); // Simulate WebKit retaining origin focus while its inert update is pending.
      } else cancelButton.focus();
      act(() => {
        for (const frame of frames.values()) frame(0);
      });
      expect(destination === 'Cancel' ? cancelButton : title).toHaveFocus();
      const captureFrames = [...frames.keys()];
      expect(captureFrames.length).toBeGreaterThan(0);
      fireEvent.click(within(dialog).getByRole('button', { name: 'Hide capture' }));
      for (const frame of captureFrames) expect(cancel).toHaveBeenCalledWith(frame);
      act(() => {
        for (const frame of frames.values()) frame(0);
      });
      expect(trigger).toHaveFocus();
    } finally {
      request.mockRestore();
      cancel.mockRestore();
    }
  },
);

test('capture opened from the palette returns focus to the visible New ticket control', async () => {
  render(<App api={api([atlas])} />);
  await screen.findByText('No tickets yet.');
  await userEvent.keyboard('{Meta>}k{/Meta}');
  await userEvent.type(
    screen.getByRole('textbox', { name: 'Search tickets, projects, work groups, modules and actions' }),
    'New ticket',
  );
  await userEvent.keyboard('{Enter}');
  const dialog = await screen.findByRole('dialog', { name: 'New ticket' });
  expect(within(dialog).getByLabelText('Title')).toHaveFocus();
  await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
  await waitFor(() => expect(screen.getByRole('button', { name: /New ticket/ })).toHaveFocus());
});

test.each(['Trash', 'Project settings'])(
  'palette ticket opening from %s selects Tickets and Back retains the draft',
  async (section) => {
    const mockApi = api([atlas], [ticket]);
    render(<App api={mockApi} />);
    await userEvent.click(await screen.findByRole('button', { name: section }));
    await openPaletteTicket('Map the terrain');
    await screen.findByRole('textbox', { name: 'Title' });
    expect(screen.getByRole('button', { name: 'Tickets', current: 'page' })).toBeVisible();
    await userEvent.type(screen.getByRole('textbox', { name: 'Title' }), ' draft');
    await userEvent.click(ticketsCrumb());
    expect(within(screen.getByRole('navigation', { name: 'Breadcrumb' })).getByText('Tickets')).toHaveAttribute(
      'aria-current',
      'page',
    );
    await userEvent.click(screen.getByRole('button', { name: /AT-1 Map the terrain/ }));
    expect(await screen.findByRole('textbox', { name: 'Title' })).toHaveValue('Map the terrain draft');
  },
);

test.each(['create', 'rename'])('a typed name to %s a label survives repeated navigation', async (kind) => {
  const mockApi = api([atlas], [ticket]);
  vi.mocked(mockApi.listLabels).mockResolvedValue([backendLabel]);
  render(
    <DraftGuardProvider>
      <App api={mockApi} />
    </DraftGuardProvider>,
  );
  await openLabels();
  if (kind === 'create') await userEvent.click(screen.getByRole('button', { name: 'New label' }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Name' }), ' draft');
  const typed = kind === 'create' ? ' draft' : 'Backend draft';
  for (const section of ['Tickets', 'Trash', 'Repository']) {
    await userEvent.click(screen.getByRole('button', { name: section }));
    expect(screen.queryByRole('textbox', { name: 'Name' })).not.toBeInTheDocument();
    await waitFor(() =>
      expect(lastDraftState()).toEqual({
        request: { hasDraft: true, uncertain: false, generation: expect.any(Number) },
      }),
    );
    await openLabels();
    expect(screen.getByRole('textbox', { name: 'Name' })).toHaveValue(typed);
  }
});

test('hidden submitting capture resumes unchanged and a late success leaves the Labels section in control', async () => {
  const mockApi = api([atlas], [ticket]);
  let complete!: (value: { ticket: TicketListItem; replayed: boolean }) => void;
  vi.mocked(mockApi.createTicket).mockImplementation(
    () =>
      new Promise((resolve) => {
        complete = resolve;
      }),
  );
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Add ticket to In-progress' }));
  let dialog = screen.getByRole('dialog', { name: 'New ticket' });
  await userEvent.type(within(dialog).getByLabelText('Title'), 'Retained capture');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Create ticket' }));
  await userEvent.click(within(dialog).getByRole('button', { name: 'Hide capture' }));
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'New ticket' }));
  dialog = screen.getByRole('dialog', { name: 'New ticket' });
  expect(within(dialog).getByLabelText('Title')).toHaveValue('Retained capture');
  expect(within(dialog).getByLabelText('Stage')).toHaveValue('in-progress');
  expect(within(dialog).getByRole('status')).toHaveTextContent('Resuming');
  expect(within(dialog).getByRole('button', { name: 'Saving' })).toBeDisabled();
  await userEvent.click(within(dialog).getByRole('button', { name: 'Hide capture' }));
  await openLabels();
  await userEvent.click(screen.getByRole('button', { name: 'New label' }));
  const labelInput = screen.getByRole('textbox', { name: 'Name' });
  expect(labelInput).toHaveFocus();
  await act(async () =>
    complete({ ticket: { ...ticket, ref: 'AT-2', title: 'Retained capture', stage: 'in-progress' }, replayed: false }),
  );
  expect(screen.getByRole('button', { name: 'Labels' })).toHaveAttribute('aria-current', 'page');
  expect(labelInput).toHaveFocus();
  expect(mockApi.createTicket).toHaveBeenCalledTimes(1);
});

test('a hidden capture commit does not steal ticket search focus', async () => {
  const mockApi = api([atlas], [ticket]);
  let complete!: (value: { ticket: TicketListItem; replayed: boolean }) => void;
  vi.mocked(mockApi.createTicket).mockImplementation(
    () =>
      new Promise((resolve) => {
        complete = resolve;
      }),
  );
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'New ticket' }));
  const dialog = screen.getByRole('dialog', { name: 'New ticket' });
  await userEvent.type(within(dialog).getByLabelText('Title'), 'Late capture');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Create ticket' }));
  await userEvent.click(within(dialog).getByRole('button', { name: 'Hide capture' }));
  const search = screen.getByRole('textbox', { name: 'Search tickets' });
  await userEvent.click(search);
  await act(async () => complete({ ticket: { ...ticket, ref: 'AT-2', title: 'Late capture' }, replayed: false }));
  expect(search).toHaveFocus();
});

test.each(['collapsed', 'filtered'])(
  'Back from a palette ticket preserves a %s view and focuses a safe fallback',
  async (visibility) => {
    const mockApi = api([atlas], [ticket]);
    vi.mocked(mockApi.listTickets).mockImplementation(async (_prefix, _cursor, query) => ({
      tickets: query?.search ? [] : [ticket],
      next_cursor: null,
    }));
    render(<App api={mockApi} />);
    await screen.findByRole('button', { name: /AT-1 Map the terrain/ });
    if (visibility === 'collapsed')
      await userEvent.click(screen.getByRole('button', { name: /To-do/, expanded: true }));
    else {
      await userEvent.type(screen.getByRole('textbox', { name: 'Search tickets' }), 'absent');
      await screen.findByText('No tickets match these filters.');
    }
    await openPaletteTicket('Map the terrain');
    await userEvent.click(await waitFor(() => ticketsCrumb()));
    if (visibility === 'collapsed') {
      expect(screen.getByRole('button', { name: /To-do/, expanded: false })).toHaveFocus();
    } else {
      expect(screen.getByRole('textbox', { name: 'Search tickets' })).toHaveValue('absent');
      expect(screen.getByRole('textbox', { name: 'Search tickets' })).toHaveFocus();
    }
    expect(screen.queryByRole('button', { name: /AT-1 Map the terrain/ })).not.toBeInTheDocument();
  },
);

test('a superseded ticket read never reopens details or steals destination focus', async () => {
  const mockApi = api([atlas], [ticket]);
  let complete!: (details: TicketDetails) => void;
  vi.mocked(mockApi.getTicket).mockImplementation(
    () =>
      new Promise((resolve) => {
        complete = resolve;
      }),
  );
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  await openLabels();
  const destination = screen.getByRole('button', { name: 'Labels', current: 'page' });
  await act(async () => complete(ticketDetails));
  expect(destination).toHaveFocus();
  expect(screen.queryByRole('textbox', { name: 'Title' })).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Labels' })).toHaveAttribute('aria-current', 'page');
});

test('uncertain retained capture resumes its original context and participates in native protection', async () => {
  const mockApi = api([atlas], [ticket]);
  vi.mocked(mockApi.createTicket).mockRejectedValueOnce(new UncertainOutcome());
  render(
    <DraftGuardProvider>
      <App api={mockApi} />
    </DraftGuardProvider>,
  );
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  await userEvent.click(await screen.findByRole('button', { name: 'Add subticket' }));
  let dialog = screen.getByRole('dialog', { name: 'New ticket' });
  await userEvent.type(within(dialog).getByLabelText('Title'), 'First submission');
  await userEvent.selectOptions(within(dialog).getByLabelText('Stage'), 'in-progress');
  await userEvent.type(within(dialog).getByRole('textbox', { name: 'Description Markdown' }), 'Original description');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Create ticket' }));
  await screen.findByRole('button', { name: 'Retry same request' });
  await userEvent.type(within(dialog).getByLabelText('Title'), ' newer');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Hide capture' }));
  await openLabels();
  await waitFor(() =>
    expect(lastDraftState()).toEqual({
      request: { hasDraft: true, uncertain: true, generation: expect.any(Number) },
    }),
  );
  expect(mockApi.createTicket).toHaveBeenCalledTimes(1);
  await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
  await userEvent.click(screen.getByRole('button', { name: 'Add ticket to Done' }));
  dialog = screen.getByRole('dialog', { name: 'New ticket' });
  expect(within(dialog).getByLabelText('Title')).toHaveValue('First submission newer');
  expect(within(dialog).getByLabelText('Stage')).toHaveValue('in-progress');
  expect(within(dialog).getByRole('combobox', { name: 'Parent ticket' })).toHaveValue('AT-1');
  expect(within(dialog).getByRole('textbox', { name: 'Description Markdown' })).toHaveValue('Original description');
  expect(within(dialog).getByRole('button', { name: 'Cancel' })).toBeDisabled();
  await userEvent.click(within(dialog).getByRole('button', { name: 'Retry same request' }));
  expect(within(dialog).getByRole('alert')).toHaveTextContent('Newer draft retained');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
  await userEvent.click(screen.getByRole('button', { name: 'Add ticket to Done' }));
  dialog = screen.getByRole('dialog', { name: 'New ticket' });
  expect(within(dialog).getByLabelText('Title')).toHaveValue('');
  expect(within(dialog).getByLabelText('Stage')).toHaveValue('done');
});

test('a hidden Label write retains uncertainty and newer typing without replaying on navigation', async () => {
  const mockApi = api([atlas], [ticket]);
  let reject!: (error: unknown) => void;
  vi.mocked(mockApi.createLabel).mockImplementationOnce(
    () =>
      new Promise((_resolve, fail) => {
        reject = fail;
      }),
  );
  render(
    <DraftGuardProvider>
      <App api={mockApi} />
    </DraftGuardProvider>,
  );
  await openLabels();
  await userEvent.click(screen.getByRole('button', { name: 'New label' }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Name' }), 'Submitted');
  await userEvent.click(screen.getByRole('button', { name: 'Create label' }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Name' }), ' newer');
  const submitted = vi.mocked(mockApi.createLabel).mock.calls[0][0];
  await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
  const search = screen.getByRole('textbox', { name: 'Search tickets' });
  await act(async () => reject(new UncertainOutcome()));
  expect(search).toHaveFocus();
  await waitFor(() =>
    expect(lastDraftState()).toEqual({
      request: { hasDraft: true, uncertain: true, generation: expect.any(Number) },
    }),
  );
  await openLabels();
  expect(screen.getByRole('textbox', { name: 'Name' })).toHaveValue('Submitted newer');
  expect(mockApi.createLabel).toHaveBeenCalledTimes(1);
  await userEvent.click(screen.getByRole('button', { name: 'Retry same request' }));
  expect(vi.mocked(mockApi.createLabel).mock.calls[1][0]).toBe(submitted);
  expect(screen.getByRole('textbox', { name: 'Name' })).toHaveValue('Submitted newer');
});

test('restore selection survives navigation and refreshed Trash rows without a write', async () => {
  const trashed = { ...ticket, trashed_at: '2026-09-21T00:00:00Z', ready: false };
  const mockApi = api([atlas], []);
  vi.mocked(mockApi.listTrashedTickets)
    .mockResolvedValueOnce({ tickets: [trashed], next_cursor: null })
    .mockResolvedValue({ tickets: [{ ...trashed, revision: 'changed-while-away' }], next_cursor: null });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Trash' }));
  await userEvent.click(await screen.findByRole('checkbox', { name: 'Select AT-1 Map the terrain' }));
  await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
  await userEvent.click(screen.getByRole('button', { name: 'Trash' }));
  expect(await screen.findByRole('checkbox', { name: 'Select AT-1 Map the terrain' })).toBeChecked();
  expect(screen.getByRole('button', { name: 'Restore' })).toBeEnabled();
  expect(mockApi.restoreTickets).not.toHaveBeenCalled();
});

test('late trash completion does not supersede opening a different Ticket', async () => {
  const second = { ...ticket, ref: 'AT-2', title: 'Second ticket' };
  const mockApi = api([atlas], [ticket, second]);
  let completeTrash!: (value: Awaited<ReturnType<ForgeApi['trashTicket']>>) => void;
  let completeRead!: (details: TicketDetails) => void;
  vi.mocked(mockApi.trashTicket).mockImplementation(
    () =>
      new Promise((resolve) => {
        completeTrash = resolve;
      }),
  );
  vi.mocked(mockApi.getTicket).mockImplementation((reference) =>
    reference === 'AT-1'
      ? Promise.resolve(ticketDetails)
      : new Promise((resolve) => {
          completeRead = resolve;
        }),
  );
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  await userEvent.click(await screen.findByRole('button', { name: 'Move to trash' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Confirm trash' }));
  await userEvent.click(ticketsCrumb());
  await userEvent.click(screen.getByRole('button', { name: /AT-2 Second ticket/ }));
  await act(async () =>
    completeTrash({
      root: { ...ticket, trashed_at: '2026-09-21T00:00:00Z' },
      scope: { affected_refs: ['AT-1'], removed_links: [] },
      subtree_count: 1,
      removed_link_count: 0,
      changed: true,
      replayed: false,
    }),
  );
  await act(async () => completeRead({ ...ticketDetails, ...second }));
  expect(await screen.findByRole('textbox', { name: 'Title' })).toHaveValue('Second ticket');
  expect(screen.getByRole('textbox', { name: 'Title' })).toHaveFocus();
});

test('a failed palette read in Trash cannot offer trashed fallback tickets', async () => {
  const trashed = { ...ticket, title: 'Only in Trash', trashed_at: '2026-09-21T00:00:00Z' };
  const mockApi = api([atlas], []);
  vi.mocked(mockApi.listTrashedTickets).mockResolvedValue({ tickets: [trashed], next_cursor: null });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Trash' }));
  await screen.findByRole('button', { name: /Only in Trash/ });
  vi.mocked(mockApi.listTickets).mockRejectedValue(new Error('Active tickets unavailable'));
  await userEvent.keyboard('{Meta>}k{/Meta}');
  await screen.findByRole('option', { name: /Search tickets/ });
  expect(screen.queryByRole('option', { name: /Only in Trash/ })).not.toBeInTheDocument();
});

test.each(['not_found', 'ticket_trashed'])(
  'a palette Ticket rejected with %s never falls through to an include-Trash read',
  async (code) => {
    const mockApi = api([atlas], [ticket]);
    vi.mocked(mockApi.getTicket)
      .mockRejectedValueOnce({ code })
      .mockResolvedValue({ ...ticketDetails, trashed_at: '2026-09-21T00:00:00Z' });
    render(<App api={mockApi} />);
    await screen.findByRole('button', { name: /AT-1 Map the terrain/ });
    await openPaletteTicket('Map the terrain');
    expect(mockApi.getTicket).toHaveBeenCalledTimes(1);
    expect(mockApi.getTicket).toHaveBeenCalledWith('AT-1');
    expect(screen.queryByText('This ticket is in trash and cannot be edited.')).not.toBeInTheDocument();
  },
);

test('a superseded palette read keeps its active-only policy after a newer row opens', async () => {
  const second = { ...ticket, ref: 'AT-2', title: 'Second ticket' };
  const mockApi = api([atlas], [ticket, second]);
  let rejectFirst!: (error: unknown) => void;
  vi.mocked(mockApi.getTicket).mockImplementation((reference) =>
    reference === 'AT-1'
      ? new Promise((_resolve, reject) => {
          rejectFirst = reject;
        })
      : Promise.resolve({ ...ticketDetails, ...second }),
  );
  render(<App api={mockApi} />);
  await screen.findByRole('button', { name: /AT-1 Map the terrain/ });
  await openPaletteTicket('Map the terrain');
  await userEvent.click(screen.getByRole('button', { name: /AT-2 Second ticket/ }));
  await act(async () => rejectFirst({ code: 'not_found' }));
  expect(mockApi.getTicket).not.toHaveBeenCalledWith('AT-1', true);
  expect(await screen.findByRole('textbox', { name: 'Title' })).toHaveValue('Second ticket');
});

test('retained captures in different Projects focus only the visible Project draft', async () => {
  const beacon = { ...atlas, id: 'project-2', name: 'Beacon', prefix: 'BE' };
  render(<App api={api([atlas, beacon], [ticket])} />);
  await userEvent.click(await screen.findByRole('button', { name: 'New ticket' }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Title' }), 'Atlas draft');
  await userEvent.click(screen.getByRole('button', { name: 'Hide capture' }));
  await userEvent.click(screen.getByRole('button', { name: 'Beacon (BE), 0 unfinished tickets' }));
  await userEvent.click(screen.getByRole('button', { name: 'New ticket' }));
  const title = screen.getByRole('textbox', { name: 'Title' });
  expect(title).toHaveValue('');
  expect(title).toHaveFocus();
});

test('Back focuses the collapsed Stage even when filters omit the Ticket', async () => {
  const mockApi = api([atlas], [ticket]);
  vi.mocked(mockApi.listTickets).mockImplementation(async (_prefix, _cursor, query) => ({
    tickets: query?.search ? [] : [ticket],
    next_cursor: null,
  }));
  render(<App api={mockApi} />);
  await userEvent.type(await screen.findByRole('textbox', { name: 'Search tickets' }), 'absent');
  await screen.findByText('No tickets match these filters.');
  await userEvent.click(screen.getByRole('button', { name: /To-do/, expanded: true }));
  await openPaletteTicket('Map the terrain');
  await userEvent.click(await waitFor(() => ticketsCrumb()));
  expect(screen.getByRole('button', { name: /To-do/, expanded: false })).toHaveFocus();
  expect(screen.getByRole('textbox', { name: 'Search tickets' })).toHaveValue('absent');
});

test('command palette opens an active ticket from trash with the active-ticket adapter path', async () => {
  const trashed = { ...ticket, ref: 'AT-2', title: 'Old ticket', trashed_at: '2026-09-21T00:00:00Z', ready: false };
  const mockApi = api([atlas], [ticket]);
  vi.mocked(mockApi.listTrashedTickets).mockResolvedValue({ tickets: [trashed], next_cursor: null });
  render(<App api={mockApi} />);
  await screen.findByRole('button', { name: /Map the terrain/ });
  await userEvent.click(screen.getByRole('button', { name: 'Trash' }));
  await screen.findByRole('button', { name: /Old ticket/ });

  await openPaletteTicket('Map the terrain');

  expect(await screen.findByRole('heading', { name: 'Map the terrain' })).toBeVisible();
  expect(mockApi.getTicket).toHaveBeenLastCalledWith('AT-1');
  await userEvent.keyboard('{Escape}');
  expect(screen.getByRole('button', { name: 'Tickets' })).toHaveAttribute('aria-current', 'page');
});

test('full ticket view hides the list title and filter rows and N opens title-first capture', async () => {
  render(<App api={api([atlas], [ticket])} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  expect(await screen.findByRole('heading', { name: 'Map the terrain' })).toBeVisible();
  expect(screen.queryByRole('heading', { name: 'All tickets' })).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Ready' })).not.toBeInTheDocument();
  expect(within(screen.getByRole('navigation', { name: 'Breadcrumb' })).getByText('Ready')).toBeVisible();
  // The open ticket owns the Breadcrumb bar, so N opens capture.
  expect(screen.queryByRole('button', { name: 'New ticket' })).toBeNull();
  const title = screen.getByRole('textbox', { name: 'Title' });
  await waitFor(() => expect(title).toHaveFocus());
  title.blur();
  await userEvent.keyboard('n');
  expect(within(screen.getByRole('dialog', { name: 'New ticket' })).getByLabelText('Title')).toHaveFocus();
});

test('/ focuses ticket search but ordinary typing in fields is not intercepted', async () => {
  render(<App api={api([atlas], [ticket])} />);
  await screen.findByRole('button', { name: /Map the terrain/ });
  await userEvent.keyboard('/');
  const projectSearch = screen.getByRole('textbox', { name: 'Search tickets' });
  expect(projectSearch).toHaveFocus();
  expect(projectSearch).not.toHaveAttribute('placeholder');
  expect(projectSearch).toHaveAttribute('aria-keyshortcuts', '/');
  expect(projectSearch.parentElement?.querySelector('kbd')).toHaveTextContent('/');
  expect(projectSearch.parentElement?.querySelector('kbd')).toHaveAttribute('aria-hidden', 'true');
  await userEvent.type(projectSearch, 'n/e');
  expect(projectSearch).toHaveValue('n/e');
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
});

test.each(['Trash', 'Project settings'])('/ returns from %s to project ticket search', async (section) => {
  render(<App api={api([atlas], [ticket])} />);
  const navigation = await screen.findByRole('button', { name: section });
  await userEvent.click(navigation);
  navigation.focus(); // The shortcut respects typing in destination fields.
  await userEvent.keyboard('/');
  await waitFor(() => expect(screen.getByRole('textbox', { name: 'Search tickets' })).toHaveFocus());
});

test('/ searches the project without discarding an open ticket draft', async () => {
  render(<App api={api([atlas], [ticket])} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Title' }), ' draft');
  await userEvent.tab({ shift: true });
  await userEvent.keyboard('/');
  await waitFor(() => expect(screen.getByRole('textbox', { name: 'Search tickets' })).toHaveFocus());
  expect(screen.queryByRole('textbox', { name: 'Title' })).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: /AT-1 Map the terrain/ }));
  expect(screen.getByRole('textbox', { name: 'Title' })).toHaveValue('Map the terrain draft');
});

test('N opens title-first ticket capture without intercepting typing', async () => {
  render(<App api={api([atlas])} />);
  await screen.findByText('No tickets yet.');
  await userEvent.keyboard('n');
  const dialog = screen.getByRole('dialog', { name: 'New ticket' });
  const title = within(dialog).getByLabelText('Title');
  expect(title).toHaveFocus();
  expect(within(dialog).getByLabelText('Stage')).toHaveValue('backlog');
  expect(title).toHaveAttribute('placeholder', 'What needs doing?');
  expect(within(dialog).getByText(/Only a title is required/)).toBeVisible();

  await userEvent.type(title, 'new ticket');
  expect(screen.getAllByRole('dialog')).toHaveLength(1);
});

test('the palette groups results into sections that Tab, arrows and search move through', async () => {
  const second = { ...ticket, ref: 'AT-2', title: 'Second ticket' };
  const beacon = { ...atlas, id: 'project-2', name: 'Beacon', prefix: 'BE', archived: true };
  render(<App api={api([atlas, beacon], [ticket, second])} />);
  await screen.findByRole('button', { name: /Map the terrain/ });
  await userEvent.keyboard('{Meta>}k{/Meta}');
  const palette = within(screen.getByRole('dialog', { name: 'Command palette' }));
  const search = palette.getByRole('textbox', { name: 'Search tickets, projects, work groups, modules and actions' });
  const selected = () => palette.getByRole('option', { selected: true });
  expect(await palette.findByRole('listbox', { name: 'Tickets, 2' })).toBeVisible();
  for (const name of ['Projects, 2', 'Modules, 5', 'Actions, 6', 'Work groups, 0'])
    expect(palette.getByRole('listbox', { name })).toBeVisible();
  expect(palette.getByRole('option', { name: /Beacon.*BE · Archived/ })).toBeVisible();
  expect(palette.queryByRole('option', { name: /Inspect|Manage project labels/ })).not.toBeInTheDocument();
  expect(selected()).toHaveTextContent('Map the terrain');
  expect(search).toHaveAttribute('aria-activedescendant', selected().id);
  expect(palette.getByText(/Tab/).closest('p')).toHaveTextContent('↑↓ Move Tab Next section Enter Open Esc Close');

  await userEvent.keyboard('{ArrowDown}{ArrowDown}');
  expect(selected()).toHaveTextContent('Second ticket');
  await userEvent.keyboard('{Tab}');
  expect(selected()).toHaveTextContent('New ticket');
  await userEvent.keyboard('{Tab}');
  expect(selected()).toHaveTextContent('Beacon');
  await userEvent.keyboard('{Shift>}{Tab}{/Shift}');
  expect(selected()).toHaveTextContent('New ticket');
  await userEvent.keyboard('{ArrowUp}');
  expect(selected()).toHaveTextContent('New ticket');

  await userEvent.type(search, 'trash');
  expect(selected()).toHaveTextContent('Trash');
  expect(palette.getByRole('listbox', { name: 'Tickets, 0' })).toHaveTextContent('No matches');
  await userEvent.keyboard('{Enter}');
  expect(await screen.findByRole('button', { name: 'Trash' })).toHaveAttribute('aria-current', 'page');
});

test('the palette with no project selected offers Create project', async () => {
  render(<App api={api([])} />);
  await screen.findByRole('button', { name: /Create project/ });
  await userEvent.keyboard('{Meta>}k{/Meta}');
  const palette = within(screen.getByRole('dialog', { name: 'Command palette' }));
  expect(palette.getByRole('option', { name: 'Create project', selected: true })).toBeVisible();
  await userEvent.keyboard('{Enter}');
  expect(await screen.findByRole('dialog', { name: 'Create project' })).toBeVisible();
});

test('the palette in an archived project hides Work groups and offers only actions that write no ticket', async () => {
  const archived = { ...atlas, archived: true };
  render(<App api={api([archived], [ticket])} />);
  await screen.findByRole('button', { name: /Map the terrain/ });
  await userEvent.keyboard('{Meta>}k{/Meta}');
  const palette = within(screen.getByRole('dialog', { name: 'Command palette' }));
  expect(await palette.findByRole('listbox', { name: 'Tickets, 1' })).toBeVisible();
  expect(palette.queryByRole('listbox', { name: /Work groups/ })).not.toBeInTheDocument();
  const actions = palette.getByRole('listbox', { name: 'Actions, 3' });
  expect(
    within(actions)
      .getAllByRole('option')
      .map((option) => option.firstChild?.textContent),
  ).toEqual(['Search tickets', 'Manage labels', 'Restore project']);
  await userEvent.type(palette.getByRole('textbox'), 'zzz');
  expect(palette.getByRole('listbox', { name: 'Actions, 0' })).toHaveTextContent('No matches');
});
