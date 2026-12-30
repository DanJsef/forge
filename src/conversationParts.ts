import type { ConversationEntry, ReportReceipt } from './generated/orchestration';
import { toolKind, type RecordedToolCall } from './toolCalls';

/** `ended` marks a call in a response that was cut off, so it no longer runs whatever its status says. */
export type ShownCall = { type: 'call'; key: string; call: RecordedToolCall; ended: boolean };
export type ConversationPart =
  | { type: 'text'; key: string; text: string }
  | { type: 'thinking'; key: string; thinking: string }
  | { type: 'report'; key: string; receipt: ReportReceipt }
  | ShownCall
  /**
   * Consecutive calls shown as one line, and every message they came from. `commands` holds successful commands, or a
   * single command of any status, which shows without a line.
   */
  | { type: 'fold'; key: string; calls: ShownCall[]; entryIds: string[]; commands: boolean };
type Fold = Extract<ConversationPart, { type: 'fold' }>;

/**
 * What each agent message shows, in recorded order. Calls that fold join the line before them, also when an earlier
 * message holds it, because agents send most calls as messages of their own.
 */
export function conversationParts(
  entries: ConversationEntry[],
  reports: ReportReceipt[],
): Map<string, ConversationPart[]> {
  const shown = new Map<string, ConversationPart[]>();
  let fold: Fold | undefined;
  const endFold = () => {
    fold = undefined;
  };
  for (const entry of entries) {
    if (entry.kind !== 'assistant') {
      // Lifecycle events are not on screen, so they do not part the calls around them.
      if (['user', 'submitted_input', 'command_output'].includes(entry.kind)) endFold();
      continue;
    }
    const parts: ConversationPart[] = [];
    shown.set(entry.id, parts);
    entry.blocks.forEach((block, index) => {
      const key = block.type === 'toolCall' ? block.id : `${entry.id}/${index}`;
      const receipt = block.type === 'toolCall' && reports.find((report) => report.tool_call_id === block.id);
      if (receipt) {
        parts.push({ type: 'report', key, receipt });
        endFold();
        return;
      }
      if (block.type === 'text') {
        if (!block.text.trim()) return;
        parts.push({ type: 'text', key, text: block.text });
        endFold();
        return;
      }
      if (block.type === 'thinking') {
        if (!block.thinking.trim()) return;
        parts.push({ type: 'thinking', key, thinking: block.thinking });
        endFold();
        return;
      }
      const shownCall: ShownCall = { type: 'call', key, call: block, ended: !!entry.outcome };
      const kind = toolKind(block);
      if (kind === 'edit' || kind === 'write') {
        parts.push(shownCall);
        endFold();
        return;
      }
      const commands = kind === 'command';
      const alone = commands && block.status !== 'success';
      if (!fold || fold.commands !== commands || alone) {
        fold = { type: 'fold', key, calls: [], entryIds: [], commands };
        parts.push(fold);
      }
      fold.calls.push(shownCall);
      if (!fold.entryIds.includes(entry.id)) fold.entryIds.push(entry.id);
      if (alone) endFold();
    });
    // The note that a response was cut off stands between it and what follows.
    if (entry.outcome) endFold();
  }
  return shown;
}
