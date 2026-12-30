import type { AssignmentSnapshot } from './generated/orchestration';
import { callTarget, skillLabel, toolKind, type RecordedToolCall } from './toolCalls';

const doing = {
  edit: ['Editing', 'a file'],
  write: ['Writing', 'a file'],
  command: ['Running', 'a command'],
  read: ['Reading', 'a file'],
  search: ['Searching for', 'text'],
} as const;

function describeCall(block: RecordedToolCall): string {
  const kind = toolKind(block);
  if (kind === 'other') return `Using ${block.name || 'a tool'}`;
  if (kind === 'skill') return `Loading ${skillLabel(callTarget(block))}`;
  const [verb, unnamed] = doing[kind];
  // Arguments may still be streaming.
  return `${verb} ${callTarget(block).split('\n')[0] || unnamed}`;
}

/** What a working run is doing now: its agent's running call or thinking, else what Forge says about the run. */
export function currentActivity({ settled, activity, conversation }: AssignmentSnapshot): string {
  const last = conversation.at(-1);
  if (!settled && last?.kind === 'assistant' && !last.outcome) {
    const call = last.blocks
      .filter((block): block is RecordedToolCall => block.type === 'toolCall' && block.status === 'running')
      .at(-1);
    if (call) return describeCall(call);
    if (!last.completed && last.blocks.at(-1)?.type === 'thinking') return 'Thinking';
  }
  // A single word is a session event's label, such as "tool_started"; Forge's own activities are phrases.
  return /^\w*$/.test(activity) ? 'Working' : activity[0].toUpperCase() + activity.slice(1);
}
