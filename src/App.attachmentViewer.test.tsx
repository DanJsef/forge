import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, vi } from 'vitest';
import { App } from './App';
import type { RefreshEvent } from './api';
import type { TicketListItem } from './generated/contracts';
import { invoke } from '@tauri-apps/api/core';
import { atlas, makeApi, makeAttachment, ticket, ticketDetails } from './test/attachmentFixtures';
import { deferred } from './test/deferred';

vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

beforeEach(() => {
  vi.mocked(invoke).mockImplementation(async (command) => (command === 'discover_work_group_parents' ? [] : undefined));
  localStorage.clear();
});

test('image attachments show thumbnails in the list and fall back to an icon if the image fails to load', async () => {
  const mockApi = makeApi();
  const png = makeAttachment({
    id: 'att-png',
    name: 'crash.png',
    media_type: 'image/png',
    stored_path: '/tmp/forge/attachments/att-png',
    created_at: '2026-10-03T12:00:00Z',
  });
  const svg = makeAttachment({
    id: 'att-svg',
    name: 'diagram.svg',
    media_type: 'image/svg+xml',
    stored_path: '/tmp/forge/attachments/att-svg',
    created_at: '2026-10-02T12:00:00Z',
  });
  const pdf = makeAttachment({
    id: 'att-pdf',
    name: 'spec.pdf',
    media_type: 'application/pdf',
    stored_path: '/tmp/forge/attachments/att-pdf',
    created_at: '2026-10-01T12:00:00Z',
  });
  vi.mocked(mockApi.listAttachments).mockResolvedValue([png, svg, pdf]);

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const attachments = await screen.findByRole('region', { name: 'Attachments' });
  const items = await within(attachments).findAllByRole('listitem');

  const pngImg = items[0].querySelector('img');
  expect(pngImg).not.toBeNull();
  expect(pngImg).toHaveAttribute('src', 'asset://localhost/tmp/forge/attachments/att-png');

  const svgImg = items[1].querySelector('img');
  expect(svgImg).not.toBeNull();
  expect(svgImg).toHaveAttribute('src', 'asset://localhost/tmp/forge/attachments/att-svg');

  expect(items[2].querySelector('img')).toBeNull();
  expect(items[2].querySelector('svg')).not.toBeNull();

  // If the thumbnail fails to load, it falls back to the file-type icon.
  fireEvent.error(pngImg!);
  expect(items[0].querySelector('img')).toBeNull();
  expect(items[0].querySelector('svg')).not.toBeNull();
});

test('viewer displays images (including SVG strictly as img), video, audio, PDF, and fallback panels', async () => {
  const mockApi = makeApi();
  const list = [
    makeAttachment({
      id: 'att-6',
      name: 'photo.webp',
      media_type: 'image/webp',
      size_bytes: 12_288,
      stored_path: '/tmp/forge/attachments/att-6',
      created_at: '2026-10-06T12:00:00Z',
    }),
    makeAttachment({
      id: 'att-5',
      name: 'vector.svg',
      media_type: 'image/svg+xml',
      size_bytes: 3_072,
      stored_path: '/tmp/forge/attachments/att-5',
      created_at: '2026-10-05T12:00:00Z',
    }),
    makeAttachment({
      id: 'att-4',
      name: 'repro.mp4',
      media_type: 'video/mp4',
      size_bytes: 2_097_152,
      stored_path: '/tmp/forge/attachments/att-4',
      created_at: '2026-10-04T12:00:00Z',
    }),
    makeAttachment({
      id: 'att-3',
      name: 'note.wav',
      media_type: 'audio/wav',
      size_bytes: 65_536,
      stored_path: '/tmp/forge/attachments/att-3',
      created_at: '2026-10-03T12:00:00Z',
    }),
    makeAttachment({
      id: 'att-2',
      name: 'report.pdf',
      media_type: 'application/pdf',
      size_bytes: 524_288,
      stored_path: '/tmp/forge/attachments/att-2',
      created_at: '2026-10-02T12:00:00Z',
    }),
    makeAttachment({
      id: 'att-1',
      name: 'archive.zip',
      media_type: 'application/zip',
      size_bytes: 4_096,
      stored_path: '/tmp/forge/attachments/att-1',
      created_at: '2026-10-01T12:00:00Z',
    }),
  ];
  vi.mocked(mockApi.listAttachments).mockResolvedValue(list);

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const attachments = await screen.findByRole('region', { name: 'Attachments' });

  await userEvent.click(await within(attachments).findByRole('button', { name: 'View photo.webp' }));
  let dialog = screen.getByRole('dialog', { name: /photo\.webp/ });
  expect(within(dialog).getByRole('img', { name: 'photo.webp' })).toHaveAttribute(
    'src',
    'asset://localhost/tmp/forge/attachments/att-6',
  );

  // Next -> SVG rendered strictly in <img>, never iframe/object/embed/inline document.
  await userEvent.click(within(dialog).getByRole('button', { name: 'Next attachment' }));
  dialog = screen.getByRole('dialog', { name: /vector\.svg/ });
  expect(within(dialog).getByRole('img', { name: 'vector.svg' })).toHaveAttribute(
    'src',
    'asset://localhost/tmp/forge/attachments/att-5',
  );
  expect(dialog.querySelector('iframe, object, embed')).toBeNull();

  // Next -> Video with controls.
  await userEvent.click(within(dialog).getByRole('button', { name: 'Next attachment' }));
  dialog = screen.getByRole('dialog', { name: /repro\.mp4/ });
  const video = dialog.querySelector('video');
  expect(video).not.toBeNull();
  expect(video).toHaveAttribute('controls');
  expect(video).toHaveAttribute('src', 'asset://localhost/tmp/forge/attachments/att-4');

  // Next -> Audio with controls.
  await userEvent.click(within(dialog).getByRole('button', { name: 'Next attachment' }));
  dialog = screen.getByRole('dialog', { name: /note\.wav/ });
  const audio = dialog.querySelector('audio');
  expect(audio).not.toBeNull();
  expect(audio).toHaveAttribute('controls');
  expect(audio).toHaveAttribute('src', 'asset://localhost/tmp/forge/attachments/att-3');

  // Next -> PDF in a frame.
  await userEvent.click(within(dialog).getByRole('button', { name: 'Next attachment' }));
  dialog = screen.getByRole('dialog', { name: /report\.pdf/ });
  const frame = dialog.querySelector('iframe');
  expect(frame).not.toBeNull();
  expect(frame).toHaveAttribute('title', 'report.pdf');
  expect(frame).toHaveAttribute('src', 'asset://localhost/tmp/forge/attachments/att-2');

  // Next -> Unsupported binary type uses fallback panel showing name, media type, and size.
  await userEvent.click(within(dialog).getByRole('button', { name: 'Next attachment' }));
  dialog = screen.getByRole('dialog', { name: /archive\.zip/ });
  expect(dialog.querySelector('iframe, object, embed')).toBeNull();
  expect(within(dialog).getByText('Preview is not available for this file type.')).toBeVisible();
  const details = dialog.querySelector('dl')!;
  expect(within(details).getByText('archive.zip')).toBeVisible();
  expect(within(details).getByText('application/zip')).toBeVisible();
  expect(within(details).getByText('4 KB')).toBeVisible();
});

test('viewer supports arrow keys, traps focus, returns focus on Escape, and calls Open and Reveal by ticket ref and name', async () => {
  const mockApi = makeApi();
  const first = makeAttachment({
    id: 'att-2',
    name: 'first.png',
    media_type: 'image/png',
    created_at: '2026-10-02T12:00:00Z',
  });
  const second = makeAttachment({
    id: 'att-1',
    name: 'second.gif',
    media_type: 'image/gif',
    created_at: '2026-10-01T12:00:00Z',
  });
  vi.mocked(mockApi.listAttachments).mockResolvedValue([first, second]);

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const attachments = await screen.findByRole('region', { name: 'Attachments' });

  const opener = await within(attachments).findByRole('button', { name: 'View first.png' });
  opener.focus();
  await userEvent.click(opener);

  const dialog = screen.getByRole('dialog', { name: /first\.png/ });
  expect(within(dialog).getByRole('button', { name: 'Previous attachment' })).toBeDisabled();
  expect(within(dialog).getByRole('button', { name: 'Next attachment' })).toBeEnabled();

  await userEvent.click(within(dialog).getByRole('button', { name: 'Open in default app' }));
  expect(mockApi.openAttachment).toHaveBeenCalledWith({
    ticket_ref: 'AT-1',
    name: 'first.png',
    include_trash: false,
  });

  await userEvent.click(within(dialog).getByRole('button', { name: 'Reveal in Finder' }));
  expect(mockApi.revealAttachment).toHaveBeenCalledWith({
    ticket_ref: 'AT-1',
    name: 'first.png',
    include_trash: false,
  });

  // ArrowRight moves to second attachment; ArrowLeft returns to first.
  await userEvent.keyboard('{ArrowRight}');
  expect(screen.getByRole('dialog', { name: /second\.gif/ })).toBeVisible();
  expect(within(dialog).getByRole('button', { name: 'Next attachment' })).toBeDisabled();

  await userEvent.keyboard('{ArrowLeft}');
  expect(screen.getByRole('dialog', { name: /first\.png/ })).toBeVisible();

  // Tab stays trapped inside the dialog.
  for (let step = 0; step < 8; step++) {
    await userEvent.tab();
    expect(dialog.contains(document.activeElement)).toBe(true);
  }

  // Escape closes the viewer and returns focus to the attachment button that opened it.
  await userEvent.keyboard('{Escape}');
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  expect(opener).toHaveFocus();
});

test('viewer shows a clear message when the stored file is missing or unreadable', async () => {
  const mockApi = makeApi();
  const broken = makeAttachment({
    id: 'att-missing',
    name: 'deleted-on-disk.png',
    media_type: 'image/png',
    stored_path: '/tmp/forge/attachments/att-missing',
  });
  vi.mocked(mockApi.listAttachments).mockResolvedValue([broken]);

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const attachments = await screen.findByRole('region', { name: 'Attachments' });
  await userEvent.click(await within(attachments).findByRole('button', { name: 'View deleted-on-disk.png' }));

  const dialog = screen.getByRole('dialog', { name: /deleted-on-disk\.png/ });
  const img = within(dialog).getByRole('img', { name: 'deleted-on-disk.png' });
  fireEvent.error(img);

  expect(within(dialog).getByRole('alert')).toHaveTextContent(/missing or unreadable/i);
  expect(within(dialog).getByRole('button', { name: 'Open in default app' })).toBeEnabled();
  expect(within(dialog).getByRole('button', { name: 'Reveal in Finder' })).toBeEnabled();
});

test('archived and trashed tickets still allow viewing attachments and pass include_trash when in Trash', async () => {
  const trashedTicket: TicketListItem = { ...ticket, trashed_at: '2026-10-02T00:00:00Z', ready: false };
  const mockApi = makeApi([atlas], []);
  const trashedAttachment = makeAttachment({
    id: 'att-trash',
    name: 'trashed-shot.png',
    media_type: 'image/png',
    stored_path: '/tmp/forge/attachments/att-trash',
  });
  vi.mocked(mockApi.listTrashedTickets).mockResolvedValue({ tickets: [trashedTicket], next_cursor: null });
  vi.mocked(mockApi.getTicket).mockResolvedValue({
    ...ticketDetails,
    trashed_at: '2026-10-02T00:00:00Z',
    ready: false,
  });
  vi.mocked(mockApi.listAttachments).mockResolvedValue([trashedAttachment]);

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Trash' }));
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));

  const attachments = await screen.findByRole('region', { name: 'Attachments' });
  await userEvent.click(await within(attachments).findByRole('button', { name: 'View trashed-shot.png' }));

  const dialog = screen.getByRole('dialog', { name: /trashed-shot\.png/ });
  await userEvent.click(within(dialog).getByRole('button', { name: 'Reveal in Finder' }));
  expect(mockApi.revealAttachment).toHaveBeenCalledWith({
    ticket_ref: 'AT-1',
    name: 'trashed-shot.png',
    include_trash: true,
  });
});

test('viewer displays plain text, code, logs, JSON, CSV, and HTML as monospaced source text and never renders HTML', async () => {
  const mockApi = makeApi();
  const list = [
    makeAttachment({
      id: 'att-log',
      name: 'trace.log',
      media_type: 'text/plain',
      size_bytes: 128,
      created_at: '2026-10-05T12:00:00Z',
    }),
    makeAttachment({
      id: 'att-code',
      name: 'worker.ts',
      media_type: 'text/typescript',
      size_bytes: 256,
      created_at: '2026-10-04T12:00:00Z',
    }),
    makeAttachment({
      id: 'att-json',
      name: 'payload.json',
      media_type: 'application/json',
      size_bytes: 192,
      created_at: '2026-10-03T12:00:00Z',
    }),
    makeAttachment({
      id: 'att-csv',
      name: 'metrics.csv',
      media_type: 'text/csv',
      size_bytes: 96,
      created_at: '2026-10-02T12:00:00Z',
    }),
    makeAttachment({
      id: 'att-html',
      name: 'report.html',
      media_type: 'text/html',
      size_bytes: 320,
      created_at: '2026-10-01T12:00:00Z',
    }),
  ];
  const contents: Record<string, string> = {
    'trace.log': '[INFO] boot complete\n[WARN] retrying sync',
    'worker.ts': 'export const run = (n: number): number => n + 1;',
    'payload.json': '{\n  "status": "ok",\n  "count": 3\n}',
    'metrics.csv': 'step,ms\nparse,12\nrender,28',
    'report.html': '<!doctype html><html><body><h1>Injected</h1><script>window.__xss = true;</script></body></html>',
  };
  vi.mocked(mockApi.listAttachments).mockResolvedValue(list);
  vi.mocked(mockApi.readAttachmentText).mockImplementation(async ({ name }) => ({
    content: contents[name],
    truncated: false,
  }));

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const attachments = await screen.findByRole('region', { name: 'Attachments' });

  await userEvent.click(await within(attachments).findByRole('button', { name: 'View trace.log' }));
  let dialog = screen.getByRole('dialog', { name: /trace\.log/ });
  await waitFor(() => expect(dialog.querySelector('pre')).toHaveTextContent('[WARN] retrying sync'));
  expect(mockApi.readAttachmentText).toHaveBeenCalledWith({
    ticket_ref: 'AT-1',
    name: 'trace.log',
    include_trash: false,
  });

  // Code (TypeScript)
  await userEvent.click(within(dialog).getByRole('button', { name: 'Next attachment' }));
  dialog = screen.getByRole('dialog', { name: /worker\.ts/ });
  await waitFor(() =>
    expect(dialog.querySelector('pre')).toHaveTextContent('export const run = (n: number): number => n + 1;'),
  );

  // JSON
  await userEvent.click(within(dialog).getByRole('button', { name: 'Next attachment' }));
  dialog = screen.getByRole('dialog', { name: /payload\.json/ });
  await waitFor(() => expect(dialog.querySelector('pre')).toHaveTextContent('"status": "ok"'));

  // CSV
  await userEvent.click(within(dialog).getByRole('button', { name: 'Next attachment' }));
  dialog = screen.getByRole('dialog', { name: /metrics\.csv/ });
  await waitFor(() => expect(dialog.querySelector('pre')).toHaveTextContent('parse,12'));

  // HTML shown strictly as source text in <pre>, never rendered as DOM or iframe.
  await userEvent.click(within(dialog).getByRole('button', { name: 'Next attachment' }));
  dialog = screen.getByRole('dialog', { name: /report\.html/ });
  await waitFor(() => expect(dialog.querySelector('pre')).toHaveTextContent('<h1>Injected</h1>'));
  expect(dialog.querySelector('pre')).toHaveTextContent('<script>window.__xss = true;</script>');
  expect(dialog.querySelector('iframe, object, embed, script, h1')).toBeNull();
});

test('viewer renders Markdown with link-safety rules and handles empty Markdown without saying No description', async () => {
  const mockApi = makeApi();
  const list = [
    makeAttachment({
      id: 'att-md',
      name: 'notes.md',
      media_type: 'text/markdown',
      size_bytes: 512,
      created_at: '2026-10-02T12:00:00Z',
    }),
    makeAttachment({
      id: 'att-empty-md',
      name: 'empty.md',
      media_type: 'text/markdown',
      size_bytes: 0,
      created_at: '2026-10-01T12:00:00Z',
    }),
  ];
  vi.mocked(mockApi.listAttachments).mockResolvedValue(list);
  vi.mocked(mockApi.readAttachmentText).mockImplementation(async ({ name }) => ({
    content:
      name === 'notes.md'
        ? '# Release Notes\n\nSee [docs](https://example.com/docs) and [unsafe](javascript:alert(1)).\n\n<script>alert(1)</script>'
        : '',
    truncated: false,
  }));

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const attachments = await screen.findByRole('region', { name: 'Attachments' });

  await userEvent.click(await within(attachments).findByRole('button', { name: 'View notes.md' }));
  let dialog = screen.getByRole('dialog', { name: /notes\.md/ });
  expect(await within(dialog).findByRole('heading', { name: 'Release Notes' })).toBeVisible();
  expect(dialog.querySelector('script')).toBeNull();

  const safeLink = within(dialog).getByRole('link', { name: 'docs' });
  await userEvent.click(safeLink);
  expect(mockApi.openExternalUrl).toHaveBeenCalledWith('https://example.com/docs');

  expect(within(dialog).queryByRole('link', { name: 'unsafe' })).toBeNull();
  expect(within(dialog).getByText('unsafe')).toBeVisible();

  // Next -> empty Markdown file must not show "No description."
  await userEvent.click(within(dialog).getByRole('button', { name: 'Next attachment' }));
  dialog = screen.getByRole('dialog', { name: /empty\.md/ });
  await waitFor(() =>
    expect(mockApi.readAttachmentText).toHaveBeenCalledWith({
      ticket_ref: 'AT-1',
      name: 'empty.md',
      include_trash: false,
    }),
  );
  expect(within(dialog).queryByText('No description.')).toBeNull();
});

test('viewer shows cut-off notice with Open in default app when a text attachment is truncated', async () => {
  const mockApi = makeApi();
  const huge = makeAttachment({
    id: 'att-huge',
    name: 'huge.log',
    media_type: 'text/plain',
    size_bytes: 5 * 1024 * 1024,
  });
  vi.mocked(mockApi.listAttachments).mockResolvedValue([huge]);
  vi.mocked(mockApi.readAttachmentText).mockResolvedValue({
    content: 'first 1 MB content\uFFFD',
    truncated: true,
  });

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const attachments = await screen.findByRole('region', { name: 'Attachments' });

  await userEvent.click(await within(attachments).findByRole('button', { name: 'View huge.log' }));
  const dialog = screen.getByRole('dialog', { name: /huge\.log/ });
  const notice = await within(dialog).findByRole('status');
  expect(notice).toHaveTextContent('Showing the first 1 MB.');
  expect(dialog.querySelector('pre')).toHaveTextContent('first 1 MB content\uFFFD');

  await userEvent.click(within(notice).getByRole('button', { name: 'Open in default app' }));
  expect(mockApi.openAttachment).toHaveBeenCalledWith({
    ticket_ref: 'AT-1',
    name: 'huge.log',
    include_trash: false,
  });
});

test('viewer reports missing or unreadable text attachments and ignores stale responses during rapid navigation', async () => {
  const mockApi = makeApi();
  const first = makeAttachment({
    id: 'att-first',
    name: 'slow.log',
    media_type: 'text/plain',
    created_at: '2026-10-03T12:00:00Z',
  });
  const second = makeAttachment({
    id: 'att-second',
    name: 'fast.log',
    media_type: 'text/plain',
    created_at: '2026-10-02T12:00:00Z',
  });
  const missing = makeAttachment({
    id: 'att-missing-text',
    name: 'gone.log',
    media_type: 'text/plain',
    created_at: '2026-10-01T12:00:00Z',
  });
  vi.mocked(mockApi.listAttachments).mockResolvedValue([first, second, missing]);

  let resolveSlow!: (value: { content: string; truncated: boolean }) => void;
  vi.mocked(mockApi.readAttachmentText).mockImplementation(({ name }) => {
    if (name === 'slow.log') {
      return new Promise((resolve) => {
        resolveSlow = resolve;
      });
    }
    if (name === 'fast.log') {
      return Promise.resolve({ content: 'fresh fast log', truncated: false });
    }
    return Promise.reject(new Error("The stored file for 'gone.log' is missing or unreadable."));
  });

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const attachments = await screen.findByRole('region', { name: 'Attachments' });

  await userEvent.click(await within(attachments).findByRole('button', { name: 'View slow.log' }));
  let dialog = screen.getByRole('dialog', { name: /slow\.log/ });
  // Navigate immediately to fast.log before slow.log resolves.
  await userEvent.click(within(dialog).getByRole('button', { name: 'Next attachment' }));
  dialog = screen.getByRole('dialog', { name: /fast\.log/ });
  await waitFor(() => expect(dialog.querySelector('pre')).toHaveTextContent('fresh fast log'));

  // Stale slow.log response arrives late and must not overwrite fast.log.
  resolveSlow({ content: 'stale slow log', truncated: false });
  await waitFor(() => expect(dialog.querySelector('pre')).toHaveTextContent('fresh fast log'));
  expect(dialog.querySelector('pre')).not.toHaveTextContent('stale slow log');

  // Navigate to gone.log -> shows missing or unreadable alert.
  await userEvent.click(within(dialog).getByRole('button', { name: 'Next attachment' }));
  dialog = screen.getByRole('dialog', { name: /gone\.log/ });
  expect(await within(dialog).findByRole('alert')).toHaveTextContent(/missing or unreadable/i);
});

test('viewer shows a missing-file message when a PDF stored file is missing or unreadable', async () => {
  const mockApi = makeApi();
  const missingPdf = makeAttachment({
    id: 'att-missing-pdf',
    name: 'missing-spec.pdf',
    media_type: 'application/pdf',
    stored_path: '/tmp/forge/attachments/att-missing-pdf.pdf',
  });
  vi.mocked(mockApi.listAttachments).mockResolvedValue([missingPdf]);
  vi.mocked(mockApi.checkAttachmentFile).mockRejectedValue({
    code: 'not_found',
    message: "The stored file for 'missing-spec.pdf' is missing or unreadable.",
  });

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const attachments = await screen.findByRole('region', { name: 'Attachments' });
  await userEvent.click(await within(attachments).findByRole('button', { name: 'View missing-spec.pdf' }));

  const dialog = screen.getByRole('dialog', { name: /missing-spec\.pdf/ });
  expect(await within(dialog).findByRole('alert')).toHaveTextContent(/missing or unreadable/i);
  expect(dialog.querySelector('iframe')).toBeNull();
  expect(mockApi.checkAttachmentFile).toHaveBeenCalledWith({
    ticket_ref: 'AT-1',
    name: 'missing-spec.pdf',
    include_trash: false,
  });
});

test('viewer isolates e, s, and Cmd+K shortcuts and returns focus to the clicked attachment on Escape', async () => {
  const mockApi = makeApi();
  const shot = makeAttachment({
    id: 'att-shot',
    name: 'shot.png',
    media_type: 'image/png',
    stored_path: '/tmp/forge/attachments/att-shot.png',
  });
  vi.mocked(mockApi.listAttachments).mockResolvedValue([shot]);

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const attachments = await screen.findByRole('region', { name: 'Attachments' });
  const opener = await within(attachments).findByRole('button', { name: 'View shot.png' });

  // Simulate macOS WebKit mouse click where clicking a button does not focus it beforehand.
  (document.activeElement as HTMLElement | null)?.blur?.();
  fireEvent.click(opener);

  const dialog = screen.getByRole('dialog', { name: /shot\.png/ });
  expect(dialog.contains(document.activeElement)).toBe(true);

  // `e` and `s` must not bubble to TicketDetailsView and move focus to Title/Stage.
  await userEvent.keyboard('e');
  expect(dialog.contains(document.activeElement)).toBe(true);
  await userEvent.keyboard('s');
  expect(dialog.contains(document.activeElement)).toBe(true);

  // Cmd+K must not open the Command Palette while the viewer is open.
  fireEvent.keyDown(window, { key: 'k', metaKey: true });
  expect(screen.queryByRole('dialog', { name: /Command palette/i })).not.toBeInTheDocument();
  expect(screen.getByRole('dialog', { name: /shot\.png/ })).toBeVisible();

  // Escape closes the viewer and returns focus to the clicked opener button.
  await userEvent.keyboard('{Escape}');
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  expect(opener).toHaveFocus();
});

test('ArrowLeft steps immediately from the clamped index after the last attachment is removed externally', async () => {
  const mockApi = makeApi();
  let emitRefresh: ((event: { status: 'invalidated'; code: null; message: null }) => void) | undefined;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    emitRefresh = listener;
    return () => {};
  });

  const first = makeAttachment({
    id: 'att-3',
    name: 'first.png',
    created_at: '2026-10-03T12:00:00Z',
  });
  const second = makeAttachment({
    id: 'att-2',
    name: 'second.png',
    created_at: '2026-10-02T12:00:00Z',
  });
  const third = makeAttachment({
    id: 'att-1',
    name: 'third.png',
    created_at: '2026-10-01T12:00:00Z',
  });
  vi.mocked(mockApi.listAttachments).mockResolvedValue([first, second, third]);

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const attachments = await screen.findByRole('region', { name: 'Attachments' });
  await userEvent.click(await within(attachments).findByRole('button', { name: 'View third.png' }));

  expect(screen.getByRole('dialog', { name: /third\.png/ })).toBeVisible();

  // Externally remove third.png and trigger a refresh: viewer clamps to second.png (2 of 2).
  vi.mocked(mockApi.listAttachments).mockResolvedValue([first, second]);
  await act(async () => {
    emitRefresh?.({ status: 'invalidated', code: null, message: null });
  });
  expect(await screen.findByRole('dialog', { name: /second\.png/ })).toBeVisible();

  // A single ArrowLeft must move immediately to first.png (no no-op).
  await userEvent.keyboard('{ArrowLeft}');
  expect(screen.getByRole('dialog', { name: /first\.png/ })).toBeVisible();
});

test('PDF iframe is not mounted until checkAttachmentFile resolves and stays unmounted on rejection', async () => {
  const mockApi = makeApi();
  const pendingCheck = deferred<void>();
  vi.mocked(mockApi.checkAttachmentFile).mockImplementationOnce(() => pendingCheck.promise);

  const evilPdf = makeAttachment({
    id: 'att-evil-pdf',
    name: 'evil.pdf',
    media_type: 'application/pdf',
    created_at: '2026-10-02T12:00:00Z',
    stored_path: '/tmp/forge/attachments/att-evil-pdf.pdf',
  });
  const realPdf = makeAttachment({
    id: 'att-real-pdf',
    name: 'real.pdf',
    media_type: 'application/pdf',
    created_at: '2026-10-01T12:00:00Z',
    stored_path: '/tmp/forge/attachments/att-real-pdf.pdf',
  });
  vi.mocked(mockApi.listAttachments).mockResolvedValue([evilPdf, realPdf]);

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const attachments = await screen.findByRole('region', { name: 'Attachments' });
  await userEvent.click(await within(attachments).findByRole('button', { name: 'View evil.pdf' }));

  const dialog = screen.getByRole('dialog', { name: /evil\.pdf/ });
  // While checkAttachmentFile is pending, iframe must NOT be mounted.
  expect(dialog.querySelector('iframe')).toBeNull();
  expect(within(dialog).getByRole('status', { name: 'Loading attachment' })).toBeInTheDocument();

  await act(async () => {
    pendingCheck.reject({
      code: 'invalid_input',
      message: "'evil.pdf' is not a valid PDF file.",
      details: {},
      retryable: false,
    });
  });

  expect(await within(dialog).findByRole('alert')).toHaveTextContent(/missing or unreadable/i);
  expect(dialog.querySelector('iframe')).toBeNull();

  // Navigate to real.pdf with a second pending check that succeeds.
  const okCheck = deferred<void>();
  vi.mocked(mockApi.checkAttachmentFile).mockImplementationOnce(() => okCheck.promise);
  await userEvent.click(within(dialog).getByRole('button', { name: 'Next attachment' }));

  const realDialog = screen.getByRole('dialog', { name: /real\.pdf/ });
  expect(realDialog.querySelector('iframe')).toBeNull();

  await act(async () => {
    okCheck.resolve(undefined);
  });

  await waitFor(() => expect(realDialog.querySelector('iframe')).not.toBeNull());
  expect(realDialog.querySelector('iframe')).toHaveAttribute('title', 'real.pdf');
});

test('removing the last attachment externally closes the viewer so adding a new file later does not auto-open it', async () => {
  const mockApi = makeApi();
  let emitRefresh: ((event: RefreshEvent) => void) | undefined;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    emitRefresh = listener;
    return () => {};
  });

  const only = makeAttachment({ id: 'att-only', name: 'only.png' });
  const later = makeAttachment({ id: 'att-later', name: 'later.png', created_at: '2026-10-05T12:00:00Z' });
  vi.mocked(mockApi.listAttachments).mockResolvedValue([only]);

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const attachments = await screen.findByRole('region', { name: 'Attachments' });
  await userEvent.click(await within(attachments).findByRole('button', { name: 'View only.png' }));
  expect(screen.getByRole('dialog', { name: /only\.png/ })).toBeVisible();

  // External removal empties the list.
  vi.mocked(mockApi.listAttachments).mockResolvedValue([]);
  await act(async () => {
    emitRefresh?.({ status: 'invalidated', code: null, message: null });
  });
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

  // Adding a new attachment later must NOT auto-open the viewer.
  vi.mocked(mockApi.listAttachments).mockResolvedValue([later]);
  await act(async () => {
    emitRefresh?.({ status: 'invalidated', code: null, message: null });
  });
  expect(await within(attachments).findByRole('button', { name: 'View later.png' })).toBeVisible();
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
});

test('external prepend while viewing keeps the viewer on the same attachment by id', async () => {
  const mockApi = makeApi();
  let emitRefresh: ((event: RefreshEvent) => void) | undefined;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    emitRefresh = listener;
    return () => {};
  });

  const newest = makeAttachment({ id: 'att-3', name: 'newest.png', created_at: '2026-10-03T12:00:00Z' });
  const middle = makeAttachment({ id: 'att-2', name: 'middle.png', created_at: '2026-10-02T12:00:00Z' });
  const oldest = makeAttachment({ id: 'att-1', name: 'oldest.png', created_at: '2026-10-01T12:00:00Z' });
  vi.mocked(mockApi.listAttachments).mockResolvedValue([middle, oldest]);

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const attachments = await screen.findByRole('region', { name: 'Attachments' });
  await userEvent.click(await within(attachments).findByRole('button', { name: 'View middle.png' }));

  let dialog = screen.getByRole('dialog', { name: /middle\.png/ });
  expect(within(dialog).getByText('1 of 2')).toBeVisible();

  // Another agent prepends newest.png at index 0.
  vi.mocked(mockApi.listAttachments).mockResolvedValue([newest, middle, oldest]);
  await act(async () => {
    emitRefresh?.({ status: 'invalidated', code: null, message: null });
  });

  await waitFor(() => expect(within(dialog).getByText('2 of 3')).toBeVisible());
  dialog = screen.getByRole('dialog', { name: /middle\.png/ });
  expect(dialog).toBeVisible();
});

test('viewer skips arrow navigation on media elements and modifier keys, and traps Tab when focus leaves dialog', async () => {
  const mockApi = makeApi();
  const clip = makeAttachment({
    id: 'att-clip',
    name: 'clip.mp4',
    media_type: 'video/mp4',
    stored_path: '/tmp/forge/attachments/att-clip.mp4',
  });
  const shot = makeAttachment({
    id: 'att-shot',
    name: 'shot.png',
    media_type: 'image/png',
    stored_path: '/tmp/forge/attachments/att-shot.png',
  });
  vi.mocked(mockApi.listAttachments).mockResolvedValue([clip, shot]);

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const attachments = await screen.findByRole('region', { name: 'Attachments' });
  await userEvent.click(await within(attachments).findByRole('button', { name: 'View clip.mp4' }));

  const dialog = screen.getByRole('dialog', { name: /clip\.mp4/ });
  const video = dialog.querySelector('video');
  expect(video).not.toBeNull();

  // ArrowRight on the video element should seek, not switch attachments.
  fireEvent.keyDown(video!, { key: 'ArrowRight' });
  expect(screen.getByRole('dialog', { name: /clip\.mp4/ })).toBeVisible();

  // ArrowRight with modifier keys held should not switch attachments.
  fireEvent.keyDown(dialog, { key: 'ArrowRight', metaKey: true });
  fireEvent.keyDown(dialog, { key: 'ArrowRight', altKey: true });
  expect(screen.getByRole('dialog', { name: /clip\.mp4/ })).toBeVisible();

  // Simulate focus dropping to document.body (e.g. after Previous becomes disabled): Tab must pull focus back inside dialog.
  (document.activeElement as HTMLElement | null)?.blur();
  expect(dialog.contains(document.activeElement)).toBe(false);
  fireEvent.keyDown(document, { key: 'Tab' });
  expect(dialog.contains(document.activeElement)).toBe(true);
});

test('unrelated refreshes with new attachment object references do not re-read text previews', async () => {
  const mockApi = makeApi();
  let emitRefresh: ((event: RefreshEvent) => void) | undefined;
  vi.mocked(mockApi.onRefresh).mockImplementation(async (listener) => {
    emitRefresh = listener;
    return () => {};
  });

  const makeNotes = () =>
    makeAttachment({
      id: 'att-notes',
      name: 'notes.md',
      media_type: 'text/markdown',
      stored_path: '/tmp/forge/attachments/att-notes.md',
    });
  vi.mocked(mockApi.listAttachments).mockImplementation(async () => [makeNotes()]);
  vi.mocked(mockApi.readAttachmentText).mockResolvedValue({ content: '# Hello', truncated: false });

  render(<App api={mockApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /AT-1 Map the terrain/ }));
  const attachments = await screen.findByRole('region', { name: 'Attachments' });
  await userEvent.click(await within(attachments).findByRole('button', { name: 'View notes.md' }));

  const dialog = screen.getByRole('dialog', { name: /notes\.md/ });
  expect(await within(dialog).findByRole('heading', { name: 'Hello' })).toBeVisible();
  expect(mockApi.readAttachmentText).toHaveBeenCalledTimes(1);

  // Trigger an unrelated refresh returning new array/object references for the same attachment.
  await act(async () => {
    emitRefresh?.({ status: 'invalidated', code: null, message: null });
  });
  await waitFor(() => expect(vi.mocked(mockApi.listAttachments).mock.calls.length).toBeGreaterThanOrEqual(2));
  expect(mockApi.readAttachmentText).toHaveBeenCalledTimes(1);
});
