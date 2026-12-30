import type { ConversationPart, ShownCall } from './conversationParts';
import { Icon } from './Icon';
import { callState, CallStatus, PlainText, ToolBlock, useToolCall } from './ToolBlock';
import { callTarget, recordedObject, skillLabel, toolKind } from './toolCalls';
import type { Expanded } from './useExpanded';

type Fold = Extract<ConversationPart, { type: 'fold' }>;

/** "Read 2 files, searched the code": what the calls looked at. */
function summary(calls: ShownCall[]) {
  const made = calls.map(({ call }) => call);
  const files = new Set<string>();
  let unnamed = 0;
  for (const call of made)
    if (toolKind(call) === 'read') {
      const target = callTarget(call);
      if (target) files.add(target);
      else unnamed++;
    }
  const read = files.size + unnamed;
  const others = new Set(made.filter((call) => toolKind(call) === 'other').map(({ name }) => name || 'a tool'));
  const loaded = made.filter((call) => toolKind(call) === 'skill').map(callTarget);
  const skills = [...new Set(loaded.filter(Boolean))];
  const line = [
    read === 1 && `read ${[...files][0]?.split('/').at(-1) || 'a file'}`,
    read > 1 && `read ${read} files`,
    made.some((call) => toolKind(call) === 'search') && 'searched the code',
    skills.length > 0 && `loaded ${skills.length > 1 ? 'skills' : 'skill'} ${skills.join(', ')}`,
    loaded.includes('') && 'loaded a skill',
    others.size > 0 && `used ${[...others].join(', ')}`,
  ]
    .filter(Boolean)
    .join(', ');
  return line[0].toUpperCase() + line.slice(1);
}

/** One call in an open line, which opens to everything recorded of it. A call alone is open with its line. */
function Call({ item, live, alone, expanded }: { item: ShownCall; live: boolean; alone: boolean; expanded: Expanded }) {
  const call = useToolCall(item.call);
  const args = recordedObject(item.call.arguments);
  const range = ['offset', 'limit'].filter((key) => typeof args[key] === 'number').map((key) => `${key} ${args[key]}`);
  const state = callState(call.status, live && !item.ended);
  const title = {
    read: ['Read', call.target || 'a file'],
    search: ['Searched for', call.target || 'text'],
    skill: ['Loaded', skillLabel(call.target)],
    other: ['Used', item.call.name || 'a tool'],
  }[call.kind as 'read' | 'search' | 'skill' | 'other'].join(' ');
  const open = alone || expanded.isOpen(item.key);
  const what = [title, ...(call.kind === 'read' ? range : [])].join(' · ');
  // The line names a skill or an unknown tool in full, but only the end of a file's path and nothing of a search.
  const namedByLine = call.kind === 'skill' || call.kind === 'other';
  const status = <CallStatus state={state} />;
  return (
    <>
      {!alone && (
        <button className="quiet-action" aria-expanded={open} onClick={() => expanded.toggle(item.key)}>
          <span>{what}</span>
          {state !== 'success' && ' '}
          {status}
        </button>
      )}
      {alone && !(namedByLine && state === 'success') && (
        <p className="tool-call">
          {!namedByLine && <span>{what}</span>}
          {status}
        </p>
      )}
      {open && (
        <>
          {/* Arguments its line does not say: those of a skill or an unknown tool, or ones Forge could not read. */}
          {(namedByLine || !call.target) && item.call.arguments && (
            <PlainText label="Arguments" text={item.call.arguments} />
          )}
          <PlainText label="Output" text={call.output || (state === 'running' ? 'No output yet' : 'No output')} />
        </>
      )}
    </>
  );
}

/** Reads, searches, skills and unknown tools, or successful commands, as one line, which opens to its calls. */
export function ToolFold({
  fold: { calls, entryIds, commands },
  live,
  expanded,
}: {
  fold: Fold;
  live: boolean;
  expanded: Expanded;
}) {
  const keys = calls.map(({ key }) => key);
  const line = commands ? `Ran ${calls.length} commands` : summary(calls);
  const failed = calls.filter(({ call }) => call.status === 'error').length;
  // The line has its own keys, apart from those of the calls in it.
  const lineKeys = keys.map((key) => `${key}/line`);
  // A command alone shows without a line, in the place it keeps once others join it.
  const alone = calls.length === 1;
  const bare = commands && alone;
  const open = bare || expanded.isOpen(...lineKeys);
  /** What is expanded in a command alone keeps the line open that it later folds into. */
  const block: Expanded = {
    ...expanded,
    toggle: (key) => {
      if (bare && expanded.isOpen(key) === expanded.isOpen(`${key}/line`)) expanded.toggle(`${key}/line`);
      expanded.toggle(key);
    },
  };
  /** Opening the line of a call alone opens the call, which stays open once others join it. */
  const toggleLine = () => {
    if (alone && expanded.isOpen(keys[0]) === open) expanded.toggle(keys[0]);
    expanded.toggle(...lineKeys);
  };
  return (
    <div className="tool-fold" data-folded={JSON.stringify(entryIds)} data-calls={JSON.stringify(keys)}>
      {!bare && (
        <button className="quiet-action" aria-expanded={open} onClick={toggleLine}>
          <Icon name="chevron" />
          <span>
            {line}
            {failed > 0 && (
              <>
                {' · '}
                <span className="danger-text">{failed} failed</span>
              </>
            )}
          </span>
        </button>
      )}
      {open && (
        <ul aria-label={bare ? undefined : line}>
          {calls.map((item) => (
            <li key={item.key} className="dense" data-call={item.key}>
              {commands ? (
                <ToolBlock id={item.key} block={item.call} live={live && !item.ended} expanded={block} />
              ) : (
                <Call item={item} live={live} alone={alone} expanded={expanded} />
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
