import { Icon } from './Icon';
import { FormEvent, KeyboardEvent, useRef } from 'react';
import type { ForgeApi } from './api';
import type { Project, Stage, TicketListItem } from './generated/contracts';
import { useTicketCapture } from './useTicketDraft';
import { stageOptions } from './ticketStages';
import { trapFocus } from './keyboard';
import { useDraftGuard } from './DraftGuard';
import { Skeleton, SkeletonLine } from './Skeleton';

export function TicketCaptureDialog({
  project,
  api,
  tickets,
  relationshipsLoading,
  relationshipRefreshError,
  onRetryRelationships,
  initialParentRef,
  initialStage = 'backlog',
  visible,
  resumed,
  onHide,
  onCreated,
  onClose,
}: {
  project: Project;
  api: ForgeApi;
  tickets: TicketListItem[];
  relationshipsLoading: boolean;
  relationshipRefreshError?: string;
  onRetryRelationships(): void;
  initialParentRef?: string;
  initialStage?: Stage;
  visible: boolean;
  resumed: boolean;
  onHide(): void;
  onCreated(ticket: TicketListItem, replayed: boolean): void;
  onClose(): void;
}) {
  const capture = useTicketCapture({ project, api, initialParentRef, initialStage, onCreated, onClose });
  const draft = capture.fields;
  const { phase, note } = capture;
  const dialogRef = useRef<HTMLElement>(null);
  const titleId = `capture-title-${project.id}`;
  const stageId = `capture-stage-${project.id}`;
  const parentId = `capture-parent-${project.id}`;
  const descriptionId = `capture-description-${project.id}`;
  const headingId = `capture-heading-${project.id}`;
  useDraftGuard(`ticket-capture-${project.prefix}`, capture.dirty, capture.uncertain);

  function submit(event: FormEvent) {
    event.preventDefault();
    void capture.submit();
  }

  function handleKeyDown(event: KeyboardEvent<HTMLElement>) {
    if (!visible) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      onHide();
      return;
    }
    trapFocus(event, dialogRef.current);
  }

  return (
    <div className="dialog-backdrop">
      <section
        ref={dialogRef}
        className="dialog ticket-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby={headingId}
        onKeyDown={handleKeyDown}
      >
        <div className="dialog-body">
          <button className="quiet-action dialog-close" aria-label="Hide capture" onClick={onHide}>
            <Icon name="close" />
          </button>
          <h2 id={headingId}>New ticket</h2>
          <p className="capture-project">{project.name}</p>
          {resumed && (
            <p role="status">
              Resuming your retained capture. Finish or Cancel this draft before starting another ticket.
            </p>
          )}
          <form onSubmit={submit}>
            <div className="field">
              <label htmlFor={titleId}>Title</label>
              <input
                id={titleId}
                required
                placeholder="What needs doing?"
                value={draft.title}
                onChange={(event) => capture.edit({ title: event.target.value })}
              />
            </div>
            <div className="field">
              <label htmlFor={stageId}>Stage</label>
              <select
                id={stageId}
                value={draft.stage}
                onChange={(event) => capture.edit({ stage: event.target.value as Stage })}
              >
                {stageOptions.map((stage) => (
                  <option key={stage.value} value={stage.value}>
                    {stage.label}
                  </option>
                ))}
              </select>
            </div>
            <p className="capture-helper">Only a title is required. Description, labels, and blockers can follow.</p>
            {relationshipsLoading && (
              <Skeleton label="Loading parent choices">
                <SkeletonLine width="60%" tall />
              </Skeleton>
            )}
            {relationshipRefreshError && (
              <div className="callout danger" role="alert">
                <strong>Parent choices could not be refreshed.</strong>
                <span>{relationshipRefreshError}</span>
                <button
                  type="button"
                  className="text-button"
                  disabled={relationshipsLoading}
                  onClick={onRetryRelationships}
                >
                  Retry parent choices
                </button>
              </div>
            )}
            <div className="capture-footer">
              <details className="capture-more" open={Boolean(initialParentRef)}>
                <summary className="quiet-action">More options{initialParentRef ? ' · Subticket' : ''}</summary>
                <div className="field">
                  <label htmlFor={parentId}>
                    Parent <small>optional</small>
                  </label>
                  <select
                    id={parentId}
                    aria-label="Parent ticket"
                    value={draft.parentRef}
                    onChange={(event) => capture.edit({ parentRef: event.target.value })}
                  >
                    <option value="">Top-level ticket</option>
                    {tickets.map((ticket) => (
                      <option key={ticket.ref} value={ticket.ref}>
                        {ticket.ref} — {ticket.title}
                      </option>
                    ))}
                  </select>
                </div>
                <div className="field">
                  <label htmlFor={descriptionId}>
                    Description <small>Markdown, optional</small>
                  </label>
                  <textarea
                    id={descriptionId}
                    aria-label="Description Markdown"
                    value={draft.description}
                    onChange={(event) => capture.edit({ description: event.target.value })}
                  />
                </div>
              </details>
              {note && (
                <div
                  className={`callout${phase === 'uncertain' ? ' warning' : phase === 'draft-retained' ? '' : ' danger'}`}
                  role="alert"
                >
                  <strong>
                    {phase === 'uncertain'
                      ? 'Outcome not confirmed'
                      : phase === 'draft-retained'
                        ? 'Newer draft retained'
                        : 'Could not save ticket'}
                  </strong>
                  <span>{note}</span>
                </div>
              )}
              <div className="dialog-actions">
                <button
                  type="button"
                  className="secondary-button"
                  disabled={!capture.canCancel}
                  onClick={capture.cancel}
                >
                  Cancel
                </button>
                <button type="submit" className="primary-button" disabled={!capture.canSubmit}>
                  {phase === 'submitting' ? 'Saving' : phase === 'uncertain' ? 'Retry same request' : 'Create ticket'}
                </button>
              </div>
            </div>
          </form>
        </div>
      </section>
    </div>
  );
}
