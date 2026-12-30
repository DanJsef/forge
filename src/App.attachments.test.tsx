import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, vi } from 'vitest';
import { App } from './App';
import type { AddAttachmentOutcome, FileDropEvent, RefreshEvent } from './api';
import type { Project, TicketListItem } from './generated/contracts';
import { invoke } from '@tauri-apps/api/core';
import { atlas, makeApi, makeAttachment, ticket, ticketDetails } from './test/attachmentFixtures';
import { deferred } from './test/deferred';

vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

beforeEach(() => {
  vi.mocked(invoke).mockImplementation(async (command) => (command === 'discover_work_group_parents' ? [] : undefined));
  localStorage.clear();
});

test('attachments section closes the ticket sidebar, shows count, newest-first order, metadata, and empty guidance', async () => {
  const mockApi = makeApi();
  const older = makeAttachment({
    id: 'att-1',
    name: 'trace.log',
    media_type: 'text/plain',
    size_bytes: 512,
    created_at: '2026-10-01T10:00:00Z',
  });
  const newer = makeAttachment({
    id: 'att-2',
    name: 'crash.png',
    media_type: 'image/png',
    size_bytes: 1_572_864,
    created_at: '2026-10-02T14:30:00Z',
  });
  vi.mocked(mockApi.listAttachments).mockResolvedValue([older, newer]);

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));

  const description = await screen.findByRole('region', { name: 'Description · Markdown' });
  const attachments = await screen.findByRole('region', { name: 'Attachments' });
  const sidebar = screen.getByRole('complementary', { name: 'Ticket properties' });
  expect(sidebar.lastElementChild).toBe(attachments);
  expect(sidebar).not.toContainElement(description);
  expect(await within(attachments).findByRole('heading', { name: 'Attachments 2' })).toBeVisible();

  const items = within(attachments).getAllByRole('listitem');
  expect(items).toHaveLength(2);
  expect(within(items[0]).getByText('crash.png')).toBeVisible();
  expect(within(items[0]).getByText('1.5 MB')).toBeVisible();
  expect(items[0].querySelector('time')).toHaveAttribute('datetime', '2026-10-02T14:30:00Z');
  expect(items[0].querySelector('img')).toHaveAttribute('src', 'asset://localhost/tmp/forge/attachments/att-1');

  expect(within(items[1]).getByText('trace.log')).toBeVisible();
  expect(within(items[1]).getByText('512 B')).toBeVisible();
  expect(items[1].querySelector('time')).toHaveAttribute('datetime', '2026-10-01T10:00:00Z');
  expect(items[1].querySelector('svg')).not.toBeNull();
});

test('empty attachments section explains how to attach files', async () => {
  const mockApi = makeApi();
  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));

  const attachments = await screen.findByRole('region', { name: 'Attachments' });
  expect(await within(attachments).findByRole('heading', { name: 'Attachments 0' })).toBeVisible();
  expect(within(attachments).getByText(/Drop files here or use Add files to attach them/i)).toBeVisible();
});

test('Add files opens picker, shows progress while copying, attaches valid files, and reports each failure by name and reason', async () => {
  const mockApi = makeApi();
  const added = makeAttachment({
    id: 'att-new',
    name: 'evidence.png',
    media_type: 'image/png',
    size_bytes: 4096,
    created_at: '2026-10-03T09:00:00Z',
  });
  const pendingAdd = deferred<AddAttachmentOutcome[]>();
  vi.mocked(mockApi.pickAttachmentFiles).mockResolvedValue(['/tmp/evidence.png', '/tmp/screenshots', '/tmp/huge.bin']);
  vi.mocked(mockApi.addAttachments).mockReturnValueOnce(pendingAdd.promise);
  vi.mocked(mockApi.listAttachments).mockResolvedValueOnce([]).mockResolvedValue([added]);

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const attachments = await screen.findByRole('region', { name: 'Attachments' });
  await within(attachments).findByRole('heading', { name: 'Attachments 0' });

  await userEvent.click(within(attachments).getByRole('button', { name: 'Add files' }));
  expect(mockApi.pickAttachmentFiles).toHaveBeenCalledTimes(1);
  expect(await within(attachments).findByRole('status')).toHaveTextContent('Attaching 3 files…');

  pendingAdd.resolve([
    { status: 'added', source_path: '/tmp/evidence.png', file_name: 'evidence.png', attachment: added },
    {
      status: 'failed',
      source_path: '/tmp/screenshots',
      file_name: 'screenshots',
      code: 'invalid_input',
      message: 'Folders cannot be attached. Zip the folder first and attach the archive.',
    },
    {
      status: 'failed',
      source_path: '/tmp/huge.bin',
      file_name: 'huge.bin',
      code: 'invalid_input',
      message: 'Attachments cannot exceed 100 MiB.',
    },
  ]);

  expect(await within(attachments).findByRole('heading', { name: 'Attachments 1' })).toBeVisible();
  expect(within(attachments).getByText('evidence.png')).toBeVisible();
  const alert = within(attachments).getByRole('alert');
  expect(alert).toHaveTextContent(
    'screenshots: Folders cannot be attached. Zip the folder first and attach the archive.',
  );
  expect(alert).toHaveTextContent('huge.bin: Attachments cannot exceed 100 MiB.');
  expect(within(attachments).queryByText(/Attaching/)).not.toBeInTheDocument();
});

test('adding an attachment takes effect immediately and never saves, discards, or blocks an unsaved ticket draft', async () => {
  const mockApi = makeApi();
  const added = makeAttachment({
    id: 'att-draft-test',
    name: 'notes.txt',
    media_type: 'text/plain',
    size_bytes: 128,
    created_at: '2026-10-03T10:00:00Z',
  });
  const pendingAdd = deferred<AddAttachmentOutcome[]>();
  vi.mocked(mockApi.pickAttachmentFiles).mockResolvedValue(['/tmp/notes.txt']);
  vi.mocked(mockApi.addAttachments).mockReturnValueOnce(pendingAdd.promise);
  vi.mocked(mockApi.listAttachments).mockResolvedValueOnce([]).mockResolvedValue([added]);

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const titleInput = await screen.findByRole('textbox', { name: 'Title' });
  await userEvent.type(titleInput, ' (draft)');

  const attachments = screen.getByRole('region', { name: 'Attachments' });
  await userEvent.click(within(attachments).getByRole('button', { name: 'Add files' }));
  expect(await within(attachments).findByText('Attaching 1 file…')).toBeVisible();

  // Ticket draft remains editable while the file is being copied.
  await userEvent.type(titleInput, ' still editing');
  expect(titleInput).toHaveValue('Map the terrain (draft) still editing');

  pendingAdd.resolve([{ status: 'added', source_path: '/tmp/notes.txt', file_name: 'notes.txt', attachment: added }]);

  expect(await within(attachments).findByText('notes.txt')).toBeVisible();
  expect(titleInput).toHaveValue('Map the terrain (draft) still editing');
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
});

test('removing an attachment requires inline confirmation and deletes only once confirmed', async () => {
  const mockApi = makeApi();
  const existing = makeAttachment({ id: 'att-1', name: 'crash.png' });
  vi.mocked(mockApi.listAttachments).mockResolvedValueOnce([existing]).mockResolvedValue([]);
  vi.mocked(mockApi.removeAttachment).mockResolvedValue({ attachment: existing, changed: true, replayed: false });

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const attachments = await screen.findByRole('region', { name: 'Attachments' });
  await within(attachments).findByText('crash.png');

  await userEvent.click(within(attachments).getByRole('button', { name: 'Remove crash.png' }));
  const dialog = within(attachments).getByRole('alertdialog', { name: 'Permanently remove crash.png' });
  expect(dialog).toHaveTextContent('Permanently remove crash.png? This cannot be undone.');
  expect(mockApi.removeAttachment).not.toHaveBeenCalled();

  await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
  expect(within(attachments).queryByRole('alertdialog')).not.toBeInTheDocument();
  expect(mockApi.removeAttachment).not.toHaveBeenCalled();

  await userEvent.click(within(attachments).getByRole('button', { name: 'Remove crash.png' }));
  const confirmDialog = within(attachments).getByRole('alertdialog', { name: 'Permanently remove crash.png' });
  await userEvent.click(within(confirmDialog).getByRole('button', { name: 'Remove attachment' }));

  await waitFor(() =>
    expect(mockApi.removeAttachment).toHaveBeenCalledWith(
      expect.objectContaining({ ticket_ref: 'AT-1', name: 'crash.png', confirm: true }),
    ),
  );
  expect(await within(attachments).findByRole('heading', { name: 'Attachments 0' })).toBeVisible();
  expect(within(attachments).queryByText('crash.png')).not.toBeInTheDocument();
});

test('archived project shows attachments without add or remove controls', async () => {
  const archivedAtlas: Project = { ...atlas, archived: true };
  const archivedTicket: TicketListItem = { ...ticket, ready: false };
  const mockApi = makeApi([archivedAtlas], [archivedTicket]);
  const existing = makeAttachment({ id: 'att-arch', name: 'frozen.pdf', media_type: 'application/pdf' });
  vi.mocked(mockApi.getTicket).mockResolvedValue({ ...ticketDetails, ready: false });
  vi.mocked(mockApi.listAttachments).mockResolvedValue([existing]);

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Archived projects/i }));
  await userEvent.click(await screen.findByRole('button', { name: /Atlas \(AT\)/ }));
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));

  const attachments = await screen.findByRole('region', { name: 'Attachments' });
  expect(await within(attachments).findByRole('heading', { name: 'Attachments 1' })).toBeVisible();
  expect(within(attachments).getByText('frozen.pdf')).toBeVisible();
  expect(within(attachments).queryByRole('button', { name: 'Add files' })).not.toBeInTheDocument();
  expect(within(attachments).queryByRole('button', { name: /Remove/ })).not.toBeInTheDocument();
});

test('ticket in Trash shows attachments without add or remove controls', async () => {
  const trashedTicket: TicketListItem = { ...ticket, trashed_at: '2026-10-02T00:00:00Z', ready: false };
  const mockApi = makeApi([atlas], []);
  const existing = makeAttachment({ id: 'att-trash', name: 'old-log.txt', media_type: 'text/plain' });
  vi.mocked(mockApi.listTrashedTickets).mockResolvedValue({ tickets: [trashedTicket], next_cursor: null });
  vi.mocked(mockApi.getTicket).mockResolvedValue({
    ...ticketDetails,
    trashed_at: '2026-10-02T00:00:00Z',
    ready: false,
  });
  vi.mocked(mockApi.listAttachments).mockResolvedValue([existing]);

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Trash' }));
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));

  const attachments = await screen.findByRole('region', { name: 'Attachments' });
  expect(await within(attachments).findByRole('heading', { name: 'Attachments 1' })).toBeVisible();
  expect(within(attachments).getByText('old-log.txt')).toBeVisible();
  expect(mockApi.listAttachments).toHaveBeenCalledWith({ ticket_ref: 'AT-1', include_trash: true });
  expect(within(attachments).queryByRole('button', { name: 'Add files' })).not.toBeInTheDocument();
  expect(within(attachments).queryByRole('button', { name: /Remove/ })).not.toBeInTheDocument();
});

test('attachments list refreshes automatically on external CLI changes while ticket is open', async () => {
  const mockApi = makeApi();
  let emitRefresh: ((event: RefreshEvent) => void) | undefined;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    emitRefresh = listener;
    return () => {};
  });
  const fromCli = makeAttachment({
    id: 'att-cli',
    name: 'cli-output.log',
    media_type: 'text/plain',
    size_bytes: 1024,
    created_at: '2026-10-04T08:00:00Z',
  });
  vi.mocked(mockApi.listAttachments)
    .mockResolvedValueOnce([])
    .mockResolvedValueOnce([fromCli])
    .mockResolvedValueOnce([]);

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));

  const attachments = await screen.findByRole('region', { name: 'Attachments' });
  expect(await within(attachments).findByRole('heading', { name: 'Attachments 0' })).toBeVisible();

  await act(async () => {
    emitRefresh?.({ status: 'invalidated', code: null, message: null });
  });
  expect(await within(attachments).findByRole('heading', { name: 'Attachments 1' })).toBeVisible();
  expect(within(attachments).getByText('cli-output.log')).toBeVisible();

  await act(async () => {
    emitRefresh?.({ status: 'invalidated', code: null, message: null });
  });
  expect(await within(attachments).findByRole('heading', { name: 'Attachments 0' })).toBeVisible();
  expect(within(attachments).queryByText('cli-output.log')).not.toBeInTheDocument();
});

function mockDetailRect(left = 204, top = 0, right = 1000, bottom = 800) {
  const article = screen.getByRole('article');
  vi.spyOn(article, 'getBoundingClientRect').mockReturnValue({
    left,
    top,
    right,
    bottom,
    width: right - left,
    height: bottom - top,
    x: left,
    y: top,
    toJSON: () => ({}),
  });
  return article;
}

test('dragging over ticket detail shows Drop to attach, clears on leave or drop, ignores outside drops, and preserves drafts', async () => {
  const mockApi = makeApi();
  let emitDrop: ((event: FileDropEvent) => void) | undefined;
  vi.mocked(mockApi.onFileDrop).mockImplementation(async (listener) => {
    emitDrop = listener;
    return () => {};
  });
  const added = makeAttachment({
    id: 'att-drop-1',
    name: 'dropped.png',
    media_type: 'image/png',
    size_bytes: 1024,
    created_at: '2026-10-05T10:00:00Z',
  });
  vi.mocked(mockApi.addAttachments).mockResolvedValue([
    { status: 'added', source_path: '/tmp/dropped.png', file_name: 'dropped.png', attachment: added },
  ]);
  vi.mocked(mockApi.listAttachments).mockResolvedValueOnce([]).mockResolvedValue([added]);

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const titleInput = await screen.findByRole('textbox', { name: 'Title' });
  await userEvent.type(titleInput, ' (unsaved)');
  mockDetailRect(204, 0, 1000, 800);

  // Dragging over the sidebar (outside x < 204) does not show the overlay.
  await act(async () => {
    emitDrop?.({ type: 'enter', paths: ['/tmp/dropped.png'], position: { x: 100, y: 200 } });
  });
  expect(screen.queryByText('Drop to attach')).not.toBeInTheDocument();

  // Dropping on the sidebar is ignored.
  await act(async () => {
    emitDrop?.({ type: 'drop', paths: ['/tmp/dropped.png'], position: { x: 100, y: 200 } });
  });
  expect(mockApi.addAttachments).not.toHaveBeenCalled();

  // Dragging over the ticket detail shows Drop to attach.
  await act(async () => {
    emitDrop?.({ type: 'over', position: { x: 400, y: 300 } });
  });
  expect(screen.getByText('Drop to attach')).toBeVisible();

  // Leaving clears Drop to attach.
  await act(async () => {
    emitDrop?.({ type: 'leave' });
  });
  expect(screen.queryByText('Drop to attach')).not.toBeInTheDocument();

  // Dragging back over and dropping inside attaches the file and clears the overlay.
  await act(async () => {
    emitDrop?.({ type: 'over', position: { x: 400, y: 300 } });
  });
  expect(screen.getByText('Drop to attach')).toBeVisible();

  await act(async () => {
    emitDrop?.({ type: 'drop', paths: ['/tmp/dropped.png'], position: { x: 400, y: 300 } });
  });
  expect(screen.queryByText('Drop to attach')).not.toBeInTheDocument();

  const attachments = screen.getByRole('region', { name: 'Attachments' });
  expect(await within(attachments).findByText('dropped.png')).toBeVisible();
  expect(mockApi.addAttachments).toHaveBeenCalledWith({
    ticket_ref: 'AT-1',
    items: [expect.objectContaining({ source_path: '/tmp/dropped.png' })],
  });
  expect(titleInput).toHaveValue('Map the terrain (unsaved)');
  expect(mockApi.updateTicket).not.toHaveBeenCalled();
});

test('drop hit-testing compares logical viewport positions directly against zoomed getBoundingClientRect()', async () => {
  const mockApi = makeApi();
  let emitDrop: ((event: FileDropEvent) => void) | undefined;
  vi.mocked(mockApi.onFileDrop).mockImplementation(async (listener) => {
    emitDrop = listener;
    return () => {};
  });
  const added = makeAttachment({
    id: 'att-zoom',
    name: 'zoomed.png',
    media_type: 'image/png',
    size_bytes: 2048,
    created_at: '2026-10-05T11:00:00Z',
  });
  vi.mocked(mockApi.addAttachments).mockResolvedValue([
    { status: 'added', source_path: '/tmp/zoomed.png', file_name: 'zoomed.png', attachment: added },
  ]);
  vi.mocked(mockApi.listAttachments).mockResolvedValueOnce([]).mockResolvedValue([added]);

  document.documentElement.style.setProperty('--interface-scale', '1.5');
  try {
    render(<App api={mockApi} />);
    await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
    await screen.findByRole('region', { name: 'Attachments' });
    // Under WebKit CSS zoom (1.5x), getBoundingClientRect() is already in zoomed logical viewport pixels.
    mockDetailRect(306, 0, 1500, 1200);

    // Logical x=250 is left of rect.left=306 (outside detail).
    await act(async () => {
      emitDrop?.({ type: 'over', position: { x: 250, y: 300 } });
    });
    expect(screen.queryByText('Drop to attach')).not.toBeInTheDocument();
    await act(async () => {
      emitDrop?.({ type: 'drop', paths: ['/tmp/zoomed.png'], position: { x: 250, y: 300 } });
    });
    expect(mockApi.addAttachments).not.toHaveBeenCalled();

    // Logical (350, 300) is inside [306, 1500] x [0, 1200] (would have failed if double-divided by 1.5 -> 233).
    await act(async () => {
      emitDrop?.({ type: 'over', position: { x: 350, y: 300 } });
    });
    expect(screen.getByText('Drop to attach')).toBeVisible();
    await act(async () => {
      emitDrop?.({ type: 'drop', paths: ['/tmp/zoomed.png'], position: { x: 350, y: 300 } });
    });
    expect(screen.queryByText('Drop to attach')).not.toBeInTheDocument();
    expect(await screen.findByText('zoomed.png')).toBeVisible();
    expect(mockApi.addAttachments).toHaveBeenCalledTimes(1);
  } finally {
    document.documentElement.style.removeProperty('--interface-scale');
  }
});

test('file drops are ignored while a modal dialog such as AttachmentViewer or TicketCaptureDialog is open', async () => {
  const mockApi = makeApi();
  let emitDrop: ((event: FileDropEvent) => void) | undefined;
  vi.mocked(mockApi.onFileDrop).mockImplementation(async (listener) => {
    emitDrop = listener;
    return () => {};
  });
  const existing = makeAttachment({
    id: 'att-existing',
    name: 'existing.png',
    media_type: 'image/png',
    stored_path: '/tmp/forge/attachments/att-existing.png',
  });
  vi.mocked(mockApi.listAttachments).mockResolvedValue([existing]);

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const attachments = await screen.findByRole('region', { name: 'Attachments' });
  mockDetailRect(204, 0, 1000, 800);

  // Open AttachmentViewer modal dialog.
  await userEvent.click(await within(attachments).findByRole('button', { name: 'View existing.png' }));
  expect(screen.getByRole('dialog', { name: /existing\.png/ })).toBeVisible();

  await act(async () => {
    emitDrop?.({ type: 'over', position: { x: 500, y: 400 } });
    emitDrop?.({ type: 'drop', paths: ['/tmp/ignored.png'], position: { x: 500, y: 400 } });
  });
  expect(screen.queryByText('Drop to attach')).not.toBeInTheDocument();
  expect(mockApi.addAttachments).not.toHaveBeenCalled();

  await userEvent.keyboard('{Escape}');
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

  // Open TicketCaptureDialog modal (where detail is inert and a dialog is open).
  await userEvent.click(screen.getByRole('button', { name: 'Add subticket' }));
  expect(screen.getByRole('dialog', { name: /New ticket/i })).toBeVisible();

  await act(async () => {
    emitDrop?.({ type: 'over', position: { x: 500, y: 400 } });
    emitDrop?.({ type: 'drop', paths: ['/tmp/ignored-capture.png'], position: { x: 500, y: 400 } });
  });
  expect(screen.queryByText('Drop to attach')).not.toBeInTheDocument();
  expect(mockApi.addAttachments).not.toHaveBeenCalled();
});

test('multi-file drop attaches valid files independently and reports dropped folders and oversized files by name', async () => {
  const mockApi = makeApi();
  let emitDrop: ((event: FileDropEvent) => void) | undefined;
  vi.mocked(mockApi.onFileDrop).mockImplementation(async (listener) => {
    emitDrop = listener;
    return () => {};
  });
  const added = makeAttachment({
    id: 'att-multi-1',
    name: 'trace.log',
    media_type: 'text/plain',
    size_bytes: 512,
    created_at: '2026-10-05T12:00:00Z',
  });
  vi.mocked(mockApi.addAttachments).mockResolvedValue([
    { status: 'added', source_path: '/tmp/trace.log', file_name: 'trace.log', attachment: added },
    {
      status: 'failed',
      source_path: '/tmp/logs-folder',
      file_name: 'logs-folder',
      code: 'invalid_input',
      message: 'Folders cannot be attached. Zip the folder first and attach the archive.',
    },
  ]);
  vi.mocked(mockApi.listAttachments).mockResolvedValueOnce([]).mockResolvedValue([added]);

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const attachments = await screen.findByRole('region', { name: 'Attachments' });
  mockDetailRect(204, 0, 1000, 800);

  await act(async () => {
    emitDrop?.({
      type: 'drop',
      paths: ['/tmp/trace.log', '/tmp/logs-folder'],
      position: { x: 500, y: 400 },
    });
  });

  expect(await within(attachments).findByText('trace.log')).toBeVisible();
  expect(within(attachments).getByRole('alert')).toHaveTextContent(
    'logs-folder: Folders cannot be attached. Zip the folder first and attach the archive.',
  );
  expect(mockApi.addAttachments).toHaveBeenCalledWith({
    ticket_ref: 'AT-1',
    items: [
      expect.objectContaining({ source_path: '/tmp/trace.log' }),
      expect.objectContaining({ source_path: '/tmp/logs-folder' }),
    ],
  });
});

test('dropping on a ticket in an archived project attaches nothing and explains to restore the project', async () => {
  const archivedAtlas: Project = { ...atlas, archived: true };
  const archivedTicket: TicketListItem = { ...ticket, ready: false };
  const mockApi = makeApi([archivedAtlas], [archivedTicket]);
  let emitDrop: ((event: FileDropEvent) => void) | undefined;
  vi.mocked(mockApi.onFileDrop).mockImplementation(async (listener) => {
    emitDrop = listener;
    return () => {};
  });
  vi.mocked(mockApi.getTicket).mockResolvedValue({ ...ticketDetails, ready: false });

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /Archived projects/i }));
  await userEvent.click(await screen.findByRole('button', { name: /Atlas \(AT\)/ }));
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const attachments = await screen.findByRole('region', { name: 'Attachments' });
  mockDetailRect(204, 0, 1000, 800);

  // Hovering does not show Drop to attach on archived tickets.
  await act(async () => {
    emitDrop?.({ type: 'over', position: { x: 500, y: 400 } });
  });
  expect(screen.queryByText('Drop to attach')).not.toBeInTheDocument();

  // Dropping outside shows no notice.
  await act(async () => {
    emitDrop?.({ type: 'drop', paths: ['/tmp/file.txt'], position: { x: 100, y: 200 } });
  });
  expect(within(attachments).queryByRole('alert')).not.toBeInTheDocument();

  // Dropping inside attaches nothing and explains why.
  await act(async () => {
    emitDrop?.({ type: 'drop', paths: ['/tmp/file.txt'], position: { x: 500, y: 400 } });
  });
  expect(mockApi.addAttachments).not.toHaveBeenCalled();
  expect(within(attachments).getByRole('alert')).toHaveTextContent(
    'This project is archived. Restore the project to attach files.',
  );
});

test('dropping on a ticket in Trash attaches nothing and explains that trashed attachments are read-only', async () => {
  const trashedTicket: TicketListItem = { ...ticket, trashed_at: '2026-10-02T00:00:00Z', ready: false };
  const mockApi = makeApi([atlas], []);
  let emitDrop: ((event: FileDropEvent) => void) | undefined;
  vi.mocked(mockApi.onFileDrop).mockImplementation(async (listener) => {
    emitDrop = listener;
    return () => {};
  });
  vi.mocked(mockApi.listTrashedTickets).mockResolvedValue({ tickets: [trashedTicket], next_cursor: null });
  vi.mocked(mockApi.getTicket).mockResolvedValue({
    ...ticketDetails,
    trashed_at: '2026-10-02T00:00:00Z',
    ready: false,
  });

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Trash' }));
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const attachments = await screen.findByRole('region', { name: 'Attachments' });
  mockDetailRect(204, 0, 1000, 800);

  await act(async () => {
    emitDrop?.({ type: 'over', position: { x: 500, y: 400 } });
  });
  expect(screen.queryByText('Drop to attach')).not.toBeInTheDocument();

  await act(async () => {
    emitDrop?.({ type: 'drop', paths: ['/tmp/file.txt'], position: { x: 500, y: 400 } });
  });
  expect(mockApi.addAttachments).not.toHaveBeenCalled();
  expect(within(attachments).getByRole('alert')).toHaveTextContent(
    'Attachments on a ticket in Trash are read-only. Restore the ticket to attach files.',
  );
});

test('a hidden New ticket capture dialog does not block file drops onto an open ticket', async () => {
  const mockApi = makeApi();
  let emitDrop: ((event: FileDropEvent) => void) | undefined;
  vi.mocked(mockApi.onFileDrop).mockImplementation(async (listener) => {
    emitDrop = listener;
    return () => {};
  });
  const added = makeAttachment({ id: 'att-drop', name: 'dropped.txt', media_type: 'text/plain' });
  vi.mocked(mockApi.addAttachments).mockResolvedValue([
    { status: 'added', source_path: '/tmp/dropped.txt', file_name: 'dropped.txt', attachment: added },
  ]);

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'New ticket' }));
  const captureDialog = screen.getByRole('dialog', { name: 'New ticket' });
  await userEvent.type(within(captureDialog).getByLabelText('Title'), 'Unsaved draft');
  await userEvent.click(within(captureDialog).getByRole('button', { name: 'Hide capture' }));

  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  await screen.findByRole('region', { name: 'Attachments' });
  mockDetailRect(204, 0, 1000, 800);

  await act(async () => {
    emitDrop?.({ type: 'over', position: { x: 500, y: 400 } });
  });
  expect(screen.getByText('Drop to attach')).toBeVisible();

  await act(async () => {
    emitDrop?.({ type: 'drop', paths: ['/tmp/dropped.txt'], position: { x: 500, y: 400 } });
  });
  expect(mockApi.addAttachments).toHaveBeenCalledTimes(1);
});
