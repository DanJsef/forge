import { render, screen, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { ClaudeCodeInheritance } from './ClaudeCodeInheritance';
import type { ClaudeCodeAuthentication, ClaudeCodePreflight } from './generated/orchestration';

const emptyReport: ClaudeCodePreflight = {
  repository: '/repo',
  installation: null,
  authentication: null,
  hooks: [],
  mcp_servers: [],
  skills: [],
  steps: [],
  problems: [],
};

test('the inheritance panel lists the settings Forge always forces, with no way to turn them off', () => {
  render(<ClaudeCodeInheritance report={emptyReport} />);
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

test.each<[ClaudeCodeAuthentication, string]>([
  [{ kind: 'subscription', source: null }, 'Authentication: Claude subscription'],
  [{ kind: 'api_key', source: 'apiKeyHelper' }, 'Authentication: API key (apiKeyHelper)'],
  [
    { kind: 'api_key_over_subscription', source: 'ANTHROPIC_API_KEY' },
    'Authentication: API key (ANTHROPIC_API_KEY), used instead of your Claude subscription',
  ],
  [{ kind: 'token', source: 'ANTHROPIC_AUTH_TOKEN' }, 'Authentication: Token (ANTHROPIC_AUTH_TOKEN)'],
  [{ kind: 'cloud_provider', source: 'bedrock' }, 'Authentication: Amazon Bedrock'],
  [{ kind: 'cloud_provider', source: 'vertex' }, "Authentication: Google Cloud's Agent Platform"],
  [{ kind: 'cloud_provider', source: 'foundry' }, 'Authentication: Microsoft Foundry'],
  [{ kind: 'cloud_provider', source: 'new-cloud' }, 'Authentication: Cloud provider (new-cloud)'],
])('the inheritance panel names the active authentication: %j', (authentication, expected) => {
  render(<ClaudeCodeInheritance report={{ ...emptyReport, authentication }} />);
  expect(screen.getByText(/^Authentication:/)).toHaveTextContent(expected, { normalizeWhitespace: true });
});

test.each<ClaudeCodeAuthentication>([
  { kind: 'api_key', source: 'apiKeyHelper' },
  { kind: 'api_key_over_subscription', source: 'ANTHROPIC_API_KEY' },
  { kind: 'token', source: 'ANTHROPIC_AUTH_TOKEN' },
  { kind: 'cloud_provider', source: 'new-cloud' },
])('the inheritance panel shows the authentication source as a machine identifier: %j', (authentication) => {
  render(<ClaudeCodeInheritance report={{ ...emptyReport, authentication }} />);
  expect(screen.getByText(authentication.source!, { selector: 'code' })).toBeVisible();
});
