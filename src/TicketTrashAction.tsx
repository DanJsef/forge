import type { useTicketEditing } from './useTicketDraft';

type TrashActions = ReturnType<typeof useTicketEditing>['trash'];

// Presentation only: the retained Ticket module owns review, submission, recovery and gates.
export function TicketTrashAction({ trash }: { trash: TrashActions }) {
  const { preview, note, busy } = trash;
  if (!trash.available) return null;
  return (
    <section className="trash-action" aria-label="Move ticket to trash">
      {!preview && (
        <button
          className="secondary-button danger-text"
          disabled={!trash.canPreview}
          onClick={() => void trash.loadPreview()}
        >
          {busy ? 'Preparing trash preview' : 'Move to trash'}
        </button>
      )}
      {trash.phase === 'previewing' && (
        <p className="loading" role="status">
          Preparing trash preview…
        </p>
      )}
      {preview && (
        <div className="callout danger" role="alert">
          <strong>
            {preview.subtree_count} {preview.subtree_count === 1 ? 'ticket' : 'tickets'} will move to trash.
          </strong>
          <span>
            {preview.removed_link_count} dependency {preview.removed_link_count === 1 ? 'link' : 'links'} will be
            permanently removed and {preview.removed_link_count === 1 ? 'is' : 'are'} not restored later.
          </span>
          <p>Affected: {preview.scope.affected_refs.join(', ')}</p>
          <ul>
            {preview.scope.removed_links.map((link) => (
              <li key={`${link.blocker_ref}-${link.dependent_ref}`}>
                {link.blocker_ref} → {link.dependent_ref}
              </li>
            ))}
          </ul>
          {!preview.scope.removed_links.length && <p>No dependency links will be removed.</p>}
          {note && <p>{note}</p>}
          <div className="callout-actions">
            <button
              className="secondary-button danger-text"
              disabled={!trash.canConfirm && !trash.canRetry}
              onClick={() => void (trash.canRetry ? trash.retry() : trash.confirm())}
            >
              {busy ? 'Moving to trash' : trash.pending ? 'Retry same request' : 'Confirm trash'}
            </button>
            <button className="secondary-button" disabled={!trash.canCancel || busy} onClick={trash.cancel}>
              Cancel
            </button>
          </div>
        </div>
      )}
      {!preview && note && (
        <div className="callout danger" role="alert">
          {note}
        </div>
      )}
    </section>
  );
}
