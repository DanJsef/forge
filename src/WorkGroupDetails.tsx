import { useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import type { WorkGroupsApi } from './api';
import { ClaudeCodeInheritance } from './ClaudeCodeInheritance';
import { elapsedSince } from './elapsedSince';
import { errorMessage } from './errorMessage';
import type {
  AssignmentPage,
  AssignmentSnapshot,
  AssignmentTarget,
  GroupSnapshot,
  RootState,
} from './generated/orchestration';
import { runtimeLabels } from './ExecutionSelections';
import { Icon } from './Icon';
import { trapFocus } from './keyboard';
import { Skeleton, SkeletonLine } from './Skeleton';

const messageKinds = ['user', 'submitted_input', 'assistant'];
const pageSize = 50;

/** The machine facts, warnings and logs of a work group and its open run. */
export function WorkGroupDetails({
  api,
  group,
  run,
  onClose,
  returnFocus,
}: {
  api: Pick<WorkGroupsApi, 'inspectAssignment'>;
  group: GroupSnapshot;
  /** The open run; its assignment is missing until it is read. */
  run?: { name: string; target: AssignmentTarget; assignment?: AssignmentSnapshot };
  onClose(): void;
  returnFocus: HTMLElement;
}) {
  const dialog = useRef<HTMLElement>(null);
  const title = useId();
  function close() {
    onClose();
    returnFocus.focus();
  }
  const assignment = run?.assignment;
  return createPortal(
    <div className="dialog-backdrop" onMouseDown={(event) => event.target === event.currentTarget && close()}>
      <section
        ref={dialog}
        tabIndex={-1}
        className="dialog details-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby={title}
        onKeyDown={(event) => {
          event.stopPropagation();
          if (event.key === 'Escape') {
            event.preventDefault();
            close();
          } else trapFocus(event, dialog.current);
        }}
      >
        <div className="dialog-body">
          <button className="quiet-action dialog-close" aria-label="Close" autoFocus onClick={close}>
            <Icon name="close" />
          </button>
          <h2 id={title}>Details</h2>
          <Notices title="Warnings" messages={group.warnings} />
          <section aria-label="Work group">
            <h3>Work group</h3>
            <Facts
              facts={[
                ['Workflow', group.workflow_name],
                ['Feature branch', group.feature ? <code>{group.feature.reference}</code> : 'Not created yet'],
                ['Worktree', group.feature ? <code>{group.feature.path}</code> : 'Not created yet'],
                ['Starting commit', <code>{group.scope.starting_point?.commit}</code>],
                [
                  'Time running',
                  elapsedSince(group.started_at, group.ended_at ? Date.parse(group.ended_at) : undefined),
                ],
                ['Settings revision', <code>{group.native.settings_revision}</code>],
                ['Agents’ forge CLI', group.native.forge_cli ? <code>{group.native.forge_cli}</code> : 'Not recorded'],
                ['Identifier', <code>{group.id}</code>],
              ]}
            />
            {group.native.claude_code && <ClaudeCodeInheritance report={group.native.claude_code} />}
          </section>
          {run && (
            <section aria-label={run.name}>
              <h3>{run.name}</h3>
              {assignment && (
                <>
                  <Notices title="Run warnings" messages={assignment.warnings} />
                  <Facts
                    facts={[
                      ['Worktree', assignment.workspace ? <code>{assignment.workspace.path}</code> : 'Not created yet'],
                      [
                        'Agent runtime',
                        assignment.command === undefined
                          ? runtimeLabels[assignment.profile.configured.runtime]
                          : 'None',
                      ],
                      [
                        'Model and reasoning',
                        `${assignment.profile.model ?? 'Unresolved'} · ${assignment.profile.reasoning ?? 'Unresolved'}`,
                      ],
                      ['Identifier', <code>{assignment.id}</code>],
                      ['Session', sessionState(assignment)],
                    ]}
                  />
                </>
              )}
              <h4>Logs</h4>
              <RunLogs key={run.target.assignment_id} api={api} target={run.target} revision={group.revision} />
            </section>
          )}
        </div>
      </section>
    </div>,
    document.body,
  );
}

const sessionStates: Record<Exclude<RootState, 'owned'>, string> = {
  pending: 'Not started',
  no_spawn: 'Never started',
  exited: 'Ended',
  uncertain: 'Exit not confirmed',
};
const sessionState = ({ root, settled }: AssignmentSnapshot) =>
  root === 'owned' ? `Open, ${settled ? 'idle' : 'working'}` : sessionStates[root];

function Facts({ facts }: { facts: [term: string, value: ReactNode][] }) {
  return (
    <dl className="fact-list">
      {facts.map(([term, value]) => (
        <div key={term}>
          <dt>{term}</dt>
          <dd>{value}</dd>
        </div>
      ))}
    </dl>
  );
}

export function Notices({ title, messages }: { title: string; messages: string[] }) {
  return (
    messages.length > 0 && (
      <section className="callout warning scope-attention" aria-label={title} tabIndex={0}>
        <strong>{title}</strong>
        <ul>
          {messages.map((message, index) => (
            <li key={index}>{message}</li>
          ))}
        </ul>
      </section>
    )
  );
}

/** What a run recorded besides its messages, a page of the whole record at a time. */
function RunLogs({
  api,
  target,
  revision,
}: {
  api: Pick<WorkGroupsApi, 'inspectAssignment'>;
  target: AssignmentTarget;
  revision: number;
}) {
  const { group_id, assignment_id } = target;
  const [offset, setOffset] = useState(0);
  const [retry, setRetry] = useState(0);
  const [page, setPage] = useState<AssignmentPage>();
  const [failure, setFailure] = useState<string>();
  const wanted = useRef(offset);
  useEffect(() => {
    wanted.current = offset;
    // A newer revision does not cancel a read: while an agent streams, one that lags must still show.
    api
      .inspectAssignment({ target: { group_id, assignment_id }, offset, limit: pageSize, conversation_only: false })
      .then(
        (read) => {
          if (wanted.current !== offset) return;
          setPage((shown) => (shown?.offset === offset && shown.revision > read.revision ? shown : read));
          setFailure(undefined);
        },
        (error) => {
          if (wanted.current === offset) setFailure(errorMessage(error, 'The logs could not be read.'));
        },
      );
  }, [api, group_id, assignment_id, offset, revision, retry]);
  const entries = page?.assignment.conversation ?? [];
  const logs = entries.filter((entry) => !messageKinds.includes(entry.kind));
  // Native disabled buttons lose focus during page reads; aria-disabled retains it with guarded activation.
  const hasPrevious = offset > 0;
  const hasNext = !!page && offset + pageSize < page.total;
  return (
    <>
      {failure && (
        <div className="callout danger" role="alert">
          <span>{failure}</span>
          <div className="callout-actions">
            <button className="secondary-button" onClick={() => setRetry((n) => n + 1)}>
              Try again
            </button>
          </div>
        </div>
      )}
      {!page && !failure && (
        <Skeleton label="Loading logs">
          <SkeletonLine width="70%" tall />
        </Skeleton>
      )}
      {page && (hasPrevious || hasNext) && (
        <div className="details-paging">
          <button
            className="secondary-button"
            aria-disabled={!hasPrevious}
            onClick={() => hasPrevious && setOffset(Math.max(0, offset - pageSize))}
          >
            Previous entries
          </button>
          <button
            className="secondary-button"
            aria-disabled={!hasNext}
            onClick={() => hasNext && setOffset(offset + pageSize)}
          >
            Next entries
          </button>
          <span aria-live="polite">
            Entries {page.offset + 1}–{page.offset + entries.length} of {page.total}
          </span>
        </div>
      )}
      {page && logs.length === 0 && (
        <p className="empty-state">{hasPrevious || hasNext ? 'No logs in these entries' : 'No logs yet'}</p>
      )}
      {logs.map((entry) => (
        <article key={entry.id} aria-label={`${entry.kind} log`}>
          <h5>{entry.kind}</h5>
          <pre>{entry.text}</pre>
        </article>
      ))}
    </>
  );
}
