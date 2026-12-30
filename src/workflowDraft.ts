import type { StepOutcome, StepTarget, WorkflowStep } from './generated/contracts';

/** Pure edits to one workflow part's ordered steps. */

export function addStep(steps: WorkflowStep[]): WorkflowStep[] {
  let number = steps.length + 1;
  while (steps.some((s) => s.name === `Step ${number}`)) number++;
  return [
    ...steps,
    {
      name: `Step ${number}`,
      role: 'implementer',
      targets: [{ name: '', target: '' }],
      runtime: 'pi',
      model: null,
      reasoning: null,
      max_runs: 3,
      outcomes: [{ name: 'done', hint: '', next: null, session: 'continue' }],
    },
  ];
}

export function moveStep(steps: WorkflowStep[], index: number, offset: number): WorkflowStep[] {
  const reordered = [...steps];
  [reordered[index], reordered[index + offset]] = [reordered[index + offset], reordered[index]];
  return reordered;
}

export const removeStep = (steps: WorkflowStep[], index: number) => steps.filter((_, i) => i !== index);

/** Renaming keeps the routes that led to the step, unless a name is shared: those routes are another step's. */
export function renameStep(steps: WorkflowStep[], index: number, to: string): WorkflowStep[] {
  const from = steps[index].name;
  if (from === to) return steps;
  const renamed = steps.map((s, i) => (i === index ? { ...s, name: to } : s));
  if (steps.some((s, i) => i !== index && (s.name === from || s.name === to))) return renamed;
  return renamed.map((s) => ({ ...s, outcomes: s.outcomes.map((o) => (o.next === from ? { ...o, next: to } : o)) }));
}

/** A step's only target uses the step's agent, so its own agent becomes the step's. */
const withOnlyTarget = (step: WorkflowStep, { agent, ...target }: StepTarget): WorkflowStep => ({
  ...step,
  ...agent,
  targets: [target],
});

export function removeTarget(step: WorkflowStep, index: number): WorkflowStep {
  const targets = step.targets.filter((_, i) => i !== index);
  return targets.length === 1 ? withOnlyTarget(step, targets[0]) : { ...step, targets };
}

export type Route = {
  from: number; // step index in the part
  port: number; // outcome index in that step
  to: number | 'done' | 'missing';
  outcome: StepOutcome;
  fresh: boolean;
};

/** Routes never cross parts (ADR 0013): a next no step in this part has is missing. */
export function partRoutes(steps: WorkflowStep[]): Route[] {
  return steps.flatMap((step, from) =>
    step.outcomes.map((outcome, port) => {
      const index = outcome.next === null ? -1 : steps.findIndex((s) => s.name === outcome.next);
      const to = outcome.next === null ? 'done' : index < 0 ? 'missing' : index;
      const fresh = typeof to === 'number' && steps[to].role === 'implementer' && outcome.session === 'fresh';
      return { from, port, to, outcome, fresh };
    }),
  );
}

/** Changes a step's role, keeping its name, max runs and first route. A command step has only a command and that
 * route, its single `succeeded` outcome (ADR 0015); an agent step regains a target and agent selections. */
export function setRole(step: WorkflowStep, role: WorkflowStep['role']): WorkflowStep {
  if (role === step.role) return step;
  const next = step.outcomes[0]?.next ?? null;
  if (role === 'command')
    return {
      name: step.name,
      role,
      targets: [],
      runtime: step.runtime,
      model: null,
      reasoning: null,
      max_runs: step.max_runs,
      outcomes: [{ name: 'succeeded', hint: 'The command succeeded.', next, session: 'continue' }],
      command: '',
    };
  if (step.role === 'command') {
    const { command: _, ...agent } = step;
    return {
      ...agent,
      role,
      targets: [{ name: '', target: '' }],
      outcomes: [{ name: 'done', hint: '', next, session: 'continue' }],
    };
  }
  return role === 'implementer'
    ? withOnlyTarget({ ...step, role }, { ...step.targets[0], name: '' })
    : { ...step, role };
}
