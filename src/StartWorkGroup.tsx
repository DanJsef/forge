import { useOptionSelection } from './useOptionSelection';
import { createContext, useContext, useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import type { WorkGroupsApi } from './api';
import type { Project, TicketListItem } from './generated/contracts';
import type { ClaudeCodePreflight, GroupSnapshot, QueueSnapshot, ScopePreview } from './generated/orchestration';
import { ClaudeCodeInheritance } from './ClaudeCodeInheritance';
import { errorMessage } from './errorMessage';
import { trapFocus } from './keyboard';
import { useDraftGuard } from './DraftGuard';
import { Skeleton, SkeletonLine, SkeletonRow } from './Skeleton';

// Native pre-admission checks return typed domain/store errors; transport failures do not.
const startRejections = new Set([
  'invalid_input',
  'ticket_trashed',
  'not_found',
  'domain_restriction',
  'storage',
  'storage_open',
  'storage_corrupt',
  'storage_incompatible',
  'contention',
]);

/** Why Start is refused for a top-level ticket, or null when it is free. */
export const StartBlockerContext = createContext<(ref?: string) => { description: string; open?(): void } | null>(
  () => null,
);

type LaunchTicket = Pick<TicketListItem, 'ref' | 'title'>;
/** What the ticket's queued entry holds. */
type LaunchEntries = {
  startingRef: string;
  branch: string;
  workflowId: string;
};
export type LaunchForm = {
  ticket?: LaunchTicket;
  /** Changes the ticket's queued entry instead of adding one. */
  entries?: LaunchEntries;
  origin: 'toolbar' | 'overview' | 'palette';
};

export function LaunchDialog({
  refreshVersion,
  project,
  api,
  onSettings,
  onStarted,
  queue,
  queueFailure,
  onQueued,
  onOpenQueue,
  close,
  onCancel,
  initialTicket,
  entries,
}: {
  refreshVersion: number;
  project: Project;
  api: WorkGroupsApi;
  onSettings(): void;
  onStarted(group: GroupSnapshot): void;
  /** The project's queue, which decides what adding the group will do; undefined until read. */
  queue?: QueueSnapshot;
  /** Why the queue could not be read. */
  queueFailure?: string;
  /** The ticket's group waits in the queue. */
  onQueued(ticketRef: string): void;
  onOpenQueue(): void;
  close(): void;
  onCancel?(): void;
  initialTicket?: LaunchTicket;
  /** Changes the ticket's queued entry, which keeps its place, instead of adding one. */
  entries?: LaunchEntries;
}) {
  const editing = !!entries;
  const startBlocker = useContext(StartBlockerContext);
  const dialog = useRef<HTMLElement>(null);
  const abandoned = useRef(false);
  useEffect(() => {
    abandoned.current = false;
    return () => {
      abandoned.current = true;
    };
  }, []);
  const list = useId();
  const [tickets, setTickets] = useState<TicketListItem[]>();
  const [query, setQuery] = useState('');
  const [ticket, select] = useState(initialTicket);
  const [confirmation, setConfirmation] = useState<string>();
  const [scope, setScope] = useState<ScopePreview>();
  const [scopeCheck, recheckScope] = useState(0);
  const root = scope?.parent ?? ticket;
  const [repository] = useState(project.repository);
  const [startingRef, setStartingRef] = useState(entries?.startingRef ?? 'HEAD');
  const [branch, setBranch] = useState(() => entries?.branch ?? (initialTicket ? suggestedBranch(initialTicket) : ''));
  const [chosenWorkflow, setWorkflow] = useState(entries?.workflowId);
  const workflows = queue?.workflows ?? [];
  // A chosen workflow that is gone leaves none selected, so the group never runs another one unnoticed.
  const workflow = chosenWorkflow ? workflows.find(({ id }) => id === chosenWorkflow) : workflows[0];
  const [pending, setPending] = useState(false);
  const [attempt, setAttempt] = useState<string>();
  const [error, setError] = useState('');
  const [inherited, setInherited] = useState<ClaudeCodePreflight | null>(null);
  useLayoutEffect(() => {
    if (pending) dialog.current?.focus();
    else if (dialog.current === document.activeElement)
      dialog.current?.querySelector<HTMLElement>('input:not(:disabled),button:not(:disabled)')?.focus();
  }, [pending]);
  const place = queue ? queue.entries.findIndex((entry) => entry.ticket_ref === root?.ref) + 1 : 0;
  const blocker =
    startBlocker(root?.ref) ??
    (place && !editing
      ? { description: `${root?.ref} is already queued in place ${place}.`, open: onOpenQueue }
      : null);
  const title = editing ? 'Edit queued work group' : 'Queue work group';
  const busy = !!blocker && !pending && !attempt;
  useDraftGuard(`start-${project.id}`, false, pending || !!attempt, attempt ? 'uncertain' : 'sending');
  useEffect(() => {
    if (ticket || busy || project.archived) return;
    let current = true;
    api.discoverParents(project.prefix).then(
      (value) => {
        if (current) {
          setTickets(value);
          setError('');
        }
      },
      (cause) => {
        if (current) {
          setTickets([]);
          setError(errorMessage(cause, 'Close and retry ticket discovery.'));
        }
      },
    );
    return () => {
      current = false;
    };
  }, [api, project.prefix, project.archived, busy, ticket, refreshVersion]);
  useEffect(() => {
    if (busy || !ticket || !repository) return;
    let current = true;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- a new scope read clears the previous scope, which also holds a confirmation the cleanup releases and Start rewrites, so it cannot be keyed to one read.
    setConfirmation(undefined);
    setScope(undefined);
    setError('');
    let opened: string | undefined;
    const release = (id: string) => {
      void api.releaseConfirmation(id).catch((cause) => console.error('Could not release Start confirmation.', cause));
    };
    api.prepareScope(ticket.ref, repository).then(
      ([value, id]) => {
        if (current) {
          opened = id;
          setConfirmation(id);
          setScope(value);
          setError(value.problems.join(' '));
        } else release(id);
      },
      (cause) => {
        if (current) setError(errorMessage(cause, 'Could not read the scope. Recheck scope to retry.'));
      },
    );
    return () => {
      current = false;
      if (opened) release(opened);
    };
  }, [api, ticket, repository, busy, scopeCheck]);
  const matches = project.archived
    ? []
    : tickets?.filter((t) => `${t.ref} ${t.title}`.toLowerCase().includes(query.trim().toLowerCase()));
  const [selectedIndex, setIndex] = useOptionSelection(matches?.map((ticket) => ticket.ref) ?? [], query);
  useEffect(() => {
    if (!ticket) document.getElementById(`${list}-${selectedIndex}`)?.scrollIntoView?.({ block: 'nearest' });
  }, [list, selectedIndex, query, ticket]);
  function choose(t: TicketListItem) {
    select(t);
    setBranch(suggestedBranch(t));
  }
  function cancel() {
    abandoned.current = true;
    close();
    onCancel?.();
  }
  function started(group: GroupSnapshot) {
    close();
    onStarted(group);
  }
  function waits(ticketRef: string) {
    close();
    onQueued(ticketRef);
  }
  async function add() {
    if (project.archived || !ticket || !confirmation || !scope || !repository || !workflow || pending || attempt)
      return;
    setPending(true);
    setError('');
    setInherited(null);
    try {
      const prepared = await api.prepareLaunch(
        { parent_ref: ticket.ref, git: { repository, starting_ref: startingRef, feature_branch: branch } },
        confirmation,
        workflow.id,
      );
      if (abandoned.current) return;
      if (prepared.problems.length) {
        setError(prepared.problems.join(' '));
        setInherited(prepared.native.claude_code);
        return;
      }
      if (scopeIdentity(scope) !== scopeIdentity(prepared.scope)) {
        setScope(prepared.scope);
        setError('Ticket scope changed. Review the updated scope and try again.');
        return;
      }
      setAttempt(prepared.id);
      try {
        if (editing) {
          await api.editQueued({ preparation_id: prepared.id });
          cancel();
          return;
        }
        const group = await api.queue({ preparation_id: prepared.id });
        if (group) started(group);
        else waits(prepared.scope.parent.ref);
      } catch (cause) {
        if (editing) {
          // Saving the same change again is harmless, so a lost response needs no observing.
          setAttempt(undefined);
          setError(errorMessage(cause, 'The change could not be saved.'));
        } else if (
          typeof cause === 'object' &&
          cause !== null &&
          'code' in cause &&
          typeof cause.code === 'string' &&
          startRejections.has(cause.code) &&
          !(cause as { details?: { background_task_join?: boolean } }).details?.background_task_join
        ) {
          setAttempt(undefined);
          setError(
            errorMessage(cause, 'Add to queue was rejected.') +
              ' Review the setup or cancel and reopen Queue work group.',
          );
        } else
          setError(
            errorMessage(cause, 'Add to queue response unavailable.') +
              ' Observe the original attempt; do not resend Add to queue.',
          );
      }
    } catch (cause) {
      setError(errorMessage(cause, 'Check the project setup and retry.'));
    } finally {
      setPending(false);
    }
  }
  async function observe() {
    try {
      if (!attempt || pending) return;
      setPending(true);
      const result = await api.reconcileStart({ preparation_id: attempt });
      if (result) started(result);
      else if (
        scope &&
        (await api.workGroupQueue(project.prefix)).entries.some((entry) => entry.ticket_ref === scope.parent.ref)
      )
        waits(scope.parent.ref);
      else {
        setAttempt(undefined);
        setError('The original attempt was not queued. Review the setup or cancel.');
      }
    } catch (cause) {
      setError(errorMessage(cause, 'Could not observe the original attempt.'));
    } finally {
      setPending(false);
    }
  }
  return (
    <div className="dialog-backdrop">
      <section
        ref={dialog}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-label={title}
        className="dialog"
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229) return;
          if (pending && attempt && e.key === 'Tab') e.preventDefault();
          else if (e.key === 'Escape' && !attempt) cancel();
          else trapFocus(e, dialog.current);
        }}
      >
        <div className="dialog-body group-launch-fields">
          <h2>{title}</h2>
          {busy ? (
            <>
              <p>{blocker.description}</p>
              {blocker.open && (
                <button
                  className="secondary-button"
                  autoFocus
                  onClick={() => {
                    close();
                    blocker.open?.();
                  }}
                >
                  {place ? 'Open queue' : 'Open running group'}
                </button>
              )}
            </>
          ) : root ? (
            <>
              <p>
                {root.ref} · {root.title}
              </p>
              {repository ? (
                <>
                  <p>Repository: {repository}</p>
                  {scope && <p>Included: {scope.included.map((t) => t.ref).join(', ')}</p>}
                  <label className="field">
                    Starting ref
                    <input
                      autoFocus
                      disabled={pending || !!attempt}
                      value={startingRef}
                      onChange={(e) => setStartingRef(e.target.value)}
                    />
                  </label>
                  <label className="field">
                    New feature branch
                    <input disabled={pending || !!attempt} value={branch} onChange={(e) => setBranch(e.target.value)} />
                  </label>
                  {(workflows.length > 1 || (!!queue && !workflow)) && (
                    <label className="field">
                      Workflow
                      <select
                        disabled={pending || !!attempt}
                        value={workflow?.id ?? ''}
                        onChange={(e) => setWorkflow(e.target.value)}
                      >
                        {!workflow && (
                          <option value="" disabled>
                            Choose a workflow
                          </option>
                        )}
                        {workflows.map(({ id, name }, index) => (
                          <option key={id} value={id}>
                            {index ? name : `${name} · default`}
                          </option>
                        ))}
                      </select>
                    </label>
                  )}
                  {queue && (!editing || !!place) && (
                    <p>
                      {editing
                        ? `Keeps place ${place} of the queue.`
                        : queue.starts_at_once || queue.starts_in_place.includes(root?.ref ?? '')
                          ? 'Starts right away.'
                          : queue.held_by
                            ? `The queue is held, so this group waits in place ${queue.entries.length + 1} until you resume it.`
                            : `Waits in place ${queue.entries.length + 1} of the queue and starts when there is room.`}
                    </p>
                  )}
                </>
              ) : (
                <>
                  <p>No repository configured for this project.</p>
                  <button
                    className="secondary-button"
                    autoFocus
                    onClick={() => {
                      close();
                      onSettings();
                    }}
                  >
                    Open repository settings
                  </button>
                </>
              )}
            </>
          ) : (
            <>
              <label className="field">
                Agent-ready ticket
                <input
                  autoFocus
                  role="combobox"
                  aria-expanded="true"
                  aria-autocomplete="list"
                  aria-controls={list}
                  aria-activedescendant={matches?.[selectedIndex] && `${list}-${selectedIndex}`}
                  value={query}
                  onChange={(e) => {
                    setQuery(e.target.value);
                  }}
                  onKeyDown={(e) => {
                    if (e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229 || !matches?.length) return;
                    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
                      e.preventDefault();
                      setIndex((selectedIndex + (e.key === 'ArrowDown' ? 1 : -1) + matches.length) % matches.length);
                    } else if (e.key === 'Enter') {
                      e.preventDefault();
                      choose(matches[selectedIndex]);
                    }
                  }}
                />
              </label>
              <div className="group-launch-options" role="listbox" id={list} aria-label="Matching tickets">
                {matches?.map((t, i) => (
                  <button
                    className="list-row"
                    type="button"
                    role="option"
                    tabIndex={-1}
                    id={`${list}-${i}`}
                    aria-selected={selectedIndex === i}
                    key={t.ref}
                    onClick={() => choose(t)}
                  >
                    {t.ref} · {t.title}
                  </button>
                ))}
              </div>
              {!tickets && !error && (
                <Skeleton label="Loading eligible tickets">
                  <SkeletonRow>
                    <SkeletonLine width="64px" />
                    <SkeletonLine width="60%" tall />
                  </SkeletonRow>
                  <SkeletonRow>
                    <SkeletonLine width="64px" />
                    <SkeletonLine width="48%" tall />
                  </SkeletonRow>
                  <SkeletonRow>
                    <SkeletonLine width="64px" />
                    <SkeletonLine width="54%" tall />
                  </SkeletonRow>
                </Skeleton>
              )}
              {matches?.length === 0 && <p className="empty-state">No matching tickets.</p>}
            </>
          )}
          {pending && (
            <p className="loading" role="status">
              Checking the setup…
            </p>
          )}
          {error && (
            <p className="callout danger" role="alert">
              {error}
            </p>
          )}
          {!queue && queueFailure && (
            <p className="callout danger" role="alert">
              {queueFailure}
            </p>
          )}
          {inherited && <ClaudeCodeInheritance report={inherited} />}
          <div className="dialog-actions">
            {!busy && root && repository && (!!scope?.problems.length || (!scope && !!error)) && (
              <button
                className="secondary-button"
                disabled={pending || !!attempt}
                onClick={() => {
                  setConfirmation(undefined);
                  recheckScope((n) => n + 1);
                }}
              >
                Recheck scope
              </button>
            )}
            {attempt && !pending && (
              <button className="secondary-button" onClick={observe}>
                Observe outcome
              </button>
            )}
            <button
              className="secondary-button"
              autoFocus={busy && !blocker?.open}
              disabled={!!attempt}
              onClick={cancel}
            >
              Cancel
            </button>
            {!busy && root && repository && (
              <button
                className="primary-button"
                disabled={
                  project.archived ||
                  pending ||
                  !!attempt ||
                  !confirmation ||
                  !scope ||
                  !workflow ||
                  !!scope.problems.length ||
                  !branch ||
                  !startingRef
                }
                onClick={add}
              >
                {editing ? 'Save' : 'Add to queue'}
              </button>
            )}
          </div>
        </div>
      </section>
    </div>
  );
}

function scopeIdentity(scope: ScopePreview) {
  const tickets = (rows: TicketListItem[]) => rows.map((t) => [t.ref, t.revision]);
  return JSON.stringify([
    tickets([scope.parent]),
    tickets(scope.included),
    tickets(scope.excluded),
    scope.prerequisites.map((p) => [p.ticket.ref, p.ticket.revision, p.external, p.dependent_refs]),
  ]);
}

function suggestedBranch(t: LaunchTicket) {
  return `${t.ref}-${t.title}`
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .slice(0, 100)
    .replace(/-$/, '');
}
