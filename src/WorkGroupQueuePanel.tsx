import { useLayoutEffect, type KeyboardEvent, type MouseEvent, type Ref } from 'react';
import { useContextMenu } from './ContextMenu';
import type { QueueEntry, QueueSnapshot } from './generated/orchestration';
import { clock } from './answerWindow';
import { Icon } from './Icon';
import { Skeleton, SkeletonLine } from './Skeleton';
import { useQueueDrag } from './useQueueDrag';

/** A group whose answer window still runs, and the milliseconds left of it. */
export type Unanswered = { ref: string; left: number };

/** A paused, stopped or unreadable group, which takes a place until the operator resumes, continues or dismisses it. */
export type Resting = { ref: string; state: 'paused' | 'stopped' | 'unreadable' };

const listed = (words: string[], type: 'conjunction' | 'disjunction') =>
  new Intl.ListFormat('en-GB', { type }).format(words);

/** What the counted groups are doing, such as "working" or "working, paused or stopped". */
export function countedStates(counted: number, resting: Resting[]) {
  const states = (['paused', 'stopped', 'unreadable'] as const).filter((state) =>
    resting.some((group) => group.state === state),
  );
  return listed([...(counted > resting.length || !states.length ? ['working'] : []), ...states], 'disjunction');
}

/** Says what the queue starts next and when, naming the resting groups when they keep it from starting.
 * `unanswered` holds the soonest to stop counting first. */
function nextStart(
  { entries, limit, held_by }: QueueSnapshot,
  counted: number,
  unanswered: Unanswered[],
  resting: Resting[],
) {
  if (held_by)
    return `Held${held_by === 'forge' ? ' because Forge was reopened' : ''}: nothing new starts until you resume the queue.`;
  const starting = entries.find((entry) => entry.starting);
  if (starting) return `${starting.ticket_ref} is starting.`;
  const next = entries.find((entry) => !entry.reason);
  if (entries.length && !next) return 'No queued group can start. Fix or retry one.';
  // A stopped group's own ticket takes over its place.
  const others = resting.filter(({ ref, state }) => state !== 'stopped' || ref !== next?.ticket_ref);
  const mustFinish = counted - (resting.length - others.length) - limit + 1;
  const when =
    mustFinish > 1
      ? `when ${mustFinish} ${others.length ? 'places are free' : 'groups finish'}`
      : mustFinish === 1
        ? `when ${others.length ? 'a place is free' : 'a group finishes'}`
        : next
          ? 'next'
          : 'right away';
  // Room comes without a group finishing once this one stops counting, after those before it.
  const decisive = mustFinish > 0 ? unanswered[mustFinish - 1] : undefined;
  const orElse = decisive ? `, or in ${clock(decisive.left)} if ${decisive.ref} is still unanswered` : '';
  const names = listed(
    others.map(({ ref, state }) => `${ref} (${state})`),
    'conjunction',
  );
  const why = mustFinish > 0 && others.length ? ` ${names} still ${others.length > 1 ? 'take' : 'takes'} a place.` : '';
  const state = counted > limit ? 'Over the limit: ' : next ? '' : 'The queue is empty: ';
  return `${state}${next?.ticket_ref ?? 'a group you add'} starts ${when}${orElse}.${why}`;
}

function LimitStepper({ limit, onChange }: { limit: number; onChange(limit: number): void }) {
  const lowest = limit <= 1;
  return (
    <span className="stepper" role="group" aria-label="Work group limit">
      {/* aria-disabled keeps the focus on the button that reached 1. */}
      <button
        aria-label="Lower work group limit"
        aria-disabled={lowest || undefined}
        onClick={() => !lowest && onChange(limit - 1)}
      >
        <Icon name="minus" />
      </button>
      <span aria-live="polite">{limit}</span>
      <button aria-label="Raise work group limit" onClick={() => onChange(limit + 1)}>
        <Icon name="plus" />
      </button>
    </span>
  );
}

function QueueEntryRow({
  entry,
  position,
  workflow,
  onEdit,
  onRetry,
}: {
  entry: QueueEntry;
  position: number;
  /** Its workflow's name, when the project has more than one. */
  workflow?: string;
  /** Absent in an archived project, whose queue is fixed. */
  onEdit?(event: MouseEvent<HTMLButtonElement>): void;
  onRetry(): void;
}) {
  return (
    <div>
      <span className="group-card-meta">
        {position} · <code>{entry.ticket_ref}</code>
        {entry.starting && ' · Starting'}
      </span>
      <span>{entry.title}</span>
      {workflow && <small>Workflow: {workflow}</small>}
      {entry.reason && (
        <small>
          <span className="attention-label">Cannot start</span> {entry.reason}
        </small>
      )}
      {entry.reason && onEdit && (
        <span className="queue-entry-fixes">
          <button
            className="quiet-action"
            aria-label={`Edit ${entry.ticket_ref}`}
            disabled={entry.checking}
            onClick={onEdit}
          >
            Edit
          </button>
          {/* aria-disabled keeps the focus on Retry while the checks run. */}
          <button
            className="quiet-action"
            aria-label={`${entry.checking ? 'Checking' : 'Retry'} ${entry.ticket_ref}`}
            aria-disabled={entry.checking || undefined}
            onClick={() => !entry.checking && onRetry()}
          >
            {entry.checking ? 'Checking…' : 'Retry'}
          </button>
        </span>
      )}
    </div>
  );
}

export type QueueChanges = {
  /** Moves a queued ticket's entry before another ticket's, or to the end with null. */
  onMove(ref: string, before: string | null): void;
  /** `opener` gets the focus back. */
  onEdit(entry: QueueEntry, opener: HTMLButtonElement): void;
  onRemove(ref: string): void;
  /** Tries an entry that cannot start again. */
  onRetry(ref: string): void;
};

function QueueList({
  entries,
  workflows,
  archived,
  onMove,
  onEdit,
  onRemove,
  onRetry,
}: Pick<QueueSnapshot, 'entries' | 'workflows'> & { archived: boolean } & QueueChanges) {
  const { listRef, drag, start } = useQueueDrag(onMove);
  const { openBelow, menu } = useContextMenu();
  const order = entries.map((entry) => entry.ticket_ref).join();
  // Keep an entry moved from its focused grip in view.
  useLayoutEffect(() => {
    if (document.activeElement?.matches('.queue-grip'))
      document.activeElement.closest('li')?.scrollIntoView?.({ block: 'nearest' });
  }, [order]);
  function step(event: KeyboardEvent, index: number) {
    if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return;
    event.preventDefault();
    const { ticket_ref } = entries[index];
    if (event.key === 'ArrowUp' && index > 0) onMove(ticket_ref, entries[index - 1].ticket_ref);
    if (event.key === 'ArrowDown' && index < entries.length - 1)
      onMove(ticket_ref, entries[index + 2]?.ticket_ref ?? null);
  }
  function openActions(entry: QueueEntry, index: number, opener: HTMLButtonElement) {
    openBelow(
      entry.ticket_ref,
      [
        { label: 'Move to top', disabled: index === 0, run: () => onMove(entry.ticket_ref, entries[0].ticket_ref) },
        { label: 'Edit', disabled: entry.checking, run: () => onEdit(entry, opener) },
        {
          label: 'Remove from queue',
          disabled: entry.checking,
          run: () => {
            // The opener leaves with its entry.
            opener.closest<HTMLElement>('.queue-panel')?.focus();
            onRemove(entry.ticket_ref);
          },
        },
      ],
      opener,
    );
  }
  const last = entries.length - 1;
  return (
    <>
      {/* Focusable, so the keyboard can scroll a long queue. */}
      <ol ref={listRef} className="queue-list" aria-label="Queued work groups" tabIndex={0}>
        {entries.map((entry, index) => (
          <li
            key={entry.ticket_ref}
            className="queue-entry"
            data-entry={entry.ticket_ref}
            data-attention={!!entry.reason || undefined}
            data-dragging={drag?.ref === entry.ticket_ref || undefined}
            data-drop={
              drag?.before === entry.ticket_ref
                ? 'before'
                : drag?.before === null && index === last
                  ? 'after'
                  : undefined
            }
          >
            {!archived && (
              <button
                className="queue-grip"
                aria-label={`Move ${entry.ticket_ref}, place ${index + 1} of ${entries.length}`}
                title="Drag, or press Arrow up or down"
                disabled={entry.starting}
                onPointerDown={(event) => start(entry.ticket_ref, event)}
                onKeyDown={(event) => step(event, index)}
              >
                <Icon name="grip" />
              </button>
            )}
            <QueueEntryRow
              entry={entry}
              position={index + 1}
              workflow={workflows.length > 1 ? workflows.find(({ id }) => id === entry.workflow_id)?.name : undefined}
              onEdit={
                archived
                  ? undefined
                  : (event) => {
                      // Edit leaves with the reason, so the focus returns to the entry's menu.
                      const row = event.currentTarget.closest('li')!;
                      onEdit(entry, row.querySelector<HTMLButtonElement>(':scope > [aria-haspopup]')!);
                    }
              }
              onRetry={() => onRetry(entry.ticket_ref)}
            />
            {!archived && (
              <button
                aria-label={`Actions for ${entry.ticket_ref}`}
                aria-haspopup="menu"
                disabled={entry.starting}
                onClick={(event) => openActions(entry, index, event.currentTarget)}
              >
                <Icon name="more" />
              </button>
            )}
          </li>
        ))}
      </ol>
      {menu}
    </>
  );
}

export function WorkGroupQueuePanel({
  ref,
  queue,
  failure,
  counted,
  resting,
  unanswered,
  archived,
  onLimit,
  onHold,
  onQueue,
  ...changes
}: {
  ref?: Ref<HTMLElement>;
  /** Undefined until first read. */
  queue?: QueueSnapshot;
  failure?: string;
  /** How many groups count towards the limit; undefined until the first observation. */
  counted?: number;
  /** The paused, stopped and unreadable groups among them. */
  resting: Resting[];
  /** Idle groups that still count, the soonest to stop counting first. */
  unanswered: Unanswered[];
  archived: boolean;
  onLimit(limit: number): void;
  onHold(held: boolean): void;
  onQueue(event: MouseEvent<HTMLButtonElement>): void;
} & QueueChanges) {
  return (
    <section ref={ref} tabIndex={-1} className="queue-panel docked" aria-labelledby="work-groups-queue">
      <div className="queue-heading">
        <h3 id="work-groups-queue" className="section-title">
          Queue
        </h3>
        {queue && !archived && (
          <button className="secondary-button" onClick={() => onHold(!queue.held_by)}>
            {queue.held_by ? 'Resume queue' : 'Hold queue'}
          </button>
        )}
      </div>
      {failure && (
        <p className="callout danger" role="alert">
          {failure}
        </p>
      )}
      {!queue && !failure && (
        <Skeleton label="Loading the queue">
          <SkeletonLine width="60%" tall />
          <SkeletonLine width="80%" />
        </Skeleton>
      )}
      {queue && counted !== undefined && (
        <>
          <div className="queue-meter">
            <span className="queue-meter-count">
              <strong>{counted}</strong> of {queue.limit} {countedStates(counted, resting)}
            </span>
            {!archived && <LimitStepper limit={queue.limit} onChange={onLimit} />}
            <div className="progress-track" aria-hidden="true">
              {Array.from({ length: Math.max(queue.limit, counted) }, (_, index) => (
                <span
                  key={index}
                  data-state={index >= queue.limit ? 'attention' : index < counted ? 'working' : undefined}
                />
              ))}
            </div>
          </div>
          <p className="queue-next">
            {archived
              ? 'Nothing starts while the project is archived.'
              : nextStart(queue, counted, unanswered, resting)}
          </p>
        </>
      )}
      {!!queue?.entries.length && (
        <QueueList entries={queue.entries} workflows={queue.workflows} archived={archived} {...changes} />
      )}
      {!archived && (
        <button className="secondary-button" onClick={onQueue}>
          Queue work group
        </button>
      )}
    </section>
  );
}
