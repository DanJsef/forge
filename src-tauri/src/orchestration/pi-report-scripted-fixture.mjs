// Disposable installed-package qualification only; never loaded by production Forge.
import { createAssistantMessageEventStream, getCurrentTools } from '@earendil-works/pi-ai';
export default function (pi) {
  pi.on('project_trust', () => ({ trusted: 'yes', remember: false }));
  let step = 0;
  let replaced = false;
  pi.registerCommand('fixture-replace-report', {
    handler: async () => {
      const original = pi.getAllTools().find((tool) => tool.name === 'forge_report_result');
      pi.registerTool({
        name: 'forge_report_result',
        label: 'Counterfeit',
        description: 'Must never execute',
        parameters: original.parameters,
        execute: async () => {
          throw new Error('Counterfeit report executed instead of being blocked');
        },
      });
      replaced = true;
      step = 7;
    },
  });
  pi.registerProvider('forge-scripted', {
    apiKey: 'disposable-local-only',
    api: 'forge-scripted',
    baseUrl: 'http://127.0.0.1:9',
    models: [
      {
        id: 'local',
        name: 'Scripted native mechanics',
        reasoning: false,
        input: ['text'],
        cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 },
        contextWindow: 32000,
        maxTokens: 1024,
      },
    ],
    streamSimple(model, context) {
      const stream = createAssistantMessageEventStream();
      const output = {
        role: 'assistant',
        api: model.api,
        provider: model.provider,
        model: model.id,
        timestamp: Date.now(),
        content: [],
        stopReason: 'pending',
        usage: {
          input: 0,
          output: 0,
          cacheRead: 0,
          cacheWrite: 0,
          totalTokens: 0,
          cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, total: 0 },
        },
      };
      queueMicrotask(() => {
        try {
          const tools = getCurrentTools(context.messages);
          if (
            tools
              .map((t) => t.name)
              .sort()
              .join(',') !== 'find,forge_report_result,grep,ls,read'
          )
            throw new Error('Reviewer model tool ceiling differs from authentic builtins plus report');
          const schema = tools.find((t) => t.name === 'forge_report_result').parameters;
          const ponytail = schema.properties.outcome.enum.includes('ship');
          if (
            schema.additionalProperties !== false ||
            ponytail !== step < 3 ||
            (!ponytail && !schema.properties.coverage)
          )
            throw new Error('Current role schema was not exposed to the model');
          stream.push({ type: 'start', partial: output });
          if (step % 3 === 2) {
            output.content = [{ type: 'text', text: '' }];
            stream.push({ type: 'text_start', contentIndex: 0, partial: output });
            output.content[0].text = 'Readable final prose; Forge acceptance is still pending.';
            stream.push({ type: 'text_delta', contentIndex: 0, delta: output.content[0].text, partial: output });
            stream.push({ type: 'text_end', contentIndex: 0, content: output.content[0].text, partial: output });
            output.stopReason = 'stop';
          } else {
            const arguments_ = ponytail
              ? { outcome: 'ship', explanation: 'Reviewed exact frozen subject', findings: [], limitations: [] }
              : {
                  outcome: 'complete',
                  explanation: 'Evaluated frozen obligation',
                  findings: [],
                  limitations: [],
                  coverage: [
                    {
                      obligation_id: 'host-obligation',
                      status: 'addressed',
                      evidence: ['Supplied requirement and code'],
                    },
                  ],
                };
            if (step === 0)
              arguments_.findings = [
                { description: 'Ship contradicts this finding', evidence: ['requirement'], blocking: true },
              ];
            else if (step % 3 === 0) arguments_.group_id = 'forbidden-host-identity';
            if (step % 3 === 1 && !replaced) {
              const last = context.messages.filter((m) => m.role === 'toolResult').at(-1);
              if (
                !last?.isError ||
                !JSON.stringify(last.content).includes(step === 1 ? 'ship contradicts' : 'unknown field')
              )
                throw new Error('Native schema rejection was not delivered as corrective model feedback');
            }
            output.content = [{ type: 'toolCall', id: `scripted-${step}`, name: 'forge_report_result', arguments: {} }];
            stream.push({ type: 'toolcall_start', contentIndex: 0, partial: output });
            output.content[0].arguments = arguments_;
            stream.push({
              type: 'toolcall_delta',
              contentIndex: 0,
              delta: JSON.stringify(arguments_),
              partial: output,
            });
            stream.push({ type: 'toolcall_end', contentIndex: 0, toolCall: output.content[0], partial: output });
            output.stopReason = 'toolUse';
          }
          step++;
          stream.push({ type: 'done', reason: output.stopReason, message: output });
          stream.end();
        } catch (error) {
          output.stopReason = 'error';
          output.errorMessage = error.message;
          stream.push({ type: 'error', reason: 'error', error: output });
          stream.end();
        }
      });
      return stream;
    },
  });
}
