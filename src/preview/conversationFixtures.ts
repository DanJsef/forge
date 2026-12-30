import type { ConversationEntry, MessageOrigin, ReportReceipt } from '../generated/orchestration';

/** Messages to the agent are the operator's unless `origin` says Forge sent them. */
export function conversationFixture(
  id: string,
  kind: string,
  text: string,
  completed = true,
  origin: MessageOrigin | null = kind === 'user' || kind === 'submitted_input' ? 'operator' : null,
): ConversationEntry {
  return {
    id,
    kind,
    origin,
    text,
    completed,
    outcome: null,
    blocks: ['assistant', 'user', 'submitted_input'].includes(kind) ? [{ type: 'text', text }] : [],
  };
}

/** The message in which the agent made a report, matched to its receipt by the tool call. */
export function reportFixture({ tool_call_id, report }: ReportReceipt): ConversationEntry {
  return {
    ...conversationFixture(`${tool_call_id}-message`, 'assistant', ''),
    blocks: [
      {
        type: 'toolCall',
        id: tool_call_id,
        name: 'forge_report_result',
        arguments: JSON.stringify(report),
        status: 'success',
        output: 'Report received.',
        error: null,
      },
    ],
  };
}

export function toolConversationFixture(id: string, text: string, step: number): ConversationEntry {
  return {
    ...conversationFixture(id, 'assistant', text, step === 2),
    blocks: [
      { type: 'text', text },
      { type: 'thinking', thinking: 'Fixture supplied thinking: compare both paths 猫.' },
      {
        type: 'toolCall',
        id: 'ridge-read',
        name: 'read',
        arguments: '{"path":"ridge.md"}',
        status: step === 2 ? 'success' : 'running',
        output: step
          ? JSON.stringify({
              content: [{ type: 'text', text: step === 2 ? 'Ridge inspected; fixture only.' : 'Reading ridge 猫…' }],
            })
          : '',
        error: null,
      },
      {
        type: 'toolCall',
        id: 'valley-read',
        name: 'read',
        arguments: '{"path":"valley.md"}',
        status: step === 2 ? 'error' : 'running',
        output:
          step === 2
            ? JSON.stringify({
                content: [
                  {
                    type: 'text',
                    text: `Valley map unavailable\nFull fixture diagnostic: no file or process was accessed.\n<script>untrusted content</script>\n${'retained-token-'.repeat(60)}\nRecorded fifth line 猫\nRecorded sixth line\nHidden seventh line\nFinal retained line`,
                  },
                ],
              })
            : '',
        error: step === 2 ? 'Valley map unavailable' : null,
      },
      { type: 'text', text: 'Tool activity is illustrative, not acceptance evidence.' },
    ],
  };
}
