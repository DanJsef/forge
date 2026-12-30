import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Preview } from './Preview';
import { openLabels } from '../test/appFixtures';
import { unsharedControls } from '../test/sharedControls';

test('the label-settings preview requires, creates, renames and deletes labels on its fixtures', async () => {
  render(<Preview scenario="label-settings" />);
  await openLabels();
  const list = within(screen.getByRole('region', { name: 'Project labels' }));
  expect(await list.findByRole('button', { name: 'desktop Required', current: true })).toBeVisible();
  await userEvent.click(list.getByRole('button', { name: 'cli' }));
  await userEvent.click(screen.getByRole('checkbox', { name: 'Queue work groups' }));
  expect(await list.findByRole('button', { name: 'cli Required', current: true })).toBeVisible();
  expect(await screen.findByText('Used by 1 ticket, including tickets in Trash.')).toBeVisible();
  await userEvent.click(screen.getByRole('button', { name: 'Delete label' }));
  expect(await screen.findByText('cli cannot be deleted yet')).toBeVisible();
  expect(unsharedControls(screen.getByRole('region', { name: 'Labels' }))).toEqual([]);

  await userEvent.click(screen.getByRole('button', { name: 'New label' }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Name' }), 'needs review{Enter}');
  expect(await list.findByRole('button', { name: 'needs review', current: true })).toBeVisible();

  await userEvent.clear(screen.getByRole('textbox', { name: 'Name' }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Name' }), 'reviewed{Enter}');
  expect(await list.findByRole('button', { name: 'reviewed', current: true })).toBeVisible();

  await userEvent.click(await screen.findByRole('button', { name: 'Delete label' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Confirm label deletion' }));
  await waitFor(() => expect(list.queryByRole('button', { name: 'reviewed' })).not.toBeInTheDocument());
  expect(list.getByRole('button', { name: 'cli Required', current: true })).toBeVisible();
});
