import { type ReactNode, useRef } from 'react';
import { Icon } from './Icon';
import type { StepOutcome, StepTarget, Workflow, WorkflowPart, WorkflowStep } from './generated/contracts';
import { removeTarget, renameStep, setRole } from './workflowDraft';
import { type ClaudeCodeCatalog, ExecutionSelections, type useExecutionChoices } from './ExecutionSelections';

type Catalogs = ReturnType<typeof useExecutionChoices>['catalogs'];

export const workflowParts: { key: WorkflowPart; title: string }[] = [
  { key: 'preparation', title: 'Preparation' },
  { key: 'ticket', title: 'Ticket' },
  { key: 'combined', title: 'Combined' },
];

/** Every runtime selection in the workflow, so catalogs load for each one. */
export const workflowSelections = (workflow: Workflow) => [
  ...workflowParts.flatMap(({ key }) =>
    workflow[key]
      .filter((step) => step.role !== 'command')
      .flatMap((step) => [step, ...step.targets.flatMap((target) => target.agent ?? [])]),
  ),
  workflow.merger,
];

type Shared = {
  idPrefix: string;
  catalogs: Catalogs;
  claudeCode: ClaudeCodeCatalog;
  onRefreshChoices: () => void;
  disabled: boolean;
};

export const partRuns: Record<WorkflowPart, string> = {
  preparation: 'Once, before any ticket starts',
  ticket: 'For each ticket, in parallel',
  combined: 'Once, after every ticket integrates',
};

const roleHelp = {
  implementer: 'Changes and commits work.',
  reviewer: 'Leaves the worktree unchanged.',
  command: 'Runs a command line instead of an agent.',
};
export const roleLabels: Record<WorkflowStep['role'], string> = {
  implementer: 'Implementer',
  reviewer: 'Reviewer',
  command: 'Command',
};
const needsAttentionNote =
  'Every step can also report Needs attention, and a step that would pass its max runs waits for you.';

function InspectorHead({
  title,
  chip,
  detail,
  children,
}: {
  title: string;
  chip: string;
  detail: string;
  children?: ReactNode;
}) {
  return (
    <header className="inspector-head">
      <div>
        <h3 className="section-title">
          {title} <span className="chip">{chip}</span>
        </h3>
        <p className="inspector-detail">{detail}</p>
      </div>
      {children}
    </header>
  );
}

function CloseButton({ onClose }: { onClose: () => void }) {
  return (
    <button type="button" className="quiet-action" aria-label="Close inspector" onClick={onClose}>
      <Icon name="close" />
    </button>
  );
}

function Group({
  id,
  title,
  action,
  children,
}: {
  id: string;
  title: string;
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section className="inspector-group" aria-labelledby={id}>
      <div className="inspector-group-head">
        <h4 className="item-title" id={id}>
          {title}
        </h4>
        {action}
      </div>
      {children}
    </section>
  );
}

function AddButton({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <button type="button" className="quiet-action" onClick={onClick}>
      <Icon name="plus" /> {label}
    </button>
  );
}

function RefreshChoices({ onClick }: { onClick: () => void }) {
  return (
    <button
      type="button"
      className="quiet-action"
      title="Choices use Forge-wide Pi configuration; availability is checked again at launch."
      onClick={onClick}
    >
      Refresh Pi choices
    </button>
  );
}

function RemoveButton({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <button type="button" className="quiet-action danger-text" aria-label={label} onClick={onClick}>
      Remove
    </button>
  );
}

/** Nothing selected: the parts with their step counts. */
export function WorkflowOverview({ workflow }: { workflow: Workflow }) {
  return (
    <div className="inspector-content" role="group" aria-label="Workflow overview">
      <header className="inspector-head">
        <div>
          <h3 className="section-title">Workflow</h3>
          <p className="inspector-detail">Nothing selected</p>
        </div>
      </header>
      <section className="inspector-group">
        <p className="inspector-detail">
          A work group runs three parts, with Forge integrating each ticket between them.
        </p>
        <dl className="inspector-overview">
          {workflowParts.map(({ key, title }) => (
            <div key={key}>
              <dt>{title}</dt>
              <dd>
                {partRuns[key]} · {workflow[key].length} {workflow[key].length === 1 ? 'step' : 'steps'}
              </dd>
            </div>
          ))}
        </dl>
        <p className="inspector-detail">{needsAttentionNote}</p>
      </section>
      <p className="empty-state">Select a step to configure its target, agent and outcomes.</p>
    </div>
  );
}

/** The Merger: Forge starts it only when merging a ticket conflicts. */
export function MergerInspector({
  workflow,
  onChange,
  onClose,
  ...shared
}: Shared & { workflow: Workflow; onChange: (workflow: Workflow) => void; onClose: () => void }) {
  const id = `${shared.idPrefix}-merger`;
  return (
    <div className="inspector-content" role="group" aria-label="Merger">
      <InspectorHead title="Merger" chip="Merger" detail="Integration · started by Forge only when a merge conflicts">
        <CloseButton onClose={onClose} />
      </InspectorHead>
      <fieldset className="workflow-editor" disabled={shared.disabled}>
        <Group id={`${id}-target-group`} title="Target">
          <div className="field">
            <label htmlFor={`${id}-target`}>Instructions</label>
            <textarea
              id={`${id}-target`}
              rows={4}
              value={workflow.merger.target}
              onChange={(event) =>
                onChange({ ...workflow, merger: { ...workflow.merger, target: event.target.value } })
              }
            />
          </div>
        </Group>
        <Group id={`${id}-agent`} title="Agent" action={<RefreshChoices onClick={shared.onRefreshChoices} />}>
          <ExecutionSelections
            role={id}
            name="Agent"
            selection={workflow.merger}
            catalogs={shared.catalogs}
            claudeCode={shared.claudeCode}
            onChange={(patch) => onChange({ ...workflow, merger: { ...workflow.merger, ...patch } })}
          />
        </Group>
        <Group id={`${id}-outcomes`} title="Outcomes">
          <p className="inspector-detail">
            Built in: <code>merged</code> → Forge continues integrating · <code>needs_attention</code> → You. The Merger
            keeps the integration slot until you recover it.
          </p>
        </Group>
      </fieldset>
    </div>
  );
}

type StepGroupProps = {
  id: string;
  step: WorkflowStep;
  steps: WorkflowStep[];
  patch: (changes: Partial<WorkflowStep>) => void;
  setOutcome: (i: number, changes: Partial<StepOutcome>) => void;
};

const missing = (next: string | null, steps: WorkflowStep[]) => next !== null && !steps.some((s) => s.name === next);

/** A route's next step; a route to a removed step shows as Missing instead of falling back to Done. */
function NextStepSelect({
  id,
  next,
  steps,
  onChange,
}: {
  id: string;
  next: string | null;
  steps: WorkflowStep[];
  onChange: (next: string | null) => void;
}) {
  return (
    <select id={id} value={next ?? ''} onChange={(event) => onChange(event.target.value || null)}>
      <option value="">Done</option>
      {steps
        .filter((s) => s.name)
        .map((s) => (
          <option key={s.name} value={s.name}>
            {s.name}
          </option>
        ))}
      {next !== null && missing(next, steps) && (
        <option value={next} disabled>
          Missing: {next}
        </option>
      )}
    </select>
  );
}

function CommandStepGroups({ id, step, steps, setOutcome, patch }: StepGroupProps) {
  return (
    <Group id={`${id}-command-group`} title="Command">
      <div className="field">
        <label htmlFor={`${id}-command`}>Command line</label>
        <input
          id={`${id}-command`}
          value={step.command ?? ''}
          spellCheck={false}
          onChange={(event) => patch({ command: event.target.value })}
        />
        <small>
          Runs with <code>/bin/sh</code> from the worktree root, with <code>FORGE_TICKET</code> holding the ticket
          reference. It must leave the worktree clean (committing is allowed) and should be safe to run twice. Any exit
          but 0 needs attention.
        </small>
      </div>
      <div className="field">
        <label htmlFor={`${id}-next`}>Next</label>
        <NextStepSelect
          id={`${id}-next`}
          next={step.outcomes[0]?.next ?? null}
          steps={steps}
          onChange={(next) => setOutcome(0, { next })}
        />
        {missing(step.outcomes[0]?.next ?? null, steps) && (
          <small className="danger-text">Missing: {step.outcomes[0].next}</small>
        )}
      </div>
    </Group>
  );
}

function AgentStepGroups({
  id,
  step,
  steps,
  patch,
  setOutcome,
  setTarget,
  shared,
}: StepGroupProps & { setTarget: (i: number, changes: Partial<StepTarget>) => void; shared: Shared }) {
  const parallel = step.targets.length > 1;
  return (
    <>
      <Group
        id={`${id}-targets`}
        title={parallel ? `Targets · ${step.targets.length} agents in parallel` : 'Target'}
        action={
          step.role === 'reviewer' && (
            <AddButton
              label="Add target"
              onClick={() =>
                patch({
                  // Parallel targets need names; the first target is named when the second arrives.
                  targets: [
                    ...step.targets.map((t, i) => (t.name.trim() ? t : { ...t, name: `Target ${i + 1}` })),
                    { name: `Target ${step.targets.length + 1}`, target: '' },
                  ],
                })
              }
            />
          )
        }
      >
        {parallel ? (
          <>
            <p className="inspector-detail">
              Each target runs as its own fresh agent at the same time. The step reports the highest-priority outcome
              any of them reports.
            </p>
            {step.targets.map((target, i) => (
              <fieldset className="bounded-item" key={i}>
                <legend className="sr-only">Target {i + 1}</legend>
                <div className="bounded-item-head">
                  <strong>Target {i + 1}</strong>
                  <RemoveButton
                    label={`Remove target ${target.name || i + 1}`}
                    onClick={() => patch(removeTarget(step, i))}
                  />
                </div>
                <div className="field">
                  <label htmlFor={`${id}-target-${i}-name`}>Name</label>
                  <input
                    id={`${id}-target-${i}-name`}
                    value={target.name}
                    onChange={(event) => setTarget(i, { name: event.target.value })}
                  />
                </div>
                <div className="field">
                  <label htmlFor={`${id}-target-${i}`}>Instructions</label>
                  <textarea
                    id={`${id}-target-${i}`}
                    rows={3}
                    value={target.target}
                    onChange={(event) => setTarget(i, { target: event.target.value })}
                  />
                </div>
                <div className="field">
                  <label htmlFor={`${id}-target-${i}-agent`}>Agent</label>
                  <select
                    id={`${id}-target-${i}-agent`}
                    value={target.agent ? 'own' : 'step'}
                    onChange={(event) =>
                      setTarget(i, {
                        agent:
                          event.target.value === 'own'
                            ? { runtime: step.runtime, model: step.model, reasoning: step.reasoning }
                            : undefined,
                      })
                    }
                  >
                    <option value="step">Step’s agent</option>
                    <option value="own">Own agent</option>
                  </select>
                </div>
                {target.agent && (
                  <ExecutionSelections
                    role={`${id}-target-${i}`}
                    name="Agent"
                    selection={target.agent}
                    catalogs={shared.catalogs}
                    claudeCode={shared.claudeCode}
                    onChange={(changes) => setTarget(i, { agent: { ...target.agent!, ...changes } })}
                  />
                )}
              </fieldset>
            ))}
          </>
        ) : (
          <div className="field">
            <label htmlFor={`${id}-target-0`}>Instructions</label>
            <textarea
              id={`${id}-target-0`}
              rows={4}
              value={step.targets[0]?.target ?? ''}
              onChange={(event) => setTarget(0, { target: event.target.value })}
            />
            <small>Forge adds the ticket, branch, routed summary and outcomes itself.</small>
          </div>
        )}
      </Group>

      <Group id={`${id}-agent`} title="Agent" action={<RefreshChoices onClick={shared.onRefreshChoices} />}>
        {parallel && <p className="inspector-detail">Used by every target without its own agent.</p>}
        <ExecutionSelections
          role={id}
          name="Agent"
          selection={step}
          catalogs={shared.catalogs}
          claudeCode={shared.claudeCode}
          onChange={(changes) => patch(changes)}
        />
      </Group>

      <Group
        id={`${id}-outcomes`}
        title="Outcomes"
        action={
          <AddButton
            label="Add outcome"
            onClick={() =>
              patch({ outcomes: [...step.outcomes, { name: '', hint: '', next: null, session: 'continue' }] })
            }
          />
        }
      >
        {step.outcomes.map((outcome, i) => {
          const next = outcome.next === null ? undefined : steps.find((s) => s.name === outcome.next);
          return (
            <fieldset className="bounded-item" key={i}>
              <legend className="sr-only">Outcome {i + 1}</legend>
              <div className="bounded-item-head">
                <code>{outcome.name || 'unnamed'}</code>
                <span className={outcome.next !== null && !next ? 'danger-text' : undefined}>
                  → {outcome.next === null ? 'Done' : next ? outcome.next : `Missing: ${outcome.next}`}
                </span>
                <RemoveButton
                  label={`Remove outcome ${outcome.name || i + 1}`}
                  onClick={() => patch({ outcomes: step.outcomes.filter((_, j) => j !== i) })}
                />
              </div>
              <div className="inspector-fields">
                <div className="field">
                  <label htmlFor={`${id}-outcome-${i}-name`}>Name</label>
                  <input
                    id={`${id}-outcome-${i}-name`}
                    value={outcome.name}
                    onChange={(event) => setOutcome(i, { name: event.target.value })}
                  />
                </div>
                <div className="field">
                  <label htmlFor={`${id}-outcome-${i}-next`}>Next</label>
                  <NextStepSelect
                    id={`${id}-outcome-${i}-next`}
                    next={outcome.next}
                    steps={steps}
                    onChange={(next) => setOutcome(i, { next })}
                  />
                </div>
                <div className="field inspector-wide">
                  <label htmlFor={`${id}-outcome-${i}-hint`}>When to report it</label>
                  <input
                    id={`${id}-outcome-${i}-hint`}
                    value={outcome.hint}
                    onChange={(event) => setOutcome(i, { hint: event.target.value })}
                  />
                </div>
                {next?.role === 'implementer' && (
                  <div className="field inspector-wide">
                    <label htmlFor={`${id}-outcome-${i}-session`}>Conversation</label>
                    <select
                      id={`${id}-outcome-${i}-session`}
                      value={outcome.session}
                      onChange={(event) => setOutcome(i, { session: event.target.value as StepOutcome['session'] })}
                    >
                      <option value="continue">Continue {next.name}’s conversation</option>
                      <option value="fresh">Start a fresh conversation</option>
                    </select>
                  </div>
                )}
              </div>
            </fieldset>
          );
        })}
        <p className="inspector-detail">{needsAttentionNote}</p>
      </Group>
    </>
  );
}

/** One step in labelled groups; edits, moves and removals go back as the part's whole ordered steps. */
export function StepInspector({
  part,
  index,
  steps,
  onChange,
  onMove,
  onRemove,
  onClose,
  ...shared
}: Shared & {
  part: WorkflowPart;
  index: number;
  steps: WorkflowStep[];
  onChange: (steps: WorkflowStep[]) => void;
  onMove: (offset: number) => void;
  onRemove: () => void;
  onClose: () => void;
}) {
  const step = steps[index];
  const id = `${shared.idPrefix}-${part}-${index}`;
  const label = step.name || 'Unnamed step';
  const nameOnFocus = useRef(step.name);
  const patch = (changes: Partial<WorkflowStep>) =>
    onChange(steps.map((s, i) => (i === index ? { ...step, ...changes } : s)));
  const setTarget = (i: number, changes: Partial<StepTarget>) =>
    patch({ targets: step.targets.map((t, j) => (j === i ? { ...t, ...changes } : t)) });
  const setOutcome = (i: number, changes: Partial<StepOutcome>) =>
    patch({ outcomes: step.outcomes.map((o, j) => (j === i ? { ...o, ...changes } : o)) });
  const partTitle = workflowParts.find((p) => p.key === part)!.title;

  return (
    <div className="inspector-content" role="group" aria-label={label}>
      <InspectorHead
        title={label}
        chip={roleLabels[step.role]}
        detail={`${partTitle} workflow · step ${index + 1} of ${steps.length}`}
      >
        <button
          type="button"
          className="quiet-action"
          aria-label="Move step up"
          // aria-disabled keeps focus here at an edge; disabled would drop it to <body>.
          disabled={shared.disabled}
          aria-disabled={index === 0}
          onClick={() => index > 0 && onMove(-1)}
        >
          <Icon name="arrow-up" />
        </button>
        <button
          type="button"
          className="quiet-action"
          aria-label="Move step down"
          disabled={shared.disabled}
          aria-disabled={index === steps.length - 1}
          onClick={() => index < steps.length - 1 && onMove(1)}
        >
          <Icon name="arrow-down" />
        </button>
        <CloseButton onClose={onClose} />
      </InspectorHead>

      <fieldset className="workflow-editor" disabled={shared.disabled}>
        <Group id={`${id}-step`} title="Step">
          <div className="inspector-fields">
            <div className="field inspector-wide">
              <label htmlFor={`${id}-name`}>Name</label>
              <input
                id={`${id}-name`}
                value={step.name}
                onFocus={() => (nameOnFocus.current = step.name)}
                onChange={(event) => patch({ name: event.target.value })}
                onBlur={() =>
                  onChange(
                    renameStep(
                      steps.map((s, i) => (i === index ? { ...s, name: nameOnFocus.current } : s)),
                      index,
                      step.name,
                    ),
                  )
                }
                onKeyDown={(event) => {
                  // Enter would submit before blur moves the renamed step's routes; blur here, save explicitly.
                  if (event.key === 'Enter') {
                    event.preventDefault();
                    event.currentTarget.blur();
                  }
                }}
              />
              <small>Routes that lead here follow a rename.</small>
            </div>
            <div className="field">
              <label htmlFor={`${id}-role`}>Role</label>
              <select
                id={`${id}-role`}
                value={step.role}
                onChange={(event) =>
                  onChange(
                    steps.map((s, i) => (i === index ? setRole(step, event.target.value as WorkflowStep['role']) : s)),
                  )
                }
              >
                <option value="implementer">Implementer</option>
                <option value="reviewer">Reviewer</option>
                <option value="command">Command</option>
              </select>
              <small>{roleHelp[step.role]}</small>
            </div>
            <div className="field">
              <label htmlFor={`${id}-max-runs`}>Max runs</label>
              <input
                id={`${id}-max-runs`}
                type="number"
                min={1}
                value={step.max_runs}
                onChange={(event) => patch({ max_runs: Number.parseInt(event.target.value, 10) || 0 })}
              />
              <small>Past this, the group needs attention.</small>
            </div>
          </div>
        </Group>

        {step.role === 'command' ? (
          <CommandStepGroups id={id} step={step} steps={steps} setOutcome={setOutcome} patch={patch} />
        ) : (
          <AgentStepGroups
            id={id}
            step={step}
            steps={steps}
            patch={patch}
            setTarget={setTarget}
            setOutcome={setOutcome}
            shared={shared}
          />
        )}

        <footer className="inspector-foot">
          <button type="button" className="secondary-button danger-text" onClick={onRemove}>
            Remove step
          </button>
        </footer>
      </fieldset>
    </div>
  );
}
