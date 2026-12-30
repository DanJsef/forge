import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';

/** Work groups opens on the overview; a group view opens from its card. */
export async function openWorkGroup(navigation?: HTMLElement) {
  // The rail's Work groups button, not the Breadcrumb bar's crumb of an open group.
  navigation ??= await screen.findByRole('complementary', { name: 'Projects' });
  await userEvent.click(await within(navigation).findByRole('button', { name: /^Work groups/ }));
  const [card] = await screen.findAllByRole('article', { name: / work group$/ });
  await userEvent.click(within(card).getAllByRole('button')[0]);
}
