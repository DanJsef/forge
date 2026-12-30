import { Icon } from './Icon';
import { isTicketLane, laneRun, type Lane, type RunState } from './workGroupRuns';

const stateLabels: Record<RunState, string> = {
  done: 'Done',
  working: 'Working',
  attention: 'Needs attention',
  waiting: 'Waiting',
  paused: 'Paused',
  stopped: 'Stopped',
};

export function StateMark({ state }: { state: RunState }) {
  return (
    <span className="state-mark" data-state={state} role="img" aria-label={stateLabels[state]}>
      {state === 'done' && <Icon name="check" />}
    </span>
  );
}

/** Preparation, the tickets and the combined workflow; the one holding the open run lists its runs. */
export function RunList({
  lanes,
  integrated,
  tickets,
  selected,
  select,
}: {
  lanes: Lane[];
  integrated: number;
  tickets: number;
  selected?: string;
  select: (id: string) => void;
}) {
  return (
    <div className="run-list">
      <div className="run-list-progress" role="group" aria-label="Integrated progress">
        {integrated} of {tickets} integrated
        <div className="progress-track" aria-hidden="true">
          {Array.from({ length: tickets }, (_, index) => (
            <span key={index} data-done={index < integrated} />
          ))}
        </div>
      </div>
      <ul>
        {lanes.map((lane) => (
          <LaneItem key={lane.key} lane={lane} selected={selected} select={select} />
        ))}
      </ul>
    </div>
  );
}

function LaneItem({ lane, selected, select }: { lane: Lane; selected?: string; select: (id: string) => void }) {
  const run = laneRun(lane);
  const open = lane.runs.some(({ id }) => id === selected);
  const isTicket = isTicketLane(lane);
  const content = (
    <>
      <StateMark state={lane.state} />{' '}
      <span className="run-lane-copy">
        <span>{lane.title}</span>{' '}
        {isTicket && (
          <small>
            <code>{lane.ticketRef}</code>
            {lane.after.length > 0 && ` · after ${lane.after.join(', ')}`}
          </small>
        )}{' '}
        {lane.startFailure && lane.state === 'attention' && (
          <small className="run-lane-failure">{lane.startFailure}</small>
        )}
      </span>
    </>
  );
  return (
    <li>
      {run ? (
        <button className="list-row run-lane" aria-expanded={open} onClick={() => select(run.id)}>
          {content}
        </button>
      ) : (
        <div className="run-lane">{content}</div>
      )}
      {open && (
        <ul className="run-lane-runs" aria-label={`${lane.title} runs`}>
          {lane.runs.map(({ id, name, state }) => (
            <li key={id}>
              <button className="list-row" aria-current={id === selected || undefined} onClick={() => select(id)}>
                <span>{name}</span> {state && <StateMark state={state} />}
              </button>
            </li>
          ))}
        </ul>
      )}
    </li>
  );
}
