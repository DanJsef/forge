import { existsSync } from 'node:fs';
import { resolve, join } from 'node:path';
import { homedir } from 'node:os';
import {
  DefaultPackageManager,
  SettingsManager,
  ProjectTrustStore,
  getAgentDir,
  createLocalBashOperations,
  loadSkills,
} from '@earendil-works/pi-coding-agent';

// Forge-owned inspection/reporting: no session creation, model requests or candidate writes.
export default function (pi) {
  if (['registerTool', 'getAllTools'].some((api) => typeof pi[api] !== 'function')) {
    process.stderr.write('FORGE_REPORT_CAPABILITY_REQUIRED\n');
    throw new Error('Forge requires native report tool registration and inventory');
  }
  // Pi 1.4.0 calls these setters after a remembering project_trust result, before session_start.
  // Block the native write, not arbitrary trusted extension code or normal trust discovery.
  for (const method of ['set', 'setMany']) {
    if (typeof ProjectTrustStore.prototype[method] !== 'function')
      throw new Error('Unsupported native trust-store API');
    ProjectTrustStore.prototype[method] = function () {
      process.stderr.write('FORGE_PREFLIGHT_TRUST_WRITE_BLOCKED\n');
      throw new Error(
        'Forge preflight cannot remember a native trust decision. Configure this trust hook to return remember:false and manage trust separately in native Pi.',
      );
    };
  }
  for (const method of ['getSteeringMode', 'setSteeringMode']) {
    if (typeof SettingsManager.prototype[method] !== 'function')
      throw new Error('Native process-local steering mode is unavailable');
  }
  // Forge owns this process only: never persist its batching policy in the operator's settings.
  SettingsManager.prototype.getSteeringMode = () => 'all';
  SettingsManager.prototype.setSteeringMode = (mode) => {
    if (mode !== 'all') throw new Error('Forge requires all-pending steering');
  };
  // The setup puts this app's own `forge` first; appended, it runs after shell startup files and the operator's prefix.
  const shellSetup = process.env.FORGE_AGENT_SHELL_SETUP;
  if (shellSetup) {
    const operatorPrefix = SettingsManager.prototype.getShellCommandPrefix;
    if (typeof operatorPrefix !== 'function') throw new Error('Native shell command prefix is unavailable');
    SettingsManager.prototype.getShellCommandPrefix = function () {
      return [operatorPrefix.call(this), '. "$FORGE_AGENT_SHELL_SETUP"'].filter(Boolean).join('\n');
    };
  }
  const reportName = 'forge_report_result';
  const reportSource = decodeURIComponent(new URL(import.meta.url).pathname);
  let reportContext = { outcomes: ['needs_attention'] };
  const authenticReport = (tool) => tool?.sourceInfo?.path === reportSource && tool?.sourceInfo?.source === 'cli';
  const registerReport = () =>
    pi.registerTool({
      name: reportName,
      label: 'Report assignment result',
      description: stepDescription + JSON.stringify(reportContext),
      exposure: 'model-only',
      parameters: contextSchema(reportContext),
      prepareArguments(args) {
        // Pi otherwise coerces strings/singletons/nulls before validation; reports stay strict.
        checkSchema(args, contextSchema(reportContext));
        return args;
      },
      async execute(toolCallId, payload) {
        try {
          validateReport(payload, reportContext);
          return {
            content: [{ type: 'text', text: 'Report received; acceptance pending' }],
            details: { forge_report_result: { source: reportSource, tool_call_id: toolCallId, payload } },
          };
        } catch (error) {
          return {
            isError: true,
            content: [
              {
                type: 'text',
                text: `Report rejected: ${error.message}. Correct the arguments and call forge_report_result again in this run.`,
              },
            ],
            details: {},
          };
        }
      },
    });
  registerReport();
  pi.registerCommand('forge-report-context', {
    description: "Bind the step's Forge-owned outcomes before assignment input",
    handler: async (text) => {
      reportContext = JSON.parse(text);
      if (!Array.isArray(reportContext.outcomes)) throw new Error('Unsupported Forge report context');
      registerReport();
    },
  });
  pi.on('tool_call', (event) => {
    if (
      event.toolName === reportName &&
      !authenticReport(pi.getAllTools().find((tool) => tool.name === event.toolName))
    ) {
      return { block: true, reason: 'The Forge tool was replaced. Restore the authentic Forge extension.' };
    }
  });
  const unsupportedUI = new Set();
  pi.on('session_start', (_event, ctx) => {
    for (const method of ['custom', 'setEditorComponent', 'getEditorComponent', 'setFooter', 'setHeader']) {
      ctx.ui[method] = () => {
        unsupportedUI.add(method);
        throw new Error(`Forge preflight cannot support native terminal UI method ${method} in RPC mode`);
      };
    }
  });
  pi.registerCommand('forge-native-preflight', {
    description: 'Inspect native prerequisites without running an assignment',
    handler: async (nonce, ctx) => {
      const problems = [...unsupportedUI].map(
        (method) => `Native extension requires terminal UI '${method}'. Configure it for RPC before retrying.`,
      );
      if (process.env.PI_OFFLINE !== '1')
        problems.push('Forge inspection requires process-local offline mode to prevent native package installation.');
      const trusted = ctx.isProjectTrusted();
      const agentDir = getAgentDir();
      const settings = SettingsManager.create(ctx.cwd, agentDir, { projectTrusted: trusted });
      // Reuse Pi's resource resolver, without loading a second extension runtime.
      const manager = new DefaultPackageManager({ cwd: ctx.cwd, agentDir, settingsManager: settings });
      const resolved = await manager.resolve();
      const resources = Object.values(resolved).flat();
      const skills = loadSkills({
        cwd: ctx.cwd,
        agentDir,
        skillPaths: resolved.skills.filter((resource) => resource.enabled).map((resource) => resource.path),
        includeDefaults: false,
      });
      if (skills.diagnostics.length)
        problems.push(
          'Native skill metadata or name collisions need attention. Inspect skill diagnostics in native Pi and repair the affected resources before retrying.',
        );
      for (const [index, pkg] of manager.listConfiguredPackages().entries()) {
        if (
          !pkg.installedPath ||
          !resources.some(
            (resource) =>
              resource.metadata.origin === 'package' &&
              resource.metadata.source === pkg.source &&
              resource.metadata.scope === pkg.scope,
          )
        ) {
          problems.push(
            `Native ${pkg.scope} package entry ${index + 1} is missing, version-mismatched, overridden or has no discoverable resources. Inspect native package declarations and resolve it explicitly in Pi; offline inspection never installs or silently accepts omitted packages.`,
          );
        }
      }
      for (const [scope, values, base] of [
        ['user', settings.getGlobalSettings(), agentDir],
        ['project', settings.getProjectSettings(), join(ctx.cwd, '.pi')],
      ]) {
        for (const kind of ['extensions', 'skills', 'prompts', 'themes']) {
          for (const [index, entry] of (values[kind] ?? []).entries()) {
            // Native wildcard/exclusion entries select resources; they are not literal paths.
            if (/^[!-]/.test(entry) || /[*?]/.test(entry)) continue;
            const included = entry.replace(/^\+/, '');
            if (included.startsWith('builtin:')) continue;
            const path = included.startsWith('~/') ? join(homedir(), included.slice(2)) : resolve(base, included);
            if (!existsSync(path))
              problems.push(
                `Native ${scope} ${kind} resource entry ${index + 1} is missing. Repair that path in native settings and retry.`,
              );
          }
        }
      }
      if (shellSetup) {
        const found = await agentForge(settings, ctx.cwd);
        if (found !== process.env.FORGE_AGENT_CLI)
          problems.push(
            `Pi agents would run ${found ? `\`${found}\`` : 'no `forge` at all'} instead of this app's own \`forge\` CLI at \`${process.env.FORGE_AGENT_CLI}\`. Check Pi's shellPath and shellCommandPrefix settings and your shell startup files, then retry.`,
          );
      }
      if (ctx.modelRegistry.getError())
        problems.push('Native model configuration has errors. Resolve them in native Pi before retrying.');
      if (ctx.model && !ctx.modelRegistry.getProviderAuthStatus(ctx.model.provider).configured)
        problems.push(
          'Native authentication is not configured for the selected provider. Sign in through native Pi and retry.',
        );
      const tools = pi.getAllTools();
      if (!authenticReport(tools.find((tool) => tool.name === reportName)))
        problems.push(
          'The authentic Forge reporting tool is unavailable or replaced. Restore its registration before retrying.',
        );
      if (ctx.model && ctx.model.api === 'pi-virtual')
        problems.push(
          'The selected model is a virtual router, not a fixed physical model. Select an exact physical model for this profile.',
        );
      ctx.ui.notify(JSON.stringify({ forge_native_preflight: nonce, trusted, problems }), 'info');
    },
  });
}

/** The `forge` Pi's bash tool finds, by its last line of output; empty when the shell cannot run or finds none. */
async function agentForge(settings, cwd) {
  let output = '';
  try {
    await createLocalBashOperations({ shellPath: settings.getShellPath() }).exec(
      [
        // zsh parses the whole command before the setup runs, so an alias its startup files set still applies.
        'forge_startup_alias="${ZSH_VERSION:+$(alias forge)}"',
        settings.getShellCommandPrefix(),
        `printf '\\n%s' "\${forge_startup_alias:-$(command -v forge)}"`,
      ].join('\n'),
      cwd,
      { onData: (data) => (output += data), timeout: 10 },
    );
  } catch {
    return '';
  }
  return output.split('\n').at(-1);
}

const textSchema = { type: 'string', minLength: 1, pattern: '\\S' };
const object = (properties, required = Object.keys(properties)) => ({
  type: 'object',
  properties,
  required,
  additionalProperties: false,
});
const stepDescription =
  "Report this step's result: one of its outcomes and a summary for the next step or the operator. Report needs_attention only when you need the operator, with your question in the summary. Reporting is the last substantive action. Host-bound context:\n";
// A step reports { outcome, summary }, its outcome one of the context's.
function contextSchema(context) {
  return object({ outcome: { enum: context.outcomes }, summary: textSchema });
}
function checkSchema(value, schema, path = 'report') {
  if (schema.enum && !schema.enum.includes(value)) throw new Error(`${path}: expected ${schema.enum.join('|')}`);
  if (schema.type === 'object') {
    if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error(`${path}: expected object`);
    for (const key of Object.keys(value))
      if (!Object.hasOwn(schema.properties, key)) throw new Error(`${path}.${key}: unknown field`);
    for (const key of schema.required) if (!Object.hasOwn(value, key)) throw new Error(`${path}.${key}: required`);
    for (const [key, item] of Object.entries(value)) checkSchema(item, schema.properties[key], `${path}.${key}`);
  } else if (schema.type === 'string' && (typeof value !== 'string' || !value.trim())) {
    throw new Error(`${path}: expected nonblank string`);
  }
}
function validateReport(payload, context) {
  checkSchema(payload, contextSchema(context));
}
