import { createContext, useContext } from 'react';
import type { GroupSnapshot } from './generated/orchestration';

export function isTerminalGroup(status: GroupSnapshot['status']) {
  return status === 'completed' || status === 'stopped' || status === 'rejected';
}

export const TicketResultsContext = createContext<{ results: GroupSnapshot[]; open: (id: string) => void } | null>(
  null,
);

export function TicketWorkGroupResult({ reference }: { reference: string }) {
  const catalog = useContext(TicketResultsContext);
  if (!catalog) return null;
  const latest = catalog.results.find((result) => result.scope.parent.ref === reference);
  return (
    latest && (
      <button className="quiet-action" onClick={() => catalog.open(latest.id)}>
        View work group result
      </button>
    )
  );
}

export function ResultChooser({ group }: { group: GroupSnapshot }) {
  const catalog = useContext(TicketResultsContext);
  if (!catalog || !['completed', 'stopped'].includes(group.status)) return null;
  const runs = catalog.results.filter((run) => run.scope.parent.ref === group.scope.parent.ref);
  return (
    runs.length > 1 && (
      <select
        className="input"
        aria-label="Work group result"
        value={group.id}
        onChange={(event) => catalog.open(event.target.value)}
      >
        {runs.map((run) => (
          <option key={run.id} value={run.id}>
            {new Date(run.started_at).toLocaleString()} · {run.status}
          </option>
        ))}
      </select>
    )
  );
}
