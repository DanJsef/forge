import type { ReactNode, RefObject } from 'react';
import { type ForgeApi } from './api';
import type { TicketDetails } from './generated/contracts';
import { TicketWorkGroupResult } from './TicketWorkGroupResult';
import { MarkdownPreview } from './MarkdownPreview';

export function TrashedTicketView({
  ticket,
  api,
  containerRef,
  attachments,
  children,
}: {
  ticket: TicketDetails;
  api: ForgeApi;
  containerRef?: RefObject<HTMLElement | null>;
  attachments?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <article ref={containerRef} className="ticket-page ticket-editor" tabIndex={-1}>
      <h2 className="ticket-title-heading ticket-title">{ticket.title}</h2>
      <aside className="ticket-sidebar" aria-label="Ticket properties">
        <dl className="ticket-fields ticket-read-fields">
          <div>
            <dt>Stage</dt>
            <dd>{ticket.stage}</dd>
          </div>
          <div>
            <dt>Parent</dt>
            <dd>{ticket.parent_ref ?? 'Top-level ticket'}</dd>
          </div>
          <div>
            <dt>Trashed</dt>
            <dd>{ticket.trashed_at}</dd>
          </div>
          <div>
            <dt>Labels</dt>
            <dd>{ticket.labels.length ? ticket.labels.map((label) => label.name).join(', ') : 'None'}</dd>
          </div>
        </dl>
        {attachments}
      </aside>
      <div className="ticket-main">
        <TicketWorkGroupResult reference={ticket.ref} />
        <div className="callout" role="status">
          <strong>This ticket is in trash and cannot be edited.</strong>
          <span>Its fields, hierarchy, labels, stage and timestamps remain available for inspection.</span>
        </div>
        <MarkdownPreview source={ticket.description ?? ''} api={api} />
        {children}
      </div>
    </article>
  );
}
