import { Fragment, useEffect, useEffectEvent, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { ForgeApi, WorkGroupsApi } from './api';
import type {
  AssignmentChanges,
  AssignmentPage,
  AssignmentSnapshot,
  AssignmentTarget,
  ObservedCandidate,
} from './generated/orchestration';
import { MarkdownPreview } from './MarkdownPreview';
import { AgentMessage, Instructions, OutcomeChoice, RunReport, SentMessage } from './ConversationMessage';
import { Icon } from './Icon';
import { errorMessage } from './errorMessage';
import { conversationParts, type ConversationPart } from './conversationParts';
import { parsePatch } from './git/patch';
import { CommandBlock, PatchBlock, ToolBlock } from './ToolBlock';
import { Thought } from './Thought';
import { ToolFold } from './ToolFold';
import { useExpanded, type Expanded } from './useExpanded';
import { ConversationSkeleton, Skeleton, SkeletonLine, SkeletonRow } from './Skeleton';

export const inspectorViews = ['Conversation', 'Changes'] as const;
export type InspectorView = (typeof inspectorViews)[number];

/** Whether a scroller stands at its end, give or take a line. */
const atEnd = (node: HTMLElement) => node.scrollHeight - node.clientHeight - node.scrollTop <= 24;

/** Where a message stands. One whose calls joined a line of an earlier message stands at that line. */
function placeOf(panel: HTMLElement, id: string) {
  return (
    Array.from(panel.querySelectorAll<HTMLElement>('[data-folded]')).find((line) =>
      (JSON.parse(line.dataset.folded!) as string[]).includes(id),
    ) ??
    Array.from(panel.querySelectorAll<HTMLElement>('article[data-message-id]')).find(
      (article) => article.dataset.messageId === id,
    )
  );
}

/** What takes the focus of a call that moved: its block's first control, or the line it folded into. */
function callControl(panel: HTMLElement, id: string) {
  const fold = Array.from(panel.querySelectorAll<HTMLElement>('[data-calls]')).find((line) =>
    (JSON.parse(line.dataset.calls!) as string[]).includes(id),
  );
  const call = Array.from(fold?.querySelectorAll<HTMLElement>('[data-call]') ?? []).find(
    (item) => item.dataset.call === id,
  );
  return (call ?? fold)?.querySelector<HTMLElement>('button, pre');
}

export function InspectorViews({
  api,
  markdownApi,
  target,
  assignment,
  page,
  onOffset,
  loading,
  historyFailure,
  onRetry,
  activity,
  starting,
  view,
}: {
  api: Pick<WorkGroupsApi, 'assignmentChanges'>;
  markdownApi: Pick<ForgeApi, 'openExternalUrl'>;
  target: AssignmentTarget;
  assignment: AssignmentSnapshot;
  page: AssignmentPage | undefined;
  onOffset: (offset: number) => void;
  loading: boolean;
  historyFailure: string | undefined;
  onRetry: () => void;
  /** What the run is doing now, while it works. */
  activity?: string;
  starting: boolean;
  view: InspectorView;
}) {
  const panel = useRef<HTMLElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const following = useRef(true);
  const jumpOwnsScroll = useRef(false);
  const anchor = useRef<{ id: string; top: number } | undefined>(undefined);
  const lastTop = useRef(0);
  const [atLatest, setAtLatest] = useState(true);
  function rememberAnchor() {
    const node = panel.current;
    if (!node) return;
    const top = node.getBoundingClientRect().top;
    const visible = Array.from(node.querySelectorAll<HTMLElement>('article[data-message-id]')).find(
      (article) => article.getBoundingClientRect().bottom > top,
    );
    const id = visible?.dataset.messageId;
    anchor.current = id ? { id, top: placeOf(node, id)!.getBoundingClientRect().top - top } : undefined;
    lastTop.current = node.scrollTop;
  }
  function restorePosition() {
    const node = panel.current;
    if (!node || view !== 'Conversation') return;
    if (following.current) node.scrollTop = node.scrollHeight;
    else if (anchor.current) {
      const place = placeOf(node, anchor.current.id);
      if (place)
        node.scrollTop += place.getBoundingClientRect().top - node.getBoundingClientRect().top - anchor.current.top;
    }
    rememberAnchor();
  }
  useLayoutEffect(() => {
    /* eslint-disable react-hooks/set-state-in-effect -- a new target resets the scroll-follow refs and the indicator together, before paint. */
    following.current = true;
    jumpOwnsScroll.current = false;
    anchor.current = undefined;
    setAtLatest(true);
    /* eslint-enable react-hooks/set-state-in-effect */
  }, [target.group_id, target.assignment_id]);
  useLayoutEffect(restorePosition, [page, view]);
  const focusedCall = useRef<string>(undefined);
  useLayoutEffect(() => {
    // A command that joins another one's line is built anew there, which drops the focus it had.
    if (panel.current && focusedCall.current && document.activeElement === document.body)
      callControl(panel.current, focusedCall.current)?.focus({ preventScroll: true });
  }, [page]);
  const restoreOnResize = useEffectEvent(restorePosition);
  useEffect(() => {
    if (!content.current || typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(() => restoreOnResize());
    observer.observe(content.current);
    if (panel.current) observer.observe(panel.current);
    return () => observer.disconnect();
  }, [view]);
  function jumpToLatest() {
    // The button goes away, so the conversation takes the focus; taking it also releases the jump, so it comes first.
    panel.current?.focus({ preventScroll: true });
    jumpOwnsScroll.current = true;
    following.current = true;
    setAtLatest(true);
    restorePosition();
  }
  function showEarlier(offset: number) {
    // What is on screen stays there while the earlier messages join above it. The button may go away with them.
    panel.current?.focus({ preventScroll: true });
    rememberAnchor();
    following.current = false;
    onOffset(Math.max(0, offset - 50));
  }
  useLayoutEffect(() => {
    const node = panel.current;
    if (!node || view !== 'Conversation') return;
    following.current = atEnd(node);
    setAtLatest(following.current);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- only earlier messages move the end this way.
  }, [page?.offset]);
  const expanded = useExpanded(target.assignment_id);
  useLayoutEffect(() => {
    const node = panel.current;
    if (!node || view !== 'Conversation') return;
    // What the operator opens stays where it is, also at the end of the conversation.
    following.current = atEnd(node);
    setAtLatest(following.current);
    rememberAnchor();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- only expanding moves the end this way.
  }, [expanded.open]);
  const entries = page?.assignment.conversation ?? [];
  const parts = useMemo(
    () => conversationParts(page?.assignment.conversation ?? [], assignment.report_history),
    [page, assignment.report_history],
  );
  const live = assignment.root === 'owned';
  const total = page?.total ?? 0;
  // Read with the shown messages, so the choice keeps its place among them.
  const { operator_choice: choice, steering_messages: sent = [] } = page?.assignment ?? {};
  const afterChoice = choice && sent.find(({ revision }) => revision > choice.input_revision)?.id;
  return (
    <>
      {view === 'Conversation' && historyFailure && (
        <div className="conversation-controls">
          <span role="alert">{historyFailure}</span>
          <button className="secondary-button" onClick={onRetry}>
            Retry history
          </button>
        </div>
      )}
      {view === 'Conversation' && !historyFailure && !page && (
        <div className="conversation-controls">
          <ConversationSkeleton />
        </div>
      )}
      <div className="inspector-stage">
        <section
          ref={panel}
          className="inspector-content"
          aria-label={view}
          tabIndex={0}
          onFocusCapture={(event) => {
            jumpOwnsScroll.current = false;
            focusedCall.current = event.target.closest<HTMLElement>('[data-call]')?.dataset.call;
          }}
          onBlurCapture={() => {
            focusedCall.current = undefined;
          }}
          onWheel={() => {
            jumpOwnsScroll.current = false;
          }}
          onTouchStart={() => {
            jumpOwnsScroll.current = false;
          }}
          onPointerDown={() => {
            jumpOwnsScroll.current = false;
          }}
          onKeyDown={(event) => {
            if (['Home', 'End', 'PageUp', 'PageDown', 'ArrowUp', 'ArrowDown', ' '].includes(event.key))
              jumpOwnsScroll.current = false;
          }}
          onScroll={() => {
            const node = panel.current;
            if (!node || view !== 'Conversation') return;
            // Native keyboard scrolling can keep moving after Jump; only fresh user intent may revoke it.
            if (jumpOwnsScroll.current) {
              restorePosition();
              return;
            }
            // Forge's own scroll, reported late; the resize observer handles what grew since.
            const moved = node.scrollTop !== lastTop.current;
            if (following.current && !moved) return;
            const upward = node.scrollTop < lastTop.current;
            following.current = atEnd(node);
            setAtLatest(following.current);
            if (moved) rememberAnchor();
            if (upward && node.scrollTop < 120 && page && page.offset > 0 && !loading && !historyFailure)
              onOffset(Math.max(0, page.offset - 50));
          }}
        >
          <div ref={content}>
            {view === 'Conversation' && (
              <>
                {/* Folded messages can leave nothing to scroll, so scrolling is not the only way to earlier ones. */}
                {page && page.offset > 0 && !historyFailure && (
                  <button className="quiet-action conversation-earlier" onClick={() => showEarlier(page.offset)}>
                    Show earlier messages
                  </button>
                )}
                {total === 0 && page && !activity && <p className="empty-state">No messages yet</p>}
                {entries.map((entry, index) => {
                  // A command step's output stands in for its conversation.
                  if (entry.kind === 'command_output')
                    return (
                      <article className="chat-message" data-message-id={entry.id} key={entry.id} aria-label="Command">
                        <CommandBlock
                          command={assignment.command ?? ''}
                          output={entry.text}
                          state={assignment.command_end ?? 'running'}
                          open={expanded.isOpen(entry.id)}
                          onToggle={() => expanded.toggle(entry.id)}
                        />
                      </article>
                    );
                  if (entry.kind === 'assistant') {
                    const shown = parts.get(entry.id) ?? [];
                    // Its calls joined the line of an earlier message.
                    if (!shown.length && !entry.outcome && entry.blocks.some(({ type }) => type !== 'text'))
                      return null;
                    return (
                      <AgentMessage key={entry.id} entry={entry}>
                        {shown.map((part) => (
                          <ConversationContent
                            key={part.key}
                            part={part}
                            live={live}
                            expanded={expanded}
                            markdownApi={markdownApi}
                          />
                        ))}
                      </AgentMessage>
                    );
                  }
                  if (!['user', 'submitted_input'].includes(entry.kind)) return null;
                  if (page?.offset === 0 && index === 0 && entry.origin === 'forge')
                    return <Instructions key={entry.id} id={entry.id} text={entry.text} />;
                  return (
                    <Fragment key={entry.id}>
                      {choice && entry.id === afterChoice && <OutcomeChoice report={choice.report} />}
                      <SentMessage
                        entry={entry}
                        steering={assignment.steering_messages.find((sent) => sent.id === entry.id)}
                      />
                    </Fragment>
                  );
                })}
              </>
            )}
            {view === 'Conversation' && choice && !afterChoice && <OutcomeChoice report={choice.report} />}
            {view === 'Conversation' && activity && (
              <p
                className="loading"
                role={starting ? 'status' : 'group'}
                aria-label={starting ? 'Startup progress' : 'Current activity'}
              >
                {activity}
              </p>
            )}
            {view === 'Changes' && (
              <ExactChanges api={api} target={target} commits={assignment.result?.observed_git} expanded={expanded} />
            )}
          </div>
        </section>
        {view === 'Conversation' && !atLatest && (
          <button className="secondary-button conversation-latest" aria-label="Jump to latest" onClick={jumpToLatest}>
            <Icon name="arrow-down" /> Latest
          </button>
        )}
      </div>
    </>
  );
}

/** Opening Changes reads afresh; an answer shows only for the assignment and commits it was read for. */
function ExactChanges({
  api,
  target,
  commits,
  expanded,
}: {
  api: Pick<WorkGroupsApi, 'assignmentChanges'>;
  target: AssignmentTarget;
  commits: ObservedCandidate | null | undefined;
  expanded: Expanded;
}) {
  const readKey = `${target.group_id}\n${target.assignment_id}\n${commits?.base}\n${commits?.head}`;
  const [read, setRead] = useState<{ key: string; changes?: AssignmentChanges; failure?: string }>();
  const { changes, failure } = read?.key === readKey ? read : {};
  const files = useMemo(() => parsePatch(changes?.patch ?? ''), [changes?.patch]);
  useEffect(() => {
    let current = true;
    api.assignmentChanges(target).then(
      (value) => {
        if (current && value.group_id === target.group_id && value.assignment_id === target.assignment_id)
          setRead({ key: readKey, changes: value });
      },
      (error) => {
        if (current)
          setRead({
            key: readKey,
            failure: errorMessage(error, 'The changes could not be read.'),
          });
      },
    );
    return () => {
      current = false;
    };
  }, [api, target, readKey]);
  return (
    <>
      {failure && <p role="status">{failure}</p>}
      {!changes && !failure && (
        <Skeleton label="Loading exact changes">
          <SkeletonLine width="50%" />
          <SkeletonRow>
            <SkeletonLine width="40%" tall />
            <SkeletonLine width="48px" />
          </SkeletonRow>
          <SkeletonRow>
            <SkeletonLine width="32%" tall />
            <SkeletonLine width="48px" />
          </SkeletonRow>
        </Skeleton>
      )}
      {changes && (
        <>
          <p>
            Base <code>{changes.base}</code> → Head <code>{changes.head}</code>
          </p>
          {files.length === 0 && <p className="empty-state">No committed changes</p>}
          {files.map((file, index) => (
            <PatchBlock
              key={`${index}/${file.name}`}
              id={`changes/${index}/${file.name}`}
              file={file}
              expanded={expanded}
            />
          ))}
        </>
      )}
    </>
  );
}

function ConversationContent({
  part,
  live,
  expanded,
  markdownApi,
}: {
  part: ConversationPart;
  live: boolean;
  expanded: Expanded;
  markdownApi: Pick<ForgeApi, 'openExternalUrl'>;
}) {
  switch (part.type) {
    case 'text':
      return <MarkdownPreview source={part.text} api={markdownApi} />;
    case 'thinking':
      return <Thought id={part.key} text={part.thinking} expanded={expanded} markdownApi={markdownApi} />;
    case 'report':
      return (
        <RunReport report={part.receipt.report} superseded={!!part.receipt.invalidated} markdownApi={markdownApi} />
      );
    case 'call':
      return <ToolBlock id={part.key} block={part.call} live={live && !part.ended} expanded={expanded} />;
    case 'fold':
      return <ToolFold fold={part} live={live} expanded={expanded} />;
  }
}
