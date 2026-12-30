import type { ConversationBlock, ToolStatus } from './generated/orchestration';

export type RecordedToolCall = Extract<ConversationBlock, { type: 'toolCall' }>;

export type ToolCall = {
  kind: 'edit' | 'write' | 'command' | 'read' | 'search' | 'skill' | 'other';
  /** The command, file, search or skill the call was about; empty while its arguments are incomplete. */
  target: string;
  /** Lines marked `+`, `-` or a space. A recorded diff may also number its lines; a computed one never does. */
  diff: string;
  /** What the call returned, ending with its error when the output does not hold it. */
  output: string;
  status: ToolStatus;
};

const kinds = new Map<string, ToolCall['kind']>([
  ['edit', 'edit'],
  ['multiedit', 'edit'],
  ['write', 'write'],
  ['bash', 'command'],
  ['read', 'read'],
  ['grep', 'search'],
  ['glob', 'search'],
  ['find', 'search'],
  ['skill', 'skill'],
]);

/** Pi loads a skill by reading its `SKILL.md`, which its folder names. */
const skillFile = /([^/]*[^/.])\/SKILL\.md$/;

export const toolKind = (call: Pick<RecordedToolCall, 'name' | 'arguments'>): ToolCall['kind'] => {
  const kind = kinds.get(call.name.toLowerCase()) ?? 'other';
  return kind === 'read' && skillFile.test(targetOf(kind, recordedObject(call.arguments))) ? 'skill' : kind;
};

export const skillLabel = (name: string) => (name ? `skill ${name}` : 'a skill');

/** What a call is about, without reading its output, which may be a whole file. */
export const callTarget = (call: RecordedToolCall): string => targetOf(toolKind(call), recordedObject(call.arguments));

/** Reads what a recorded call did, whichever runtime made it. Arguments may be cut short while a call streams. */
export function readToolCall({ name, arguments: recorded, output, status, error }: RecordedToolCall): ToolCall {
  const kind = toolKind({ name, arguments: recorded });
  const args = recordedObject(recorded);
  const result = piResult(output);
  const recordedDiff = kind === 'edit' || kind === 'write' ? text(asObject(result.details), 'diff') : '';
  const returned = Array.isArray(result.content) ? result.content.map(contentText).join('\n') : output;
  return {
    kind,
    target: targetOf(kind, args),
    diff: recordedDiff || computedDiff(kind, args),
    output: error && !returned.includes(error) ? [returned, error].filter(Boolean).join('\n') : returned,
    status,
  };
}

export function recordedObject(json: string): Record<string, unknown> {
  return asObject(parsed(json));
}

function parsed(json: string): unknown {
  try {
    return JSON.parse(json);
  } catch {
    return undefined;
  }
}

function asObject(value: unknown): Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value) ? (value as Record<string, unknown>) : {};
}

/** The first of these arguments that holds text. */
function text(args: Record<string, unknown>, ...keys: string[]): string {
  return keys.map((key) => args[key]).find((value): value is string => typeof value === 'string' && value !== '') ?? '';
}

function targetOf(kind: ToolCall['kind'], args: Record<string, unknown>): string {
  const path = text(args, 'path', 'file_path');
  if (kind === 'command') return text(args, 'command');
  if (kind === 'skill') return text(args, 'skill') || (skillFile.exec(path)?.[1] ?? '');
  if (kind !== 'search') return path;
  const pattern = text(args, 'pattern');
  const where = [path, text(args, 'glob')].filter(Boolean).join(' ');
  return pattern && where ? `${pattern} in ${where}` : pattern;
}

// The fields of Pi's AgentToolResult.
const piResultKeys = ['content', 'details', 'structuredContent', 'usage', 'isError', 'terminate'];

/** Pi keeps its whole result envelope; Claude Code's output is already text, which may itself be JSON. */
function piResult(output: string): Record<string, unknown> {
  const result = recordedObject(output);
  return Object.keys(result).every((key) => piResultKeys.includes(key)) ? result : {};
}

function contentText(item: unknown): string {
  const content = asObject(item);
  if (content.type === 'text' && typeof content.text === 'string') return content.text;
  return typeof content.type === 'string' ? `[Nontext content: ${content.type}]` : '[Nontext content]';
}

function computedDiff(kind: ToolCall['kind'], args: Record<string, unknown>): string {
  if (kind === 'write') return lineDiff('', text(args, 'content'));
  if (kind !== 'edit') return '';
  // Models also send Pi's edits as JSON text or as a single object.
  const sent = typeof args.edits === 'string' ? parsed(args.edits) : args.edits;
  return [...(Array.isArray(sent) ? sent : [sent]), args]
    .map(asObject)
    .map((edit) => lineDiff(text(edit, 'oldText', 'old_string'), text(edit, 'newText', 'new_string')))
    .filter(Boolean)
    .join('\n ...\n');
}

/** A final newline ends the last line; it does not start another. */
export function linesOf(value: string): string[] {
  return value ? value.replace(/\r?\n$/, '').split(/\r?\n/) : [];
}

function lineDiff(before: string, after: string): string {
  const old = linesOf(before);
  const next = linesOf(after);
  let start = 0;
  while (start < old.length && start < next.length && old[start] === next[start]) start++;
  let end = 0;
  while (end < Math.min(old.length, next.length) - start && old.at(-1 - end) === next.at(-1 - end)) end++;
  return [
    ...old.slice(0, start).map((line) => ` ${line}`),
    ...changedLines(old.slice(start, old.length - end), next.slice(start, next.length - end)),
    ...old.slice(old.length - end).map((line) => ` ${line}`),
  ].join('\n');
}

/** Longest common subsequence, so unchanged lines stay in place between the changed ones. */
function changedLines(old: string[], next: string[]): string[] {
  // shortcut: past a million line pairs everything reads as replaced, use a linear-space diff if such edits turn up.
  if (old.length * next.length > 1_000_000)
    return [...old.map((line) => `-${line}`), ...next.map((line) => `+${line}`)];
  const common = Array.from({ length: old.length + 1 }, () => new Array<number>(next.length + 1).fill(0));
  for (let i = old.length - 1; i >= 0; i--)
    for (let j = next.length - 1; j >= 0; j--)
      common[i][j] = old[i] === next[j] ? common[i + 1][j + 1] + 1 : Math.max(common[i + 1][j], common[i][j + 1]);
  const lines: string[] = [];
  let i = 0;
  let j = 0;
  while (i < old.length || j < next.length) {
    if (i < old.length && j < next.length && old[i] === next[j]) {
      lines.push(` ${old[i++]}`);
      j++;
    } else if (i < old.length && (j === next.length || common[i + 1][j] >= common[i][j + 1]))
      lines.push(`-${old[i++]}`);
    else lines.push(`+${next[j++]}`);
  }
  return lines;
}
