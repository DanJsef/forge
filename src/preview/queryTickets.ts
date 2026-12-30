import type { TicketListQuery } from '../api';
import type { TicketListItem } from '../generated/contracts';

// Scenarios own their hierarchy support and sort defaults; this is fixture data only.
export function queryTickets(tickets: TicketListItem[], query: TicketListQuery) {
  const search = query.search?.toLowerCase();
  const matches = tickets.filter(
    (ticket) =>
      (!search || `${ticket.ref} ${ticket.title}`.toLowerCase().includes(search)) &&
      (!query.stages?.length || query.stages.includes(ticket.stage)) &&
      (query.ready == null || ticket.ready === query.ready) &&
      (query.blocked == null || ticket.blocked === query.blocked) &&
      (!query.label_ids?.length || query.label_ids.every((id) => ticket.labels.some((label) => label.id === id))),
  );
  const { sort, direction } = query;
  if (sort) matches.sort((a, b) => a[sort].localeCompare(b[sort]) * (direction === 'desc' ? -1 : 1));
  return matches;
}
