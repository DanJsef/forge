import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, test, vi } from 'vitest';
import { App } from '../App';
import { openWorkGroup } from '../test/openWorkGroup';
import { unsharedControls } from '../test/sharedControls';
import { createPreviewScenario } from './scenarios';

beforeEach(() => localStorage.clear());

const bar = () => within(screen.getByRole('navigation', { name: 'Breadcrumb' }));
const button = (name: string) => bar().getByRole('button', { name });
const resumeToReply = 'The group is paused. Resume it to reply.';

async function open(scenario: string) {
  const { api, groupsApi } = createPreviewScenario(scenario);
  render(<App api={api} groupsApi={groupsApi} />);
  await openWorkGroup();
  await screen.findByRole('navigation', { name: 'Runs' });
  return groupsApi;
}

test('Pause group stands beside Stop group, and a paused group offers only Resume group and Stop group', async () => {
  await open('work-group-active');
  await userEvent.type(await screen.findByRole('textbox', { name: 'Message' }), 'Keep the ridge');
  expect(button('Pause group').nextElementSibling).toBe(button('Stop group'));
  await userEvent.click(button('Pause group'));

  expect(await bar().findByText('Paused')).toHaveClass('chip', { exact: true });
  expect(button('Resume group')).toHaveClass('primary-button');
  expect(button('Stop group')).toBeEnabled();
  expect(bar().queryByRole('button', { name: 'Pause group' })).not.toBeInTheDocument();
  expect(await screen.findByText(resumeToReply)).toBeVisible();
  expect(screen.queryByRole('form', { name: 'Answer box' })).not.toBeInTheDocument();
  expect(screen.getByRole('region', { name: 'Conversation' })).toHaveTextContent('the ridge route is mapped');
  expect(within(screen.getByRole('navigation', { name: 'Runs' })).getAllByLabelText('Paused')).not.toHaveLength(0);
  expect(unsharedControls(screen.getByRole('navigation', { name: 'Breadcrumb' }))).toEqual([]);

  await userEvent.click(button('Resume group'));
  expect(await bar().findByText('Running')).toBeVisible();
  expect(await screen.findByRole('textbox', { name: 'Message' })).toHaveValue('Keep the ridge');
  expect(screen.queryByText(resumeToReply)).not.toBeInTheDocument();
});

test('a paused group still shows what its agent asked, and asks it again once resumed', async () => {
  await open('work-group-attention');
  const question = /ended without a valid forge_report_result/;
  await screen.findByRole('form', { name: 'Answer box' });
  await userEvent.click(button('Pause group'));
  expect(await screen.findByText(resumeToReply)).toBeVisible();
  expect(screen.getByText(question)).toBeVisible();
  await userEvent.click(button('Resume group'));
  expect(await bar().findByText('Needs attention')).toBeVisible();
  expect(within(await screen.findByRole('form', { name: 'Answer box' })).getByText(question)).toBeVisible();
});

test('a pausing group says so and can only be stopped', async () => {
  await open('work-group-pausing');
  expect(bar().getByText('Pausing')).toBeVisible();
  expect(button('Pause group')).toBeDisabled();
  expect(button('Stop group')).toBeEnabled();
  expect(await screen.findByText('The group is pausing. Resume it to reply.')).toBeVisible();
});

test('a paused group can be stopped', async () => {
  await open('work-group-paused');
  await userEvent.click(button('Stop group'));
  expect(await bar().findByText('Stopped')).toBeVisible();
});

test('a refused pause says why', async () => {
  const groupsApi = await open('work-group-active');
  vi.spyOn(groupsApi, 'pauseGroup').mockRejectedValue({
    code: 'invalid_input',
    message: 'Only a running work group can be paused.',
  });
  await userEvent.click(button('Pause group'));
  expect(await screen.findByRole('alert')).toHaveTextContent(
    'Could not pause the groupOnly a running work group can be paused.',
  );
});

test('the overview shows a paused group as Paused and not as needing attention', async () => {
  const { api, groupsApi } = createPreviewScenario('work-group-attention');
  const [group] = await groupsApi.currentGroups();
  await groupsApi.pauseGroup({ group_id: group.id });
  render(<App api={api} groupsApi={groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Work groups' }));
  const card = await screen.findByRole('article', { name: 'PV-1 work group' });
  expect(within(card).getByText('Paused')).toBeVisible();
  expect(card).not.toHaveAttribute('data-attention');
  expect(within(card).queryByText(/forge_report_result/)).not.toBeInTheDocument();
});

test('a group whose Resume was refused lists the reasons, stays paused and can be resumed again', async () => {
  await open('work-group-resume-refused');
  const notice = screen.getByRole('region', { name: 'Could not resume' });
  expect(within(notice).getAllByRole('listitem')).toHaveLength(2);
  expect(notice).toHaveTextContent('is no longer on branch');
  expect(notice).toHaveTextContent('Ticket · Implement: Claude Code is signed out.');
  expect(bar().getByText('Paused')).toBeVisible();
  await userEvent.click(button('Resume group'));
  expect(await bar().findByText('Running')).toBeVisible();
  expect(screen.queryByRole('region', { name: 'Could not resume' })).not.toBeInTheDocument();
});

test('the overview counts a refused Resume as needing attention and shows why on the card', async () => {
  const { api, groupsApi } = createPreviewScenario('work-group-resume-refused');
  render(<App api={api} groupsApi={groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: /^Work groups/ }));
  const card = await screen.findByRole('article', { name: 'PV-1 work group' });
  expect(card).toHaveAttribute('data-attention');
  expect(within(card).getByText('Paused')).toBeVisible();
  expect(within(card).getByText('Could not resume')).toBeVisible();
  expect(within(card).getByText(/is no longer on branch/)).toBeVisible();
  expect(within(card).getByText(/Claude Code is signed out/)).toBeVisible();
  expect(bar().getByRole('status')).toHaveTextContent('1 needs attention');
});
