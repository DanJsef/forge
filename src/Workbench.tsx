import { isTerminalGroup, ResultChooser } from './TicketWorkGroupResult';
import { createPortal } from 'react-dom';
import { useEffect, useRef, useState } from 'react';
import { forgeApi, workGroupsApi, type ForgeApi, type WorkGroupsApi } from './api';
import type { AssignmentPage, AssignmentTarget, ConversationEntry, GroupSnapshot } from './generated/orchestration';
import { errorMessage, refusalOf } from './errorMessage';
import { AnswerBox } from './AnswerBox';
import { currentActivity } from './currentActivity';
import { RunList } from './RunList';
import { isReleased, lanesOf, openingRun } from './workGroupRuns';
import { ConversationSkeleton } from './Skeleton';
import { InspectorViews, inspectorViews, type InspectorView } from './InspectorViews';
import { ContinueWork } from './ContinueWork';
import { Notices, WorkGroupDetails } from './WorkGroupDetails';
import './WorkGroups.css';

type LiveApi = Pick<
  WorkGroupsApi,
  | 'retainedResults'
  | 'currentGroups'
  | 'onInvalidated'
  | 'dismissResult'
  | 'inspectRetainedWork'
  | 'continueRetainedWork'
  | 'workGroupQueue'
  | 'stopGroup'
  | 'pauseGroup'
  | 'resumeGroup'
  | 'pauseAssignment'
  | 'resumeAssignment'
  | 'inspectAssignment'
  | 'assignmentChanges'
  | 'sendMessage'
  | 'authorizeAttempt'
  | 'chooseOutcome'
>;

/** The commands on the whole group, and the states in which one has taken effect, so its failure no longer matters. */
const groupCommands = {
  stop: { send: 'stopGroup', name: 'Stop', verb: 'stop', settled: ['stopping'] },
  pause: { send: 'pauseGroup', name: 'Pause', verb: 'pause', settled: ['pausing', 'paused', 'stopping'] },
  resume: {
    send: 'resumeGroup',
    name: 'Resume',
    verb: 'resume',
    settled: ['starting', 'running', 'attention', 'stopping'],
  },
} as const;
type GroupCommand = keyof typeof groupCommands;

// Coalesced hints and one in-flight read avoid per-token snapshots; command responses are not installed.
export function Workbench({
  api = workGroupsApi,
  markdownApi = forgeApi,
  visible = true,
  reconnect,
  groupId,
  onObservation,
  onReadError,
  onBack,
  onContinued,
  barSlot,
}: {
  api?: LiveApi;
  markdownApi?: Pick<ForgeApi, 'openExternalUrl'>;
  visible?: boolean;
  reconnect?: number;
  groupId?: string;
  onObservation?: (live: GroupSnapshot[], results: GroupSnapshot[]) => void;
  onReadError?: (error?: string) => void;
  onBack?: () => void;
  /** Continue work started this new group. */
  onContinued?: (group: GroupSnapshot) => void;
  /** The Breadcrumb bar's slot; the visible group's trail, chips and actions render there. */
  barSlot?: HTMLElement | null;
}) {
  const [current, setCurrent] = useState<GroupSnapshot[]>([]);
  // Each group keeps its own revision so a stale snapshot never replaces a newer one.
  const latest = useRef(new Map<string, GroupSnapshot>());
  const [retained, setRetained] = useState<GroupSnapshot[]>([]);
  const [seenLive, setSeenLive] = useState<ReadonlySet<string>>(new Set());
  const group = groupId
    ? (current.find((g) => g.id === groupId) ?? retained.find((result) => result.id === groupId))
    : current[0];
  const [failure, setFailure] = useState<string>();
  useEffect(() => {
    onReadError?.(failure);
  }, [failure, onReadError]);
  const [retry, setRetry] = useState(0);
  useEffect(() => {
    let current = true;
    let reading = false;
    let dirty = false;
    let unlisten: (() => void) | undefined;
    let listening = false;
    let hintTimer: ReturnType<typeof setTimeout> | undefined;
    async function refresh() {
      dirty = true;
      if (reading) return;
      reading = true;
      try {
        while (current && dirty) {
          dirty = false;
          try {
            const [read, results] = await Promise.all([api.currentGroups(), api.retainedResults()]);
            if (current) {
              const seen = latest.current;
              const live = read.map((snapshot) => {
                const previous = seen.get(snapshot.id);
                return previous && snapshot.revision < previous.revision ? previous : snapshot;
              });
              latest.current = new Map(live.map((g) => [g.id, g]));
              setCurrent(live);
              setSeenLive((seen) =>
                live.every(({ id }) => seen.has(id)) ? seen : new Set([...seen, ...live.map(({ id }) => id)]),
              );
              setRetained(results ?? []);
              const previous = (results ?? []).filter((result) => !latest.current.has(result.id));
              const ended = [...live, ...previous]
                .filter((result) => isTerminalGroup(result.status))
                .sort((a, b) => b.started_at.localeCompare(a.started_at));
              onObservation?.(live, ended);
              const known = (id: string) => latest.current.has(id) || previous.some((result) => result.id === id);
              if (groupId && !known(groupId)) onBack?.();
              setFailure(undefined);
            }
          } catch (error) {
            if (current) setFailure(errorMessage(error, 'The work group could not be read.'));
          }
        }
      } finally {
        reading = false;
      }
    }
    api
      .onInvalidated(() => {
        if (hintTimer !== undefined) return;
        hintTimer = setTimeout(() => {
          hintTimer = undefined;
          void refresh();
        }, 100);
      })
      .then(
        (stop) => {
          if (!current) {
            stop();
            return;
          }
          unlisten = stop;
          listening = true;
          void refresh();
        },
        (error) => {
          if (current) setFailure(errorMessage(error, 'Live updates could not be started.'));
        },
      );
    const reconcile = () => {
      if (listening) void refresh();
    };
    window.addEventListener('focus', reconcile);
    const poll = setInterval(() => {
      if (document.visibilityState === 'visible') reconcile();
    }, 5000);
    return () => {
      current = false;
      clearTimeout(hintTimer);
      clearInterval(poll);
      window.removeEventListener('focus', reconcile);
      unlisten?.();
    };
  }, [api, retry, reconnect, onObservation, groupId, onBack]);

  if (current.length === 0 && !group && !failure && retained.length === 0) return null;
  // Every group seen live keeps its drafts and quit guard mounted while another group is open, until it is dismissed.
  const live = new Set(current.map(({ id }) => id));
  const views: (GroupSnapshot | undefined)[] = [
    ...current,
    ...retained.filter(({ id }) => seenLive.has(id) && !live.has(id)),
  ];
  if (!views.includes(group)) views.push(group);
  return (
    <>
      {views.map((view) => (
        <GroupWorkbench
          // A live group that ends moves to the results and stays the same view, so its open run and drafts stay.
          key={view && seenLive.has(view.id) ? view.id : 'result'}
          group={view}
          api={api}
          markdownApi={markdownApi}
          visible={visible && view === group}
          failure={failure}
          retry={retry}
          refresh={() => setRetry((n) => n + 1)}
          barSlot={barSlot}
          onBack={onBack}
          onContinued={onContinued}
        />
      ))}
    </>
  );
}

function GroupWorkbench({
  group,
  api,
  markdownApi,
  visible,
  failure,
  retry,
  refresh,
  barSlot,
  onBack,
  onContinued,
}: {
  group?: GroupSnapshot | null;
  api: LiveApi;
  markdownApi: Pick<ForgeApi, 'openExternalUrl'>;
  visible: boolean;
  failure?: string;
  retry: number;
  refresh(): void;
  barSlot?: HTMLElement | null;
  onBack?(): void;
  onContinued?(group: GroupSnapshot): void;
}) {
  /** Names its group: results opened after they ended share one view. */
  const [commandFailure, setCommandFailure] = useState<{ groupId: string; text: string }>();
  const [groupFailure, setGroupFailure] = useState<{ command: GroupCommand; title: string; text: string }>();
  /** The button that opened Details, while the dialog is open. */
  const [detailsButton, setDetailsButton] = useState<HTMLButtonElement>();
  /** The group command whose response is awaited. */
  const [commanding, setCommanding] = useState<GroupCommand>();
  const [dismissing, setDismissing] = useState(false);
  const [selected, setSelected] = useState<AssignmentTarget>();
  const [page, setPage] = useState<AssignmentPage>();
  const [historyStart, setHistoryStart] = useState<number>();
  const [historyLoading, setHistoryLoading] = useState(false);
  const pageRef = useRef<AssignmentPage | undefined>(undefined);
  const historyEntries = useRef(new Map<number, AssignmentPage['assignment']['conversation'][number]>());
  const inspectionQueue = useRef(Promise.resolve());
  const [inspectorView, setInspectorView] = useState<InspectorView>('Conversation');
  const [inspectionFailure, setInspectionFailure] = useState<string>();
  const lanes = group ? lanesOf(group) : [];
  // Chosen once, when the operator first sees the group with a run; afterwards only they change it.
  if (visible && group && selected?.group_id !== group.id) {
    const opening = openingRun(group, lanes);
    // Another result's selection goes too when this one has no run to open.
    if (opening || selected) {
      setSelected(opening ? { group_id: group.id, assignment_id: opening } : undefined);
      setHistoryStart(undefined);
      setInspectionFailure(undefined);
    }
  }
  useEffect(() => {
    // A hidden conversation costs nothing; it reads what it missed when it is shown.
    if (!selected || !visible) return;
    let current = true;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- reads share one serialized queue with paging and retry, which reuse this loading and failure state, so it cannot be keyed to one read.
    setInspectionFailure(undefined);
    setHistoryLoading(true);
    // Serialize reads, including obsolete selections, so repeated scroll hints cannot fan out.
    inspectionQueue.current = inspectionQueue.current.then(async () => {
      if (!current) return;
      try {
        const previous = pageRef.current;
        const same = previous?.group_id === selected.group_id && previous.assignment.id === selected.assignment_id;
        const start = same ? Math.min(previous.offset, historyStart ?? previous.offset) : undefined;
        let revision = Math.max(group?.revision ?? 0, same ? previous.revision : 0);
        const read = async (offset: number | null) => {
          const value = await api.inspectAssignment({
            target: selected,
            offset,
            limit: 50,
            conversation_only: true,
          });
          if (!current) return;
          if (
            value.group_id !== selected.group_id ||
            value.assignment.id !== selected.assignment_id ||
            (offset !== null && value.offset !== offset) ||
            value.revision < revision
          ) {
            throw new Error('Inspection is older than the current snapshot.');
          }
          revision = value.revision;
          return value;
        };
        // Publish the live tail first: unrelated runtime revisions must not require a quiescent transcript.
        const latest = await read(null);
        if (!latest) return;
        const entries = same
          ? new Map(historyEntries.current)
          : new Map<number, AssignmentPage['assignment']['conversation'][number]>();
        const publish = (value: AssignmentPage) => {
          value.assignment.conversation.forEach((entry, i) => entries.set(value.offset + i, entry));
          const ordered = [...entries].sort(([a], [b]) => a - b);
          const result = {
            ...latest,
            revision: Math.max(latest.revision, value.revision),
            offset: ordered[0]?.[0] ?? latest.offset,
            assignment: { ...value.assignment, conversation: ordered.map(([, entry]) => entry) },
          };
          historyEntries.current = entries;
          pageRef.current = result;
          setPage(result);
        };
        publish(latest);
        // Before the tail, read only what is missing or can still change, merging by stable position/identity.
        for (let next = start ?? latest.offset; next < latest.offset;) {
          const known = entries.get(next);
          if (known && isFinal(known)) {
            next++;
            continue;
          }
          const value = await read(next);
          if (!value) return;
          if (!value.assignment.conversation.length)
            throw new Error('Incomplete retained history read. Retry history.');
          publish(value);
          next += value.assignment.conversation.length;
        }
      } catch (error) {
        if (current) setInspectionFailure(errorMessage(error, 'The run could not be read.'));
      } finally {
        if (current) setHistoryLoading(false);
      }
    });
    return () => {
      current = false;
    };
  }, [api, selected, visible, historyStart, group?.id, group?.revision, retry]);
  function selectAssignment(id: string) {
    if (!group) return;
    setSelected({ group_id: group.id, assignment_id: id });
    setHistoryStart(undefined);
  }

  async function commandGroup(command: GroupCommand) {
    if (!group || commanding) return;
    const { send, name, verb } = groupCommands[command];
    setCommanding(command);
    setGroupFailure(undefined);
    setCommandFailure(undefined);
    try {
      await api[send]({ group_id: group.id });
    } catch (error) {
      const refusal = refusalOf(error);
      setGroupFailure({
        command,
        title: refusal ? `Could not ${verb} the group` : `${name} not confirmed`,
        text: refusal ?? `${errorMessage(error, 'The response was lost.')} Forge has not sent it again.`,
      });
    } finally {
      setCommanding(undefined);
      refresh();
    }
  }
  async function dismiss() {
    if (!group || dismissing || group.finishing_cleanup) return;
    setDismissing(true);
    setCommandFailure(undefined);
    try {
      await api.dismissResult({ group_id: group.id });
    } catch (error) {
      setCommandFailure({
        groupId: group.id,
        text:
          refusalOf(error) ??
          `Dismiss not confirmed. ${errorMessage(error, 'The response was lost.')} No command has been resent.`,
      });
    } finally {
      setDismissing(false);
      refresh();
    }
  }
  const ended = !!group && isTerminalGroup(group.status);
  const paused = group?.status === 'pausing' || group?.status === 'paused' ? group.status : undefined;
  // Nothing in the group works on, or takes a command of its own.
  const halted = !!commanding || !!paused || group?.status === 'stopping';
  // Why an ended group can be neither dismissed nor continued yet.
  const endedUnavailable = group?.finishing_cleanup
    ? 'Finishing cleanup'
    : group?.native_cleanup_pending
      ? 'Forge cannot confirm that an agent has exited'
      : failure
        ? 'Live state is unavailable'
        : undefined;
  const selectedPage =
    page?.group_id === group?.id &&
    page?.group_id === selected?.group_id &&
    page?.assignment.id === selected?.assignment_id
      ? page
      : undefined;
  const assignment =
    selected && group?.id === selected.group_id && group.assignment?.id === selected.assignment_id
      ? group.assignment
      : selectedPage?.assignment;
  const selectedLane = lanes.find((lane) => lane.runs.some((run) => run.id === selected?.assignment_id));
  const selectedRun = selectedLane?.runs.find((run) => run.id === selected?.assignment_id);
  const selectedTicket =
    group && [...group.scope.included, group.scope.parent].find((ticket) => ticket.ref === selectedLane?.ticketRef);
  const selectedSummary = group?.assignments?.find((a) => a.id === selected?.assignment_id);
  const currentAssignment =
    selected?.group_id === group?.id && (selected?.assignment_id === group?.assignment?.id || !!selectedSummary);
  const pauseState = selectedSummary?.pause ?? assignment?.pause;
  // The run is read after the group, so its page is often newer; only a missing or older one is stale.
  const inspectionStale =
    currentAssignment &&
    selected?.assignment_id !== group?.assignment?.id &&
    (!selectedPage || selectedPage.revision < group!.revision);
  // Every command is rechecked natively, so a pending same-assignment re-read keeps the last page's controls;
  // only a missing page or a read that failed behind the snapshot blocks them.
  const commandsStale = inspectionStale && (!selectedPage || !!inspectionFailure);
  const assignmentStarting =
    currentAssignment &&
    !ended &&
    !halted &&
    !failure &&
    !inspectionFailure &&
    !inspectionStale &&
    assignment?.attention.length === 0 &&
    ['pending', 'owned'].includes(selectedSummary?.root ?? assignment.root) &&
    assignment.input === 'not_submitted';
  const working = assignmentStarting || (selectedRun?.state === 'working' && !pauseState && !ended && !halted);
  // Every command is checked natively against input_revision.
  const answerDisabled = commandsStale || halted || !!failure;
  const settled: readonly string[] = groupFailure ? groupCommands[groupFailure.command].settled : [];
  const groupProblem = !ended && !settled.includes(group?.status ?? '') ? groupFailure : undefined;
  const groupAttention =
    group?.attention.filter((message) => !group.assignments.some((a) => a.attention.includes(message))) ?? [];
  return (
    <>
      {visible &&
        barSlot &&
        createPortal(
          <>
            <span aria-hidden="true">/</span>
            {group ? (
              <span
                className="workspace-topbar-crumb"
                aria-current="page"
                title={`${group.scope.parent.ref} · ${group.scope.parent.title}`}
              >
                <span className="workbench-value">{group.scope.parent.ref}</span> · {group.scope.parent.title}
              </span>
            ) : (
              <span className="workspace-topbar-crumb muted" aria-current="page">
                Unavailable
              </span>
            )}
            {group && <span className={statusChip(group.status)}>{statusLabels[group.status]}</span>}
            <div className="workspace-topbar-actions">
              {group && <ResultChooser group={group} />}
              {group && (
                <button
                  className="secondary-button"
                  aria-haspopup="dialog"
                  onClick={(event) => setDetailsButton(event.currentTarget)}
                >
                  Details
                  {group.warnings.length > 0 &&
                    ` · ${group.warnings.length} ${group.warnings.length === 1 ? 'warning' : 'warnings'}`}
                </button>
              )}
              {group && ended && (
                <button
                  className="secondary-button"
                  disabled={dismissing || !!endedUnavailable}
                  title={endedUnavailable}
                  onClick={() => void dismiss()}
                >
                  Dismiss
                </button>
              )}
              {/* A stopped group that created its feature worktree keeps it. */}
              {group?.status === 'stopped' && group.feature && (
                <ContinueWork
                  key={group.id}
                  group={group}
                  api={api}
                  unavailable={endedUnavailable ?? (dismissing ? 'Dismissing' : undefined)}
                  onContinued={onContinued}
                  onOpenQueue={onBack}
                  refresh={refresh}
                />
              )}
              {group && !ended && (
                <>
                  {group.status === 'paused' ? (
                    <button
                      className="primary-button"
                      disabled={!!commanding || !!failure}
                      onClick={() => void commandGroup('resume')}
                    >
                      Resume group
                    </button>
                  ) : (
                    <button
                      className="secondary-button"
                      disabled={halted || !!failure}
                      onClick={() => void commandGroup('pause')}
                    >
                      Pause group
                    </button>
                  )}
                  <button
                    className="secondary-button"
                    disabled={!!commanding || !!failure || group.status === 'stopping'}
                    onClick={() => void commandGroup('stop')}
                  >
                    Stop group
                  </button>
                </>
              )}
            </div>
          </>,
          barSlot,
        )}
      {visible && group && detailsButton && (
        <WorkGroupDetails
          api={api}
          group={group}
          run={selected && selectedRun && { name: selectedRun.name, target: selected, assignment }}
          onClose={() => setDetailsButton(undefined)}
          returnFocus={detailsButton}
        />
      )}
      <div className="workbench-host" hidden={!visible}>
        <section className="work-groups live-workbench" aria-label="Live Workbench">
          {group && (
            <nav className="workbench-runs" aria-label="Runs">
              <RunList
                lanes={lanes}
                integrated={group.integrated.length}
                tickets={group.scope.included.length}
                selected={selected?.assignment_id}
                select={selectAssignment}
              />
            </nav>
          )}
          <section className="assignment-inspector" aria-label="Selected run">
            <div className="workbench-notices">
              {failure && (
                <div className="callout danger" role="alert">
                  <strong>Live state unavailable</strong>
                  <span>{failure}</span>
                  <div className="callout-actions">
                    <button className="secondary-button" onClick={refresh}>
                      Try again
                    </button>
                  </div>
                </div>
              )}
              {groupProblem && (
                <div className="callout danger" role="alert">
                  <strong>{groupProblem.title}</strong>
                  <span>{groupProblem.text}</span>
                </div>
              )}
              {commandFailure && commandFailure.groupId === group?.id && (
                <p className="callout danger" role="alert">
                  {commandFailure.text}
                </p>
              )}
              {group && (
                <>
                  {group.native_cleanup_pending && (
                    <p className="callout danger" role="alert">
                      Forge cannot confirm that an agent has exited. Keep Forge open.
                    </p>
                  )}
                  <Notices title="Could not resume" messages={group.resume_refused ?? []} />
                  <Notices title="Needs attention" messages={groupAttention} />
                </>
              )}
            </div>
            {group && (
              <>
                {selectedRun && selectedTicket && (
                  <header className="run-header">
                    <h2>{selectedRun.name}</h2>
                    <span className="run-header-ticket" title={selectedTicket.title}>
                      {selectedTicket.ref} · {selectedTicket.title}
                    </span>
                    <nav className="run-header-views" aria-label="Run views">
                      <div className="tabs" role="tablist">
                        {inspectorViews.map((name) => (
                          <button
                            key={name}
                            role="tab"
                            aria-selected={inspectorView === name}
                            onClick={() => setInspectorView(name)}
                          >
                            {name}
                          </button>
                        ))}
                      </div>
                    </nav>
                  </header>
                )}
                <div className="assignment-body">
                  {inspectionFailure && (!assignment || inspectorView !== 'Conversation') && (
                    <div className="callout danger" role="alert">
                      <span>{inspectionFailure}</span>
                      <div className="callout-actions">
                        <button className="secondary-button" onClick={refresh}>
                          Try again
                        </button>
                      </div>
                    </div>
                  )}
                  {assignment ? (
                    <>
                      {/* A run that takes answers shows its reason on its answer box. */}
                      {(ended || paused) && <Notices title="Needs attention" messages={assignment.attention} />}
                      {selected && (
                        <InspectorViews
                          api={api}
                          markdownApi={markdownApi}
                          target={selected}
                          assignment={assignment}
                          page={selectedPage}
                          onOffset={setHistoryStart}
                          loading={historyLoading}
                          historyFailure={inspectionFailure}
                          onRetry={refresh}
                          activity={
                            assignmentStarting
                              ? `${assignment.activity}…`
                              : working
                                ? currentActivity(selectedPage?.assignment ?? assignment)
                                : undefined
                          }
                          starting={assignmentStarting}
                          view={inspectorView}
                        />
                      )}
                    </>
                  ) : selected ? (
                    !inspectionFailure && <ConversationSkeleton />
                  ) : group.status === 'starting' && !failure ? (
                    <p className="loading" role="status" aria-label="Startup progress">
                      {group.startup_activity}…
                    </p>
                  ) : (
                    <p className="empty-state">No runs yet</p>
                  )}
                </div>
                {group.assignments.map(({ id, outcomes, root, suspended }) => (
                  <AnswerBox
                    key={`${group.id}/${id}`}
                    api={api}
                    markdownApi={markdownApi}
                    target={{ group_id: group.id, assignment_id: id }}
                    assignment={assignment?.id === id ? { ...assignment, pause: pauseState } : undefined}
                    outcomes={outcomes}
                    ended={ended}
                    groupPaused={suspended || !isReleased({ root }) ? paused : undefined}
                    disabled={answerDisabled}
                    refresh={refresh}
                  />
                ))}
              </>
            )}
          </section>
        </section>
      </div>
    </>
  );
}

/** Whether a message has ended and so have its tools; Forge does not change it after that. */
const isFinal = ({ completed, outcome, blocks }: ConversationEntry) =>
  (completed || !!outcome) && !blocks.some((block) => block.type === 'toolCall' && block.status === 'running');

const statusTones: Partial<Record<GroupSnapshot['status'], string>> = {
  attention: 'warning',
  rejected: 'warning',
  completed: 'success',
};
export function statusChip(status: GroupSnapshot['status']) {
  return statusTones[status] ? `chip ${statusTones[status]}` : 'chip';
}
export const statusLabels: Record<GroupSnapshot['status'], string> = {
  starting: 'Starting',
  running: 'Running',
  attention: 'Needs attention',
  pausing: 'Pausing',
  paused: 'Paused',
  stopping: 'Stopping',
  stopped: 'Stopped',
  completed: 'Completed',
  rejected: 'Rejected',
};
