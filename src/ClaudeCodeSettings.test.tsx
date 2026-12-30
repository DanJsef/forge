import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { ClaudeCodeSettings } from './ClaudeCodeSettings';
import type { ClaudeCodePreflight, ClaudeCodeSettings as Settings } from './generated/orchestration';

const local = { executable: '/home/owner/.local/bin/claude', version: '2.1.335' };
const nvm = { executable: '/home/owner/.nvm/versions/node/v24/bin/claude', version: '2.1.340' };

function fakeApi() {
  let selected: string | null = null;
  return {
    claudeCodeSettings: vi.fn(async (): Promise<Settings> => ({
      selected,
      selection_error: null,
      detected: [local, nvm],
      problems: ['/old/claude: Claude Code 2.0.1 is older than the minimum 2.1.335.'],
    })),
    selectClaudeCode: vi.fn(async (value: string | null) => {
      selected = value;
    }),
    claudeCodePreflight: vi.fn(async (): Promise<ClaudeCodePreflight> => ({
      repository: '/tmp/scratch',
      installation: local,
      authentication: null,
      hooks: ['PreToolUse (Bash): ./guard.sh'],
      mcp_servers: [{ name: 'docs', status: 'connected', source: 'project' }],
      skills: ['tdd', 'grilling'],
      steps: [{ label: 'Combined · Ponytail', problems: ['Required Claude Code skill /ponytail-review is missing.'] }],
      problems: ['Claude Code is not signed in.'],
    })),
  };
}

test('an installation among several is chosen, saved and remembered', async () => {
  const api = fakeApi();
  const onSaved = vi.fn();
  render(<ClaudeCodeSettings api={api} onSaved={onSaved} />);
  await screen.findByRole('option', { name: `${nvm.executable} · 2.1.340` });
  expect(screen.getByText(/older than the minimum/)).toBeInTheDocument();
  fireEvent.change(screen.getByLabelText('Claude Code installation'), { target: { value: nvm.executable } });
  fireEvent.click(screen.getByRole('button', { name: 'Save Claude Code' }));
  await waitFor(() => expect(api.selectClaudeCode).toHaveBeenCalledWith(nvm.executable));
  expect(onSaved).toHaveBeenCalled();

  fireEvent.change(screen.getByLabelText('Claude Code installation'), { target: { value: 'custom' } });
  fireEvent.change(screen.getByLabelText('Claude Code executable'), { target: { value: '/opt/tools/claude' } });
  fireEvent.click(screen.getByRole('button', { name: 'Save Claude Code' }));
  await waitFor(() => expect(api.selectClaudeCode).toHaveBeenLastCalledWith('/opt/tools/claude'));
});

test('a failed save keeps the draft until the operator reloads', async () => {
  const api = fakeApi();
  api.selectClaudeCode.mockRejectedValueOnce(new Error('Stop active work first.'));
  render(<ClaudeCodeSettings api={api} onSaved={vi.fn()} />);
  await screen.findByRole('option', { name: `${local.executable} · 2.1.335` });
  fireEvent.change(screen.getByLabelText('Claude Code installation'), { target: { value: local.executable } });
  fireEvent.click(screen.getByRole('button', { name: 'Save Claude Code' }));
  await screen.findByText('Stop active work first.');
  expect(screen.getByLabelText('Claude Code installation')).toHaveValue(local.executable);
});

test('the check reports problems and what agents inherit', async () => {
  const api = fakeApi();
  render(<ClaudeCodeSettings api={api} onSaved={vi.fn()} />);
  await screen.findByRole('option', { name: `${local.executable} · 2.1.335` });
  fireEvent.click(screen.getByRole('button', { name: 'Check Claude Code' }));
  expect(await screen.findByText('Claude Code is not signed in.')).toBeInTheDocument();
  expect(screen.getByText(/Combined · Ponytail: Required Claude Code skill \/ponytail-review/)).toBeInTheDocument();
  expect(screen.getByText('PreToolUse (Bash): ./guard.sh')).toBeInTheDocument();
  expect(screen.getByText('docs · connected · project')).toBeInTheDocument();
  expect(screen.getByText('tdd, grilling')).toBeInTheDocument();
});

test('an unconfirmed save keeps the draft, blocks a re-save and clears after reload', async () => {
  const api = fakeApi();
  api.selectClaudeCode.mockRejectedValueOnce(new Error('Save not confirmed.'));
  render(<ClaudeCodeSettings api={api} onSaved={vi.fn()} />);
  await screen.findByRole('option', { name: `${local.executable} · 2.1.335` });
  fireEvent.change(screen.getByLabelText('Claude Code installation'), { target: { value: local.executable } });
  fireEvent.click(screen.getByRole('button', { name: 'Save Claude Code' }));
  expect(await screen.findByText(/Reload Claude Code before retrying/)).toBeInTheDocument();
  expect(screen.getByLabelText('Claude Code installation')).toHaveValue(local.executable);
  expect(screen.getByRole('button', { name: 'Save Claude Code' })).toBeDisabled();
  fireEvent.click(screen.getByRole('button', { name: 'Reload Claude Code' }));
  await waitFor(() => expect(screen.queryByText(/Reload Claude Code before retrying/)).not.toBeInTheDocument());
  expect(screen.getByLabelText('Claude Code installation')).toHaveValue(local.executable);
  expect(api.selectClaudeCode).toHaveBeenCalledTimes(1);
});

test('reloading keeps an unsaved draft', async () => {
  const api = fakeApi();
  render(<ClaudeCodeSettings api={api} onSaved={vi.fn()} />);
  await screen.findByRole('option', { name: `${nvm.executable} · 2.1.340` });
  fireEvent.change(screen.getByLabelText('Claude Code installation'), { target: { value: nvm.executable } });
  fireEvent.click(screen.getByRole('button', { name: 'Reload Claude Code' }));
  await waitFor(() => expect(api.claudeCodeSettings).toHaveBeenCalledTimes(2));
  await waitFor(() => expect(screen.getByRole('button', { name: 'Reload Claude Code' })).toBeEnabled());
  expect(screen.getByLabelText('Claude Code installation')).toHaveValue(nvm.executable);
});
