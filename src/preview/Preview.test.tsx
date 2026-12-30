import { render, screen, within, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { Preview } from './Preview';
import { createPreviewScenario } from './scenarios';
import { preferencesStorageKey } from '../preferences';

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(() => {
    throw new Error('Preview invoked Tauri');
  }),
}));
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(() => {
    throw new Error('Preview subscribed to Tauri');
  }),
}));

beforeEach(() => vi.clearAllMocks());
afterEach(() => {
  expect(invoke).not.toHaveBeenCalled();
  expect(listen).not.toHaveBeenCalled();
});

test('preview opens the production ticket list and resets navigation and drafts without native services', async () => {
  render(<Preview scenario="ticket-list" />);
  expect(await screen.findByRole('button', { name: /PV-1 Map the terrain/ })).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: 'New ticket' }));
  await userEvent.type(screen.getByLabelText('Title'), 'Disposable draft');
  await userEvent.click(screen.getByRole('button', { name: 'Hide capture' }));
  expect(screen.getByDisplayValue('Disposable draft')).not.toBeVisible();
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Reset preview' }));
  expect(await screen.findByRole('button', { name: /PV-1 Map the terrain/ })).toBeVisible();
  expect(screen.queryByDisplayValue('Disposable draft')).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'New ticket' }));
  expect(screen.getByLabelText('Title')).toHaveValue('');
});

test('unsupported mutations and work-group discovery fail visibly instead of invoking native services', async () => {
  render(<Preview scenario="ticket-list" />);
  await screen.findByRole('button', { name: /PV-1 Map the terrain/ });
  await userEvent.click(screen.getByRole('button', { name: 'Create project' }));
  await userEvent.type(screen.getByLabelText('Project name'), 'No real project');
  await userEvent.type(screen.getByLabelText('Prefix'), 'NR');
  await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Create project' }));
  expect(await screen.findByText(/Preview does not support createProject/)).toBeVisible();
  await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Close' }));
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Reset preview' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Queue work group' }));
  expect(await screen.findByText(/Preview does not support discoverParents/)).toBeVisible();
});

test('list search, preferences, scale, focus and scroll are disposable on reset', async () => {
  localStorage.setItem(preferencesStorageKey, JSON.stringify({ version: 1, showArchived: true, projects: {} }));
  render(<Preview scenario="ticket-list" />);
  await screen.findByRole('button', { name: /PV-1 Map the terrain/ });
  await userEvent.type(screen.getByRole('textbox', { name: 'Search tickets' }), 'route');
  await waitFor(() => expect(screen.queryByRole('button', { name: /PV-1 Map the terrain/ })).not.toBeInTheDocument());
  expect(screen.getByRole('button', { name: /PV-2 Review the route/ })).toBeVisible();
  document.documentElement.style.setProperty('--interface-scale', '1.4');
  document.documentElement.scrollTop = 120;
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Reset preview' }));
  expect(await screen.findByRole('button', { name: /PV-1 Map the terrain/ })).toBeVisible();
  expect(screen.getByRole('textbox', { name: 'Search tickets' })).toHaveValue('');
  expect(document.documentElement.style.getPropertyValue('--interface-scale')).toBe('');
  expect(document.documentElement.scrollTop).toBe(0);
  expect(screen.getByRole('button', { name: 'Reset preview' })).not.toHaveFocus();
});

test('ticket previews preserve scenario-specific filters and ordering', async () => {
  const basic = createPreviewScenario('ticket-list').api;
  const list = await basic.listTickets('PV', undefined, { sort: 'title', blocked: false });
  expect(list.tickets.map((t) => t.ref)).toEqual(['PV-1', 'PV-3', 'PV-2']);
  await expect(basic.listTickets('PV', undefined, { blocked: true })).rejects.toThrow('this ticket query');

  const work = createPreviewScenario('work-group-preparation').api;
  const ready = await work.listTickets('PV', undefined, {
    search: 'pV-',
    stages: ['to-do'],
    ready: true,
    label_ids: ['preview-ready'],
  });
  expect(ready.tickets.map((t) => t.ref)).toEqual(['PV-1', 'PV-10']);
  ready.tickets[0].labels.length = 0;
  expect((await work.listTickets('PV', undefined, { label_ids: ['preview-ready'] })).tickets).toHaveLength(2);
  expect((await work.listTickets('PV', undefined, { blocked: true })).tickets.map((t) => t.ref)).toEqual(['PV-12']);

  const details = createPreviewScenario('ticket-details').api;
  const children = await details.listTickets('FRG', undefined, { parent_ref: 'FRG-3' });
  expect(children.tickets.map((t) => t.ref)).toEqual(['FRG-7', 'FRG-5', 'FRG-4']);
});

test('unknown scenarios reject before resetting any browser preferences', () => {
  localStorage.setItem(preferencesStorageKey, 'preserve on error');
  expect(() => createPreviewScenario('missing')).toThrow(
    'Unknown preview scenario: missing. Available: ticket-list, command-palette, command-palette-no-project, ticket-details, ticket-empty, ticket-loading, ticket-error, ticket-detail-loading, ticket-detail-error, label-settings, work-group-preparation, work-group-empty, work-group-loading, work-group-error, work-group-blocked, work-group-settings-error, work-group-settings-conflict, project-workflows, work-group-starting, work-group-multiple-results, work-group-history, work-group-streaming, work-group-interrupted, work-group-active, work-group-attention, work-group-attention-layout, work-group-pausing, work-group-paused, work-group-resume-refused, work-group-stopping, work-group-stopped, work-group-after-crash, work-group-review, work-group-completed, work-group-retained, work-group-message-error, work-group-workflow, work-group-workflow-combined, work-group-tickets, work-group-tickets-many-commands, work-group-tickets-stopped, work-group-tickets-completed, work-groups-overview, work-groups-overview-ended, work-groups-overview-many, work-groups-unreadable, work-groups-queue-busy, work-groups-queue-over, work-groups-queue-unanswered, work-groups-queue-reopened, work-groups-queue-workflows, git-browser, git-fetch, git-pull, git-pull-dirty, git-linked-worktree, git-detached, git-no-commits.',
  );
  expect(localStorage.getItem(preferencesStorageKey)).toBe('preserve on error');
});

test('browser drafts protect unload and reset clears that protection', async () => {
  render(<Preview scenario="ticket-list" />);
  await screen.findByRole('button', { name: /PV-1 Map the terrain/ });
  await userEvent.click(screen.getByRole('button', { name: 'New ticket' }));
  await userEvent.type(screen.getByLabelText('Title'), 'Draft');
  await userEvent.click(screen.getByRole('button', { name: 'Hide capture' }));
  expect(screen.getByDisplayValue('Draft')).not.toBeVisible();
  await waitFor(() => expect(window.dispatchEvent(new Event('beforeunload', { cancelable: true }))).toBe(false));
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Reset preview' }));
  await screen.findByRole('button', { name: /PV-1 Map the terrain/ });
  expect(window.dispatchEvent(new Event('beforeunload', { cancelable: true }))).toBe(true);
});
