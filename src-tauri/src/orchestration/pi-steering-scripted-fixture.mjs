// Disposable installed-Pi mechanics only; never loaded by production Forge.
import { createAssistantMessageEventStream } from '@earendil-works/pi-ai';
export default function (pi) {
  pi.on('project_trust', () => ({ trusted: 'yes', remember: false }));
  let release;
  pi.registerCommand('fixture-boundary', {
    handler: async () => {
      release?.();
    },
  });
  pi.registerProvider('forge-steering', {
    apiKey: 'disposable-local-only',
    api: 'forge-steering',
    baseUrl: 'http://127.0.0.1:9',
    models: [
      {
        id: 'local',
        name: 'Steering mechanics',
        reasoning: false,
        input: ['text'],
        cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 },
        contextWindow: 32000,
        maxTokens: 1024,
      },
    ],
    streamSimple(model, context, options) {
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
      queueMicrotask(() => stream.push({ type: 'start', partial: output }));
      options?.signal?.addEventListener(
        'abort',
        () => {
          release = undefined;
          output.stopReason = 'aborted';
          output.errorMessage = 'Interrupted by fixture';
          stream.push({ type: 'error', reason: 'aborted', error: output });
          stream.end();
        },
        { once: true },
      );
      // The operator-controlled boundary proves both queued messages precede the next inference.
      release = () => {
        const text = JSON.stringify(
          context.messages
            .filter((message) => message.role === 'user')
            .map((message) =>
              typeof message.content === 'string'
                ? message.content
                : message.content
                    .filter((block) => block.type === 'text')
                    .map((block) => block.text)
                    .join(''),
            ),
        );
        output.content = [{ type: 'text', text }];
        output.stopReason = 'stop';
        stream.push({ type: 'text_start', contentIndex: 0, partial: output });
        stream.push({ type: 'text_delta', contentIndex: 0, delta: text, partial: output });
        stream.push({ type: 'text_end', contentIndex: 0, content: text, partial: output });
        stream.push({ type: 'done', reason: 'stop', message: output });
        stream.end();
      };
      return stream;
    },
  });
}
