import type { AgentSelection, StepOutcome, Workflow, WorkflowStep } from '../generated/contracts';

const outcome = (name: string, hint: string, next: string | null, session: 'continue' | 'fresh' = 'continue') =>
  ({ name, hint, next, session }) satisfies StepOutcome;

const step = (
  name: string,
  role: WorkflowStep['role'],
  targets: [string, string][],
  outcomes: StepOutcome[],
): WorkflowStep => ({
  name,
  role,
  targets: targets.map(([name, target]) => ({ name, target })),
  runtime: 'pi',
  model: null,
  reasoning: null,
  max_runs: 3,
  outcomes,
});

/** A fixture copy of Forge's built-in workflow. */
export function previewWorkflow(): Workflow {
  return {
    preparation: [],
    ticket: [
      step(
        'Implement',
        'implementer',
        [['', 'Implement the ticket with /tdd at approved test seams. Run focused tests and static checks. Commit.']],
        [outcome('done', 'The ticket is implemented and committed.', null)],
      ),
    ],
    merger: {
      target: "Resolve the conflicts, keeping both sides' intent. Run focused tests for the files you resolved.",
      runtime: 'pi',
      model: null,
      reasoning: null,
    },
    combined: [
      step(
        'Verify',
        'reviewer',
        [['', 'Run the full suites.']],
        [outcome('passed', 'Every suite passed.', 'Review'), outcome('failed', 'A suite failed.', 'Repair', 'fresh')],
      ),
      step(
        'Repair',
        'implementer',
        [['', 'Fix the suite failures below with /tdd. Commit.']],
        [outcome('fixed', 'Every suite failure is fixed.', 'Verify')],
      ),
      step(
        'Review',
        'reviewer',
        [
          ['Standards', 'Review the diff along the /code-review Standards axis.'],
          ['Spec', 'Review the diff along the /code-review Spec axis.'],
        ],
        [
          outcome('changes_required', 'Findings must be fixed.', 'Fix', 'fresh'),
          outcome('approved', 'No findings need fixing.', 'Ponytail'),
        ],
      ),
      step(
        'Ponytail',
        'reviewer',
        [['', 'Run /ponytail-review on the diff from the base.']],
        [
          outcome('ship', 'The verdict is Ship.', null),
          outcome('changes_required', 'Findings must be fixed.', 'Fix', 'fresh'),
        ],
      ),
      step(
        'Fix',
        'implementer',
        [['', 'Fix the findings below with /tdd. Run the full suites. Commit.']],
        [outcome('fixed', 'Every finding is fixed.', 'Ponytail')],
      ),
    ],
  };
}

/** What preparation checks for a workflow, as Forge does: each step's agent keyed `<Part> · <Step>`, each target's own
 * agent keyed `<Part> · <Step> · <Target>`, then the Merger's. */
export function previewStepPreflights(workflow: Workflow): [string, AgentSelection][] {
  const selection = ({ runtime, model, reasoning }: AgentSelection): AgentSelection => ({ runtime, model, reasoning });
  const parts: [string, WorkflowStep[]][] = [
    ['Preparation', workflow.preparation],
    ['Ticket', workflow.ticket],
    ['Combined', workflow.combined],
  ];
  return [
    ...parts.flatMap(([part, steps]) =>
      steps.flatMap((step): [string, AgentSelection][] => {
        const key = `${part} · ${step.name}`;
        const own = step.targets.flatMap(({ name, agent }): [string, AgentSelection][] =>
          agent ? [[`${key} · ${name}`, selection(agent)]] : [],
        );
        return [[key, selection(step)], ...own];
      }),
    ),
    ['Integration · Merger', selection(workflow.merger)],
  ];
}
