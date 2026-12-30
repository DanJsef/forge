// Fake `claude` for session tests: speaks the stream-json and control-protocol shapes recorded in
// claude-wire-fixtures (FG-153). Usage: node fake-claude-session.mjs <scenario.json> [claude args...].
// Scenario: args_file, env_file, log_file (every stdin line), capabilities, mcp_servers, model, turns: one step
// list per user message. Steps: {text}, {tool, input} (mcp__forge__* tools are called over MCP; other
// tools ask the host when --permission-prompt-tool stdio is set; with await_input: n the tool finishes only
// once n user messages are queued), {hang: true} (until interrupted) and {usage_limit: {text, resetsAt}}
// (the refused turn of a reached subscription usage limit, as claude 2.1.336 writes it: a synthetic
// api-error assistant message, then an is_error result). A user message sent mid-turn is queued and
// folded in after the running tool call, taking the next step list; interrupt with cancel_queued
// cancels queued messages. mcp_requires_file: {name, file} adds a failed project server `name` unless `file`
// exists in the working directory, as a project server needing installed dependencies does. sessions_gone: true
// refuses every --resume.
import { appendFileSync, existsSync, readFileSync } from 'node:fs';
import { createInterface } from 'node:readline';

const [scenarioPath, ...args] = process.argv.slice(2);
const scenario = JSON.parse(readFileSync(scenarioPath, 'utf8'));
if (scenario.args_file) appendFileSync(scenario.args_file, JSON.stringify(args) + '\n');
if (scenario.env_file) appendFileSync(scenario.env_file, JSON.stringify(process.env) + '\n');
if (args.includes('--bare')) process.exit(9);
// As claude 2.1.358 ends when --resume names a session it no longer has.
if (scenario.sessions_gone && args.includes('--resume')) {
  const session_id = args[args.indexOf('--resume') + 1];
  console.log(JSON.stringify({ type: 'result', subtype: 'error_during_execution', is_error: true, session_id }));
  process.exit(1);
}

const session_id = '00000000-0000-4000-8000-0000000000aa';
const emit = (msg) => process.stdout.write(JSON.stringify(msg) + '\n');
const waiting = new Map();
let next = 0;
const ask = (request) =>
  new Promise((resolve) => {
    const request_id = `cli-${next++}`;
    waiting.set(request_id, resolve);
    emit({ type: 'control_request', request_id, request });
  });
const mcp = (message) =>
  ask({ subtype: 'mcp_message', server_name: 'forge', message: { jsonrpc: '2.0', ...message } }).then(
    (response) => response.response.mcp_response,
  );
let interrupted = null;
let turns = 0;
let queue = Promise.resolve();
let running = false;
let queued = [];
let inputQueued = null;

const lifecycle = (uuid, state) =>
  emit({ type: 'command_lifecycle', command_uuid: uuid, state, uuid: `life-${next++}`, session_id });
const stream = (event) => emit({ type: 'stream_event', event, session_id, parent_tool_use_id: null });
function assistant(block, index) {
  const id = `msg_${next++}`;
  stream({ type: 'message_start', message: { id, role: 'assistant', content: [] } });
  if (block.type === 'text') {
    stream({ type: 'content_block_start', index, content_block: { type: 'text', text: '' } });
    stream({ type: 'content_block_delta', index, delta: { type: 'text_delta', text: block.text } });
  } else {
    stream({
      type: 'content_block_start',
      index,
      content_block: { type: 'tool_use', id: block.id, name: block.name, input: {} },
    });
    stream({
      type: 'content_block_delta',
      index,
      delta: { type: 'input_json_delta', partial_json: JSON.stringify(block.input) },
    });
  }
  emit({
    type: 'assistant',
    message: { id, role: 'assistant', content: [block] },
    parent_tool_use_id: null,
    session_id,
  });
  stream({ type: 'content_block_stop', index });
  stream({ type: 'message_stop' });
}

async function step(step, index) {
  if (step.text !== undefined) return assistant({ type: 'text', text: step.text }, 0);
  if (step.usage_limit) {
    const { text, resetsAt } = step.usage_limit;
    emit({
      type: 'assistant',
      message: { id: `msg_${next++}`, model: '<synthetic>', role: 'assistant', content: [{ type: 'text', text }] },
      parent_tool_use_id: null,
      session_id,
      error: 'rate_limit',
      is_api_error_message: true,
      api_error_status: 429,
      api_error: 'usage_limit_reached',
      api_error_params: {
        rate_limit_info: { status: 'rejected', isUsingOverage: false, rateLimitType: 'five_hour', resetsAt },
      },
    });
    return 'api_error';
  }
  if (step.hang) {
    await new Promise((resolve) => {
      interrupted = resolve;
    });
    return 'aborted';
  }
  const id = `toolu_${index}_${next++}`;
  assistant({ type: 'tool_use', id, name: step.tool, input: step.input }, 0);
  let content = 'ok';
  let is_error = false;
  if (step.tool.startsWith('mcp__forge__')) {
    const response = await mcp({
      id: next++,
      method: 'tools/call',
      params: { name: step.tool.slice(12), arguments: step.input, _meta: { 'claudecode/toolUseId': id } },
    });
    content = response.result.content.map((block) => block.text).join('\n');
    is_error = response.result.isError === true;
  } else if (args.includes('--permission-prompt-tool')) {
    const decision = (await ask({ subtype: 'can_use_tool', tool_name: step.tool, input: step.input, tool_use_id: id }))
      .response;
    if (decision.behavior === 'deny') {
      content = decision.message;
      is_error = true;
    }
  }
  while (queued.length < (step.await_input ?? 0))
    await new Promise((resolve) => {
      inputQueued = resolve;
    });
  emit({
    type: 'user',
    message: { role: 'user', content: [{ type: 'tool_result', tool_use_id: id, content, is_error }] },
    parent_tool_use_id: null,
    session_id,
  });
}

async function turn(message) {
  running = true;
  lifecycle(message.uuid, 'started');
  if (turns === 0) {
    const listed = await mcp({ id: next++, method: 'tools/list' });
    if (scenario.log_file) appendFileSync(scenario.log_file, JSON.stringify({ tools: listed.result.tools }) + '\n');
  }
  emit({
    type: 'system',
    subtype: 'init',
    session_id,
    model: scenario.model ?? 'claude-haiku-5-5',
    mcp_servers: [
      ...(scenario.mcp_servers ?? [{ name: 'forge', status: 'connected', source: 'sdk' }]),
      ...(scenario.mcp_requires_file && !existsSync(scenario.mcp_requires_file.file)
        ? [{ name: scenario.mcp_requires_file.name, status: 'failed', source: 'project' }]
        : []),
    ],
    capabilities: scenario.capabilities ?? [
      'interrupt_receipt_v1',
      'interrupt_cancel_queued_v1',
      'msg_lifecycle_v1',
      'lifecycle_idle_v1',
    ],
  });
  emit({ ...message, session_id, isReplay: true });
  const folded = [message];
  const steps = [...(scenario.turns[turns++] ?? [])];
  let outcome = 'success';
  for (let index = 0; index < steps.length; index++) {
    const ended = await step(steps[index], index);
    if (ended === 'aborted' || ended === 'api_error') {
      outcome = ended;
      break;
    }
    // Input queued during a tool call is folded into this turn after its result.
    if (steps[index].tool)
      for (const queuedMessage of queued.splice(0)) {
        emit({ ...queuedMessage, session_id, isReplay: true });
        lifecycle(queuedMessage.uuid, 'started');
        folded.push(queuedMessage);
        steps.push(...(scenario.turns[turns++] ?? []));
      }
  }
  emit({
    type: 'result',
    subtype: outcome === 'aborted' ? 'error_during_execution' : 'success',
    is_error: outcome !== 'success',
    terminal_reason: { success: 'completed', aborted: 'aborted_streaming', api_error: 'api_error' }[outcome],
    session_id,
  });
  running = false;
  for (const done of folded) lifecycle(done.uuid, outcome === 'success' ? 'completed' : 'cancelled');
  for (const later of queued.splice(0)) queue = queue.then(() => turn(later));
}

createInterface({ input: process.stdin })
  .on('line', (line) => {
    if (scenario.log_file) appendFileSync(scenario.log_file, line + '\n');
    const msg = JSON.parse(line);
    if (msg.type === 'control_response') {
      const resolve = waiting.get(msg.response.request_id);
      waiting.delete(msg.response.request_id);
      resolve?.(msg.response);
    } else if (msg.type === 'user') {
      lifecycle(msg.uuid, 'queued');
      if (running) {
        queued.push(msg);
        inputQueued?.();
        inputQueued = null;
      } else queue = queue.then(() => turn(msg));
    } else if (msg.request?.subtype === 'initialize') {
      (async () => {
        if (msg.request.sdkMcpServers?.includes('forge')) {
          await mcp({ id: next++, method: 'initialize', params: { protocolVersion: '2025-11-25', capabilities: {} } });
          await mcp({ method: 'notifications/initialized' });
        }
        emit({
          type: 'control_response',
          response: {
            subtype: 'success',
            request_id: msg.request_id,
            response: { claude_code_version: '2.1.335', commands: [] },
          },
        });
      })();
    } else if (msg.request?.subtype === 'interrupt') {
      const cancelled = msg.request.cancel_queued ? queued.splice(0).map((m) => m.uuid) : [];
      for (const uuid of cancelled) lifecycle(uuid, 'cancelled');
      emit({
        type: 'control_response',
        response: {
          subtype: 'success',
          request_id: msg.request_id,
          response: { still_queued: queued.map((m) => m.uuid), cancelled },
        },
      });
      interrupted?.();
      interrupted = null;
    }
  })
  .on('close', () => queue.then(() => process.exit(0)));
