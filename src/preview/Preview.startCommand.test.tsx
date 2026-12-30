import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { vi } from 'vitest';
import { App } from '../App';
import { createPreviewScenario } from './scenarios';
import { openWorkGroup } from '../test/openWorkGroup';

test('command palette skips only the picker and Escape restores the ticket caller without starting', async () => {
  const { api, groupsApi } = createPreviewScenario('work-group-preparation');
  const prepare = vi.spyOn(groupsApi, 'prepareLaunch');
  const queue = vi.spyOn(groupsApi, 'queue');
  render(<App api={api} groupsApi={groupsApi} />);
  const caller = await screen.findByRole('button', { name: /PV-10 Prepare the expedition/ });
  caller.focus();
  await userEvent.keyboard('{Meta>}k{/Meta}');
  const palette = within(screen.getByRole('dialog', { name: 'Command palette' }));
  expect(await palette.findByRole('option', { name: /Queue .*PV-10/ })).toBeVisible();
  await waitFor(() =>
    expect(palette.getByRole('option', { selected: true })).toHaveTextContent('Queue Prepare the expedition'),
  );
  expect(palette.getAllByRole('option', { name: /^Queue / })).toHaveLength(2);
  const search = palette.getByRole('textbox');
  fireEvent.keyDown(search, { key: 'Enter', isComposing: true });
  fireEvent.keyDown(search, { key: 'Escape', keyCode: 229 });
  expect(search).toHaveFocus();
  await userEvent.keyboard('{Enter}');
  expect(screen.getByLabelText('New feature branch')).toHaveValue('pv-10-prepare-the-expedition');
  await userEvent.keyboard('{Escape}');
  expect(caller).toHaveFocus();
  expect(prepare).not.toHaveBeenCalled();
  expect(queue).not.toHaveBeenCalled();
});

test.each(['toolbar', 'palette'])('%s confirms the same ticket by keyboard and opens its workbench', async (entry) => {
  const { api, groupsApi } = createPreviewScenario('work-group-preparation');
  const queue = vi.spyOn(groupsApi, 'queue');
  render(<App api={api} groupsApi={groupsApi} />);
  const trigger = await screen.findByRole('button', { name: 'Queue work group' });
  if (entry === 'toolbar') {
    trigger.focus();
    await userEvent.keyboard('{Enter}PV-10');
    await screen.findByRole('option', { name: /PV-10/ });
  } else {
    await userEvent.keyboard('{Meta>}k{/Meta}Queue work group PV-10');
    await screen.findByRole('option', { name: /Queue .*PV-10/ });
  }
  await userEvent.keyboard('{Enter}');
  expect(await screen.findByText('Included: PV-11, PV-12')).toBeVisible();
  expect(screen.getByLabelText('Starting ref')).toHaveFocus();
  expect(screen.getByLabelText('New feature branch')).toHaveValue('pv-10-prepare-the-expedition');
  expect(queue).not.toHaveBeenCalled();
  // Starting ref → New feature branch → Cancel → Start: the primary action sits last.
  await userEvent.keyboard('{Tab}{Tab}{Tab}{Enter}');
  await screen.findByRole('region', { name: 'Live Workbench' });
  expect(screen.getByRole('navigation', { name: 'Breadcrumb' })).toHaveTextContent('Prepare the expedition');
  expect(queue).toHaveBeenCalledTimes(1);
});

test.each(['toolbar', 'palette'])(
  'a group that waits, queued from the %s, leaves the operator there with its place',
  async (entry) => {
    const { api, groupsApi } = createPreviewScenario('work-group-active');
    render(<App api={api} groupsApi={groupsApi} />);
    const trigger = await screen.findByRole('button', { name: 'Queue work group' });
    const settings = screen.getByRole('button', { name: 'Agent runtimes' });
    if (entry === 'toolbar') {
      await userEvent.click(trigger);
      await userEvent.click(await screen.findByRole('option', { name: /PV-10 ·/ }));
    } else {
      await userEvent.click(settings);
      await userEvent.keyboard('{Meta>}k{/Meta}Queue work group PV-10');
      await screen.findByRole('option', { name: /Queue .*PV-10/ });
      await userEvent.keyboard('{Enter}');
    }
    const add = await screen.findByRole('button', { name: 'Add to queue' });
    await waitFor(() => expect(add).toBeEnabled());
    await userEvent.click(add);
    expect(await screen.findByText('PV-10 is queued in place 1.')).toBeVisible();
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(screen.queryByRole('region', { name: 'Live Workbench' })).not.toBeInTheDocument();
    if (entry === 'toolbar') expect(trigger).toHaveFocus();
    else {
      expect(settings).toHaveAttribute('aria-pressed', 'true');
      expect(settings).toHaveFocus();
    }
  },
);

test('a busy palette start can return to its workbench message draft without dispatch', async () => {
  const { api, groupsApi } = createPreviewScenario('work-group-active');
  const queue = vi.spyOn(groupsApi, 'queue');
  // Offer the live group's own ticket, as a stale eligibility read would.
  const discover = groupsApi.discoverParents.bind(groupsApi);
  vi.spyOn(groupsApi, 'discoverParents').mockImplementation(async (...args) =>
    (await discover(...args)).map((ticket) => (ticket.ref === 'PV-10' ? { ...ticket, ref: 'PV-1' } : ticket)),
  );
  render(<App api={api} groupsApi={groupsApi} />);
  await openWorkGroup();
  const caller = await screen.findByRole('textbox', { name: 'Message' });
  await userEvent.type(caller, 'Unsent message');
  await userEvent.keyboard('{Meta>}k{/Meta}Queue work group PV-1 {Enter}');
  expect(await screen.findByText('Preview Atlas · PV-1 already owns the live work group.')).toBeVisible();
  expect(screen.getByRole('button', { name: 'Open running group' })).toHaveFocus();
  await userEvent.keyboard('{Escape}');
  expect(caller).toBeVisible();
  expect(caller).toHaveFocus();
  expect(caller).toHaveValue('Unsent message');
  expect(queue).not.toHaveBeenCalled();
});

test('canceling a Queue command from Agent runtimes restores that page and its focused control', async () => {
  const { api, groupsApi } = createPreviewScenario('work-group-preparation');
  render(<App api={api} groupsApi={groupsApi} />);
  const caller = await screen.findByRole('button', { name: 'Agent runtimes' });
  await userEvent.click(caller);
  await userEvent.keyboard('{Meta>}k{/Meta}Queue work group PV-10{Enter}');
  expect(screen.getByLabelText('New feature branch')).toHaveValue('pv-10-prepare-the-expedition');
  await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
  expect(caller).toHaveAttribute('aria-pressed', 'true');
  expect(caller).toHaveFocus();
});

test('Queue work group from the palette hides capture and restores its exact draft and focus on Escape', async () => {
  const { api, groupsApi } = createPreviewScenario('work-group-preparation');
  render(<App api={api} groupsApi={groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'New ticket' }));
  const capture = screen.getByRole('dialog', { name: 'New ticket' });
  const title = within(capture).getByLabelText('Title');
  await userEvent.type(title, 'Unsubmitted capture');
  await userEvent.keyboard('{Meta>}k{/Meta}Queue work group PV-10{Enter}');
  expect(await screen.findByRole('dialog', { name: 'Queue work group' })).toBeVisible();
  expect(screen.getAllByRole('dialog')).toHaveLength(1);
  expect(capture).not.toBeVisible();
  await userEvent.keyboard('{Escape}');
  expect(capture).toBeVisible();
  expect(title).toHaveValue('Unsubmitted capture');
  expect(title).toHaveFocus();
});

test('external archive removes cached Queue commands while the palette stays open', async () => {
  const { api, groupsApi } = createPreviewScenario('work-group-preparation');
  render(<App api={api} groupsApi={groupsApi} />);
  await screen.findByRole('button', { name: 'New ticket' });
  await userEvent.keyboard('{Meta>}k{/Meta}');
  const palette = within(screen.getByRole('dialog', { name: 'Command palette' }));
  await palette.findByRole('option', { name: /Queue .*PV-10/ });
  const projects = await api.listProjects();
  vi.spyOn(api, 'listProjects').mockResolvedValue(projects.map((p) => ({ ...p, archived: true })));
  fireEvent(document, new Event('visibilitychange'));
  await palette.findByRole('option', { name: /Trash/ });
  expect(palette.queryAllByRole('option', { name: /^Queue / })).toHaveLength(0);
});

test('unavailable tickets to queue leave unrelated commands available and can be retried', async () => {
  const { api, groupsApi } = createPreviewScenario('work-group-preparation');
  render(<App api={api} groupsApi={groupsApi} />);
  await screen.findByRole('button', { name: 'New ticket' });
  vi.spyOn(groupsApi, 'discoverParents').mockRejectedValueOnce(new Error('unavailable'));
  await userEvent.keyboard('{Meta>}k{/Meta}');
  expect(await screen.findByRole('status')).toHaveTextContent('Tickets to queue could not be read');
  expect(screen.getByRole('option', { name: /Search tickets/ })).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: 'Retry tickets to queue' }));
  expect(await screen.findByRole('option', { name: /Queue .*PV-10/ })).toBeVisible();
});

test('command-palette fixture fills every palette section', async () => {
  const { api, groupsApi } = createPreviewScenario('command-palette');
  render(<App api={api} groupsApi={groupsApi} />);
  await screen.findByRole('button', { name: /PV-1 Map the terrain/ });
  await userEvent.keyboard('{Meta>}k{/Meta}');
  const palette = within(screen.getByRole('dialog', { name: 'Command palette' }));
  expect(await palette.findByRole('listbox', { name: 'Tickets, 120' })).toBeVisible();
  expect(await palette.findByRole('listbox', { name: 'Work groups, 12' })).toBeVisible();
  expect(palette.getByRole('option', { name: /Drift.*DR · Archived/ })).toBeVisible();
});

test('the palette lists live work groups of this project after the open ticket Queue and opens one', async () => {
  const { api, groupsApi } = createPreviewScenario('command-palette');
  render(<App api={api} groupsApi={groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /PV-4 Refactor the terrain/ }));
  await userEvent.keyboard('{Meta>}k{/Meta}');
  const palette = within(screen.getByRole('dialog', { name: 'Command palette' }));
  const section = within(await palette.findByRole('listbox', { name: 'Work groups, 12' }));
  const labels = section.getAllByRole('option').map((option) => option.textContent);
  expect(labels.slice(0, 5)).toEqual([
    'Queue Refactor the terrainPV-4',
    'Review the terrainPV-2 · Needs attention',
    'Record the terrainPV-3 · Stopping',
    'Fix the terrainPV-5 · Starting',
    'Map the terrainPV-1 · Running',
  ]);
  expect(labels.slice(5).every((label) => label?.startsWith('Queue '))).toBe(true);
  expect(section.getByRole('option', { name: /PV-2 · Needs attention/ })).toHaveAttribute('data-attention', 'true');
  expect(section.getByText('PV-2 · Needs attention')).toHaveClass('attention-label');
  expect(section.getByRole('option', { name: /PV-1 · Running/ })).not.toHaveAttribute('data-attention');
  expect(palette.queryByRole('option', { name: /BC-1|PV-6 ·/ })).not.toBeInTheDocument();

  await userEvent.type(palette.getByRole('textbox'), 'PV-2 · Needs{Enter}');
  expect(await screen.findByRole('region', { name: 'Live Workbench' })).toHaveTextContent('Review the terrain');
});

test('Enter runs the strongest palette match across sections', async () => {
  const { api, groupsApi } = createPreviewScenario('command-palette');
  render(<App api={api} groupsApi={groupsApi} />);
  await screen.findByRole('button', { name: /PV-1 Map the terrain/ });
  await userEvent.keyboard('{Meta>}k{/Meta}');
  const palette = within(screen.getByRole('dialog', { name: 'Command palette' }));
  await palette.findByRole('listbox', { name: 'Work groups, 12' });
  const search = palette.getByRole('textbox');
  const selected = () => palette.getByRole('option', { selected: true });
  const searchFor = async (text: string) => {
    await userEvent.clear(search);
    await userEvent.type(search, text);
  };

  await searchFor('PV-12');
  expect(selected()).toHaveTextContent(/PV-12$/);
  const tickets = palette.getByRole('listbox', { name: /^Tickets/ });
  expect(within(tickets).getAllByRole('option')[0]).toHaveTextContent(/PV-12$/);
  await searchFor('git');
  expect(selected()).toHaveTextContent(/^Git$/);
  await searchFor('re');
  expect(within(tickets).getAllByRole('option')[0]).toHaveTextContent(/^Review/);
  expect(selected()).toHaveTextContent(/^Rename project/);
  await userEvent.keyboard('{ArrowDown}');
  const moved = selected().id;
  await waitFor(() => expect(selected().id).toBe(moved));
  await searchFor('beacon');
  expect(selected()).toHaveTextContent('Beacon');
  expect(selected()).toHaveTextContent('BC');
  await userEvent.keyboard('{Enter}');
  await waitFor(() =>
    expect(screen.getByRole('button', { name: /^Beacon \(BC\)/ })).toHaveAttribute('aria-current', 'true'),
  );
});

test('moving the mouse over a palette row highlights it and clicking runs it', async () => {
  localStorage.clear(); // the previous test switched project
  const { api, groupsApi } = createPreviewScenario('command-palette');
  render(<App api={api} groupsApi={groupsApi} />);
  await screen.findByRole('button', { name: /PV-4 Refactor the terrain/ });
  await userEvent.keyboard('{Meta>}k{/Meta}');
  const palette = within(screen.getByRole('dialog', { name: 'Command palette' }));
  const projects = within(await palette.findByRole('listbox', { name: /^Projects/ }));
  const row = projects.getByRole('option', { name: /Beacon/ });
  await userEvent.hover(row);
  expect(row).toHaveAttribute('aria-selected', 'true');
  await userEvent.click(row);
  expect(screen.queryByRole('dialog', { name: 'Command palette' })).not.toBeInTheDocument();
  await waitFor(() =>
    expect(screen.getByRole('button', { name: /^Beacon \(BC\)/ })).toHaveAttribute('aria-current', 'true'),
  );
});
