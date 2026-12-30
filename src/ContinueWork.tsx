import { useContext, useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import type { WorkGroupsApi } from './api';
import { errorMessage, refusalOf } from './errorMessage';
import type { GroupSnapshot, RetainedWorkPlan } from './generated/orchestration';
import { trapFocus } from './keyboard';
import { StartBlockerContext } from './StartWorkGroup';

/** Each included ticket in one of three cases, in scope order, with what the operator needs to know about it. */
function ticketCases(group: GroupSnapshot, plan: RetainedWorkPlan) {
  // As the runtime decides it: a waiting ticket runs once every ticket it waits for in this group has integrated.
  const needsOperator = (ref: string): boolean =>
    ref in plan.blocked ||
    (plan.waiting[ref]
      ? plan.waiting[ref].some(needsOperator)
      : !(ref in plan.reusable || plan.integrated.includes(ref)));
  const after = (ref: string) => (plan.waiting[ref] ? `after ${plan.waiting[ref].join(', ')}` : undefined);
  const rows = group.scope.included.map(({ ref, title }) => ({ ref, title, detail: plan.blocked[ref] ?? after(ref) }));
  const blocked = rows.filter(({ ref }) => needsOperator(ref));
  const open = rows.filter((row) => !blocked.includes(row));
  return [
    { name: 'Stay integrated', tickets: open.filter(({ ref }) => plan.integrated.includes(ref)) },
    { name: 'Picked up again', tickets: open.filter(({ ref }) => !plan.integrated.includes(ref)) },
    { name: 'Need something from you first', tickets: blocked },
  ].filter(({ tickets }) => tickets.length > 0);
}

/** The bar's Continue work: inspects a stopped group's kept work, then asks before it starts the new group. */
export function ContinueWork({
  group,
  api,
  unavailable,
  onContinued,
  onOpenQueue,
  refresh,
}: {
  group: GroupSnapshot;
  api: Pick<WorkGroupsApi, 'inspectRetainedWork' | 'continueRetainedWork' | 'workGroupQueue'>;
  /** Why the group cannot be continued right now. */
  unavailable?: string;
  onContinued?(group: GroupSnapshot): void;
  onOpenQueue?(): void;
  refresh(): void;
}) {
  const [inspected, setInspected] = useState<{ plan: RetainedWorkPlan; queued: boolean }>();
  const [failure, setFailure] = useState<{ title: string; message: string }>();
  const [busy, setBusy] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const dialog = useRef<HTMLElement>(null);
  const blocker = useContext(StartBlockerContext)(group.scope.parent.ref);
  const { ref, project_prefix } = group.scope.parent;
  const shown = !!inspected || !!failure;
  // Keeps the focus inside: the confirm button is disabled while it runs and gone after it failed.
  useEffect(() => {
    (dialog.current?.querySelector<HTMLElement>('button:not(:disabled)') ?? dialog.current)?.focus();
  }, [shown, busy, failure]);

  async function inspect() {
    setBusy(true);
    try {
      const [plan, queue] = await Promise.all([
        api.inspectRetainedWork({ group_id: group.id }),
        // Only decides whether the dialog offers the queue; the plan itself names a queued ticket.
        api.workGroupQueue(project_prefix).catch(() => undefined),
      ]);
      setInspected({ plan, queued: !!queue?.entries.some((entry) => entry.ticket_ref === ref) });
    } catch (error) {
      setFailure({
        title: 'Could not inspect the kept work',
        message: errorMessage(error, 'Close this and try again.'),
      });
    } finally {
      setBusy(false);
    }
  }
  async function start(plan: RetainedWorkPlan) {
    setBusy(true);
    try {
      const started = await api.continueRetainedWork({ target: { group_id: group.id }, expected: plan });
      close();
      onContinued?.(started);
    } catch (error) {
      const refusal = refusalOf(error);
      setInspected(undefined);
      setFailure({
        title: refusal ? 'Could not continue the work' : 'Continue work not confirmed',
        message:
          refusal ?? `${errorMessage(error, 'Check the work groups before you try again.')} Nothing was sent again.`,
      });
    } finally {
      setBusy(false);
      refresh();
    }
  }
  function close() {
    setInspected(undefined);
    setFailure(undefined);
    queueMicrotask(() => trigger.current?.focus());
  }

  const plan = inspected?.plan;
  const nothing = !!plan && !Object.keys(plan.reusable).length && !plan.combined_verification;
  const way = blocker
    ? blocker.open && { label: 'Open work group', open: blocker.open }
    : inspected?.queued && onOpenQueue && { label: 'Open queue', open: onOpenQueue };
  return (
    <>
      <button
        ref={trigger}
        className="primary-button"
        disabled={!!unavailable || busy || shown}
        title={unavailable}
        onClick={() => void inspect()}
      >
        Continue work
      </button>
      {shown &&
        createPortal(
          <div className="dialog-backdrop">
            <section
              ref={dialog}
              tabIndex={-1}
              className="dialog continue-work"
              role="dialog"
              aria-modal="true"
              aria-labelledby="continue-work-title"
              onKeyDown={(event) => {
                event.stopPropagation();
                if (event.key === 'Escape' && !busy) close();
                else trapFocus(event, dialog.current);
              }}
            >
              <h2 id="continue-work-title">Continue {ref}</h2>
              {failure && (
                <div className="callout danger" role="alert">
                  <strong>{failure.title}</strong>
                  <p>{failure.message}</p>
                </div>
              )}
              {plan &&
                (blocker ? [blocker.description] : plan.problems).map((problem) => (
                  <p key={problem} className="callout warning">
                    {problem}
                  </p>
                ))}
              {plan && (
                <p>
                  {plan.own_copy
                    ? `The ${plan.workflow_name} workflow was deleted. Uses this group’s own copy of its steps.`
                    : `Uses the ${plan.workflow_name} workflow.`}
                </p>
              )}
              {way && (
                <button
                  className="secondary-button"
                  onClick={() => {
                    close();
                    way.open();
                  }}
                >
                  {way.label}
                </button>
              )}
              {plan &&
                !blocker &&
                ticketCases(group, plan).map(({ name, tickets }) => (
                  <section key={name}>
                    <h3 className="item-title">{name}</h3>
                    <ul aria-label={name}>
                      {tickets.map(({ ref, title, detail }) => (
                        <li key={ref}>
                          <code>{ref}</code> · {title}
                          {detail && ` · ${detail}`}
                        </li>
                      ))}
                    </ul>
                  </section>
                ))}
              {plan?.combined_verification && !blocker && <p>Only the combined workflow is left to run.</p>}
              {nothing && !blocker && !plan.problems.length && <p>Nothing can be picked up yet.</p>}
              <div className="dialog-actions">
                <button className="secondary-button" disabled={busy} onClick={close}>
                  {plan ? 'Cancel' : 'Close'}
                </button>
                {plan && (
                  <button
                    className="primary-button"
                    disabled={busy || !!unavailable || !!blocker || plan.problems.length > 0 || nothing}
                    onClick={() => void start(plan)}
                  >
                    Continue work
                  </button>
                )}
              </div>
            </section>
          </div>,
          document.body,
        )}
    </>
  );
}
