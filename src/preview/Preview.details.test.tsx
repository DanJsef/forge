import { StrictMode } from 'react';
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, test } from 'vitest';
import { App } from '../App';
import { openWorkGroup } from '../test/openWorkGroup';
import { unsharedControls } from '../test/sharedControls';
import { createPreviewScenario } from './scenarios';

type Groups = Awaited<ReturnType<ReturnType<typeof createPreviewScenario>['groupsApi']['currentGroups']>>;

async function open(scenario: string, change: (group: Groups[number]) => Partial<Groups[number]> = () => ({})) {
  localStorage.clear();
  const { api, groupsApi } = createPreviewScenario(scenario);
  const read = groupsApi.currentGroups;
  groupsApi.currentGroups = async () => (await read()).map((group) => ({ ...group, ...change(group) }));
  render(
    <StrictMode>
      <App api={api} groupsApi={groupsApi} />
    </StrictMode>,
  );
  await openWorkGroup();
  await screen.findByRole('navigation', { name: 'Runs' });
  return groupsApi;
}
const details = () =>
  within(screen.getByRole('navigation', { name: 'Breadcrumb' })).getByRole('button', { name: /^Details/ });
const fact = (scope: HTMLElement, term: string) => within(scope).getByText(term, { selector: 'dt' }).nextElementSibling;

test('Details lists the group’s facts and the open run’s, and gives focus back on Escape', async () => {
  await open('work-group-tickets', () => ({ started_at: new Date(Date.now() - 75 * 60_000).toISOString() }));
  expect(details()).toHaveAccessibleName('Details');
  await userEvent.click(details());
  const dialog = screen.getByRole('dialog', { name: 'Details' });
  expect(within(dialog).getByRole('button', { name: 'Close' })).toHaveFocus();
  expect(within(dialog).queryByRole('region', { name: 'Warnings' })).not.toBeInTheDocument();
  const group = within(dialog).getByRole('region', { name: 'Work group' });
  expect(fact(group, 'Workflow')).toHaveTextContent(/^Standard$/);
  expect(fact(group, 'Time running')).toHaveTextContent('1h 15m');
  for (const term of ['Feature branch', 'Worktree', 'Starting commit', 'Settings revision', 'Identifier'])
    expect(fact(group, term)).not.toBeEmptyDOMElement();
  const run = await within(dialog).findByRole('region', { name: 'Review · Spec' });
  for (const term of ['Worktree', 'Model and reasoning', 'Identifier', 'Session'])
    expect(fact(run, term)).not.toBeEmptyDOMElement();
  expect(fact(run, 'Agent runtime')).toHaveTextContent('Pi');
  expect(unsharedControls(dialog)).toEqual([]);
  await userEvent.keyboard('{Escape}');
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  await waitFor(() => expect(details()).toHaveFocus());
});

test('Details still closes with Escape after a click on one of its facts', async () => {
  await open('work-group-tickets');
  await userEvent.click(details());
  const group = within(screen.getByRole('dialog', { name: 'Details' })).getByRole('region', { name: 'Work group' });
  await userEvent.click(fact(group, 'Worktree')!);
  await userEvent.keyboard('{Escape}');
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  expect(details()).toHaveFocus();
});

test('Shift+Tab stays in Details after a click on one of its facts', async () => {
  await open('work-group-tickets');
  await userEvent.click(details());
  const dialog = screen.getByRole('dialog', { name: 'Details' });
  await userEvent.click(fact(within(dialog).getByRole('region', { name: 'Work group' }), 'Worktree')!);
  expect(dialog).toHaveFocus();
  await userEvent.tab({ shift: true });
  expect(dialog).toContainElement(document.activeElement as HTMLElement);
  await userEvent.keyboard('{Escape}');
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
});

test('the command palette does not open over Details', async () => {
  await open('work-group-tickets');
  await userEvent.click(details());
  await userEvent.keyboard('{Meta>}k{/Meta}');
  expect(screen.getAllByRole('dialog')).toEqual([screen.getByRole('dialog', { name: 'Details' })]);
});

test.each([
  [['Cleanup failed for PV-14.'], 'Details · 1 warning'],
  [['Cleanup failed for PV-14.', 'Stage not updated for PV-15.'], 'Details · 2 warnings'],
])('the Details button counts %j and its dialog lists them first', async (warnings, name) => {
  await open('work-group-tickets', () => ({ warnings }));
  expect(details()).toHaveAccessibleName(name);
  expect(screen.queryByText(warnings[0])).not.toBeInTheDocument();
  await userEvent.click(details());
  const [first] = within(screen.getByRole('dialog', { name: 'Details' })).getAllByRole('region');
  expect(first).toHaveAccessibleName('Warnings');
  expect(
    within(first)
      .getAllByRole('listitem')
      .map((item) => item.textContent),
  ).toEqual(warnings);
});

test('a problem of the whole group stays visible whichever run is open, and a run’s own is not repeated', async () => {
  let asked = '';
  await open('work-group-tickets', (group) => {
    asked = group.attention[0];
    return { attention: [...group.attention, 'The feature branch moved outside Forge.'] };
  });
  const problem = () => screen.getByRole('region', { name: 'Needs attention' });
  expect(
    within(problem())
      .getAllByRole('listitem')
      .map((item) => item.textContent),
  ).toEqual(['The feature branch moved outside Forge.']);
  expect(asked).not.toBe('');
  const runs = within(screen.getByRole('navigation', { name: 'Runs' }));
  await userEvent.click(runs.getByRole('button', { name: /Store map tiles on disk/ }));
  expect(problem()).toBeVisible();
  expect(problem()).not.toHaveTextContent(asked);
});

test('an agent exit Forge cannot confirm asks the operator to keep Forge open', async () => {
  let pending = true;
  const api = await open('work-group-tickets', (group) => ({
    native_cleanup_pending: pending,
    revision: group.revision + (pending ? 0 : 1),
  }));
  expect(screen.getByRole('alert')).toHaveTextContent(
    'Forge cannot confirm that an agent has exited. Keep Forge open.',
  );
  pending = false;
  await api.currentGroups();
  window.dispatchEvent(new Event('focus'));
  await waitFor(() => expect(screen.queryByRole('alert')).not.toBeInTheDocument());
});

test('lost live state says so, blocks actions and offers Try again', async () => {
  let lost = false;
  await open('work-group-tickets', () => {
    if (lost) throw new Error('The runtime did not answer.');
    return {};
  });
  const bar = within(screen.getByRole('navigation', { name: 'Breadcrumb' }));
  expect(bar.queryByRole('button', { name: /Refresh/ })).not.toBeInTheDocument();
  lost = true;
  window.dispatchEvent(new Event('focus'));
  const notice = await screen.findByRole('alert');
  expect(notice).toHaveTextContent('Live state unavailable');
  expect(notice).toHaveTextContent('The runtime did not answer.');
  expect(bar.getByRole('button', { name: 'Stop group' })).toBeDisabled();
  lost = false;
  await userEvent.click(within(notice).getByRole('button', { name: 'Try again' }));
  await waitFor(() => expect(screen.queryByRole('alert')).not.toBeInTheDocument());
  expect(bar.getByRole('button', { name: 'Stop group' })).toBeEnabled();
});
