import type { SortDirection, TicketListItem, TicketSort } from './generated/contracts';
import { stageOrder } from './ticketStages';

export function compareTickets(
  left: TicketListItem,
  right: TicketListItem,
  field: TicketSort,
  direction: SortDirection,
): number {
  const primary =
    field === 'title'
      ? left.title.localeCompare(right.title, undefined, { sensitivity: 'base' })
      : field === 'stage'
        ? stageOrder[left.stage] - stageOrder[right.stage]
        : left[field].localeCompare(right[field]);
  const order = primary || Number(left.ref.split('-').at(-1)) - Number(right.ref.split('-').at(-1));
  return direction === 'asc' ? order : -order;
}
