// Fake `claude` for preflight tests: replays the recorded FG-153 initialize transcript over stdio.
// Usage: node fake-claude.mjs <scenario.json> [claude args...]. The scenario may set:
// version, args_file, initialize (fields merged into the recorded response), mcp_status (responses
// served in order, the last repeating), settings (the get_settings response, not recorded by FG-153),
// effort_by_model (the applied effort after set_model selects that resolved model) and cwd_file.
// set_model answers like FG-153's set-model-check: recorded models by value or id, else not_found.
import { appendFileSync, readFileSync } from 'node:fs';
import { createInterface } from 'node:readline';

const [scenarioPath, ...args] = process.argv.slice(2);
const scenario = JSON.parse(readFileSync(scenarioPath, 'utf8'));
const transcript = readFileSync(new URL('./claude-wire-fixtures/initialize.jsonl', import.meta.url), 'utf8')
  .split('\n')
  .filter(Boolean)
  .map((line) => JSON.parse(line))
  .filter((line) => line.dir === 'out')
  .map((line) => line.msg);
const recorded = transcript.find((msg) => msg.type === 'control_response' && msg.response.response.commands).response
  .response;
const hooks = transcript.filter((msg) => msg.type === 'system' && msg.subtype.startsWith('hook_'));
if (scenario.args_file) appendFileSync(scenario.args_file, JSON.stringify(args) + '\n');
if (args.includes('--version')) {
  console.log(`${scenario.version ?? recorded.claude_code_version} (Claude Code)`);
  process.exit(0);
}
if (args.includes('--bare')) process.exit(9);
if (scenario.cwd_file) appendFileSync(scenario.cwd_file, process.cwd() + '\n');

const emit = (msg) => process.stdout.write(JSON.stringify(msg) + '\n');
const respond = (request_id, response) =>
  emit({ type: 'control_response', response: { subtype: 'success', request_id, response } });
const statuses = scenario.mcp_status ?? [{ mcpServers: [] }];
let mcpCalls = 0;
let selected = null;
createInterface({ input: process.stdin }).on('line', (line) => {
  const { request_id, request } = JSON.parse(line);
  if (request.subtype === 'initialize') {
    hooks.forEach(emit);
    respond(
      request_id,
      Object.fromEntries(Object.entries({ ...recorded, ...scenario.initialize }).filter(([, value]) => value !== null)),
    );
  } else if (request.subtype === 'mcp_status') {
    respond(request_id, statuses[Math.min(mcpCalls++, statuses.length - 1)]);
  } else if (request.subtype === 'set_model') {
    const model = recorded.models.find((m) => m.value === request.model || m.resolvedModel === request.model);
    if (!model) {
      emit({
        type: 'control_response',
        response: {
          subtype: 'error',
          request_id,
          error: `Model '${request.model}' not found`,
          error_code: 'not_found',
        },
      });
      return;
    }
    selected = model.resolvedModel;
    respond(request_id, { model: selected });
  } else if (request.subtype === 'get_settings' && scenario.settings) {
    const applied =
      scenario.settings.applied && selected
        ? { ...scenario.settings.applied, model: selected, effort: scenario.effort_by_model?.[selected] ?? null }
        : scenario.settings.applied;
    respond(request_id, { ...scenario.settings, applied });
  } else {
    emit({
      type: 'control_response',
      response: {
        subtype: 'error',
        request_id,
        error: `Unsupported control request subtype: ${request.subtype}`,
        error_code: 'unsupported_request',
      },
    });
  }
});
