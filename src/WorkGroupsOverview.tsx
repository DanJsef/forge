import { useState, type MouseEvent, type Ref } from 'react';
import { createPortal } from 'react-dom';
import { answerTimeLeft, clock, useAnswerClock } from './answerWindow';
import { elapsedSince } from './elapsedSince';
import { errorMessage } from './errorMessage';
import type { GroupSnapshot, QueueSnapshot, UnreadableGroup } from './generated/orchestration';
import { isTerminalGroup } from './TicketWorkGroupResult';
import { statusChip, statusLabels } from './Workbench';
import { countedStates, WorkGroupQueuePanel, type QueueChanges, type Resting } from './WorkGroupQueuePanel';
import { isTicketLane, lanesOf, type Lane, type Run } from './workGroupRuns';
import { Skeleton, SkeletonBlock, SkeletonLine } from './Skeleton';

/** A group stays live from Start until it has ended and its cleanup has finished. */
export function isLiveGroup(group: GroupSnapshot) {
  return !isTerminalGroup(group.status) || group.finishing_cleanup;
}

/** Groups needing the operator; the counts shown add the queued groups that cannot start. */
export function attentionCount(groups: GroupSnapshot[]) {
  return groups.filter(needsOperator).length;
}

/** An ended group that still counts towards the limit, until it is continued, dismissed or its ticket starts afresh. */
const takesStoppedPlace = (group: GroupSnapshot) =>
  group.status === 'stopped' && !group.superseded && !isLiveGroup(group);

/** It needs attention, it stays paused because its Resume was refused, or it came back stopped after a crash. */
export const needsOperator = ({ status, resume_refused, closed_unexpectedly }: GroupSnapshot) =>
  status === 'attention' || !!resume_refused || !!closed_unexpectedly;

const isPausedGroup = ({ status }: GroupSnapshot) => status === 'pausing' || status === 'paused';

type LineState = 'waiting' | 'running' | 'attention' | 'integrated';
type CardLine = { ref: string; title: string; where: string; state: LineState; activity?: string };

const maxCardLines = 4;
const asks = (run: Run) => run.state === 'attention';

/** A lane of the run list as a card line, named after the run that asks, else the latest working one. */
function lineFor(group: GroupSnapshot, lane: Lane): CardLine {
  const { ticketRef, title, state, startFailure } = lane;
  const part = isTicketLane(lane) ? 'ticket' : 'combined';
  const ref = part === 'ticket' ? ticketRef : '';
  if (part === 'ticket' && state === 'done') return { ref, title, where: 'Integrated', state: 'integrated' };
  const run = lane.runs.find(asks) ?? lane.runs.filter((run) => run.state === 'working').at(-1);
  const assignment = group.assignments.find(({ id }) => id === run?.id);
  const step = group.workflow_lanes.find((l) => l.part === part && l.ticket_ref === ticketRef)?.step;
  const where = startFailure ? 'Could not start' : (assignment?.label ?? step ?? 'Waiting');
  // A paused group asks nothing until it is resumed.
  if (state === 'attention' && !isPausedGroup(group)) return { ref, title, where, state };
  if (state === 'working' && !isPausedGroup(group))
    return { ref, title, where, state: 'running', activity: assignment?.activity };
  return { ref, title, where, state: 'waiting' };
}

/** What a running card shows: one line per included ticket, the Combined workflow line, the phase and the operator request. */
export function cardProgress(group: GroupSnapshot) {
  const lanes = lanesOf(group);
  const tickets = lanes.filter(isTicketLane).map((lane) => lineFor(group, lane));
  const combined = lineFor(
    group,
    lanes.find((lane) => lane.key === 'combined')!,
  );
  const integrated = tickets.filter((line) => line.state === 'integrated').length;
  const preparation = group.workflow_lanes.find((lane) => lane.part === 'preparation' && lane.step);
  const phase = group.finishing_cleanup
    ? 'Finishing cleanup'
    : preparation
      ? `Preparation · ${preparation.step}`
      : group.integration_slot
        ? 'Integration'
        : combined.state !== 'waiting' || (tickets.length > 0 && integrated === tickets.length)
          ? `Combined · ${combined.where}`
          : 'Ticket workflow';
  // Past four tickets, a card keeps only the tickets that are running or need attention.
  const shown =
    tickets.length > maxCardLines
      ? tickets.filter((line) => line.state === 'running' || line.state === 'attention')
      : tickets;
  const hidden = tickets.filter((line) => !shown.includes(line));
  const count = (state: LineState) => hidden.filter((line) => line.state === state).length;
  const more =
    tickets.length > maxCardLines
      ? `${hidden.length} more · ${count('integrated')} integrated, ${count('waiting')} waiting`
      : undefined;
  const askingRun = lanes.flatMap((lane) => lane.runs).find(asks);
  const asking = group.assignments.find(({ id }) => id === askingRun?.id);
  const request = isPausedGroup(group)
    ? undefined
    : asking
      ? { from: `${asking.ticket_ref} · ${asking.label}`, text: asking.attention[0] }
      : group.attention[0] !== undefined
        ? { from: group.scope.parent.ref, text: group.attention[0] }
        : undefined;
  return { tickets, shown, more, combined, integrated, phase, request };
}

function CardLineRow({ line }: { line: CardLine }) {
  return (
    <li className="group-card-line" data-state={line.state}>
      <code>{line.ref}</code>
      <span className="group-card-line-copy">
        <span>{line.title}</span>
        {line.state === 'running' && line.activity && <small>{line.activity}</small>}
      </span>
      <span className="group-card-line-where">{line.where}</span>
    </li>
  );
}

/** What an idle group shows about its answer window: the time left, then that it no longer counts. */
function AnswerWindow({ left, minutes }: { left: number; minutes: number }) {
  if (!left) return <p className="answer-window">Not counted towards the limit. It resumes as soon as you answer.</p>;
  return (
    <div className="answer-window">
      <div className="answer-window-bar" aria-hidden="true">
        <span style={{ width: `${Math.min(100, left / (minutes * 600))}%` }} />
      </div>
      <span>
        <strong>{clock(left)}</strong> left to answer
      </span>
    </div>
  );
}

function WorkGroupCard({
  group,
  answerWindow,
  onOpen,
}: {
  group: GroupSnapshot;
  /** Set while the group is idle. */
  answerWindow?: { left: number; minutes: number };
  onOpen(): void;
}) {
  const progress = cardProgress(group);
  const agents = group.assignments.filter((assignment) => assignment.root === 'owned').length;
  const chip = group.finishing_cleanup
    ? { className: 'chip', label: 'Finishing cleanup' }
    : { className: statusChip(group.status), label: statusLabels[group.status] };
  return (
    <article
      className="card group-card"
      aria-label={`${group.scope.parent.ref} work group`}
      data-attention={needsOperator(group) || undefined}
    >
      <header>
        <span className="group-card-meta">
          <code>{group.scope.parent.ref}</code> · {elapsedSince(group.started_at)} · {agents}{' '}
          {agents === 1 ? 'agent' : 'agents'}
        </span>
        <span className={chip.className}>{chip.label}</span>
      </header>
      <button className="group-card-title" onClick={onOpen}>
        {group.scope.parent.title}
      </button>
      {group.feature && (
        <span className="chip ref" title={group.feature.reference}>
          {group.feature.reference}
        </span>
      )}
      <div className="group-card-progress">
        <div className="progress-track" aria-hidden="true">
          {progress.tickets.map((line) => (
            <span key={line.ref} data-state={line.state} />
          ))}
        </div>
        <span className="group-card-meta">
          {progress.integrated} of {progress.tickets.length} integrated · {progress.phase}
        </span>
      </div>
      <ul className="group-card-lines" aria-label="Tickets">
        {progress.shown.map((line) => (
          <CardLineRow key={line.ref} line={line} />
        ))}
        {progress.more && <li className="group-card-more">{progress.more}</li>}
        <CardLineRow line={progress.combined} />
      </ul>
      {progress.request && (
        <p className="group-card-request">
          <strong className="attention-label">{progress.request.from}</strong>
          <span>{progress.request.text}</span>
        </p>
      )}
      {group.resume_refused && (
        <p className="group-card-request">
          <strong className="attention-label">Could not resume</strong>
          {group.resume_refused.map((reason) => (
            <span key={reason}>{reason}</span>
          ))}
        </p>
      )}
      {answerWindow && <AnswerWindow {...answerWindow} />}
    </article>
  );
}

function endedChip(group: GroupSnapshot) {
  if (group.status === 'rejected') return { className: 'chip danger', label: 'Start rejected' };
  if (isRetained(group)) return { className: 'chip', label: 'Stopped · retained work' };
  return { className: statusChip(group.status), label: statusLabels[group.status] };
}

// A stopped group that created its feature worktree keeps it for continuation.
const isRetained = (group: GroupSnapshot) => group.status === 'stopped' && !!group.feature;

function endedOutcome(group: GroupSnapshot, done: number) {
  if (group.status === 'rejected') return group.attention[0] ?? 'Start rejected before any work began.';
  const integrated = `${done} of ${group.scope.included.length} integrated`;
  if (isRetained(group)) return `${integrated} · worktree kept, can be continued`;
  return group.feature ? `${integrated} · ${group.feature.reference}` : integrated;
}

/** Dismiss, and why it failed. */
function DismissGroup({ onDismiss }: { onDismiss(): Promise<void> }) {
  const [failure, setFailure] = useState('');
  return (
    <>
      {failure && <p role="alert">{failure}</p>}
      <button
        className="quiet-action"
        onClick={() => onDismiss().catch((error) => setFailure(errorMessage(error, 'Dismiss failed.')))}
      >
        Dismiss
      </button>
    </>
  );
}

function UnreadableGroupCard({ group, onDismiss }: { group: UnreadableGroup; onDismiss(): Promise<void> }) {
  return (
    <article
      className="card group-card group-card-ended"
      aria-label={`${group.ticket_ref ?? 'Unknown'} unreadable work group`}
      data-attention="true"
    >
      <header>
        <span className="group-card-meta">
          {group.ticket_ref ? (
            <code>{group.ticket_ref}</code>
          ) : group.project_prefix ? (
            'Unknown ticket'
          ) : (
            'Unknown project'
          )}
        </span>
        <span className="chip danger">Unreadable</span>
      </header>
      <strong>{group.title ?? 'Saved work group'}</strong>
      {group.feature_branch && (
        <span className="chip ref" title={group.feature_branch}>
          {group.feature_branch.replace('refs/heads/', '')}
        </span>
      )}
      <p className="group-card-request">
        <strong className="attention-label">Forge cannot open this group</strong>
        <span>{group.reason}</span>
      </p>
      {group.project_prefix && (
        <p className="group-card-meta">Still takes a place in the limit until you dismiss it.</p>
      )}
      <p className="group-card-meta">Dismiss deletes only what Forge saved. Branches and worktrees stay.</p>
      <DismissGroup onDismiss={onDismiss} />
    </article>
  );
}

export function EndedGroupCard({
  group,
  onOpen,
  onDismiss,
}: {
  group: GroupSnapshot;
  onOpen(): void;
  onDismiss(): Promise<void>;
}) {
  const chip = endedChip(group);
  const integrated = new Set(group.integrated.map((outcome) => outcome.ticket_ref));
  const done = group.scope.included.filter((ticket) => integrated.has(ticket.ref)).length;
  return (
    <article
      className="card group-card group-card-ended"
      aria-label={`${group.scope.parent.ref} work group`}
      data-attention={needsOperator(group) || undefined}
    >
      <header>
        <span className="group-card-meta">
          <code>{group.scope.parent.ref}</code> · ended {elapsedSince(group.ended_at ?? group.started_at)} ago
        </span>
        <span className={chip.className}>{chip.label}</span>
      </header>
      <button className="group-card-title" onClick={onOpen}>
        {group.scope.parent.title}
      </button>
      <div className="progress-track" role="group" aria-label={`${done} of ${group.scope.included.length} integrated`}>
        {group.scope.included.map((ticket) => (
          <span key={ticket.ref} data-done={integrated.has(ticket.ref)} />
        ))}
      </div>
      <p className="group-card-meta">{endedOutcome(group, done)}</p>
      {takesStoppedPlace(group) && (
        <p className="group-card-meta">
          Still takes a place in the limit until you {isRetained(group) ? 'continue or dismiss' : 'dismiss'} it.
        </p>
      )}
      {group.closed_unexpectedly && (
        <p className="group-card-request">
          <strong className="attention-label">Forge did not close normally</strong>
          <span>
            The group came back as it was last saved.{' '}
            {isRetained(group) ? 'Continue its work or dismiss it.' : 'Dismiss it.'}
          </span>
        </p>
      )}
      <DismissGroup onDismiss={onDismiss} />
    </article>
  );
}

const byStart = (a: GroupSnapshot, b: GroupSnapshot) => a.started_at.localeCompare(b.started_at);

export function WorkGroupsOverview({
  groups,
  unreadable,
  queue,
  queueFailure,
  attention,
  readMessage,
  archived,
  queueRef,
  queueSectionRef,
  onLimit,
  onHold,
  onQueue,
  onOpen,
  onDismiss,
  onRefresh,
  barSlot,
  ...queueChanges
}: {
  /** Live and ended groups; undefined until the first observation. */
  groups?: GroupSnapshot[];
  /** Saved groups Forge cannot open. */
  unreadable: UnreadableGroup[];
  /** The project's queue; undefined until first read. */
  queue?: QueueSnapshot;
  queueFailure?: string;
  /** Groups needing the operator, unreadable ones and queued ones that cannot start. */
  attention: number;
  readMessage?: string;
  archived: boolean;
  /** The Breadcrumb bar's Queue work group button. */
  queueRef: Ref<HTMLButtonElement>;
  queueSectionRef: Ref<HTMLElement>;
  onLimit(limit: number): void;
  onHold(held: boolean): void;
  onQueue(event: MouseEvent<HTMLButtonElement>): void;
  onOpen(id: string): void;
  onDismiss(id: string): Promise<void>;
  onRefresh?: () => void;
  /** The Breadcrumb bar's slot; the summary and actions render there. */
  barSlot: HTMLElement | null;
} & QueueChanges) {
  const live = (groups ?? []).filter(isLiveGroup).sort(byStart);
  const ended = (groups ?? []).filter((group) => !isLiveGroup(group)).sort(byStart);
  const minutes = queue?.answer_window_minutes;
  const now = useAnswerClock(live, minutes);
  const timeLeft = (group: GroupSnapshot) => (minutes === undefined ? undefined : answerTimeLeft(group, minutes, now));
  const unreadablePlaces = unreadable.filter((group) => group.project_prefix);
  const resting: Resting[] = [
    ...[...live.filter(isPausedGroup), ...ended.filter(takesStoppedPlace)].map((group): Resting => ({
      ref: group.scope.parent.ref,
      state: isPausedGroup(group) ? 'paused' : 'stopped',
    })),
    ...unreadablePlaces.map(({ ticket_ref }): Resting => ({ ref: ticket_ref ?? 'A saved group', state: 'unreadable' })),
  ];
  const counted =
    live.filter((group) => timeLeft(group) !== 0).length +
    ended.filter(takesStoppedPlace).length +
    unreadablePlaces.length;
  const unanswered = live
    .map((group) => ({ ref: group.scope.parent.ref, left: timeLeft(group) ?? 0 }))
    .filter(({ left }) => left > 0)
    .sort((a, b) => a.left - b.left);
  const summary =
    readMessage ??
    (groups === undefined
      ? undefined
      : [
          `${counted}${queue ? ` of ${queue.limit}` : ''} ${countedStates(counted, resting)}`,
          `${attention} ${attention === 1 ? 'needs' : 'need'} attention`,
          ...(queue ? [`${queue.entries.length} queued`] : []),
          ...(queue?.held_by ? ['Held'] : []),
        ].join(' · '));
  return (
    <section className="work-groups-overview">
      {barSlot &&
        createPortal(
          <>
            {summary && <p role="status">{summary}</p>}
            <div className="workspace-topbar-actions">
              {onRefresh && (
                <button className="secondary-button" aria-label="Refresh Workbench" onClick={onRefresh}>
                  Refresh
                </button>
              )}
              {!archived && (
                <button ref={queueRef} className="primary-button" onClick={onQueue}>
                  Queue work group
                </button>
              )}
            </div>
          </>,
          barSlot,
        )}
      <section className="work-groups-section" aria-labelledby="work-groups-running">
        <h3 id="work-groups-running" className="section-title">
          Running
        </h3>
        {groups !== undefined && live.length === 0 && <p className="empty-state">No work group is running.</p>}
        {groups === undefined && (
          <Skeleton label="Loading work groups">
            <div className="work-groups-grid">
              <SkeletonBlock>
                <SkeletonLine width="40%" />
                <SkeletonLine width="80%" tall />
                <SkeletonLine width="60%" />
              </SkeletonBlock>
              <SkeletonBlock>
                <SkeletonLine width="40%" />
                <SkeletonLine width="72%" tall />
                <SkeletonLine width="52%" />
              </SkeletonBlock>
            </div>
          </Skeleton>
        )}
        <div className="work-groups-grid">
          {live.map((group) => {
            const left = timeLeft(group);
            return (
              <WorkGroupCard
                key={group.id}
                group={group}
                answerWindow={left === undefined ? undefined : { left, minutes: minutes! }}
                onOpen={() => onOpen(group.id)}
              />
            );
          })}
        </div>
      </section>
      <WorkGroupQueuePanel
        ref={queueSectionRef}
        queue={queue}
        failure={queueFailure}
        counted={groups && counted}
        resting={resting}
        unanswered={unanswered}
        archived={archived}
        onLimit={onLimit}
        onHold={onHold}
        onQueue={onQueue}
        {...queueChanges}
      />
      {unreadable.length > 0 && (
        <section className="work-groups-section" aria-labelledby="work-groups-unreadable">
          <h3 id="work-groups-unreadable" className="section-title">
            Unreadable
          </h3>
          <div className="work-groups-grid work-groups-grid-ended">
            {unreadable.map((group) => (
              <UnreadableGroupCard key={group.id} group={group} onDismiss={() => onDismiss(group.id)} />
            ))}
          </div>
        </section>
      )}
      {ended.length > 0 && (
        <section className="work-groups-section" aria-labelledby="work-groups-ended">
          <h3 id="work-groups-ended" className="section-title">
            Ended
          </h3>
          <div className="work-groups-grid work-groups-grid-ended">
            {ended.map((group) => (
              <EndedGroupCard
                key={group.id}
                group={group}
                onOpen={() => onOpen(group.id)}
                onDismiss={() => onDismiss(group.id)}
              />
            ))}
          </div>
        </section>
      )}
    </section>
  );
}
