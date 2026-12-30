import { ticketsCrumb } from './test/appFixtures';
import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, vi } from 'vitest';
import { App } from './App';
import { type RefreshEvent, UncertainOutcome } from './api';
import { invoke } from '@tauri-apps/api/core';
import { DraftGuardProvider } from './DraftGuard';
import { preferencesStorageKey } from './preferences';
import { atlas, ticket, ticketDetails, api, lastDraftState } from './test/appFixtures';
import { deferred } from './test/deferred';
import { revealListEnds } from './test/intersection';
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

beforeEach(() => {
  vi.unstubAllGlobals();
  vi.mocked(invoke).mockImplementation(async (command) => (command === 'discover_work_group_parents' ? [] : undefined));
  localStorage.clear();
  document.documentElement.style.removeProperty('--interface-scale');
});

const precedes = (a: Node, b: Node) => Boolean(a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING);

test('ticket detail puts properties and relationships in a named sidebar between the title and the document column', async () => {
  render(<App api={api([atlas], [ticket])} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const description = await screen.findByRole('region', { name: 'Description · Markdown' });
  const sidebar = screen.getByRole('complementary', { name: 'Ticket properties' });
  const title = screen.getByRole('textbox', { name: 'Title' });
  const inSidebar = [
    within(sidebar).getByLabelText('Stage'),
    within(sidebar).getByLabelText('Parent ticket'),
    within(sidebar).getByLabelText('Edit ticket labels'),
    within(sidebar).getByRole('region', { name: 'Dependencies' }),
    within(sidebar).getByRole('region', { name: 'Subtickets 0' }),
    within(sidebar).getByRole('region', { name: 'Ticket timestamps' }),
    await within(sidebar).findByRole('region', { name: 'Attachments' }),
  ];
  inSidebar.slice(1).forEach((element, index) => expect(precedes(inSidebar[index], element)).toBe(true));
  expect(within(sidebar).getByRole('heading', { name: 'Blocked by 0' })).toBeVisible();
  expect(within(sidebar).getByRole('heading', { name: 'Blocks' })).toBeVisible();

  const readingOrder = [
    title,
    sidebar,
    description,
    screen.getByRole('button', { name: 'Save changes' }),
    screen.getByRole('button', { name: 'Move to trash' }),
    screen.getByRole('region', { name: 'Comments' }),
  ];
  readingOrder.slice(1).forEach((element, index) => expect(precedes(readingOrder[index], element)).toBe(true));
  for (const element of [title, ...readingOrder.slice(2)]) expect(sidebar).not.toContainElement(element);
});

test('posting a Markdown comment leaves a dirty ticket draft alone and appears below Trash', async () => {
  const mockApi = api([atlas], [ticket]);
  const comment = {
    id: 'note-1',
    ticket_ref: 'AT-1',
    body: '**A decision**',
    created_at: '2026-10-01T00:00:00Z',
    edited_at: null,
    revision: 'comment-1',
  };
  vi.mocked(mockApi.addComment).mockResolvedValue({ comment, changed: true, replayed: false });
  vi.mocked(mockApi.listComments)
    .mockResolvedValueOnce({ comments: [], next_cursor: null })
    .mockResolvedValue({ comments: [comment], next_cursor: null });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  await userEvent.type(await screen.findByRole('textbox', { name: 'Title' }), ' unfinished');
  const composer = await screen.findByRole('textbox', { name: 'New comment Markdown' });
  expect(
    screen.getByRole('button', { name: 'Move to trash' }).compareDocumentPosition(composer) &
      Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  await userEvent.type(composer, '**A decision**');
  expect(mockApi.addComment).not.toHaveBeenCalled();
  await userEvent.click(screen.getByRole('button', { name: 'Post comment' }));
  expect(await screen.findByText('A decision')).toBeVisible();
  expect(screen.getByRole('textbox', { name: 'Title' })).toHaveValue('Map the terrain unfinished');
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
  expect(composer).toHaveValue('');
  await userEvent.type(composer, 'Next note draft');
  await userEvent.click(screen.getByRole('button', { name: 'Save changes' }));
  expect(composer).toHaveValue('Next note draft');
  expect(mockApi.addComment).toHaveBeenCalledTimes(1);
});

test('uncertain comment submissions retry the immutable request and retain newer typing', async () => {
  const mockApi = api([atlas], [ticket]);
  const comment = {
    id: 'note-1',
    ticket_ref: 'AT-1',
    body: 'Submitted',
    created_at: '2026-10-01T00:00:00Z',
    edited_at: null,
    revision: 'r1',
  };
  let resolve!: (value: { comment: typeof comment; changed: boolean; replayed: boolean }) => void;
  vi.mocked(mockApi.addComment)
    .mockRejectedValueOnce(new UncertainOutcome())
    .mockImplementationOnce(
      () =>
        new Promise((done) => {
          resolve = done;
        }),
    );
  render(
    <DraftGuardProvider>
      <App api={mockApi} />
    </DraftGuardProvider>,
  );
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const composer = await screen.findByRole('textbox', { name: 'New comment Markdown' });
  await userEvent.type(composer, 'Submitted');
  await userEvent.click(screen.getByRole('button', { name: 'Post comment' }));
  expect(await screen.findByRole('button', { name: 'Retry same comment request' })).toBeVisible();
  expect(composer).toHaveValue('Submitted');
  const request = vi.mocked(mockApi.addComment).mock.calls[0][0];
  await userEvent.clear(composer);
  await userEvent.type(composer, 'Newer draft');
  await userEvent.click(screen.getByRole('button', { name: 'Retry same comment request' }));
  expect(vi.mocked(mockApi.addComment).mock.calls[1][0]).toEqual(request);
  vi.mocked(mockApi.listComments).mockResolvedValue({ comments: [comment], next_cursor: null });
  await act(async () => resolve({ comment, changed: true, replayed: true }));
  expect(await screen.findByText('Submitted')).toBeVisible();
  expect(composer).toHaveValue('Newer draft');
  await userEvent.click(ticketsCrumb());
  await userEvent.click(screen.getByRole('button', { name: /AT-1 Map the terrain/ }));
  expect(screen.getByRole('textbox', { name: 'New comment Markdown' })).toHaveValue('Newer draft');
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith('set_draft_state', {
      request: { hasDraft: true, uncertain: false, generation: expect.any(Number) },
    }),
  );
});

test('a confirmed comment write with failed read recovers by reading, not posting again', async () => {
  const mockApi = api([atlas], [ticket]);
  const comment = {
    id: 'note-1',
    ticket_ref: 'AT-1',
    body: 'Durable note',
    created_at: '2026-10-01T00:00:00Z',
    edited_at: null,
    revision: 'r1',
  };
  vi.mocked(mockApi.addComment).mockResolvedValue({ comment, changed: true, replayed: false });
  vi.mocked(mockApi.listComments)
    .mockResolvedValueOnce({ comments: [], next_cursor: null })
    .mockRejectedValueOnce(new Error('Read failed'))
    .mockResolvedValue({ comments: [comment], next_cursor: null });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const composer = await screen.findByRole('textbox', { name: 'New comment Markdown' });
  await userEvent.type(composer, 'Durable note');
  await userEvent.click(screen.getByRole('button', { name: 'Post comment' }));
  expect(await screen.findByRole('button', { name: 'Retry comment read' })).toBeVisible();
  expect(screen.getByText('Durable note')).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: 'Retry comment read' }));
  await waitFor(() => expect(screen.queryByRole('button', { name: 'Retry comment read' })).not.toBeInTheDocument());
  expect(mockApi.addComment).toHaveBeenCalledTimes(1);
});

test('comment edits require explicit stale reconciliation and permanent deletion confirmation', async () => {
  const mockApi = api([atlas], [ticket]);
  const comment = {
    id: 'note-1',
    ticket_ref: 'AT-1',
    body: 'Original',
    created_at: '2026-10-01T00:00:00Z',
    edited_at: null,
    revision: 'r1',
  };
  vi.mocked(mockApi.listComments).mockResolvedValue({ comments: [comment], next_cursor: null });
  let refresh!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    refresh = listener;
    return () => {};
  });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  await userEvent.click(await screen.findByRole('button', { name: 'Edit comment' }));
  const editor = screen.getByRole('textbox', { name: 'Edit comment note-1 Markdown' });
  await userEvent.clear(editor);
  await userEvent.type(editor, 'My correction');
  const changed = { ...comment, body: 'External correction', revision: 'r2', edited_at: '2026-10-02T00:00:00Z' };
  vi.mocked(mockApi.listComments).mockResolvedValue({ comments: [changed], next_cursor: null });
  await act(async () => refresh({ status: 'invalidated', code: null, message: null }));
  expect(await screen.findByText('External correction')).toBeVisible();
  expect(editor).toHaveValue('My correction');
  expect(editor).toHaveFocus();
  expect(screen.getByRole('button', { name: 'Save comment' })).toBeDisabled();
  expect(screen.queryByText('Review refreshed ticket')).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Keep my comment edits against this revision' }));
  const edited = { ...changed, body: 'My correction', revision: 'r3' };
  vi.mocked(mockApi.updateComment).mockResolvedValue({ comment: edited, changed: true, replayed: false });
  vi.mocked(mockApi.listComments).mockResolvedValue({ comments: [edited], next_cursor: null });
  await userEvent.click(screen.getByRole('button', { name: 'Save comment' }));
  expect(await screen.findByText('My correction')).toBeVisible();
  expect(vi.mocked(mockApi.updateComment).mock.calls[0][0].expected_revision).toBe('r2');
  expect(screen.getByText(/Edited/)).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: 'Delete comment' }));
  const dialog = screen.getByRole('alertdialog', { name: 'Permanently delete comment' });
  expect(dialog).toHaveTextContent('cannot be undone');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel deletion' }));
  expect(mockApi.deleteComment).not.toHaveBeenCalled();
  vi.mocked(mockApi.deleteComment).mockResolvedValue({ comment: edited, changed: true, replayed: false });
  vi.mocked(mockApi.listComments).mockResolvedValue({ comments: [], next_cursor: null });
  await userEvent.click(screen.getByRole('button', { name: 'Delete comment' }));
  await userEvent.click(
    within(screen.getByRole('alertdialog')).getByRole('button', { name: 'Permanently delete comment' }),
  );
  await waitFor(() => expect(screen.queryByText('My correction')).not.toBeInTheDocument());
});

test.each(['cancelling a changed edit', 'discarding the draft of a deleted comment'])(
  '%s takes effect at once and lifts the quit warning',
  async (action) => {
    // The macOS web view never shows the browser's confirmation box and answers no.
    vi.stubGlobal('confirm', () => false);
    const mockApi = api([atlas], [ticket]);
    const comment = {
      id: 'note-1',
      ticket_ref: 'AT-1',
      body: 'Original',
      created_at: '2026-10-01T00:00:00Z',
      edited_at: null,
      revision: 'r1',
    };
    vi.mocked(mockApi.listComments).mockResolvedValue({ comments: [comment], next_cursor: null });
    render(
      <DraftGuardProvider>
        <App api={mockApi} />
      </DraftGuardProvider>,
    );
    await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
    await userEvent.click(await screen.findByRole('button', { name: 'Edit comment' }));
    await userEvent.type(screen.getByRole('textbox', { name: 'Edit comment note-1 Markdown' }), ' and more');
    await waitFor(() => expect(lastDraftState()).toMatchObject({ request: { hasDraft: true } }));
    if (action.startsWith('discarding')) {
      vi.mocked(mockApi.listComments).mockResolvedValue({ comments: [], next_cursor: null });
      await userEvent.click(screen.getByRole('button', { name: 'Refresh comments' }));
      await userEvent.click(await screen.findByRole('button', { name: 'Discard retained comment draft' }));
    } else await userEvent.click(screen.getByRole('button', { name: 'Cancel comment edit' }));

    expect(screen.queryByDisplayValue('Original and more')).not.toBeInTheDocument();
    await waitFor(() => expect(lastDraftState()).toMatchObject({ request: { hasDraft: false } }));
    expect(mockApi.updateComment).not.toHaveBeenCalled();
  },
);

test('comment keyboard actions are separate from ticket Save and read-only transitions retain drafts', async () => {
  const mockApi = api([atlas], [ticket]);
  let refresh!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    refresh = listener;
    return () => {};
  });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  await userEvent.type(await screen.findByRole('textbox', { name: 'Title' }), ' dirty');
  const composer = await screen.findByRole('textbox', { name: 'New comment Markdown' });
  await userEvent.type(composer, 'Unsent note');
  await userEvent.keyboard('{Meta>}{Enter}{/Meta}');
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
  expect(mockApi.addComment).not.toHaveBeenCalled();
  vi.mocked(mockApi.listProjects).mockResolvedValue([{ ...atlas, archived: true, revision: 'archived' }]);
  await act(async () => refresh({ status: 'invalidated', code: null, message: null }));
  expect(await screen.findByText(/Comments are read-only/)).toBeVisible();
  expect(composer).toHaveValue('Unsent note');
  expect(screen.getByRole('button', { name: 'Post comment' })).toBeDisabled();
  vi.mocked(mockApi.listProjects).mockResolvedValue([atlas]);
  await act(async () => refresh({ status: 'invalidated', code: null, message: null }));
  await waitFor(() => expect(screen.getByRole('button', { name: 'Post comment' })).toBeEnabled());
  expect(composer).toHaveValue('Unsent note');
});

test('comment pagination and external refresh preserve loaded history, safe Markdown, and a focused draft', async () => {
  const mockApi = api([atlas], [ticket]);
  const comments = Array.from({ length: 13 }, (_, i) => ({
    id: `note-${i}`,
    ticket_ref: 'AT-1',
    body: `Note ${i}`,
    created_at: `2026-10-${String(20 - i).padStart(2, '0')}T00:00:00Z`,
    edited_at: null,
    revision: `r${i}`,
  }));
  comments[0].body = '[unsafe](javascript:alert%281%29) **Latest note**';
  vi.mocked(mockApi.listComments).mockImplementation(async (request) =>
    request.cursor
      ? { comments: comments.slice(10), next_cursor: null }
      : { comments: comments.slice(0, 10), next_cursor: 'older' },
  );
  let refresh!: (event: RefreshEvent) => void;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    refresh = listener;
    return () => {};
  });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  expect(await screen.findByText('Latest note')).toBeVisible();
  expect(screen.queryByText('Note 10')).not.toBeInTheDocument();
  expect(screen.queryByRole('link', { name: 'unsafe' })).not.toBeInTheDocument();
  await revealListEnds();
  expect(await screen.findByText('Note 12')).toBeVisible();
  expect(mockApi.listComments).toHaveBeenCalledTimes(2);
  const composer = screen.getByRole('textbox', { name: 'New comment Markdown' });
  await userEvent.type(composer, 'Unsent');
  const newer = { ...comments[0], id: 'new-arrival', body: 'External arrival', created_at: '2026-10-21T00:00:00Z' };
  const refreshed = [newer, ...comments];
  vi.mocked(mockApi.listComments).mockImplementation(async (request) =>
    request.cursor
      ? { comments: refreshed.slice(10), next_cursor: null }
      : { comments: refreshed.slice(0, 10), next_cursor: 'older-now' },
  );
  await act(async () => refresh({ status: 'invalidated', code: null, message: null }));
  expect(await screen.findByText('External arrival')).toBeVisible();
  expect(screen.getByText('Note 12')).toBeVisible();
  expect(screen.getAllByText('Note 9')).toHaveLength(1);
  expect(composer).toHaveValue('Unsent');
  expect(composer).toHaveFocus();
});

test.each(['add', 'update'] as const)(
  'late %s comment success retains an edited-then-reverted draft version',
  async (kind) => {
    const mockApi = api([atlas], [ticket]);
    const comment = {
      id: 'note-1',
      ticket_ref: 'AT-1',
      body: 'Original',
      created_at: '2026-10-01T00:00:00Z',
      edited_at: null,
      revision: 'r1',
    };
    const committed = {
      ...comment,
      body: 'Submitted',
      revision: 'r2',
      edited_at: kind === 'update' ? '2026-10-02T00:00:00Z' : null,
    };
    vi.mocked(mockApi.listComments).mockResolvedValue({
      comments: kind === 'update' ? [comment] : [],
      next_cursor: null,
    });
    let resolve!: (value: { comment: typeof committed; changed: boolean; replayed: boolean }) => void;
    vi.mocked(kind === 'add' ? mockApi.addComment : mockApi.updateComment).mockImplementationOnce(
      () =>
        new Promise((done) => {
          resolve = done;
        }),
    );
    render(<App api={mockApi} />);
    await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
    if (kind === 'update') await userEvent.click(await screen.findByRole('button', { name: 'Edit comment' }));
    const editor = await screen.findByRole('textbox', {
      name: kind === 'add' ? 'New comment Markdown' : 'Edit comment note-1 Markdown',
    });
    await userEvent.clear(editor);
    await userEvent.type(editor, 'Submitted');
    await userEvent.click(screen.getByRole('button', { name: kind === 'add' ? 'Post comment' : 'Save comment' }));
    await userEvent.clear(editor);
    await userEvent.type(editor, 'Newer');
    await userEvent.clear(editor);
    await userEvent.type(editor, 'Submitted');
    vi.mocked(mockApi.listComments).mockResolvedValue({ comments: [committed], next_cursor: null });
    await act(async () => resolve({ comment: committed, changed: true, replayed: false }));
    expect(
      screen.getByRole('textbox', { name: kind === 'add' ? 'New comment Markdown' : 'Edit comment note-1 Markdown' }),
    ).toHaveValue('Submitted');
  },
);

test('legacy v1 saved discovery preferences survive the terminology upgrade', async () => {
  localStorage.setItem(
    preferencesStorageKey,
    JSON.stringify({
      version: 1,
      selectedProjectId: atlas.id,
      showArchived: false,
      projects: {
        [atlas.id]: {
          view: 'active',
          search: 'terrain',
          labelId: '',
          taskFilter: 'blocked',
          sort: 'updated_at',
          direction: 'asc',
          collapsed: [],
          selectedTaskRef: ticket.ref,
          taskOpen: true,
        },
      },
    }),
  );
  const mockApi = api([atlas], [ticket]);
  render(<App api={mockApi} />);
  expect(await screen.findByRole('textbox', { name: 'Title' })).toHaveValue('Map the terrain');
  await userEvent.click(ticketsCrumb());
  expect(screen.getByRole('textbox', { name: 'Search tickets' })).toHaveValue('terrain');
  expect(screen.getByRole('button', { name: 'Blocked' })).toHaveAttribute('aria-pressed', 'true');
});

test('a comment-only read preserves focused Markdown links in the ticket description', async () => {
  const mockApi = api([atlas], [ticket]);
  vi.mocked(mockApi.getTicket).mockResolvedValue({
    ...ticketDetails,
    description: '[Website](https://example.com/docs)',
  });
  let resolve!: (value: { comments: []; next_cursor: null }) => void;
  vi.mocked(mockApi.listComments).mockImplementationOnce(
    () =>
      new Promise((done) => {
        resolve = done;
      }),
  );
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  await screen.findByRole('link', { name: 'Website' });
  await waitFor(() => expect(screen.getByRole('textbox', { name: 'Title' })).toHaveFocus());
  screen.getByRole('link', { name: 'Website' }).focus();
  expect(screen.getByRole('link', { name: 'Website' })).toHaveFocus();
  await act(async () => resolve({ comments: [], next_cursor: null }));
  expect(screen.getByRole('link', { name: 'Website' })).toHaveFocus();
});

test('opening a ticket shows comment-shaped skeletons named Loading comments until comments arrive', async () => {
  const mockApi = api([atlas], [ticket]);
  const pending = deferred<{ comments: never[]; next_cursor: null }>();
  vi.mocked(mockApi.listComments).mockReturnValue(pending.promise);
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const status = await screen.findByRole('status', { name: 'Loading comments' });
  expect(status.closest('.skeleton')).not.toBeNull();
  expect(screen.queryByText('Loading comments…')).toBeNull();
  await act(async () => pending.resolve({ comments: [], next_cursor: null }));
  expect(screen.queryByRole('status', { name: 'Loading comments' })).toBeNull();
});

function pagedComments(count: number) {
  return Array.from({ length: count }, (_, i) => ({
    id: `note-${i}`,
    ticket_ref: 'AT-1',
    body: `Note ${i}`,
    created_at: `2026-10-${String(20 - i).padStart(2, '0')}T00:00:00Z`,
    edited_at: null,
    revision: `r${i}`,
  }));
}

test('revealing the end of the comments loads the next page with comment skeletons and no loading text', async () => {
  const mockApi = api([atlas], [ticket]);
  const comments = pagedComments(13);
  const next = deferred<{ comments: typeof comments; next_cursor: null }>();
  vi.mocked(mockApi.listComments).mockImplementation((request) =>
    request.cursor ? next.promise : Promise.resolve({ comments: comments.slice(0, 10), next_cursor: 'older' }),
  );
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  expect(await screen.findByText('Note 9')).toBeVisible();
  expect(screen.queryByRole('button', { name: 'Load earlier' })).toBeNull();
  await revealListEnds();
  expect(mockApi.listComments).toHaveBeenLastCalledWith(expect.objectContaining({ cursor: 'older', limit: 10 }));
  expect(screen.getByRole('status', { name: 'Loading comments' }).closest('.skeleton')).not.toBeNull();
  expect(screen.queryByText('Loading comments…')).toBeNull();
  await revealListEnds();
  expect(mockApi.listComments).toHaveBeenCalledTimes(2);
  await act(async () => next.resolve({ comments: comments.slice(10), next_cursor: null }));
  expect(screen.getByText('Note 12')).toBeVisible();
  await revealListEnds();
  expect(mockApi.listComments).toHaveBeenCalledTimes(2);
});

test('a failed page shows one notice with Retry, retries on scroll at most every two seconds, and clears on success', async () => {
  const now = vi.spyOn(Date, 'now').mockReturnValue(10_000);
  const mockApi = api([atlas], [ticket]);
  const comments = pagedComments(13);
  let failures = 3;
  vi.mocked(mockApi.listComments).mockImplementation(async (request) => {
    if (!request.cursor) return { comments: comments.slice(0, 10), next_cursor: 'older' };
    if (failures-- > 0) throw new Error(`Disk unavailable ${3 - failures}`);
    return { comments: comments.slice(10), next_cursor: null };
  });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  await screen.findByText('Note 9');
  await revealListEnds();
  const notice = await screen.findByText('Disk unavailable 1');
  expect(notice.closest('.callout')).not.toBeNull();
  expect(notice.closest('.ticket-comments')).toBeNull();
  await revealListEnds();
  expect(mockApi.listComments).toHaveBeenCalledTimes(2);
  now.mockReturnValue(12_001);
  await revealListEnds();
  expect(await screen.findByText('Disk unavailable 2')).toBeVisible();
  expect(screen.queryByText('Disk unavailable 1')).toBeNull();
  expect(screen.getAllByRole('button', { name: 'Retry' })).toHaveLength(1);
  await userEvent.click(screen.getByRole('button', { name: 'Retry' }));
  expect(await screen.findByText('Disk unavailable 3')).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: 'Retry' }));
  expect(await screen.findByText('Note 12')).toBeVisible();
  expect(screen.queryByText(/Disk unavailable/)).toBeNull();
  expect(screen.queryByRole('button', { name: 'Retry' })).toBeNull();
  now.mockRestore();
});

test('a hidden comment list never loads more', async () => {
  const mockApi = api([atlas], [ticket]);
  vi.mocked(mockApi.listComments).mockResolvedValue({ comments: pagedComments(10), next_cursor: 'older' });
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  await screen.findByText('Note 9');
  screen.getByRole('region', { name: 'Comments' }).setAttribute('inert', '');
  await revealListEnds();
  expect(mockApi.listComments).toHaveBeenCalledTimes(1);
});
