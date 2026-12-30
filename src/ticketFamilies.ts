import type { SortDirection, Stage, TicketListItem, TicketSort } from './generated/contracts';
import { compareTickets } from './ticketSorting';

export type TicketFamily = {
  ticket: TicketListItem;
  match: boolean;
  children: TicketFamily[];
};

export type TicketFamilyProjection = { families: TicketFamily[]; complete: boolean };

/** Projects a stage's matches with only the committed ancestors required to identify them. */
export function projectStageFamilies(
  matches: TicketListItem[],
  context: TicketListItem[],
  stage: Stage,
  field: TicketSort,
  direction: SortDirection,
): TicketFamilyProjection {
  const stageMatches = matches.filter((ticket) => ticket.stage === stage);
  if (!stageMatches.length) return { families: [], complete: true };
  const tickets = new Map(context.map((ticket) => [ticket.ref, ticket]));
  for (const ticket of stageMatches) tickets.set(ticket.ref, ticket);
  const nodes = new Map<string, TicketFamily>();
  const roots: TicketFamily[] = [];

  for (const match of stageMatches) {
    const path: TicketListItem[] = [];
    const seen = new Set<string>();
    let current: TicketListItem | undefined = match;
    while (current) {
      if (seen.has(current.ref)) return { families: [], complete: false };
      seen.add(current.ref);
      path.push(current);
      if (!current.parent_ref) break;
      current = tickets.get(current.parent_ref);
      if (!current) return { families: [], complete: false };
    }
    let siblings = roots;
    for (const ticket of path.reverse()) {
      let node = nodes.get(ticket.ref);
      if (!node) {
        node = { ticket, match: false, children: [] };
        nodes.set(ticket.ref, node);
        siblings.push(node);
      }
      if (ticket.ref === match.ref) node.match = true;
      siblings = node.children;
    }
  }

  const sort = (items: TicketFamily[]) => {
    items.sort((left, right) => compareTickets(left.ticket, right.ticket, field, direction));
    items.forEach((item) => sort(item.children));
  };
  sort(roots);
  return { families: roots, complete: true };
}
