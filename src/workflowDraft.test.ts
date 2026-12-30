import { describe, expect, it } from 'vitest';
import type { StepOutcome, WorkflowStep } from './generated/contracts';
import { addStep, moveStep, removeStep, renameStep, partRoutes, removeTarget, setRole } from './workflowDraft';

const outcome = (next: string | null, session: StepOutcome['session'] = 'continue'): StepOutcome => ({
  name: 'o',
  hint: '',
  next,
  session,
});
const step = (
  name: string,
  outcomes: StepOutcome[] = [],
  role: WorkflowStep['role'] = 'implementer',
): WorkflowStep => ({
  name,
  role,
  targets: [{ name: '', target: '' }],
  runtime: 'pi',
  model: null,
  reasoning: null,
  max_runs: 3,
  outcomes,
});
const names = (steps: WorkflowStep[]) => steps.map((s) => s.name);

describe('addStep', () => {
  it('appends a default Implementer step', () => {
    expect(addStep([step('A')])).toEqual([step('A'), step('Step 2', [{ ...outcome(null), name: 'done' }])]);
    expect(addStep([])[0].outcomes).toEqual([{ name: 'done', hint: '', next: null, session: 'continue' }]);
  });

  it('picks a name no step has', () => {
    expect(names(addStep([step('Step 2'), step('Step 3')]))).toEqual(['Step 2', 'Step 3', 'Step 4']);
  });
});

describe('moveStep and removeStep', () => {
  const steps = [step('A'), step('B'), step('C')];
  it('moves a step up or down', () => {
    expect(names(moveStep(steps, 1, -1))).toEqual(['B', 'A', 'C']);
    expect(names(moveStep(steps, 1, 1))).toEqual(['A', 'C', 'B']);
  });
  it('removes a step', () => {
    expect(names(removeStep(steps, 1))).toEqual(['A', 'C']);
  });
});

describe('renameStep', () => {
  it('renames and moves the routes that led to the step', () => {
    const steps = [step('A', [outcome('B')]), step('B', [outcome('B'), outcome(null)])];
    const renamed = renameStep(steps, 1, 'Review');
    expect(names(renamed)).toEqual(['A', 'Review']);
    expect(renamed.flatMap((s) => s.outcomes.map((o) => o.next))).toEqual(['Review', 'Review', null]);
  });

  it('moves no routes when the old or new name is shared', () => {
    const sharedOld = [step('A', [outcome('B')]), step('B'), step('B')];
    expect(renameStep(sharedOld, 1, 'X')[0].outcomes[0].next).toBe('B');
    const sharedNew = [step('A', [outcome('B')]), step('B'), step('C')];
    expect(renameStep(sharedNew, 1, 'C')[0].outcomes[0].next).toBe('B');
  });

  it('changes nothing when renamed to the same name', () => {
    const steps = [step('A', [outcome('A')])];
    expect(renameStep(steps, 0, 'A')).toBe(steps);
  });
});

describe('partRoutes', () => {
  it('classifies next, skip ahead, loop back, self loop, done and missing', () => {
    const steps = [
      step('A', [outcome('B'), outcome('C'), outcome(null), outcome('Gone')]),
      step('B', [outcome('A'), outcome('B')]),
      step('C'),
    ];
    expect(partRoutes(steps).map(({ from, port, to }) => [from, port, to])).toEqual([
      [0, 0, 1],
      [0, 1, 2],
      [0, 2, 'done'],
      [0, 3, 'missing'],
      [1, 0, 0],
      [1, 1, 1],
    ]);
    expect(partRoutes(steps)[0].outcome).toBe(steps[0].outcomes[0]);
  });

  it('is fresh only for fresh routes into Implementers', () => {
    const steps = [
      step('A', [outcome('B', 'fresh'), outcome('A', 'fresh'), outcome('A'), outcome(null, 'fresh')]),
      step('B', [], 'reviewer'),
    ];
    expect(partRoutes(steps).map((r) => r.fresh)).toEqual([false, true, false, false]);
  });
});

describe('setRole', () => {
  it('makes a command step with only a command and its first route, and back', () => {
    const agent = { ...step('Setup', [outcome('Implement'), outcome(null)]), model: 'opus' };
    const command = setRole(agent, 'command');
    expect(command).toEqual({
      ...step('Setup', [{ name: 'succeeded', hint: 'The command succeeded.', next: 'Implement', session: 'continue' }]),
      role: 'command',
      targets: [],
      command: '',
    });
    const back = setRole(command, 'reviewer');
    expect(back).not.toHaveProperty('command');
    expect(back.targets).toEqual([{ name: '', target: '' }]);
    expect(back.outcomes).toEqual([{ name: 'done', hint: '', next: 'Implement', session: 'continue' }]);
  });
});

describe('the last target’s agent', () => {
  const agent = { runtime: 'claude_code' as const, model: 'opus', reasoning: 'high' };
  const target = (name: string) => ({ name, target: `Check ${name}` });
  const parallel: WorkflowStep = {
    ...step('Review', [outcome(null)], 'reviewer'),
    targets: [{ ...target('Standards'), agent }, target('Spec'), target('Security')],
  };

  it('stays on its target while several are left, then becomes the step’s', () => {
    const two = removeTarget(parallel, 2);
    expect(two).toEqual({ ...parallel, targets: parallel.targets.slice(0, 2) });
    const one = removeTarget(two, 1);
    expect(one).toEqual({ ...parallel, ...agent, targets: [target('Standards')] });
    expect(one.targets[0]).not.toHaveProperty('agent');
    expect(removeTarget(two, 0)).toEqual({ ...parallel, targets: [target('Spec')] });
  });

  it('becomes the step’s when it turns into an Implementer', () => {
    const implementer = setRole(parallel, 'implementer');
    expect(implementer).toMatchObject({ ...agent, targets: [{ name: '', target: 'Check Standards' }] });
    expect(implementer.targets[0]).not.toHaveProperty('agent');
  });
});
