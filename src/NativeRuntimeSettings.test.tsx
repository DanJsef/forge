import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
import { invoke } from '@tauri-apps/api/core';
import { forgeApi } from './api';
import { NativeRuntimeSettings } from './NativeRuntimeSettings';
import type { NativeInstallation, NativeRuntimeSettings as RuntimeSettings } from './generated/orchestration';

const first: NativeInstallation = {
  executable: '/home/owner/.nvm/versions/node/v22/bin/pi',
  runtime: '/home/owner/.nvm/versions/node/v22/bin/node',
};
const second: NativeInstallation = {
  executable: '/home/owner/.nvm/versions/node/v24/bin/pi',
  runtime: '/home/owner/.nvm/versions/node/v24/bin/node',
};

function backend() {
  let selected: NativeInstallation | null = null;
  return {
    nativeRuntimeSettings: vi.fn(async (): Promise<RuntimeSettings> => ({
      selected,
      selection_error: null,
      detected: [first, second],
      problems: [],
    })),
    selectNativeRuntime: vi.fn(async (value: NativeInstallation | null) => {
      selected = value;
    }),
  };
}

test('custom paths retain their draft after failure and can return to automatic detection', async () => {
  const api = backend();
  api.selectNativeRuntime.mockRejectedValueOnce(new Error('Node is not executable'));
  render(<NativeRuntimeSettings api={api} onSaved={vi.fn()} />);
  await screen.findByRole('option', { name: new RegExp('v22/bin/pi') });
  fireEvent.change(screen.getByLabelText('Pi installation'), { target: { value: 'custom' } });
  fireEvent.change(screen.getByLabelText('Pi executable'), { target: { value: '/custom path/pi' } });
  fireEvent.change(screen.getByLabelText('Node executable'), { target: { value: '/custom path/node' } });
  fireEvent.click(screen.getByRole('button', { name: 'Save runtime' }));
  await screen.findByText('Node is not executable');
  expect(screen.getByLabelText('Pi executable')).toHaveValue('/custom path/pi');
  fireEvent.click(screen.getByRole('button', { name: 'Reload saved runtime' }));
  await waitFor(() => expect(screen.getByRole('button', { name: 'Save runtime' })).toBeEnabled());
  expect(screen.getByLabelText('Node executable')).toHaveValue('/custom path/node');
  fireEvent.click(screen.getByRole('button', { name: 'Save runtime' }));
  await screen.findByText('Native runtime saved. Use Queue work group from Tickets.');
  expect(api.selectNativeRuntime).toHaveBeenLastCalledWith({
    executable: '/custom path/pi',
    runtime: '/custom path/node',
  });
  fireEvent.change(screen.getByLabelText('Pi installation'), { target: { value: '' } });
  fireEvent.click(screen.getByRole('button', { name: 'Save runtime' }));
  await waitFor(() => expect(api.selectNativeRuntime).toHaveBeenLastCalledWith(null));
});

test('a lost save response can be reconciled by reading the saved selection', async () => {
  const api = backend();
  const save = api.selectNativeRuntime.getMockImplementation()!;
  api.selectNativeRuntime.mockImplementationOnce(async (selected) => {
    await save(selected);
    throw new Error('Response lost');
  });
  const onSaved = vi.fn();
  render(<NativeRuntimeSettings api={api} onSaved={onSaved} />);
  await screen.findByRole('option', { name: new RegExp('v22/bin/pi') });
  fireEvent.change(screen.getByLabelText('Pi installation'), { target: { value: JSON.stringify(first) } });
  fireEvent.click(screen.getByRole('button', { name: 'Save runtime' }));
  await screen.findByText('Response lost');
  fireEvent.click(screen.getByRole('button', { name: 'Reload saved runtime' }));
  await waitFor(() => expect(screen.getByLabelText('Pi executable')).toBeEnabled());
  expect(screen.getByLabelText('Pi executable')).toHaveValue(first.executable);
  expect(screen.getByRole('button', { name: 'Save runtime' })).toBeDisabled();
  expect(api.selectNativeRuntime).toHaveBeenCalledOnce();
  expect(onSaved).toHaveBeenCalledOnce();
});

test('an unreadable saved selection cannot clear uncertainty or discard an automatic-detection draft', async () => {
  const api = backend();
  await api.selectNativeRuntime(first);
  api.selectNativeRuntime.mockRejectedValueOnce(new Error('Response lost'));
  render(<NativeRuntimeSettings api={api} onSaved={vi.fn()} />);
  await screen.findByLabelText('Pi executable');
  fireEvent.change(screen.getByLabelText('Pi installation'), { target: { value: '' } });
  fireEvent.click(screen.getByRole('button', { name: 'Save runtime' }));
  await screen.findByText('Response lost');
  const unreadable = {
    selected: null,
    detected: [],
    problems: [],
    selection_error: 'Saved runtime could not be read.',
  };
  api.nativeRuntimeSettings.mockResolvedValueOnce(unreadable);
  fireEvent.click(screen.getByRole('button', { name: 'Reload saved runtime' }));
  await waitFor(() => expect(api.nativeRuntimeSettings).toHaveBeenCalledTimes(2));
  expect(screen.getByText(/Reload saved runtime before retrying/)).toBeInTheDocument();
  expect(screen.getByLabelText('Pi installation')).toBeDisabled();
  fireEvent.click(screen.getByRole('button', { name: 'Reload saved runtime' }));
  await waitFor(() => expect(screen.getByRole('button', { name: 'Save runtime' })).toBeEnabled());
  expect(screen.getByLabelText('Pi installation')).toHaveValue('');
});

test('a never-arriving save acknowledgement times out without replay and makes reload available', async () => {
  vi.useFakeTimers();
  let selected: NativeInstallation | null = null;
  vi.mocked(invoke).mockImplementation((command, args) => {
    if (command === 'native_runtime_settings')
      return Promise.resolve({ selected, selection_error: null, detected: [first], problems: [] });
    selected = args && 'selected' in args ? first : null;
    return new Promise(() => {});
  });
  try {
    await act(async () => {
      render(<NativeRuntimeSettings api={forgeApi} onSaved={vi.fn()} />);
    });
    fireEvent.change(screen.getByLabelText('Pi installation'), { target: { value: JSON.stringify(first) } });
    fireEvent.click(screen.getByRole('button', { name: 'Save runtime' }));
    expect(screen.getByRole('button', { name: 'Reload saved runtime' })).toBeDisabled();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(90_000);
    });
    expect(screen.getByRole('button', { name: 'Reload saved runtime' })).toBeEnabled();
    expect(screen.getByText(/Reload saved runtime before retrying/)).toBeInTheDocument();
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Reload saved runtime' }));
    });
    expect(screen.getByLabelText('Pi executable')).toHaveValue(first.executable);
    expect(screen.getByRole('button', { name: 'Save runtime' })).toBeDisabled();
    expect(vi.mocked(invoke).mock.calls.filter(([command]) => command === 'select_native_runtime')).toHaveLength(1);
  } finally {
    vi.useRealTimers();
    vi.mocked(invoke).mockReset();
  }
});

test('selects a detected installation and shows the remembered selection after reopening', async () => {
  const api = backend();
  const onSaved = vi.fn();
  const view = render(<NativeRuntimeSettings api={api} onSaved={onSaved} />);
  const select = await screen.findByLabelText('Pi installation');
  await screen.findByRole('option', { name: new RegExp('v22/bin/pi') });
  fireEvent.change(select, { target: { value: JSON.stringify(first) } });
  fireEvent.click(screen.getByRole('button', { name: 'Save runtime' }));
  await screen.findByText(/Native runtime saved/);
  expect(onSaved).toHaveBeenCalledOnce();
  view.unmount();
  render(<NativeRuntimeSettings api={api} onSaved={onSaved} />);
  await waitFor(() => expect(screen.getByLabelText('Pi executable')).toHaveValue(first.executable));
  expect(screen.getByLabelText('Node executable')).toHaveValue(first.runtime);
});
