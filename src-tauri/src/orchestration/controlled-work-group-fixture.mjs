// Disposable Pi RPC peer. The completion scenario executes Forge's delivered report tool.
import fs from 'node:fs';
import readline from 'node:readline';
import { registerHooks } from 'node:module';
import { execFileSync } from 'node:child_process';
import { pathToFileURL } from 'node:url';
const file = (name) => new URL(`../../${name}`, import.meta.url);
const completing = fs.existsSync(file('complete-process-flow'));
const extension = process.argv[process.argv.indexOf('--extension') + 1];
let context;
const tools = new Map();
const controls = new Map();
if (completing) {
  const nativeApi = `export class ProjectTrustStore { set(){} setMany(){} } export class SettingsManager { getSteeringMode(){} setSteeringMode(){} getShellCommandPrefix(){} } export class DefaultPackageManager {} export const getAgentDir=()=>'', loadSkills=()=>[], createLocalBashOperations=()=>({});`;
  registerHooks({
    resolve(specifier, context, next) {
      return specifier === '@earendil-works/pi-coding-agent'
        ? { shortCircuit: true, url: `data:text/javascript,${encodeURIComponent(nativeApi)}` }
        : next(specifier, context);
    },
  });
  const inspection = await import(pathToFileURL(extension));
  inspection.default({
    on() {},
    registerCommand(name, command) {
      controls.set(name, command);
    },
    registerTool(value) {
      tools.set(value.name, value);
    },
    getAllTools() {
      return [...tools.values()];
    },
  });
}
fs.writeFileSync(
  file('startup.json'),
  JSON.stringify({
    pid: process.pid,
    args: process.argv,
    offline: process.env.PI_OFFLINE,
    skip: process.env.PI_SKIP_VERSION_CHECK,
  }),
);
const emit = (record) => process.stdout.write(JSON.stringify(record) + '\n');
const state = {
  sessionId: `fixture-${process.pid}`,
  model: { provider: 'native', id: 'configured-model' },
  thinkingLevel: 'low',
  steeringMode: 'all',
  isStreaming: false,
  isCompacting: false,
  pendingMessageCount: 0,
};
async function report(message) {
  emit({ type: 'message_start', message: { role: 'user', content: [{ type: 'text', text: message }] } });
  const step = /^Step: (.*)$/m.exec(message)?.[1];
  // The flow completes: every step reports its first outcome that moves on.
  const outcome = context.outcomes.find((name) => !['failed', 'changes_required', 'needs_attention'].includes(name));
  if (step === 'Implement') {
    const git = (...args) => execFileSync('git', args, { encoding: 'utf8' }).trim();
    fs.writeFileSync('controlled-result', 'verified\n');
    git('add', 'controlled-result');
    git('commit', '-qm', 'controlled result');
  } else if (fs.readFileSync('controlled-result', 'utf8') !== 'verified\n') throw new Error('Missing combined result');
  const payload = { outcome, summary: `Controlled ${step} verified the fixture change.` };
  const tool = tools.get('forge_report_result');
  const call = { toolName: tool.name, toolCallId: `result-${process.pid}` };
  emit({ type: 'tool_execution_start', ...call, args: payload });
  const result = await tool.execute(call.toolCallId, tool.prepareArguments(payload));
  emit({ type: 'tool_execution_end', ...call, isError: false, result });
}
readline.createInterface({ input: process.stdin }).on('line', async (line) => {
  const c = JSON.parse(line);
  fs.appendFileSync(
    file('commands.jsonl'),
    JSON.stringify({ id: c.id, type: c.type, message: c.message, pid: process.pid }) + '\n',
  );
  let data = null;
  if (c.type === 'prompt') {
    if (c.message.startsWith('/forge-native-preflight')) {
      emit({
        type: 'extension_ui_request',
        method: 'notify',
        message: JSON.stringify({ forge_native_preflight: 'inspection-v1', trusted: true, problems: [] }),
      });
      data = { disposition: 'handled' };
    } else if (c.message.startsWith('/forge-report-context ')) {
      const text = c.message.slice('/forge-report-context '.length);
      context = JSON.parse(text);
      if (completing) await controls.get('forge-report-context').handler(text);
      data = { disposition: 'handled' };
    } else {
      data = { disposition: 'started' };
      setImmediate(async () => {
        emit({ type: 'agent_start' });
        if (completing) await report(c.message);
        emit({
          type: 'message_end',
          message: { role: 'assistant', content: [{ type: 'text', text: 'fixture conversation' }] },
        });
        emit({ type: 'agent_end' });
        emit({ type: 'agent_settled', aborted: false });
      });
    }
  } else if (c.type === 'get_state') data = state;
  else if (c.type === 'get_available_models') data = { models: [state.model] };
  else if (c.type === 'get_available_thinking_levels') data = { levels: ['off', 'low', 'high'] };
  else if (c.type === 'set_thinking_level') state.thinkingLevel = c.level;
  emit({ type: 'response', id: c.id, success: true, data });
});
// Stop scenario deliberately retains the root after EOF to exercise owned-child cleanup.
if (!completing) setInterval(() => {}, 1000);
