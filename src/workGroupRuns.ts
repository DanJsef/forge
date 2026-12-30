import type { AssignmentSummary, GroupSnapshot } from './generated/orchestration';
import { isTerminalGroup } from './TicketWorkGroupResult';

export type RunState = 'done' | 'working' | 'attention' | 'waiting' | 'paused' | 'stopped';
/** One run of a step. Pausing the group pauses the runs that were not finished. A finished run has no state: its summary does not say how it ended. */
export type Run = { id: string; name: string; state?: 'attention' | 'working' | 'paused' };
/** Preparation, one included ticket or the combined workflow, with its runs in the order they started. */
export type Lane = {
  key: string;
  title: string;
  ticketRef: string;
  state: RunState;
  /** The tickets a waiting ticket waits for. */
  after: string[];
  startFailure?: string;
  runs: Run[];
};

/** Forge no longer holds the run's session. */
export const isReleased = ({ root }: Pick<AssignmentSummary, 'root'>) => root === 'exited' || root === 'no_spawn';

/**
 * Forge keeps a finished run's session open but idle: an Implementer's in case a later step sends the work back, and
 * a ticket's last run until it integrates. Its workflow has then moved past its step. A
 * parallel step's target that has its outcome is idle too, while its step waits for the other targets.
 */
function isKeptIdle(
  { id, label, ticket_ref, part = 'ticket', waits_for_targets }: AssignmentSummary,
  group: GroupSnapshot,
) {
  if (waits_for_targets) return true;
  const lane = group.workflow_lanes.find((l) => l.part === part && l.ticket_ref === ticket_ref);
  // A Merger works outside its ticket's workflow, while it holds the integration slot.
  if (!lane || group.integration_slot?.assignment_id === id) return false;
  return label !== lane.step && !label.startsWith(`${lane.step} · `);
}

function runsOf(assignments: AssignmentSummary[], group: GroupSnapshot): Run[] {
  return assignments.map((assignment, index) => {
    const same = (other: AssignmentSummary) => other.label === assignment.label;
    const number = assignments.slice(0, index + 1).filter(same).length;
    // A later run of the step replaces what an earlier one asked.
    const latest = !assignments.slice(index + 1).some(same);
    return {
      id: assignment.id,
      name: number > 1 ? `${assignment.label}, run ${number}` : assignment.label,
      state:
        latest && assignment.attention.length > 0
          ? 'attention'
          : isKeptIdle(assignment, group)
            ? undefined
            : assignment.suspended
              ? 'paused'
              : isReleased(assignment)
                ? undefined
                : 'working',
    };
  });
}

/** What the run list shows, in the order it shows it. */
export function lanesOf(group: GroupSnapshot): Lane[] {
  const integrated = new Set(group.integrated.map((outcome) => outcome.ticket_ref));
  const lane = (part: 'preparation' | 'ticket' | 'combined', ticketRef: string, title: string): Lane => {
    const runs = runsOf(
      group.assignments.filter(
        (assignment) =>
          (assignment.part ?? 'ticket') === part && (part !== 'ticket' || assignment.ticket_ref === ticketRef),
      ),
      group,
    );
    const startFailure = part === 'ticket' ? group.start_failures?.[ticketRef] : undefined;
    const done =
      part === 'ticket'
        ? integrated.has(ticketRef)
        : group.status === 'completed' || group.workflow_lanes.some((l) => l.part === part && l.step === null);
    const state = done
      ? 'done'
      : startFailure || runs.some((run) => run.state === 'attention')
        ? 'attention'
        : runs.some((run) => run.state === 'working')
          ? 'working'
          : runs.some((run) => run.state === 'paused')
            ? 'paused'
            : isTerminalGroup(group.status)
              ? 'stopped'
              : 'waiting';
    const after =
      part === 'ticket' && state === 'waiting'
        ? group.scope.prerequisites
            .filter(
              ({ ticket, dependent_refs, external }) =>
                dependent_refs.includes(ticketRef) &&
                !(external ? ticket.stage === 'done' && !ticket.trashed_at : integrated.has(ticket.ref)),
            )
            .map(({ ticket }) => ticket.ref)
        : [];
    return { key: part === 'ticket' ? ticketRef : part, title, ticketRef, state, after, startFailure, runs };
  };
  const parent = group.scope.parent.ref;
  return [
    ...(group.workflow_lanes.some((l) => l.part === 'preparation') ? [lane('preparation', parent, 'Preparation')] : []),
    ...group.scope.included.map((ticket) => lane('ticket', ticket.ref, ticket.title)),
    lane('combined', parent, 'Combined workflow'),
  ];
}

/** The lane of an included ticket, not Preparation or the combined workflow. */
export const isTicketLane = ({ key, ticketRef }: Lane) => key === ticketRef;

/** The run a lane opens: the one that needs attention, else its latest. */
export const laneRun = ({ runs }: Lane) => runs.find((run) => run.state === 'attention') ?? runs.at(-1);

/** The run a group opens on: one that needs attention, else the latest working or paused one, else the latest. */
export function openingRun(group: GroupSnapshot, lanes: Lane[]) {
  const runs = lanes.flatMap((lane) => lane.runs);
  const working = new Set(runs.filter((run) => run.state === 'working' || run.state === 'paused').map((run) => run.id));
  return (
    runs.find((run) => run.state === 'attention')?.id ??
    group.assignments.filter((assignment) => working.has(assignment.id)).at(-1)?.id ??
    group.assignments.at(-1)?.id
  );
}
