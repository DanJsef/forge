import type { Stage, StageTotals, TicketListItem } from './generated/contracts';

const stages: Stage[] = ['backlog', 'to-do', 'in-progress', 'done', 'canceled'];

export function stageTotals(tickets: Pick<TicketListItem, 'stage'>[]): StageTotals {
  const totals: StageTotals = { backlog: 0, 'to-do': 0, 'in-progress': 0, done: 0, canceled: 0 };
  for (const ticket of tickets) totals[ticket.stage]++;
  return totals;
}

export function combineStageTotals(left: StageTotals, right: StageTotals, sign: 1 | -1): StageTotals {
  const totals = { ...left };
  // A total read concurrently with a write can briefly trail the loaded tickets.
  for (const stage of stages) totals[stage] = Math.max(0, left[stage] + sign * right[stage]);
  return totals;
}
