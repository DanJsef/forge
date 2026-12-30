import type { TicketListItem } from './generated/contracts';

export function indexTicketRelationships(tickets: TicketListItem[]) {
  const byRef = new Map<string, TicketListItem>();
  const childrenByParent = new Map<string, TicketListItem[]>();
  for (const ticket of tickets) {
    // Match list lookup semantics: first reference wins, but sibling rows keep list order.
    if (!byRef.has(ticket.ref)) byRef.set(ticket.ref, ticket);
    if (ticket.parent_ref === null) continue;
    const children = childrenByParent.get(ticket.parent_ref);
    if (children) children.push(ticket);
    else childrenByParent.set(ticket.parent_ref, [ticket]);
  }
  return { tickets, byRef, childrenByParent };
}

export type TicketRelationships = ReturnType<typeof indexTicketRelationships>;
