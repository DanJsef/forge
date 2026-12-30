import { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import type { ForgeApi } from './api';
import { formatAttachmentSize, viewerKindFor } from './attachmentMedia';
import { errorMessage } from './errorMessage';
import type { Attachment } from './generated/contracts';
import { trapFocus } from './keyboard';
import { MarkdownPreview } from './MarkdownPreview';
import { useLatest } from './useLatest';
import { Skeleton, SkeletonBlock, SkeletonLine, SkeletonMedia } from './Skeleton';

const FIRST_FOCUSABLE = ':is(button, a[href], input, select, textarea):not(:disabled), [tabindex="0"]';

type TextPreviewState =
  { id: string; status: 'loaded'; content: string; truncated: boolean } | { id: string; status: 'error' };

type PdfCheckState = { id: string; status: 'verified' } | { id: string; status: 'error' };

function AttachmentDetails({ attachment, formattedSize }: { attachment: Attachment; formattedSize: string }) {
  return (
    <dl className="attachment-viewer-details">
      <div>
        <dt>Attachment</dt>
        <dd>{attachment.name}</dd>
      </div>
      <div>
        <dt>Type</dt>
        <dd>{attachment.media_type}</dd>
      </div>
      <div>
        <dt>Size</dt>
        <dd>{formattedSize}</dd>
      </div>
    </dl>
  );
}

export function AttachmentViewer({
  attachments,
  initialIndex,
  opener,
  ticketRef,
  includeTrash,
  api,
  onClose,
}: {
  attachments: Attachment[];
  initialIndex: number;
  opener?: HTMLElement | null;
  ticketRef: string;
  includeTrash: boolean;
  api: ForgeApi;
  onClose(): void;
}) {
  const dialogRef = useRef<HTMLDivElement>(null);
  const [returnTarget] = useState(
    () => opener ?? (document.activeElement instanceof HTMLElement ? document.activeElement : null),
  );
  const [selection, setSelection] = useState<{ id: string | null; index: number }>(() => ({
    id: attachments[initialIndex]?.id ?? null,
    index: initialIndex,
  }));
  const [failedId, setFailedId] = useState<string | null>(null);
  const [textState, setTextState] = useState<TextPreviewState | null>(null);
  const [pdfState, setPdfState] = useState<PdfCheckState | null>(null);
  const [actionError, setActionError] = useState<{ id: string; message: string } | null>(null);

  const idIndex = selection.id ? attachments.findIndex((item) => item.id === selection.id) : -1;
  const clampedIndex =
    attachments.length > 0
      ? idIndex >= 0
        ? idIndex
        : Math.min(Math.max(0, selection.index), attachments.length - 1)
      : -1;

  function selectIndex(nextIndex: number) {
    const bounded = Math.min(Math.max(0, nextIndex), Math.max(0, attachments.length - 1));
    setSelection({ id: attachments[bounded]?.id ?? null, index: bounded });
  }

  const latest = useLatest({ onClose, count: attachments.length, clampedIndex, selectIndex });

  useEffect(() => {
    if (attachments.length === 0) latest.current.onClose();
  }, [attachments.length, latest]);

  useEffect(() => {
    const first = dialogRef.current?.querySelector<HTMLElement>(FIRST_FOCUSABLE);
    (first ?? dialogRef.current)?.focus();

    const handleKeyDown = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        event.stopPropagation();
        return;
      }
      if (event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        latest.current.onClose();
        return;
      }
      if (event.key === 'ArrowLeft') {
        if (
          event.metaKey ||
          event.ctrlKey ||
          event.altKey ||
          event.shiftKey ||
          event.target instanceof HTMLMediaElement
        ) {
          return;
        }
        event.preventDefault();
        latest.current.selectIndex(Math.max(0, latest.current.clampedIndex - 1));
        return;
      }
      if (event.key === 'ArrowRight') {
        if (
          event.metaKey ||
          event.ctrlKey ||
          event.altKey ||
          event.shiftKey ||
          event.target instanceof HTMLMediaElement
        ) {
          return;
        }
        event.preventDefault();
        latest.current.selectIndex(Math.min(Math.max(0, latest.current.count - 1), latest.current.clampedIndex + 1));
        return;
      }
      if (event.key === 'Tab') {
        trapFocus(event, dialogRef.current);
      }
    };

    window.addEventListener('keydown', handleKeyDown, true);
    return () => {
      window.removeEventListener('keydown', handleKeyDown, true);
      if (returnTarget?.isConnected) returnTarget.focus();
    };
  }, [latest, returnTarget]);

  const current = clampedIndex >= 0 ? attachments[clampedIndex] : null;
  const currentId = current?.id ?? null;
  const currentName = current?.name ?? null;
  const kind = current ? viewerKindFor(current.media_type) : 'fallback';
  const isTextKind = kind === 'text' || kind === 'markdown';

  useEffect(() => {
    if (!currentId || !currentName || !isTextKind) return;
    let cancelled = false;
    void api
      .readAttachmentText({ ticket_ref: ticketRef, name: currentName, include_trash: includeTrash })
      .then((result) => {
        if (!cancelled) {
          setTextState({
            id: currentId,
            status: 'loaded',
            content: result.content,
            truncated: result.truncated,
          });
        }
      })
      .catch(() => {
        if (!cancelled) {
          setTextState({ id: currentId, status: 'error' });
        }
      });
    return () => {
      cancelled = true;
    };
  }, [api, currentId, currentName, includeTrash, isTextKind, ticketRef]);

  useEffect(() => {
    if (!currentId || !currentName || kind !== 'pdf') return;
    let cancelled = false;
    void api
      .checkAttachmentFile({ ticket_ref: ticketRef, name: currentName, include_trash: includeTrash })
      .then(() => {
        if (!cancelled) {
          setPdfState({ id: currentId, status: 'verified' });
        }
      })
      .catch(() => {
        if (!cancelled) {
          setPdfState({ id: currentId, status: 'error' });
        }
      });
    return () => {
      cancelled = true;
    };
  }, [api, currentId, currentName, includeTrash, kind, ticketRef]);

  if (!current) return null;

  const url = current.stored_path ? api.attachmentUrl(current.stored_path) : '';
  const currentTextState = textState?.id === current.id ? textState : null;
  const currentPdfState = pdfState?.id === current.id ? pdfState : null;
  const isLoadFailed =
    failedId === current.id ||
    (isTextKind
      ? currentTextState?.status === 'error'
      : kind === 'pdf'
        ? currentPdfState?.status === 'error' || !url
        : kind !== 'fallback' && !url);
  const currentActionError = actionError?.id === current.id ? actionError.message : null;
  const formattedSize = formatAttachmentSize(current.size_bytes);

  async function openInDefaultApp() {
    if (!current) return;
    setActionError(null);
    try {
      await api.openAttachment({ ticket_ref: ticketRef, name: current.name, include_trash: includeTrash });
    } catch (error) {
      setActionError({
        id: current.id,
        message: errorMessage(error, 'The attachment could not be opened in its default application.'),
      });
    }
  }

  async function revealInFinder() {
    if (!current) return;
    setActionError(null);
    try {
      await api.revealAttachment({ ticket_ref: ticketRef, name: current.name, include_trash: includeTrash });
    } catch (error) {
      setActionError({
        id: current.id,
        message: errorMessage(error, 'The attachment could not be revealed in Finder.'),
      });
    }
  }

  return createPortal(
    <div
      className="attachment-viewer-backdrop"
      onKeyDown={(event) => event.stopPropagation()}
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        ref={dialogRef}
        className="attachment-viewer"
        role="dialog"
        aria-modal="true"
        aria-label={`Attachment viewer: ${current.name}`}
        tabIndex={-1}
      >
        <header className="attachment-viewer-header">
          <div className="attachment-viewer-title">
            <h2>{current.name}</h2>
            <span className="attachment-viewer-meta">
              <span>
                {clampedIndex + 1} of {attachments.length}
              </span>
              <span aria-hidden="true"> · </span>
              <span>{current.media_type}</span>
              <span aria-hidden="true"> · </span>
              <span>{formattedSize}</span>
            </span>
          </div>
          <div className="attachment-viewer-actions">
            <button
              type="button"
              className="secondary-button"
              aria-label="Previous attachment"
              disabled={clampedIndex <= 0}
              onClick={() => selectIndex(Math.max(0, clampedIndex - 1))}
            >
              Previous
            </button>
            <button
              type="button"
              className="secondary-button"
              aria-label="Next attachment"
              disabled={clampedIndex >= attachments.length - 1}
              onClick={() => selectIndex(Math.min(attachments.length - 1, clampedIndex + 1))}
            >
              Next
            </button>
            <button type="button" className="secondary-button" onClick={() => void openInDefaultApp()}>
              Open in default app
            </button>
            <button type="button" className="secondary-button" onClick={() => void revealInFinder()}>
              Reveal in Finder
            </button>
            <button type="button" className="text-button" aria-label="Close viewer" onClick={onClose}>
              Close
            </button>
          </div>
        </header>

        {currentActionError && (
          <div className="attachment-viewer-banner" role="alert">
            {currentActionError}
          </div>
        )}

        <div className="attachment-viewer-body">
          {isLoadFailed ? (
            <div className="attachment-viewer-fallback" role="alert">
              <p className="attachment-viewer-error">This attachment&apos;s stored file is missing or unreadable.</p>
              <AttachmentDetails attachment={current} formattedSize={formattedSize} />
            </div>
          ) : kind === 'image' ? (
            <img
              key={current.id}
              className="attachment-viewer-image"
              src={url}
              alt={current.name}
              onError={() => setFailedId(current.id)}
            />
          ) : kind === 'video' ? (
            <video
              key={current.id}
              className="attachment-viewer-video"
              src={url}
              controls
              onError={() => setFailedId(current.id)}
            />
          ) : kind === 'audio' ? (
            <div className="attachment-viewer-audio-wrap">
              <audio
                key={current.id}
                className="attachment-viewer-audio"
                src={url}
                controls
                onError={() => setFailedId(current.id)}
              />
            </div>
          ) : kind === 'pdf' ? (
            currentPdfState?.status === 'verified' ? (
              <iframe
                key={current.id}
                className="attachment-viewer-pdf"
                src={url}
                title={current.name}
                onError={() => setFailedId(current.id)}
              />
            ) : (
              <Skeleton label="Loading attachment">
                <SkeletonMedia />
              </Skeleton>
            )
          ) : isTextKind ? (
            currentTextState?.status === 'loaded' ? (
              <div className="attachment-viewer-text-wrap">
                {currentTextState.truncated && (
                  <div className="attachment-viewer-notice" role="status">
                    <span>Showing the first 1 MB.</span>
                    <button type="button" className="secondary-button" onClick={() => void openInDefaultApp()}>
                      Open in default app
                    </button>
                  </div>
                )}
                {kind === 'markdown' ? (
                  <div className="attachment-viewer-markdown">
                    <MarkdownPreview source={currentTextState.content} api={api} emptyText="This file is empty." />
                  </div>
                ) : (
                  <pre className="attachment-viewer-text">{currentTextState.content}</pre>
                )}
              </div>
            ) : (
              <Skeleton label="Loading attachment">
                <SkeletonBlock>
                  <SkeletonLine tall />
                  <SkeletonLine width="92%" tall />
                  <SkeletonLine width="84%" tall />
                  <SkeletonLine width="56%" tall />
                </SkeletonBlock>
              </Skeleton>
            )
          ) : (
            <div className="attachment-viewer-fallback">
              <p>Preview is not available for this file type.</p>
              <AttachmentDetails attachment={current} formattedSize={formattedSize} />
            </div>
          )}
        </div>
      </div>
    </div>,
    document.body,
  );
}
