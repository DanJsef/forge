import { render, screen, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { ClaudeCodeInheritance } from './ClaudeCodeInheritance';

test('the inheritance panel lists the settings Forge always forces, with no way to turn them off', () => {
  render(
    <ClaudeCodeInheritance
      report={{
        repository: '/repo',
        installation: null,
        hooks: [],
        mcp_servers: [],
        skills: [],
        steps: [],
        problems: [],
      }}
    />,
  );
  const forced = within(screen.getByRole('list', { name: 'Set by Forge' }));
  expect(forced.getByText('CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=1', { exact: false })).toBeVisible();
  expect(forced.getByText('BASH_MAX_TIMEOUT_MS=2700000', { exact: false })).toBeVisible();
  expect(forced.getByText('FORGE_DATA_DIR', { exact: false })).toBeVisible();
  expect(forced.getByText('CLAUDE_ENV_FILE', { exact: false })).toBeVisible();
  expect(forced.getByText('Monitor, ScheduleWakeup, CronCreate', { exact: false })).toBeVisible();
  expect(forced.getByText('permissions.ask', { exact: false })).toBeVisible();
  expect(screen.queryByRole('checkbox')).toBeNull();
  expect(screen.queryByRole('switch')).toBeNull();
});
