import { useState } from 'react';
import type { ForgeApi } from './api';
import { attachmentIconKindFor, formatAttachmentSize, isImageMediaType } from './attachmentMedia';
import { AttachmentViewer } from './AttachmentViewer';
import { Icon } from './Icon';
import type { Attachment } from './generated/contracts';
import type { AttachmentsController } from './useAttachments';

function AttachmentTypeIcon({ mediaType }: { mediaType: string }) {
  const kind = attachmentIconKindFor(mediaType);
  const common = {
    width: 16,
    height: 16,
    viewBox: '0 0 16 16',
    fill: 'none',
    stroke: 'currentColor',
    strokeWidth: 1.4,
    strokeLinecap: 'round' as const,
    strokeLinejoin: 'round' as const,
    className: 'attachment-icon',
    'aria-hidden': true as const,
  };

  if (kind === 'image') {
    return (
      <svg {...common} data-icon="image">
        <rect x="2" y="2.5" width="12" height="11" rx="1.5" />
        <circle cx="5.5" cy="6" r="1" />
        <path d="M2.5 11.5 6 8l2.5 2.5L10.5 8.5 13.5 11.5" />
      </svg>
    );
  }
  if (kind === 'video') {
    return (
      <svg {...common} data-icon="video">
        <rect x="2" y="3" width="12" height="10" rx="1.5" />
        <path d="M6.5 5.8 10.5 8l-4 2.2Z" />
      </svg>
    );
  }
  if (kind === 'audio') {
    return (
      <svg {...common} data-icon="audio">
        <path d="M3 9V7M6 11V5M9 12.5v-9M12 10V6" />
      </svg>
    );
  }
  if (kind === 'pdf') {
    return (
      <svg {...common} data-icon="pdf">
        <path d="M4 2h5l3 3v9H4Z" />
        <path d="M9 2v3h3M6 9.5h4M6 11.5h2.5" />
      </svg>
    );
  }
  if (kind === 'text') {
    return (
      <svg {...common} data-icon="text">
        <path d="M4 2h5l3 3v9H4Z" />
        <path d="M6 7.5h4M6 9.8h4M6 12h2.5" />
      </svg>
    );
  }
  if (kind === 'archive') {
    return (
      <svg {...common} data-icon="archive">
        <rect x="2.5" y="3" width="11" height="10" rx="1.5" />
        <path d="M2.5 6.5h11M8 6.5v6.5" />
      </svg>
    );
  }
  return (
    <svg {...common} data-icon="file">
      <path d="M4 2h5l3 3v9H4Z" />
      <path d="M9 2v3h3" />
    </svg>
  );
}

export function TicketAttachments({
  attachments: model,
  api,
  ticketRef,
  includeTrash,
  readOnly,
  dropNotice,
}: {
  attachments: AttachmentsController;
  api: ForgeApi;
  ticketRef: string;
  includeTrash: boolean;
  readOnly: boolean;
  dropNotice?: string;
}) {
  const [removing, setRemoving] = useState<Attachment>();
  const [viewer, setViewer] = useState<{ index: number; opener: HTMLElement | null } | null>(null);
  const [brokenThumbnails, setBrokenThumbnails] = useState<Record<string, boolean>>({});

  function markThumbnailBroken(id: string) {
    setBrokenThumbnails((current) => (current[id] ? current : { ...current, [id]: true }));
  }

  function confirmRemove() {
    if (!removing || readOnly || model.removing) return;
    const target = removing;
    setRemoving(undefined);
    void model.remove(target);
  }

  return (
    <section
      className="ticket-attachments"
      aria-label="Attachments"
      onKeyDown={(event) => {
        // Attachment keyboard actions must never bubble into Save ticket.
        if (event.key === 'Enter' && event.metaKey) {
          event.preventDefault();
          event.stopPropagation();
        }
        if (event.key === 'Escape' && removing) {
          event.preventDefault();
          event.stopPropagation();
          setRemoving(undefined);
        }
      }}
    >
      <header className="detail-section-heading">
        <h3>
          Attachments <span>{model.attachments.length}</span>
        </h3>
        {!readOnly && (
          <button type="button" className="quiet-action" onClick={() => void model.pickAndAdd()}>
            <Icon name="plus" /> Add files
          </button>
        )}
      </header>

      {model.addingCount > 0 && (
        <p className="attachment-status loading" role="status">
          Attaching {model.addingCount === 1 ? '1 file' : `${model.addingCount} files`}…
        </p>
      )}

      {dropNotice && (
        <p className="attachment-drop-notice callout warning" role="alert">
          {dropNotice}
        </p>
      )}

      {model.addErrors.length > 0 && (
        <div className="attachment-errors callout danger" role="alert">
          <ul>
            {model.addErrors.map((error, index) => (
              <li key={`${error.fileName}-${index}`}>
                <strong>{error.fileName}</strong>: {error.message}
              </li>
            ))}
          </ul>
        </div>
      )}

      {model.removeError && (
        <p className="callout danger" role="alert">
          {model.removeError}
        </p>
      )}

      {model.readError && (
        <div className="callout danger" role="alert">
          <p>{model.readError}</p>
          <button
            type="button"
            className="secondary-button"
            disabled={model.reading}
            onClick={() => void model.refresh()}
          >
            Retry attachment read
          </button>
        </div>
      )}

      {model.loaded && model.attachments.length === 0 && (
        <p className="attachment-empty empty-state">
          {readOnly ? 'No attachments.' : 'No attachments yet. Drop files here or use Add files to attach them.'}
        </p>
      )}

      {model.attachments.length > 0 && (
        <ol className="attachment-list">
          {model.attachments.map((attachment, index) => {
            const showThumbnail =
              isImageMediaType(attachment.media_type) &&
              Boolean(attachment.stored_path) &&
              !brokenThumbnails[attachment.id];
            return (
              <li key={attachment.id} className="attachment-row">
                <button
                  type="button"
                  className="list-row attachment-open"
                  aria-label={`View ${attachment.name}`}
                  onClick={(event) => setViewer({ index, opener: event.currentTarget })}
                >
                  {showThumbnail ? (
                    <img
                      className="attachment-thumbnail"
                      src={api.attachmentUrl(attachment.stored_path)}
                      alt=""
                      onError={() => markThumbnailBroken(attachment.id)}
                    />
                  ) : (
                    <AttachmentTypeIcon mediaType={attachment.media_type} />
                  )}
                  <span className="attachment-name">{attachment.name}</span>
                  <span className="attachment-meta">
                    <span>{formatAttachmentSize(attachment.size_bytes)}</span>
                    <span aria-hidden="true"> · </span>
                    <time dateTime={attachment.created_at}>{new Date(attachment.created_at).toLocaleString()}</time>
                  </span>
                </button>
                {!readOnly && (
                  <button
                    type="button"
                    className="quiet-action danger-text"
                    aria-label={`Remove ${attachment.name}`}
                    disabled={model.removing}
                    onClick={() => setRemoving(attachment)}
                  >
                    Remove
                  </button>
                )}
              </li>
            );
          })}
        </ol>
      )}

      {viewer !== null && (
        <AttachmentViewer
          attachments={model.attachments}
          initialIndex={viewer.index}
          opener={viewer.opener}
          ticketRef={ticketRef}
          includeTrash={includeTrash}
          api={api}
          onClose={() => setViewer(null)}
        />
      )}

      {removing && (
        <div className="callout danger" role="alertdialog" aria-label={`Permanently remove ${removing.name}`}>
          <p>Permanently remove {removing.name}? This cannot be undone.</p>
          <div className="callout-actions">
            <button
              type="button"
              className="secondary-button danger-text"
              disabled={model.removing}
              onClick={confirmRemove}
            >
              Remove attachment
            </button>
            <button type="button" className="secondary-button" onClick={() => setRemoving(undefined)}>
              Cancel
            </button>
          </div>
        </div>
      )}
    </section>
  );
}
