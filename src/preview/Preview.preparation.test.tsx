import { StrictMode } from 'react';
import { render, screen, fireEvent, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { App } from '../App';
import { DraftGuardProvider } from '../DraftGuard';
import { UncertainOutcome } from '../api';
import { createPreviewScenario } from './scenarios';
import { Preview } from './Preview';
import { previewWorkflow } from './workflowFixture';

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
afterEach(() => {
  expect(invoke).not.toHaveBeenCalled();
  expect(listen).not.toHaveBeenCalled();
});

async function openExecution() {
  await userEvent.click(await screen.findByRole('button', { name: 'Project settings' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Workflow' }));
}
async function settings(scenario = 'work-group-preparation') {
  render(
    <StrictMode>
      <Preview scenario={scenario} />
    </StrictMode>,
  );
  await openExecution();
  await openStep('Implement');
}
/** Selects a spine node so the docked inspector shows its fields. */
async function openStep(name: string) {
  const spine = await screen.findByRole('region', { name: 'Workflow spine' });
  await userEvent.click(
    within(spine).getByRole('button', { name: new RegExp(`^${name}(Implementer|Reviewer|Merger)`) }),
  );
}
function editPrompt(value: string) {
  fireEvent.change(screen.getByLabelText('Instructions'), { target: { value } });
}

test('execution settings support disposable model/reasoning edits, save, discard and reset', async () => {
  await settings();
  const original = (screen.getByLabelText('Instructions') as HTMLTextAreaElement).value;
  editPrompt('Disposable instructions');
  await userEvent.selectOptions(screen.getByLabelText('Agent model selection'), 'preview/small-model');
  await userEvent.selectOptions(screen.getByLabelText('Agent reasoning selection'), 'high');
  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  expect(await screen.findByRole('status')).toHaveTextContent('Future groups');
  editPrompt('Discard me');
  await userEvent.click(screen.getByRole('button', { name: 'Work groups' }));
  await openExecution();
  await openStep('Implement');
  expect(screen.getByLabelText('Instructions')).toHaveValue('Discard me');
  await userEvent.click(screen.getByRole('button', { name: 'Reset preview' }));
  await openExecution();
  await openStep('Implement');
  expect(screen.getByLabelText('Instructions')).toHaveValue(original);
  expect(screen.getByLabelText('Agent model selection')).toHaveValue('');
});

test.each(['work-group-settings-error', 'work-group-settings-conflict'])(
  '%s preserves drafts and permits explicit recovery',
  async (scenario) => {
    await settings(scenario);
    editPrompt('Retained draft');
    await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
    if (scenario.endsWith('conflict')) {
      await userEvent.click(await screen.findByText('Merger — current settings'));
      expect(screen.getByText('Fixture externally revised merger target.')).toBeVisible();
      expect(screen.getByRole('button', { name: 'Save workflow' })).toBeDisabled();
      await userEvent.click(screen.getByRole('button', { name: 'Keep my draft' }));
    } else {
      expect(await screen.findByText('Fixture settings save unavailable.')).toBeVisible();
    }
    expect(screen.getByLabelText('Instructions')).toHaveValue('Retained draft');
    await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
    expect(await screen.findByRole('status')).toHaveTextContent('Future groups');
  },
);

test('conflict review can discard the draft in favor of current fixture settings', async () => {
  await settings('work-group-settings-conflict');
  editPrompt('Discard this draft');
  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Use current settings' }));
  expect(screen.getByLabelText('Instructions')).toHaveValue(previewWorkflow().ticket[0].targets[0].target);
  await openStep('Merger');
  expect(screen.getByLabelText('Instructions')).toHaveValue('Fixture externally revised merger target.');
  expect(screen.getByRole('button', { name: 'Save workflow' })).toBeDisabled();
});

test('Execution saves preparation steps and targets independently for two projects', async () => {
  await settings();
  await userEvent.click(screen.getByRole('button', { name: 'Repository' }));
  fireEvent.change(screen.getByRole('textbox', { name: 'Local Git repository root' }), {
    target: { value: '/preview/first' },
  });
  await userEvent.click(screen.getByRole('button', { name: 'Save repository' }));
  await screen.findByText('/preview/first');
  await userEvent.click(screen.getByRole('button', { name: 'Workflow' }));
  await openStep('Implement');
  const original = (screen.getByRole('textbox', { name: 'Instructions' }) as HTMLTextAreaElement).value;
  await userEvent.click(screen.getByRole('button', { name: 'Add preparation step' }));
  await openStep('Implement');
  editPrompt('Atlas-only instructions');
  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  await screen.findByText(/Execution settings saved/);
  await userEvent.click(screen.getByRole('button', { name: /Preview Beacon \(BC\)/ }));
  await openExecution();
  await userEvent.click(screen.getByRole('button', { name: 'Repository' }));
  expect(screen.getByRole('textbox', { name: 'Local Git repository root' })).toHaveValue('');
  await userEvent.click(screen.getByRole('button', { name: 'Workflow' }));
  await openStep('Implement');
  expect(screen.getByRole('textbox', { name: 'Instructions' })).toHaveValue(original);
  expect(screen.queryByRole('button', { name: /^Step 1/ })).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: /Preview Atlas \(PV\)/ }));
  await openStep('Implement');
  expect(screen.getByRole('textbox', { name: 'Instructions' })).toHaveValue('Atlas-only instructions');
  expect(screen.getByRole('button', { name: /^Step 1/ })).toBeVisible();
  // Two full project round trips; under a parallel full-suite run this exceeds the 15s default.
}, 30_000);

test('browsing from a typed path preserves the draft on cancel or failure and never saves implicitly', async () => {
  const { api, groupsApi } = createPreviewScenario('ticket-list');
  const pick = vi
    .spyOn(api, 'pickProjectRepository')
    .mockResolvedValueOnce(null)
    .mockRejectedValueOnce('Folder chooser unavailable.');
  const save = vi.spyOn(api, 'setProjectRepository');
  render(<App api={api} groupsApi={groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Project settings' }));
  await userEvent.click(screen.getByRole('button', { name: 'Repository' }));
  const input = screen.getByLabelText('Local Git repository root');
  const browse = screen.getByRole('button', { name: 'Browse' });
  fireEvent.change(input, { target: { value: '/typed' } });
  await userEvent.click(browse);
  expect(pick).toHaveBeenCalledWith('/typed');
  expect(input).toHaveValue('/typed');
  await userEvent.click(browse);
  expect(screen.getByRole('alert')).toHaveTextContent('Folder chooser unavailable.');
  expect(input).toBeEnabled();
  expect(input).toHaveValue('/typed');
  await userEvent.click(browse);
  expect(input).toHaveValue('/preview/first');
  expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  expect(save).not.toHaveBeenCalled();
});

test('undoing a repository edit clears its quit guard but cannot rebase a stale edit', async () => {
  const { api, groupsApi, draftTransport } = createPreviewScenario('work-group-preparation');
  const guard = vi.spyOn(draftTransport, 'setDraftState');
  render(
    <DraftGuardProvider transport={draftTransport}>
      <App api={api} groupsApi={groupsApi} />
    </DraftGuardProvider>,
  );
  await userEvent.click(await screen.findByRole('button', { name: 'Project settings' }));
  await userEvent.click(screen.getByRole('button', { name: 'Repository' }));
  const repository = screen.getByLabelText('Local Git repository root');
  await userEvent.type(repository, 'x{Backspace}');
  expect(screen.getByRole('button', { name: 'Save repository' })).toBeDisabled();
  await waitFor(() => expect(guard.mock.calls.at(-1)?.[0].hasDraft).toBe(false));
  await userEvent.type(repository, 'y');
  const projects = await api.listProjects();
  vi.spyOn(api, 'listProjects').mockResolvedValue(projects.map((p) => ({ ...p, revision: 'changed' })));
  fireEvent(document, new Event('visibilitychange'));
  await screen.findByText(/Discard this draft to use the current setting/);
  await userEvent.type(repository, '{Backspace}');
  expect(screen.getByRole('button', { name: 'Discard repository draft' })).toBeVisible();
  expect(guard.mock.calls.at(-1)?.[0].hasDraft).toBe(true);
});

test('Tickets toolbar searches designated roots and cancels without preparing work', async () => {
  render(<Preview scenario="work-group-preparation" />);
  await userEvent.click(await screen.findByRole('button', { name: 'Queue work group' }));
  const search = screen.getByRole('combobox', { name: 'Agent-ready ticket' });
  await userEvent.type(search, 'unknown');
  expect(screen.getByText('No matching tickets.')).toBeVisible();
  await userEvent.clear(search);
  await userEvent.type(search, 'terrain');
  fireEvent.keyDown(search, { key: 'Enter', isComposing: true });
  fireEvent.keyDown(search, { key: 'Escape', keyCode: 229 });
  expect(search).toBeVisible();
  await userEvent.keyboard('{ArrowDown}{Enter}');
  expect(screen.getByRole('dialog')).toHaveTextContent('PV-1');
  await userEvent.keyboard('{Escape}');
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
});

test('toolbar confirms parent and pending children in saved repository after correcting a branch collision', async () => {
  render(<Preview scenario="work-group-preparation" />);
  await userEvent.click(await screen.findByRole('button', { name: 'Queue work group' }));
  await userEvent.click(await screen.findByRole('option', { name: /PV-10/ }));
  const dialog = within(screen.getByRole('dialog'));
  expect(dialog.getByText('Repository: /preview/atlas')).toBeVisible();
  const actions = dialog.getByRole('button', { name: 'Add to queue' }).parentElement!;
  expect(actions).toHaveClass('dialog-actions');
  expect(
    within(actions)
      .getAllByRole('button')
      .map((button) => button.textContent),
  ).toEqual(['Cancel', 'Add to queue']);
  expect(dialog.getByLabelText('Starting ref')).toHaveValue('HEAD');
  const branch = dialog.getByLabelText('New feature branch');
  expect(branch).toHaveValue('pv-10-prepare-the-expedition');
  fireEvent.change(branch, { target: { value: 'main' } });
  await userEvent.click(dialog.getByRole('button', { name: 'Add to queue' }));
  expect(await dialog.findByRole('alert')).toHaveTextContent('already exists');
  expect(branch).toHaveValue('main');
  fireEvent.change(branch, { target: { value: 'new-expedition' } });
  await userEvent.click(dialog.getByRole('button', { name: 'Add to queue' }));
  expect(await screen.findByRole('region', { name: 'Live Workbench' })).toBeVisible();
  // PV-20 is done outside the group, so only the unintegrated ticket holds PV-12 back.
  const runs = within(screen.getByRole('navigation', { name: 'Runs' }));
  expect(runs.getByText('Mark the trail').closest('li')).toHaveTextContent('PV-12 · after PV-11');
});

test('a role on Claude Code saves its own model and effort, and its group starts', async () => {
  render(<Preview scenario="work-group-preparation" />);
  await openExecution();
  await openStep('Merger');
  await userEvent.selectOptions(screen.getByLabelText('Agent runtime'), 'claude_code');
  await userEvent.type(screen.getByLabelText('Agent model selection'), 'sonnet');
  await userEvent.selectOptions(screen.getByLabelText('Agent reasoning selection'), 'max');
  await userEvent.click(screen.getByRole('button', { name: 'Save workflow' }));
  expect(await screen.findByRole('status')).toHaveTextContent('Future groups');
  await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Queue work group' }));
  await userEvent.click(await screen.findByRole('option', { name: /PV-10/ }));
  const dialog = within(screen.getByRole('dialog'));
  await userEvent.click(dialog.getByRole('button', { name: 'Add to queue' }));
  expect(await screen.findByRole('region', { name: 'Live Workbench' })).toBeVisible();
  // The frozen preparation shows what Claude Code agents inherit from the project checkout.
  await userEvent.click(screen.getByRole('button', { name: /^Details/ }));
  const inherited = within(screen.getByRole('group', { name: 'Claude Code inheritance' }));
  expect(inherited.getByText('PreToolUse (Bash): ./scripts/guard.sh')).toBeVisible();
  expect(inherited.getByText('docs · connected · project')).toBeVisible();
  expect(inherited.getByText('Authentication: Claude subscription')).toBeVisible();
  expect(inherited.getByText('tdd, code-review, ponytail-review')).toBeVisible();
});

test('a refused preparation shows what Claude Code agents would inherit beside its problems', async () => {
  const { api, groupsApi } = createPreviewScenario('work-group-preparation');
  const prepare = groupsApi.prepareLaunch;
  groupsApi.prepareLaunch = vi.fn(async (...args: Parameters<typeof prepare>) => {
    const prepared = await prepare(...args);
    return {
      ...prepared,
      problems: ['Claude Code MCP server tracker failed to start. Fix or disable it in Claude Code, then retry.'],
      native: {
        ...prepared.native,
        claude_code: {
          repository: '/preview/repo',
          installation: { executable: '/opt/claude', version: '2.1.336' },
          authentication: { kind: 'api_key' as const, source: 'ANTHROPIC_API_KEY' },
          hooks: ['Stop: ./notify.sh'],
          mcp_servers: [{ name: 'tracker', status: 'failed', source: 'user' }],
          skills: ['tdd'],
          steps: [],
          problems: [],
        },
      },
    };
  });
  render(<App api={api} groupsApi={groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Queue work group' }));
  await userEvent.click(await screen.findByRole('option', { name: /PV-1 ·/ }));
  await userEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  expect(await screen.findByRole('alert')).toHaveTextContent('MCP server tracker failed');
  const inherited = within(screen.getByRole('group', { name: 'Claude Code inheritance' }));
  expect(inherited.getByText(/^Authentication:/)).toHaveTextContent('API key (ANTHROPIC_API_KEY)');
  expect(inherited.getByText('Stop: ./notify.sh')).toBeVisible();
  expect(inherited.getByText('tracker · failed · user')).toBeVisible();
  expect(inherited.getByText('tdd')).toBeVisible();
});

test('lost Start response observes the original reservation without replaying dispatch', async () => {
  const { api, groupsApi } = createPreviewScenario('work-group-preparation');
  const queue = groupsApi.queue;
  groupsApi.queue = vi.fn(async (request) => {
    await queue(request);
    throw new Error('Response lost');
  });
  render(<App api={api} groupsApi={groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Queue work group' }));
  await userEvent.click(await screen.findByRole('option', { name: /PV-1 ·/ }));
  await userEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  expect(await screen.findByRole('alert')).toHaveTextContent('Response lost');
  expect(screen.getByRole('button', { name: 'Add to queue' })).toBeDisabled();
  await userEvent.click(screen.getByRole('button', { name: 'Observe outcome' }));
  expect(await screen.findByRole('region', { name: 'Live Workbench' })).toBeVisible();
  expect(groupsApi.queue).toHaveBeenCalledTimes(1);
});

test('missing saved repository links straight to Project settings without native preparation', async () => {
  render(<Preview scenario="work-group-blocked" />);
  await userEvent.click(await screen.findByRole('button', { name: 'Queue work group' }));
  await userEvent.click(await screen.findByRole('option', { name: /PV-1 ·/ }));
  await userEvent.click(screen.getByRole('button', { name: 'Open repository settings' }));
  expect(screen.getByRole('region', { name: 'Repository' })).toBeVisible();
});

test('rechecking corrected scope preserves entries and waits for explicit Start', async () => {
  const { api, groupsApi } = createPreviewScenario('work-group-preparation');
  const open = groupsApi.prepareScope;
  vi.spyOn(groupsApi, 'prepareScope').mockImplementationOnce(async (...args) => {
    const [scope, id] = await open(...args);
    return [{ ...scope, problems: ['Ticket no longer agent-ready.'] }, id];
  });
  const start = vi.spyOn(groupsApi, 'queue');
  render(<App api={api} groupsApi={groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Queue work group' }));
  await userEvent.click(await screen.findByRole('option', { name: /PV-10/ }));
  expect(await screen.findByRole('alert')).toHaveTextContent('no longer agent-ready');
  expect(screen.getByRole('button', { name: 'Add to queue' })).toBeDisabled();
  fireEvent.change(screen.getByLabelText('Starting ref'), { target: { value: 'main' } });
  fireEvent.change(screen.getByLabelText('New feature branch'), { target: { value: 'my-branch' } });
  await userEvent.click(screen.getByRole('button', { name: 'Recheck scope' }));
  await waitFor(() => expect(screen.getByRole('button', { name: 'Add to queue' })).toBeEnabled());
  expect(screen.getByLabelText('Starting ref')).toHaveValue('main');
  expect(screen.getByLabelText('New feature branch')).toHaveValue('my-branch');
  expect(start).not.toHaveBeenCalled();
  await userEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  expect(await screen.findByRole('region', { name: 'Live Workbench' })).toBeVisible();
  expect(start).toHaveBeenCalledTimes(1);
});

test('a changed child scope requires a fresh confirmation without dispatch', async () => {
  const { api, groupsApi } = createPreviewScenario('work-group-preparation');
  const open = groupsApi.prepareScope;
  groupsApi.prepareScope = async (...args) => {
    const opened = await open(...args);
    opened[0].parent.title = 'Renamed before confirmation';
    return opened;
  };
  const prepare = groupsApi.prepareLaunch;
  groupsApi.prepareLaunch = async (...args) => {
    const result = await prepare(...args);
    result.scope.included.pop();
    result.scope.parent.title = 'Renamed again before Start';
    return result;
  };
  groupsApi.queue = vi.fn(groupsApi.queue);
  render(<App api={api} groupsApi={groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Queue work group' }));
  await userEvent.click(await screen.findByRole('option', { name: /PV-10/ }));
  expect(await screen.findByText('Included: PV-11, PV-12')).toBeVisible();
  expect(screen.getByText('PV-10 · Renamed before confirmation')).toBeVisible();
  fireEvent.change(screen.getByLabelText('Starting ref'), { target: { value: 'main' } });
  fireEvent.change(screen.getByLabelText('New feature branch'), { target: { value: 'keep-my-branch' } });
  await userEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  expect(await screen.findByRole('alert')).toHaveTextContent('scope changed');
  expect(screen.getByText('PV-10 · Renamed again before Start')).toBeVisible();
  expect(screen.getByLabelText('Starting ref')).toHaveValue('main');
  expect(screen.getByLabelText('New feature branch')).toHaveValue('keep-my-branch');
  expect(groupsApi.queue).not.toHaveBeenCalled();
});

test('a known pre-admission rejection permits cancellation without observing an absent group', async () => {
  const { api, groupsApi } = createPreviewScenario('work-group-preparation');
  groupsApi.queue = vi.fn().mockRejectedValue({ code: 'ticket_trashed', message: 'Ticket is in Trash.' });
  render(<App api={api} groupsApi={groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Queue work group' }));
  await userEvent.click(await screen.findByRole('option', { name: /PV-1 ·/ }));
  await userEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  expect(await screen.findByRole('alert')).toHaveTextContent('Ticket is in Trash');
  expect(screen.getByRole('button', { name: 'Cancel' })).toBeEnabled();
  expect(screen.queryByRole('button', { name: 'Observe outcome' })).not.toBeInTheDocument();
});

test('project Work groups retries initial notification registration without a known group', async () => {
  const { api, groupsApi } = createPreviewScenario('work-group-active');
  groupsApi.onInvalidated = vi
    .fn()
    .mockRejectedValueOnce(new Error('Disconnected'))
    .mockResolvedValue(() => {});
  render(<App api={api} groupsApi={groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Work groups' }));
  expect(screen.getByRole('status', { name: '' })).toHaveTextContent('Disconnected');
  await userEvent.click(screen.getByRole('button', { name: 'Refresh Workbench' }));
  await waitFor(() => expect(groupsApi.onInvalidated).toHaveBeenCalledTimes(2));
  const card = await screen.findByRole('article', { name: 'PV-1 work group' });
  await userEvent.click(within(card).getByRole('button', { name: 'Map the terrain' }));
  expect(await screen.findByRole('button', { name: 'Stop group' })).toBeEnabled();
});

test('unreachable repository save replay retains the original request and protects discard', async () => {
  const { api, groupsApi } = createPreviewScenario('ticket-list');
  const save = vi
    .spyOn(api, 'setProjectRepository')
    .mockRejectedValueOnce(new UncertainOutcome())
    .mockRejectedValueOnce({ code: 'storage_open' });
  render(<App api={api} groupsApi={groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Project settings' }));
  await userEvent.click(screen.getByRole('button', { name: 'Repository' }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Local Git repository root' }), '/repo');
  await userEvent.click(screen.getByRole('button', { name: 'Save repository' }));
  expect(await screen.findByRole('button', { name: 'Browse' })).toBeDisabled();
  await userEvent.click(await screen.findByRole('button', { name: 'Retry repository save' }));
  expect(screen.queryByRole('button', { name: 'Discard repository draft' })).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Retry repository save' }));
  expect(save.mock.calls[2]).toEqual(save.mock.calls[0]);
});

test('a lost blocking-worker result observes Start rather than treating it as a store rejection', async () => {
  const { api, groupsApi } = createPreviewScenario('work-group-preparation');
  groupsApi.queue = vi.fn().mockRejectedValue({ code: 'storage', details: { background_task_join: true } });
  render(<App api={api} groupsApi={groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Queue work group' }));
  await userEvent.click(await screen.findByRole('option', { name: /PV-1 ·/ }));
  await userEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Observe outcome' }));
  expect(await screen.findByRole('button', { name: 'Cancel' })).toBeEnabled();
  expect(groupsApi.queue).toHaveBeenCalledTimes(1);
});

test.each(['toolbar', 'palette'])(
  '%s fixes missing repository with focus and starts from the saved root',
  async (entry) => {
    const { api, groupsApi } = createPreviewScenario('work-group-blocked');
    render(<App api={api} groupsApi={groupsApi} />);
    async function open() {
      await screen.findByRole('button', { name: 'Queue work group' });
      if (entry === 'palette') {
        await userEvent.keyboard('{Meta>}k{/Meta}Queue work group PV-10{Enter}');
      } else {
        await userEvent.click(screen.getByRole('button', { name: 'Queue work group' }));
        await userEvent.click(await screen.findByRole('option', { name: /PV-10 ·/ }));
      }
    }
    await open();
    await userEvent.click(await screen.findByRole('button', { name: 'Open repository settings' }));
    const input = screen.getByLabelText('Local Git repository root');
    expect(input).toHaveFocus();
    await userEvent.click(screen.getByRole('button', { name: 'Browse' }));
    expect(input).toHaveValue('/preview/first');
    await userEvent.click(screen.getByRole('button', { name: 'Save repository' }));
    await screen.findByText('/preview/first');
    await userEvent.click(screen.getByRole('button', { name: 'Tickets' }));
    await open();
    expect(await screen.findByText('Repository: /preview/first')).toBeVisible();
    await userEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
    expect(await screen.findByRole('region', { name: 'Live Workbench' })).toBeVisible();
    expect((await groupsApi.currentGroups())[0]?.scope.starting_point?.repository).toBe('/preview/first');
  },
);

test('external archive preserves a lost toolbar attempt until it is observed', async () => {
  const { api, groupsApi, draftTransport } = createPreviewScenario('work-group-preparation');
  const queue = groupsApi.queue;
  groupsApi.queue = vi.fn(async (request) => {
    await queue(request);
    throw new Error('Lost reply');
  });
  const guard = vi.spyOn(draftTransport, 'setDraftState');
  render(
    <DraftGuardProvider transport={draftTransport}>
      <App api={api} groupsApi={groupsApi} />
    </DraftGuardProvider>,
  );
  await userEvent.click(await screen.findByRole('button', { name: 'Queue work group' }));
  await userEvent.click(await screen.findByRole('option', { name: /PV-1 ·/ }));
  await userEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
  await screen.findByRole('button', { name: 'Observe outcome' });
  const projects = await api.listProjects();
  vi.spyOn(api, 'listProjects').mockResolvedValue(projects.map((p) => ({ ...p, archived: true })));
  fireEvent(document, new Event('visibilitychange'));
  await screen.findByText('Read-only archived project');
  expect(guard.mock.calls.at(-1)?.[0].uncertain).toBe(true);
  await userEvent.click(screen.getByRole('button', { name: 'Observe outcome' }));
  expect(await screen.findByRole('region', { name: 'Live Workbench' })).toBeVisible();
  expect(groupsApi.queue).toHaveBeenCalledTimes(1);
  await waitFor(() => expect(guard.mock.calls.at(-1)?.[0].uncertain).toBe(false));
});

test.each(['repository', 'execution'])(
  'archived project can resolve an uncertain %s save without permitting another write',
  async (kind) => {
    const { api, groupsApi, draftTransport } = createPreviewScenario('work-group-preparation');
    const guard = vi.spyOn(draftTransport, 'setDraftState');
    const send = vi
      .spyOn(api, kind === 'repository' ? 'setProjectRepository' : 'updateProjectExecutionSettings')
      .mockRejectedValueOnce(new UncertainOutcome())
      .mockRejectedValueOnce({ code: 'storage_open' })
      .mockRejectedValueOnce({ code: 'domain_restriction', details: { archived: true, project_prefix: 'PV' } });
    render(
      <DraftGuardProvider transport={draftTransport}>
        <App api={api} groupsApi={groupsApi} />
      </DraftGuardProvider>,
    );
    const retry = kind === 'repository' ? 'Retry repository save' : 'Retry same request';
    const save = kind === 'repository' ? 'Save repository' : 'Save workflow';
    if (kind === 'repository') {
      await userEvent.click(await screen.findByRole('button', { name: 'Project settings' }));
      await userEvent.click(screen.getByRole('button', { name: 'Repository' }));
      fireEvent.change(screen.getByLabelText('Local Git repository root'), { target: { value: '/preview/first' } });
    } else {
      await openExecution();
      await openStep('Implement');
      editPrompt('New instructions');
    }
    await userEvent.click(screen.getByRole('button', { name: save }));
    await screen.findByRole('button', { name: retry });
    const projects = await api.listProjects();
    vi.spyOn(api, 'listProjects').mockResolvedValue(projects.map((p) => ({ ...p, archived: true })));
    fireEvent(document, new Event('visibilitychange'));
    await screen.findByText('Read-only archived project');
    await userEvent.click(screen.getByRole('button', { name: retry }));
    expect(guard.mock.calls.at(-1)?.[0].uncertain).toBe(true);
    await userEvent.click(screen.getByRole('button', { name: retry }));
    expect(send.mock.calls[1]).toEqual(send.mock.calls[0]);
    expect(send.mock.calls[2]).toEqual(send.mock.calls[0]);
    expect(screen.getByRole('button', { name: save })).toBeDisabled();
    await waitFor(() => expect(guard.mock.calls.at(-1)?.[0].uncertain).toBe(false));
  },
);

test('canceling a pending preflight restores navigation and ignores a late successful reply', async () => {
  const { api, groupsApi } = createPreviewScenario('work-group-preparation');
  let resume!: () => void;
  const held = new Promise<void>((resolve) => {
    resume = resolve;
  });
  const prepare = groupsApi.prepareLaunch;
  groupsApi.prepareLaunch = async (...args) => {
    const prepared = await prepare(...args);
    await held;
    return prepared;
  };
  const start = vi.spyOn(groupsApi, 'queue');
  const release = vi.spyOn(groupsApi, 'releaseConfirmation');
  render(<App api={api} groupsApi={groupsApi} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Queue work group' }));
  await userEvent.click(await screen.findByRole('option', { name: /PV-1 ·/ }));
  const dialog = screen.getByRole('dialog', { name: 'Queue work group' });
  await userEvent.click(within(dialog).getByRole('button', { name: 'Add to queue' }));
  expect(dialog.closest('[inert]')).toBeNull();
  expect(document.querySelector('.workspace')).toHaveAttribute('inert');
  expect(dialog).toHaveFocus();
  await userEvent.keyboard('{Meta>}k{/Meta}');
  expect(screen.getAllByRole('dialog')).toEqual([dialog]);
  await userEvent.keyboard('{Escape}');
  expect(screen.queryByRole('dialog')).toBeNull();
  await userEvent.click(screen.getByRole('button', { name: 'Project settings' }));
  expect(release).toHaveBeenCalledWith('preview-confirmation');
  resume();
  await screen.findByRole('button', { name: 'Workflow' });
  expect(start).not.toHaveBeenCalled();
});

test.each(['picker', 'palette'])(
  'refresh updates an open %s without losing its search or active option',
  async (entry) => {
    const { api, groupsApi } = createPreviewScenario('work-group-preparation');
    const [candidate] = await groupsApi.discoverParents('PV');
    const candidates = ['PV-10', 'PV-11', 'PV-12'].map((ref) => ({ ...candidate, ref }));
    const discover = vi.spyOn(groupsApi, 'discoverParents').mockResolvedValue(candidates);
    render(<App api={api} groupsApi={groupsApi} />);
    const trigger = await screen.findByRole('button', { name: 'Queue work group' });
    if (entry === 'picker') await userEvent.click(trigger);
    else await userEvent.keyboard('{Meta>}k{/Meta}');
    const field = screen.getByRole(entry === 'picker' ? 'combobox' : 'textbox', {
      name: entry === 'picker' ? 'Agent-ready ticket' : 'Search tickets, projects, work groups, modules and actions',
    });
    const query = entry === 'picker' ? 'PV-' : 'Queue work group PV-';
    // The palette follows the ticket list, which lists stage by stage, so PV-11 leads there.
    await userEvent.type(field, query + (entry === 'picker' ? '{ArrowDown}' : ''));
    await screen.findByRole('option', { name: /PV-10/ });
    expect(screen.getByRole('option', { name: /PV-11/, selected: true })).toBeVisible();
    discover.mockResolvedValue(candidates.slice(1));
    fireEvent(document, new Event('visibilitychange'));
    await waitFor(() => expect(screen.queryByRole('option', { name: /PV-10/ })).not.toBeInTheDocument());
    expect(screen.getByRole('option', { name: /PV-11/, selected: true })).toBeVisible();
    discover.mockResolvedValue([{ ...candidates[0], ref: 'PV-20', title: 'Newly eligible' }]);
    fireEvent(document, new Event('visibilitychange'));
    expect(
      await screen.findByRole('option', {
        name: entry === 'picker' ? /PV-20.*Newly eligible/ : /Newly eligible.*PV-20/,
        selected: true,
      }),
    ).toBeVisible();
    expect(screen.queryByRole('option', { name: /PV-10/ })).not.toBeInTheDocument();
    expect(field).toHaveValue(query);
  },
);
