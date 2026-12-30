import { useState } from 'react';
import type { ForgeApi } from './api';
import type { Comment } from './generated/contracts';
import type { CommentsController } from './useComments';
import { MarkdownPreview } from './MarkdownPreview';
import { Skeleton, SkeletonBlock, SkeletonLine } from './Skeleton';
import { LoadMoreTrigger } from './LoadMoreTrigger';

export function TicketComments({
  comments: model,
  api,
  readOnly,
  inTrash,
}: {
  comments: CommentsController;
  api: ForgeApi;
  readOnly: boolean;
  inTrash: boolean;
}) {
  const [deleting, setDeleting] = useState<Comment>();
  const unavailable = readOnly || model.phase !== 'idle';
  function confirmDelete() {
    if (!deleting || unavailable) return;
    model.remove(deleting);
    setDeleting(undefined);
  }
  return (
    <section
      className="ticket-comments"
      aria-label="Comments"
      onKeyDown={(event) => {
        // A comment keyboard action must never bubble into Save ticket.
        if (event.key === 'Enter' && event.metaKey) {
          event.preventDefault();
          event.stopPropagation();
        }
        if (event.key === 'Escape' && deleting) {
          event.preventDefault();
          event.stopPropagation();
          setDeleting(undefined);
        }
      }}
    >
      <header className="detail-section-heading">
        <h3>Comments</h3>
        <button
          className="quiet-action"
          disabled={model.reading || model.phase === 'saving'}
          onClick={() => void model.refresh()}
        >
          Refresh comments
        </button>
      </header>
      {readOnly && (
        <p className="callout" role="status">
          Comments are read-only.{' '}
          {inTrash
            ? 'Restore this ticket from Trash and ensure its project is active to make changes.'
            : 'Restore the archived project to make changes.'}
        </p>
      )}
      <label className="field">
        New comment Markdown
        <textarea
          aria-label="New comment Markdown"
          value={model.body}
          readOnly={readOnly}
          onChange={(event) => model.setBody(event.target.value)}
        />
      </label>
      <button className="primary-button" disabled={unavailable || !model.body.trim()} onClick={model.post}>
        Post comment
      </button>
      {model.phase === 'saving' && (
        <p className="loading" role="status">
          Saving comment… You can keep typing.
        </p>
      )}
      {model.mutationError && (
        <p className="callout danger" role="alert">
          {model.mutationError}
        </p>
      )}
      {model.phase === 'uncertain' && (
        <button className="secondary-button" onClick={model.retry}>
          Retry same comment request
        </button>
      )}
      {model.readError && (
        <div className="callout danger" role="alert">
          <p>{model.readError}</p>
          <button className="secondary-button" disabled={model.reading} onClick={() => void model.refresh()}>
            Retry comment read
          </button>
        </div>
      )}
      {model.reading && model.loaded && !model.paging && (
        <p className="loading" role="status">
          Loading comments…
        </p>
      )}
      {model.reading && !model.loaded && <CommentSkeletons />}
      {model.loaded && !model.comments.length && <p className="empty-state">No comments yet.</p>}
      <ol className="comment-list">
        {model.comments.map((comment) => {
          const draft = model.edits[comment.id];
          const stale = draft && draft.revision !== comment.revision;
          return (
            <li key={comment.id}>
              <article aria-label={`Comment ${comment.id}`}>
                <header>
                  <time dateTime={comment.created_at}>{new Date(comment.created_at).toLocaleString()}</time>
                  {comment.edited_at && <small> · Edited</small>}
                </header>
                <MarkdownPreview source={comment.body} api={api} />
                {draft && (
                  <div className="comment-editor">
                    <label className="field">
                      Edit comment Markdown
                      <textarea
                        aria-label={`Edit comment ${comment.id} Markdown`}
                        readOnly={readOnly}
                        value={draft.body}
                        onChange={(event) => model.editBody(comment.id, event.target.value)}
                      />
                    </label>
                    {stale && (
                      <div className="callout warning" role="alert">
                        <p>This comment changed outside your draft. Review the current text above.</p>
                        <button
                          className="secondary-button"
                          disabled={unavailable}
                          onClick={() => model.reconcile(comment)}
                        >
                          Keep my comment edits against this revision
                        </button>
                      </div>
                    )}
                    <button
                      className="primary-button"
                      disabled={unavailable || Boolean(stale) || !draft.body.trim()}
                      onClick={() => model.save(comment.id)}
                    >
                      Save comment
                    </button>
                    <button
                      className="secondary-button"
                      disabled={model.phase !== 'idle'}
                      onClick={() => model.cancel(comment.id)}
                    >
                      Cancel comment edit
                    </button>
                  </div>
                )}
                {!draft && (
                  <button className="quiet-action" disabled={unavailable} onClick={() => model.edit(comment)}>
                    Edit comment
                  </button>
                )}
                <button
                  className="quiet-action danger-text"
                  disabled={unavailable || Boolean(draft)}
                  onClick={() => setDeleting(comment)}
                >
                  Delete comment
                </button>
              </article>
            </li>
          );
        })}
      </ol>
      {Object.entries(model.edits)
        .filter(([id]) => !model.comments.some((c) => c.id === id))
        .map(([id, draft]) => (
          <div key={id} className="callout warning" role="alert">
            <p>This comment is no longer available. Your draft is retained; it will not be recreated.</p>
            <textarea className="input" aria-label={`Retained comment ${id} draft`} value={draft.body} readOnly />
            <button className="secondary-button" onClick={() => model.cancel(id)}>
              Discard retained comment draft
            </button>
          </div>
        ))}
      {model.paging && <CommentSkeletons />}
      <LoadMoreTrigger
        hasMore={Boolean(model.cursor)}
        loading={model.reading}
        failed={Boolean(model.pageError)}
        onLoad={() => void model.more()}
      />
      {deleting && (
        <div className="callout danger" role="alertdialog" aria-label="Permanently delete comment">
          <p>Permanently delete this comment? This cannot be undone.</p>
          <div className="callout-actions">
            <button className="secondary-button danger-text" disabled={unavailable} onClick={confirmDelete}>
              Permanently delete comment
            </button>
            <button className="secondary-button" onClick={() => setDeleting(undefined)}>
              Cancel deletion
            </button>
          </div>
        </div>
      )}
    </section>
  );
}

function CommentSkeletons() {
  return (
    <Skeleton label="Loading comments">
      <SkeletonBlock>
        <SkeletonLine width="132px" />
        <SkeletonLine tall />
        <SkeletonLine width="94%" tall />
        <SkeletonLine width="48%" tall />
      </SkeletonBlock>
      <SkeletonBlock>
        <SkeletonLine width="132px" />
        <SkeletonLine tall />
        <SkeletonLine width="72%" tall />
      </SkeletonBlock>
    </Skeleton>
  );
}

/** A failed page load: shown once at the top of the ticket pane. */
export function CommentPageError({ comments }: { comments: CommentsController }) {
  if (!comments.pageError) return null;
  return (
    <div className="callout danger" role="alert">
      <p>{comments.pageError}</p>
      <button className="secondary-button" disabled={comments.reading} onClick={() => void comments.more()}>
        Retry
      </button>
    </div>
  );
}
