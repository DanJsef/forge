import { useLayoutEffect, useMemo, useRef, type ReactNode, type RefObject } from 'react';
import type { PatchFile } from './git/patch';
import type { ToolStatus } from './generated/orchestration';
import { linesOf, readToolCall, type RecordedToolCall } from './toolCalls';
import type { Expanded } from './useExpanded';

const diffLimit = 14;
const outputLimit = 6;
const failedLimit = 20;
const lineLimit = 300;

/** A call the run left behind when it ended is stopped, whatever was last recorded. */
export type CallState = ToolStatus | 'stopped';
export const callState = (status: ToolStatus, live: boolean): CallState =>
  status === 'running' && !live ? 'stopped' : status;

export function CallStatus({ state }: { state: CallState }) {
  if (state === 'running') return <span className="loading">Running</span>;
  if (state === 'error') return <span className="chip danger">Failed</span>;
  if (state === 'stopped') return <span className="chip">Stopped</span>;
  return null;
}

/** Re-reads a call only when what it recorded changed; every update of a run sends all its calls anew. */
export function useToolCall({ id, name, arguments: args, status, output, error }: RecordedToolCall) {
  return useMemo(
    () => readToolCall({ type: 'toolCall', id, name, arguments: args, status, output, error }),
    [id, name, args, status, output, error],
  );
}

const cutLine = (line: string) => (line.length > lineLimit ? `${line.slice(0, lineLimit)}…` : line);
const count = (lines: number, which: string) => `Show ${lines} ${which} ${lines === 1 ? 'line' : 'lines'}`;

function Block({ name, title, children }: { name: string; title: ReactNode; children?: ReactNode }) {
  return (
    <section className="tool-block dense" aria-label={name}>
      <header>{title}</header>
      {children}
    </section>
  );
}

/** The button that shows the rest of `target`, which takes the focus when an update leaves nothing to show. */
export function More({
  cut,
  label,
  open,
  onToggle,
  target,
}: {
  cut: boolean;
  label: string;
  open: boolean;
  onToggle: () => void;
  target: RefObject<HTMLElement | null>;
}) {
  const focused = useRef(false);
  useLayoutEffect(() => {
    if (cut || !focused.current) return;
    focused.current = false;
    target.current?.focus();
  }, [cut, target]);
  if (!cut) return null;
  return (
    <button
      className="quiet-action"
      aria-expanded={open}
      onClick={onToggle}
      onFocus={() => {
        focused.current = true;
      }}
      onBlur={() => {
        focused.current = false;
      }}
    >
      {open ? 'Show less' : label}
    </button>
  );
}

/** Recorded text, never rendered as Markdown or HTML. */
export function PlainText({
  label,
  text,
  target,
}: {
  label: string;
  text: string;
  target?: RefObject<HTMLPreElement | null>;
}) {
  return (
    <pre ref={target} className="tool-output" role="group" aria-label={label} tabIndex={0}>
      {text}
    </pre>
  );
}

/** The end of an output, with the lines before it on request. `cut` says that something beside it is cut too. */
function Output({
  output,
  failed,
  cut = false,
  open,
  onToggle,
}: {
  output: string;
  failed: boolean;
  cut?: boolean;
  open: boolean;
  onToggle: () => void;
}) {
  const target = useRef<HTMLPreElement>(null);
  const lines = linesOf(output);
  const end = lines.slice(failed ? -failedLimit : -outputLimit);
  const hidden = lines.length - end.length;
  return (
    <>
      <More
        cut={cut || hidden > 0 || end.some((line) => line.length > lineLimit)}
        label={hidden ? count(hidden, 'earlier') : 'Show all'}
        open={open}
        onToggle={onToggle}
        target={target}
      />
      {lines.length > 0 && (
        <PlainText label="Output" text={(open ? lines : end.map(cutLine)).join('\n')} target={target} />
      )}
    </>
  );
}

/** A command as it was run, over the end of its output. */
export function CommandBlock({
  command,
  output,
  state,
  open,
  onToggle,
}: {
  command: string;
  output: string;
  state: CallState;
  open: boolean;
  onToggle: () => void;
}) {
  const [firstLine, ...rest] = linesOf(command);
  const first = cutLine(firstLine ?? '');
  return (
    <Block
      name={`Ran ${first || 'a command'}`}
      title={
        <>
          <h5>{open ? command : first || 'Command'}</h5>
          <CallStatus state={state} />
        </>
      }
    >
      <Output
        output={output}
        failed={state === 'error'}
        cut={rest.length > 0 || first !== (firstLine ?? '')}
        open={open}
        onToggle={onToggle}
      />
      {state === 'success' && !output && <p className="empty-state">No output</p>}
    </Block>
  );
}

const lineKinds: Record<string, string> = { '+': 'insert', '-': 'delete', '@': 'hunk' };
const kindOf = (line: string) => lineKinds[line[0]];
const isChange = (line: string) => line[0] === '+' || line[0] === '-';

/** A file and its diff, whose lines start with `+`, `-`, a space or, for a hunk's header, `@@`. */
function DiffBlock({
  verb,
  file,
  lines,
  state = 'success',
  open,
  onToggle,
  children,
}: {
  verb: string;
  file: string;
  lines: string[];
  state?: CallState;
  open: boolean;
  onToggle: () => void;
  children?: ReactNode;
}) {
  const target = useRef<HTMLPreElement>(null);
  const cut = lines.length > diffLimit;
  const start = Math.max(0, lines.findIndex(isChange) - 2);
  const shown = open || !cut ? lines : lines.slice(start, start + diffLimit);
  const added = lines.filter((line) => line[0] === '+').length;
  const removed = lines.filter((line) => line[0] === '-').length;
  return (
    <Block
      name={`${verb} ${file || 'a file'}`}
      title={
        <>
          <h5>{file || 'File'}</h5>
          {added > 0 && <span className="tool-added">+{added}</span>}
          {removed > 0 && <span className="tool-removed">−{removed}</span>}
          <CallStatus state={state} />
        </>
      }
    >
      {shown.length > 0 && (
        <pre ref={target} className="tool-diff" role="group" aria-label="Diff" tabIndex={0}>
          {shown.map((line, index) => (
            <span key={index} data-kind={kindOf(line)}>
              {line}
            </span>
          ))}
        </pre>
      )}
      <More
        cut={cut}
        label={count(lines.length - shown.length, 'more')}
        open={open}
        onToggle={onToggle}
        target={target}
      />
      {children}
    </Block>
  );
}

/** An edit, a new file or a command, shown where the agent made it. */
export function ToolBlock({
  id,
  block,
  live,
  expanded,
}: {
  id: string;
  block: RecordedToolCall;
  live: boolean;
  expanded: Expanded;
}) {
  const call = useToolCall(block);
  const state = callState(call.status, live);
  const failed = state === 'error';
  const outputId = `${id}/output`;
  if (call.kind === 'command')
    return (
      <CommandBlock
        command={call.target}
        output={call.output}
        state={state}
        open={expanded.isOpen(id)}
        onToggle={() => expanded.toggle(id)}
      />
    );
  return (
    <DiffBlock
      verb={call.kind === 'write' ? 'Wrote' : 'Edited'}
      file={call.target}
      lines={linesOf(call.diff)}
      state={state}
      open={expanded.isOpen(id)}
      onToggle={() => expanded.toggle(id)}
    >
      {/* A diff says what a call that worked did; its output only repeats that. */}
      {(failed || !call.diff) && (
        <Output
          output={call.output}
          failed={failed}
          open={expanded.isOpen(outputId)}
          onToggle={() => expanded.toggle(outputId)}
        />
      )}
    </DiffBlock>
  );
}

const signs = { insert: '+', delete: '-', context: ' ' };

/** One file of a run's committed changes. */
export function PatchBlock({ id, file, expanded }: { id: string; file: PatchFile; expanded: Expanded }) {
  const lines = file.hunks.flatMap((hunk) => [
    hunk.header,
    ...hunk.lines.map((line) => `${signs[line.kind]}${line.text}`),
  ]);
  const note = file.binary ? 'Binary file' : file.notes.join('\n') || (!lines.length && 'No changed lines');
  return (
    <DiffBlock
      verb="Changed"
      file={file.name}
      lines={lines}
      open={expanded.isOpen(id)}
      onToggle={() => expanded.toggle(id)}
    >
      {note && <p className="empty-state">{note}</p>}
    </DiffBlock>
  );
}
