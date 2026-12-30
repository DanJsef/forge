import { ticketsCrumb } from '../test/appFixtures';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, vi } from 'vitest';
import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { Preview } from './Preview';

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(() => {
    throw new Error('Preview invoked Tauri');
  }),
  convertFileSrc: vi.fn(() => {
    throw new Error('Preview converted Tauri asset URL');
  }),
}));
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(() => {
    throw new Error('Preview subscribed to Tauri');
  }),
}));
vi.mock('@tauri-apps/api/webview', () => ({
  getCurrentWebview: vi.fn(() => {
    throw new Error('Preview accessed Tauri webview');
  }),
}));
beforeEach(() => vi.clearAllMocks());
afterEach(() => {
  expect(invoke).not.toHaveBeenCalled();
  expect(convertFileSrc).not.toHaveBeenCalled();
  expect(listen).not.toHaveBeenCalled();
  expect(getCurrentWebview).not.toHaveBeenCalled();
});

const row = /FRG-24 Retain drafts during concurrent edits/;

test('ticket details retain drafts on Back, discard, save and reread coherent relationships', async () => {
  render(<Preview scenario="ticket-details" />);
  await userEvent.click(await screen.findByRole('button', { name: row }));
  const title = await screen.findByRole('textbox', { name: 'Title' });
  expect(title).toHaveValue('Retain drafts during concurrent edits');
  expect(screen.getByRole('heading', { name: 'Blocked by 2' })).toBeVisible();
  await userEvent.type(title, ' draft');
  await userEvent.click(ticketsCrumb());
  await waitFor(() => expect(screen.getByRole('button', { name: row })).toHaveFocus());
  await userEvent.keyboard('{Enter}');
  expect(await screen.findByRole('textbox', { name: 'Title' })).toHaveValue(
    'Retain drafts during concurrent edits draft',
  );
  await userEvent.click(screen.getByRole('button', { name: 'Discard' }));
  expect(screen.getByRole('textbox', { name: 'Title' })).toHaveValue('Retain drafts during concurrent edits');
  await userEvent.clear(screen.getByRole('textbox', { name: 'Title' }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Title' }), 'Reviewed draft safeguards');
  await userEvent.keyboard('{Meta>}{Enter}{/Meta}');
  expect(await screen.findByText('Saved')).toBeVisible();
  await userEvent.click(ticketsCrumb());
  await userEvent.click(await screen.findByRole('button', { name: /FRG-24 Reviewed draft safeguards/ }));
  expect(await screen.findByRole('textbox', { name: 'Title' })).toHaveValue('Reviewed draft safeguards');
});

test('empty scenario creates through the keyboard dialog, retains hidden drafts and resets saved state', async () => {
  render(<Preview scenario="ticket-empty" />);
  await screen.findByText('No tickets yet.');
  await userEvent.keyboard('n');
  let dialog = screen.getByRole('dialog', { name: 'New ticket' });
  expect(within(dialog).getByLabelText('Title')).toHaveFocus();
  await userEvent.type(within(dialog).getByLabelText('Title'), 'Disposable creation');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Hide capture' }));
  await userEvent.click(screen.getByRole('button', { name: 'New ticket' }));
  dialog = screen.getByRole('dialog', { name: 'New ticket' });
  expect(within(dialog).getByLabelText('Title')).toHaveValue('Disposable creation');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Create ticket' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  expect(await screen.findByRole('button', { name: 'Forge (FRG), 1 unfinished ticket' })).toBeVisible();
  await userEvent.click(await screen.findByRole('button', { name: /FRG-1 Disposable creation/ }));
  expect(await screen.findByRole('textbox', { name: 'Title' })).toHaveValue('Disposable creation');
  await userEvent.click(ticketsCrumb());
  await userEvent.click(screen.getByRole('button', { name: 'Reset preview' }));
  expect(await screen.findByText('No tickets yet.')).toBeVisible();
  await userEvent.keyboard('n');
  expect(within(screen.getByRole('dialog')).getByLabelText('Title')).toHaveValue('');
  await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
});

test.each([
  ['ticket-loading', 'Loading tickets'],
  ['ticket-error', 'Preview ticket list is unavailable. Select ticket-details or reset to reproduce.'],
])('%s exposes a deterministic production list state', async (scenario, message) => {
  render(<Preview scenario={scenario} />);
  expect(await screen.findByText(message)).toBeVisible();
  expect(screen.queryByRole('button', { name: row })).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Reset preview' }));
  expect(await screen.findByText(message)).toBeVisible();
});

test.each([
  ['ticket-detail-loading', 'Loading ticket'],
  ['ticket-detail-error', 'Preview ticket details are unavailable. Select ticket-details or reset to reproduce.'],
])('%s exposes the real detail read state', async (scenario, message) => {
  render(<Preview scenario={scenario} />);
  await userEvent.click(await screen.findByRole('button', { name: row }));
  expect(await screen.findByText(message)).toBeVisible();
  expect(screen.queryByRole('textbox', { name: 'Title' })).not.toBeInTheDocument();
  if (scenario === 'ticket-detail-error') {
    await userEvent.click(screen.getByRole('button', { name: 'Retry refresh' }));
    expect(await screen.findByText(`Ticket details: ${message}`)).toBeVisible();
    expect(screen.queryByRole('textbox', { name: 'Title' })).not.toBeInTheDocument();
  }
  await userEvent.click(screen.getByRole('button', { name: 'Reset preview' }));
  expect(await screen.findByRole('button', { name: row })).toBeVisible();
});

test('subticket capture and editing parent, labels, stage and Markdown stay coherent after navigation and reset', async () => {
  render(<Preview scenario="ticket-details" />);
  await userEvent.click(await screen.findByRole('button', { name: row }));
  await screen.findByRole('textbox', { name: 'Title' });
  await userEvent.click(screen.getByRole('button', { name: 'Add subticket' }));
  const dialog = screen.getByRole('dialog');
  expect(within(dialog).getByRole('combobox', { name: 'Parent ticket' })).toHaveValue('FRG-24');
  await userEvent.type(within(dialog).getByLabelText('Title'), 'Inspect retained drafts');
  await userEvent.type(within(dialog).getByRole('textbox', { name: 'Description Markdown' }), '**Preview only**');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Create ticket' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  await userEvent.click(ticketsCrumb());
  await userEvent.click(await screen.findByRole('button', { name: /FRG-70 Inspect retained drafts/ }));
  expect(await screen.findByRole('combobox', { name: 'Parent ticket' })).toHaveValue('FRG-24');
  expect(screen.getByText('Preview only')).toBeVisible();
  await userEvent.selectOptions(screen.getByRole('combobox', { name: 'Parent ticket' }), 'FRG-9');
  await userEvent.selectOptions(screen.getByRole('combobox', { name: 'Stage' }), 'to-do');
  await userEvent.click(screen.getByText('None', { selector: 'summary' }));
  await userEvent.click(screen.getByRole('checkbox', { name: 'polish' }));
  await userEvent.click(screen.getByRole('button', { name: 'Save changes' }));
  expect(await screen.findByText('Saved')).toBeVisible();
  await userEvent.click(ticketsCrumb());
  await userEvent.click(await screen.findByRole('button', { name: /FRG-70 Inspect retained drafts/ }));
  expect(await screen.findByRole('combobox', { name: 'Parent ticket' })).toHaveValue('FRG-9');
  expect(screen.getByRole('combobox', { name: 'Stage' })).toHaveValue('to-do');
  expect(screen.getByText('polish', { selector: 'summary' })).toBeVisible();
  await userEvent.click(ticketsCrumb());
  await userEvent.click(screen.getByRole('button', { name: 'Reset preview' }));
  expect(await screen.findByRole('button', { name: row })).toBeVisible();
  expect(screen.queryByRole('button', { name: /FRG-70/ })).not.toBeInTheDocument();
});

test('unsupported comment writes retain the visible draft and fail explicitly', async () => {
  render(<Preview scenario="ticket-details" />);
  await userEvent.click(await screen.findByRole('button', { name: row }));
  const composer = await screen.findByRole('textbox', { name: 'New comment Markdown' });
  await userEvent.type(composer, 'No durable comment');
  await userEvent.click(screen.getByRole('button', { name: 'Post comment' }));
  expect(
    await screen.findByText('Preview does not support addComment. Reset preview to restore this scenario.'),
  ).toBeVisible();
  expect(composer).toHaveValue('No durable comment');
});

test('project Repository settings show unset, set, replace and clear', async () => {
  render(<Preview scenario="ticket-list" />);
  await userEvent.click(await screen.findByRole('button', { name: 'Project settings' }));
  await userEvent.click(screen.getByRole('button', { name: 'Repository' }));
  const field = screen.getByRole('textbox', { name: 'Local Git repository root' });
  expect(field).toHaveValue('');
  for (const root of ['/preview/first', '/preview/second', '']) {
    await userEvent.clear(field);
    if (root) await userEvent.type(field, root);
    await userEvent.click(screen.getByRole('button', { name: 'Save repository' }));
    await waitFor(() => expect(screen.getByText(root || 'No repository configured.')).toBeVisible());
  }
});

test('Project settings open on General and keep section drafts across switches', async () => {
  render(<Preview scenario="work-group-preparation" />);
  await userEvent.click(await screen.findByRole('button', { name: 'Project settings' }));
  const sections = screen.getByRole('navigation', { name: 'Project settings sections' });
  expect(
    within(sections)
      .getAllByRole('button')
      .map((button) => button.textContent?.trim()),
  ).toEqual(['General', 'Repository', 'Labels', 'Workflow', 'Archive']);
  expect(within(sections).getByRole('button', { name: 'General' })).toHaveAttribute('aria-current', 'page');
  expect(screen.getByRole('button', { name: 'Rename project' })).toBeVisible();
  await userEvent.click(within(sections).getByRole('button', { name: 'Repository' }));
  const field = screen.getByRole('textbox', { name: 'Local Git repository root' });
  await userEvent.clear(field);
  await userEvent.type(field, '/preview/draft');
  await userEvent.click(within(sections).getByRole('button', { name: 'Workflow' }));
  await userEvent.click(
    within(await screen.findByRole('region', { name: 'Workflow spine' })).getByRole('button', {
      name: /^ImplementImplementer/,
    }),
  );
  const target = await screen.findByLabelText('Instructions');
  fireEvent.change(target, { target: { value: 'Unsaved workflow draft' } });
  await userEvent.click(within(sections).getByRole('button', { name: 'Archive' }));
  expect(screen.getByRole('button', { name: 'Archive project' })).toBeVisible();
  expect(field).not.toBeVisible();
  await userEvent.click(within(sections).getByRole('button', { name: 'Repository' }));
  expect(field).toHaveValue('/preview/draft');
  await userEvent.click(within(sections).getByRole('button', { name: 'Workflow' }));
  expect(target).toHaveValue('Unsaved workflow draft');
});

test('ticket-details preview shows fixture attachments, opens viewer across media and text types, and supports adding and removing', async () => {
  render(<Preview scenario="ticket-details" />);
  await userEvent.click(await screen.findByRole('button', { name: row }));
  const attachments = await screen.findByRole('region', { name: 'Attachments' });
  expect(await within(attachments).findByRole('heading', { name: 'Attachments 11' })).toBeVisible();
  expect(within(attachments).getByText('crash-screenshot.png')).toBeVisible();

  await userEvent.click(within(attachments).getByRole('button', { name: 'View crash-screenshot.png' }));
  let viewer = screen.getByRole('dialog', { name: /crash-screenshot\.png/ });
  expect(within(viewer).getByRole('img', { name: 'crash-screenshot.png' })).toBeVisible();
  await userEvent.keyboard('{Escape}');
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

  await userEvent.click(within(attachments).getByRole('button', { name: 'View release-notes.md' }));
  viewer = screen.getByRole('dialog', { name: /release-notes\.md/ });
  expect(await within(viewer).findByRole('heading', { name: 'Draft retention notes' })).toBeVisible();
  await userEvent.keyboard('{Escape}');
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

  await userEvent.click(within(attachments).getByRole('button', { name: 'View snapshot.html' }));
  viewer = screen.getByRole('dialog', { name: /snapshot\.html/ });
  await waitFor(() => expect(viewer.querySelector('pre')).toHaveTextContent('<h1>Captured error page</h1>'));
  expect(viewer.querySelector('iframe, script, h1')).toBeNull();
  await userEvent.keyboard('{Escape}');
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

  await userEvent.click(within(attachments).getByRole('button', { name: 'View full-capture.log' }));
  viewer = screen.getByRole('dialog', { name: /full-capture\.log/ });
  expect(await within(viewer).findByRole('status')).toHaveTextContent('Showing the first 1 MB.');
  await userEvent.keyboard('{Escape}');
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

  await userEvent.click(within(attachments).getByRole('button', { name: 'View bundle.zip' }));
  viewer = screen.getByRole('dialog', { name: /bundle\.zip/ });
  expect(within(viewer).getByText('Preview is not available for this file type.')).toBeVisible();
  await userEvent.keyboard('{Escape}');
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

  await userEvent.click(within(attachments).getByRole('button', { name: 'Add files' }));
  expect(await within(attachments).findByRole('heading', { name: 'Attachments 12' })).toBeVisible();
  expect(within(attachments).getByText('notes.md')).toBeVisible();

  await userEvent.click(within(attachments).getByRole('button', { name: 'Remove notes.md' }));
  const dialog = within(attachments).getByRole('alertdialog', { name: 'Permanently remove notes.md' });
  await userEvent.click(within(dialog).getByRole('button', { name: 'Remove attachment' }));
  expect(await within(attachments).findByRole('heading', { name: 'Attachments 11' })).toBeVisible();
});
