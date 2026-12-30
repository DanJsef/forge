import type { ClaudeCodeAuthentication, ClaudeCodePreflight } from './generated/orchestration';

const cloudProviders: Record<string, string> = {
  bedrock: 'Amazon Bedrock',
  vertex: "Google Cloud's Agent Platform",
  foundry: 'Microsoft Foundry',
};

function authenticationLabel({ kind, source }: ClaudeCodeAuthentication) {
  const identifier = <code>{source}</code>;
  switch (kind) {
    case 'cloud_provider':
      return cloudProviders[source ?? ''] ?? <>Cloud provider ({identifier})</>;
    case 'api_key':
      return <>API key ({identifier})</>;
    case 'api_key_over_subscription':
      return <>API key ({identifier}), used instead of your Claude subscription</>;
    case 'token':
      return <>Token ({identifier})</>;
    case 'subscription':
      return 'Claude subscription';
  }
}

/** What a Claude Code agent started in the checked directory loads from the operator's Claude Code. */
export function ClaudeCodeInheritance({ report }: { report: ClaudeCodePreflight }) {
  return (
    <div role="group" aria-label="Claude Code inheritance">
      {report.authentication && <p>Authentication: {authenticationLabel(report.authentication)}</p>}
      <p>
        Claude Code agents load these in <code>{report.repository}</code>:
      </p>
      <h4>Hooks</h4>
      {report.hooks.length ? (
        <ul>
          {report.hooks.map((hook) => (
            <li key={hook}>{hook}</li>
          ))}
        </ul>
      ) : (
        <p>None</p>
      )}
      <h4>MCP servers</h4>
      {report.mcp_servers.length ? (
        <ul>
          {report.mcp_servers.map((server) => (
            <li key={server.name}>{[server.name, server.status, server.source].filter(Boolean).join(' · ')}</li>
          ))}
        </ul>
      ) : (
        <p>None</p>
      )}
      <h4>Skills and commands</h4>
      <p>{report.skills.length ? report.skills.join(', ') : 'None'}</p>
      <h4>Set by Forge (always on)</h4>
      <p>Forge reads the end of a turn as the agent's result, so agents cannot leave work running past it.</p>
      <ul aria-label="Set by Forge">
        <li>
          <code>CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=1</code>: no background commands
        </li>
        <li>
          <code>BASH_MAX_TIMEOUT_MS=2700000</code>: foreground commands may run up to 45 minutes
        </li>
        <li>
          <code>FORGE_DATA_DIR</code>: points <code>forge</code> CLI calls at the active Forge store
        </li>
        <li>
          <code>CLAUDE_ENV_FILE</code>: puts this app&apos;s own <code>forge</code> CLI first in every command, after
          your own file
        </li>
        <li>Disallowed tools: Monitor, ScheduleWakeup, CronCreate</li>
        <li>
          Reviewers: <code>permissions.ask</code> forces <code>Bash</code> through Forge&apos;s read-only{' '}
          <code>forge</code> CLI allowlist
        </li>
      </ul>
    </div>
  );
}
