import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { SourceTextModule, SyntheticModule, createContext } from 'node:vm';

async function inspection(missingApi) {
  const hooks = new Map();
  const commands = new Map();
  const notifications = [];
  const definitions = new Map();
  const tools = [];
  const context = createContext({
    URL,
    process: { stderr: { write() {} }, env: { PI_OFFLINE: '1' } },
  });
  const dependencies = {
    'node:fs': { existsSync: () => true },
    'node:path': { resolve: () => '/synthetic', join: () => '/synthetic' },
    'node:os': { homedir: () => '/synthetic' },
    '@earendil-works/pi-coding-agent': {
      ProjectTrustStore: class {
        set() {}
        setMany() {}
      },
      SettingsManager: class {
        static create() {
          return { getGlobalSettings: () => ({}), getProjectSettings: () => ({}) };
        }
        getSteeringMode() {
          return 'one-at-a-time';
        }
        setSteeringMode() {
          throw new Error('Settings write must not occur');
        }
      },
      DefaultPackageManager: class {
        async resolve() {
          return { skills: [] };
        }
        listConfiguredPackages() {
          return [];
        }
      },
      getAgentDir: () => '/synthetic',
      loadSkills: () => ({ diagnostics: [] }),
    },
  };
  const module = new SourceTextModule(readFileSync(new URL('./pi-inspection.mjs', import.meta.url), 'utf8'), {
    context,
    initializeImportMeta: (meta) => {
      meta.url = 'file:///forge-inspection.mjs';
    },
  });
  await module.link((specifier) => {
    const exports = dependencies[specifier];
    assert.ok(exports, `Unexpected inspection dependency: ${specifier}`);
    return new SyntheticModule(
      Object.keys(exports),
      function () {
        for (const [name, value] of Object.entries(exports)) this.setExport(name, value);
      },
      { context },
    );
  });
  await module.evaluate();
  const api = {
    on: (event, handler) => hooks.set(event, handler),
    registerCommand: (name, command) => commands.set(name, command),
    getAllTools: () => tools,
    registerTool: (definition) => {
      definitions.set(definition.name, definition);
      const metadata = { ...definition, sourceInfo: { source: 'cli', path: '/forge-inspection.mjs' } };
      const index = tools.findIndex((tool) => tool.name === definition.name);
      if (index < 0) tools.push(metadata);
      else tools[index] = metadata;
    },
  };
  if (missingApi) delete api[missingApi];
  module.namespace.default(api);
  const ctx = {
    mode: 'rpc',
    hasUI: true,
    cwd: '/synthetic',
    isProjectTrusted: () => true,
    modelRegistry: { getError: () => undefined },
    ui: {
      // Pi 1.4 RPC neither retains nor invokes terminal listeners.
      onTerminalInput() {
        return () => {};
      },
      notify: (message) => notifications.push(JSON.parse(message)),
    },
  };
  hooks.get('session_start')({}, ctx);
  return {
    ctx,
    tools,
    hooks,
    definitions,
    commands,
    settings: new dependencies['@earendil-works/pi-coding-agent'].SettingsManager(),
    async problems() {
      await commands.get('forge-native-preflight').handler('synthetic-nonce', ctx);
      return notifications.at(-1).problems;
    },
  };
}

test('all-pending steering is process-local and never invokes the settings writer', async () => {
  const { settings } = await inspection();
  settings.setSteeringMode('all');
  assert.equal(settings.getSteeringMode(), 'all');
  assert.throws(() => settings.setSteeringMode('one-at-a-time'), /all-pending/);
});

test('pi-inspection preserves inert RPC terminal listener registration and unsubscribe', async () => {
  const { ctx, problems } = await inspection();
  let callbackCalls = 0;
  const unsubscribe = ctx.ui.onTerminalInput(() => {
    callbackCalls++;
  });
  assert.equal(typeof unsubscribe, 'function');
  assert.doesNotThrow(() => unsubscribe());
  assert.equal(callbackCalls, 0);
  assert.deepEqual(await problems(), []);
});

test('pi-inspection still rejects custom, editor, header and footer UI', async () => {
  const { ctx, problems } = await inspection();
  const methods = ['custom', 'setEditorComponent', 'getEditorComponent', 'setFooter', 'setHeader'];
  for (const method of methods) {
    assert.throws(() => ctx.ui[method](), {
      message: `Forge preflight cannot support native terminal UI method ${method} in RPC mode`,
    });
  }
  assert.deepEqual(
    await problems(),
    methods.map((method) => `Native extension requires terminal UI '${method}'. Configure it for RPC before retrying.`),
  );
});

test('authentic report tool is non-terminating and returns corrective feedback in the ongoing loop', async () => {
  const { definitions, commands, ctx, tools, hooks } = await inspection();
  await commands.get('forge-report-context').handler(JSON.stringify({ outcomes: ['ship', 'needs_attention'] }), ctx);
  const tool = definitions.get('forge_report_result');
  assert.ok(tool);
  assert.equal(tool.parameters.additionalProperties, false);
  assert.deepEqual(Array.from(tool.parameters.properties.outcome.enum), ['ship', 'needs_attention']);
  const invalid = await tool.execute('bad', { outcome: 'changes_required', summary: 'Reviewed' });
  assert.equal(invalid.isError, true);
  assert.match(invalid.content[0].text, /outcome: expected ship\|needs_attention.*call forge_report_result again/);
  const receipt = await tool.execute('good', { outcome: 'ship', summary: 'Reviewed' });
  assert.equal(receipt.terminate, undefined);
  assert.equal(receipt.content[0].text, 'Report received; acceptance pending');
  assert.equal(receipt.details.forge_report_result.tool_call_id, 'good');
  tools.find((t) => t.name === 'forge_report_result').sourceInfo.path = '/replacement.mjs';
  assert.equal(hooks.get('tool_call')({ toolName: 'forge_report_result' }).block, true);
});

test('missing native report registration/inventory APIs identify the required capability', async () => {
  for (const api of ['registerTool', 'getAllTools'])
    await assert.rejects(inspection(api), /requires native report tool registration and inventory/);
});

test('a workflow step reports only one of its outcomes and a nonempty summary', async () => {
  const { commands, definitions, ctx } = await inspection();
  await commands.get('forge-report-context').handler(JSON.stringify({ outcomes: ['done', 'needs_attention'] }), ctx);
  const tool = definitions.get('forge_report_result');
  for (const payload of [
    { outcome: 'approved', summary: 'Done.' },
    { outcome: 'done', summary: ' ' },
    { outcome: 'done' },
    { outcome: 'done', summary: 'Done.', explanation: 'Extra.' },
  ]) {
    assert.equal((await tool.execute('rejected', payload)).isError, true, JSON.stringify(payload));
  }
  const receipt = await tool.execute('accepted', { outcome: 'done', summary: 'Implemented and committed.' });
  assert.equal(receipt.isError, undefined, receipt.content[0].text);
});
