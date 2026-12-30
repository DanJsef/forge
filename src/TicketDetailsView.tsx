import { TicketWorkGroupResult } from './TicketWorkGroupResult';
import { QueuedChip, type QueuedStatus } from './QueuedChip';
import { Checkbox } from './Checkbox';
import { Fragment, type KeyboardEvent, useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import type { ForgeApi } from './api';
import type {
  Label,
  SortDirection,
  Stage,
  TicketDetails,
  TicketListItem,
  TicketSort,
  TrashResult,
} from './generated/contracts';
import type { TicketRelationships } from './ticketRelationships';
import type { DependencyChange } from './useTicketView';
import { useTicketEditing } from './useTicketDraft';
import { MarkdownPreview } from './MarkdownPreview';
import { stageOptions } from './ticketStages';
import { compareTickets } from './ticketSorting';
import { TicketTrashAction } from './TicketTrashAction';
import { TrashedTicketView } from './TrashedTicketView';
import { useDraftGuard } from './DraftGuard';
import { DependencyColumn } from './DependencyColumn';
import { useComments } from './useComments';
import { CommentPageError, TicketComments } from './TicketComments';
import { useAttachments } from './useAttachments';
import { TicketAttachments } from './TicketAttachments';
import { useTicketFileDrop } from './useTicketFileDrop';
import { Icon } from './Icon';
import { useContextMenu } from './ContextMenu';

type DescriptionTab = 'write' | 'preview';
type SortField = 'created' | 'updated' | 'title' | 'stage';

function SubticketTree({
  parentRef,
  childrenByParent,
  blockerCounts,
  field,
  direction,
  onNavigate,
}: {
  parentRef: string;
  childrenByParent: TicketRelationships['childrenByParent'];
  blockerCounts: Record<string, number>;
  field: TicketSort;
  direction: SortDirection;
  onNavigate(reference: string): void;
}) {
  const children = childrenByParent.get(parentRef);
  if (!children) return null;
  const sorted = [...children].sort((left, right) => compareTickets(left, right, field, direction));
  return (
    <ul className="subticket-tree">
      {sorted.map((child) => {
        const stageLabel = stageOptions.find((option) => option.value === child.stage)?.label ?? child.stage;
        const signal = child.ready ? 'Ready' : child.blocked ? `Blocked by ${blockerCounts[child.ref] ?? '…'}` : '';
        return (
          <li key={child.ref}>
            <button
              className="list-row relationship-link"
              aria-label={`${child.ref} ${child.title} · ${stageLabel}${signal ? ` · ${signal}` : ''}`}
              title={`${child.ref} · ${stageLabel}`}
              onClick={() => onNavigate(child.ref)}
            >
              <span className={`stage-dot ${child.stage}`} aria-hidden="true" />
              <span>{child.title}</span>
              {signal && (
                <small className={child.ready ? 'chip success' : 'chip warning'}>
                  {child.ready ? 'Ready' : `Blocked · ${blockerCounts[child.ref] ?? '…'}`}
                </small>
              )}
            </button>
            <SubticketTree
              parentRef={child.ref}
              childrenByParent={childrenByParent}
              blockerCounts={blockerCounts}
              field={field}
              direction={direction}
              onNavigate={onNavigate}
            />
          </li>
        );
      })}
    </ul>
  );
}

export function TicketDetailsView({
  ticket,
  api,
  relationships,
  blockerCounts,
  labels,
  onClose,
  onCommitted,
  onTrashed,
  dependencyChange,
  onChangeDependency,
  onRetryDependency,
  onNavigate,
  onNewSubticket,
  onPendingMutationRefsChanged,
  onDraftEligibilityChanged,
  externalMutationPending,
  pendingMutationRefs,
  readOnly = false,
  queued,
  barSlot,
  refreshVersion = 0,
}: {
  ticket: TicketDetails;
  api: ForgeApi;
  relationships: TicketRelationships;
  blockerCounts: Record<string, number>;
  labels: Label[];
  onClose(): void;
  onCommitted(ticket: TicketDetails, replayed?: boolean): void;
  onTrashed(result: TrashResult): void;
  dependencyChange?: DependencyChange;
  onChangeDependency(
    reference: string,
    action: 'add' | 'remove',
    blocker: TicketListItem,
    dependent: TicketListItem,
  ): Promise<void>;
  onRetryDependency(reference: string): Promise<void>;
  onNavigate(reference: string): void;
  onNewSubticket(reference: string, trigger: HTMLElement): void;
  onPendingMutationRefsChanged?(ownerRef: string, references: string[]): void;
  onDraftEligibilityChanged?(reference: string, guarded: boolean): void;
  externalMutationPending?: boolean;
  pendingMutationRefs?: Set<string>;
  readOnly?: boolean;
  /** Where the ticket stands in its project's queue. */
  queued?: QueuedStatus;
  /** The Breadcrumb bar's slot while this ticket is the visible page; the trail and chips render there. */
  barSlot?: HTMLElement | null;
  refreshVersion?: number;
}) {
  const { tickets, byRef, childrenByParent } = relationships;
  const editing = useTicketEditing({
    ticket,
    api,
    labels,
    onCommitted,
    dependencyChange,
    readOnly,
    onPendingMutationRefsChanged,
    onDraftEligibilityChanged,
    externalMutationPending,
    pendingMutationRefs,
    onTrashed,
  });
  const {
    committed,
    phase,
    note,
    conflict,
    dirty,
    unknownLabelIds,
    relationshipView,
    save,
    discard,
    keepEditedFields,
  } = editing;
  const inTrash = Boolean(ticket.trashed_at || committed.trashed_at);
  const detailRef = useRef<HTMLElement>(null);
  const attachments = useAttachments(api, ticket.ref, inTrash, refreshVersion, readOnly || inTrash);
  const { dragOver, dropNotice } = useTicketFileDrop({
    api,
    ticketRef: ticket.ref,
    containerRef: detailRef,
    readOnly,
    inTrash,
    onDropPaths: (paths) => void attachments.addPaths(paths),
  });
  const attachmentSection = (
    <TicketAttachments
      attachments={attachments}
      api={api}
      ticketRef={ticket.ref}
      includeTrash={inTrash}
      readOnly={readOnly || inTrash}
      dropNotice={dropNotice}
    />
  );
  const comments = useComments(api, ticket.ref, inTrash, refreshVersion, readOnly || inTrash);
  const commentSection = (
    <TicketComments comments={comments} api={api} readOnly={readOnly || inTrash} inTrash={inTrash} />
  );
  const { title, stage, description, parentRef, labelIds } = editing.fields;
  const [descriptionTab, setDescriptionTab] = useState<DescriptionTab>('preview');
  const [sortField, setSortField] = useState<SortField>('created');
  const [sortDirection, setSortDirection] = useState<SortDirection>('desc');
  const [blockedByRef, setBlockedByRef] = useState('');
  const [blocksRef, setBlocksRef] = useState('');
  const ancestorMenu = useContextMenu();
  // The menu draws only while the ticket owns the bar; don't let it come back later.
  if (!barSlot && ancestorMenu.menu) ancestorMenu.close();
  const titleRef = useRef<HTMLInputElement>(null);
  const stageRef = useRef<HTMLSelectElement>(null);

  useDraftGuard(
    `ticket-fields-${committed.ref}`,
    dirty,
    editing.uncertain,
    JSON.stringify({
      ticket: phase === 'uncertain',
      dependency: dependencyChange?.phase === 'uncertain',
      trash: editing.trash.uncertain,
    }),
  );

  useEffect(() => {
    if (!editing.completedDependency) return;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- the pickers clear when the hook reports a completed dependency write, which render cannot observe as an event.
    setBlockedByRef('');
    setBlocksRef('');
  }, [editing.completedDependency]);

  function changeDependency(action: 'add' | 'remove', blockerRef: string, dependentRef: string) {
    if (!editing.canChangeDependency || !blockerRef || !dependentRef) return;
    const blocker = blockerRef === committed.ref ? committed : byRef.get(blockerRef);
    const dependent = dependentRef === committed.ref ? committed : byRef.get(dependentRef);
    if (blocker && dependent) void onChangeDependency(committed.ref, action, blocker, dependent);
  }

  function selectDescriptionTab(tab: DescriptionTab, focus = false) {
    setDescriptionTab(tab);
    if (focus) queueMicrotask(() => document.getElementById(`description-${tab}-tab-${committed.ref}`)?.focus());
  }

  function handleDescriptionTabKeyDown(event: KeyboardEvent<HTMLButtonElement>) {
    let next: DescriptionTab | undefined;
    if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
      next = descriptionTab === 'write' ? 'preview' : 'write';
    } else if (event.key === 'Home') {
      next = 'write';
    } else if (event.key === 'End') {
      next = 'preview';
    }
    if (next) {
      event.preventDefault();
      selectDescriptionTab(next, true);
    }
  }

  function handleKeyDown(event: KeyboardEvent<HTMLElement>) {
    // The "…" menu is portalled into the bar but still bubbles here; it owns its keys.
    if (event.target instanceof Element && event.target.closest('[role="menu"]')) return;
    if (event.key === 'Escape' && !event.defaultPrevented) {
      event.preventDefault();
      onClose();
    } else if (!readOnly && event.key === 'Enter' && event.metaKey) {
      event.preventDefault();
      save();
    } else if (
      event.target === event.currentTarget ||
      !(
        event.target instanceof HTMLInputElement ||
        event.target instanceof HTMLSelectElement ||
        event.target instanceof HTMLTextAreaElement
      )
    ) {
      if (event.key.toLowerCase() === 'e') {
        event.preventDefault();
        titleRef.current?.focus();
      } else if (event.key.toLowerCase() === 's') {
        event.preventDefault();
        stageRef.current?.focus();
      }
    }
  }

  // More than three ancestors: first, "…" for the middle, then the direct parent, so the trail stays one line.
  const ancestors = inTrash ? [] : committed.ancestor_refs;
  const collapse = ancestors.length > 3;
  const shownAncestors = collapse ? [ancestors[0], ancestors[ancestors.length - 1]] : ancestors;
  const hiddenAncestors = collapse ? ancestors.slice(1, -1) : [];
  const trail =
    barSlot &&
    createPortal(
      <>
        <span className="ticket-trail">
          {shownAncestors.map((reference, index) => {
            const ancestor = byRef.get(reference);
            const name = `${reference} ${ancestor?.title ?? ''}`.trim();
            return (
              <Fragment key={reference}>
                {index === 1 && hiddenAncestors.length > 0 && (
                  <>
                    <span aria-hidden="true">/</span>
                    <button
                      className="quiet-action ticket-crumb-more"
                      aria-label="Hidden ancestors"
                      aria-haspopup="menu"
                      title="Hidden ancestors"
                      onClick={(event) =>
                        ancestorMenu.openBelow(
                          'Hidden ancestors',
                          hiddenAncestors.map((hidden) => ({
                            label: `${hidden} ${byRef.get(hidden)?.title ?? ''}`.trim(),
                            run: () => onNavigate(hidden),
                          })),
                          event.currentTarget,
                        )
                      }
                    >
                      …
                    </button>
                  </>
                )}
                <span aria-hidden="true">/</span>
                <button
                  className="quiet-action ticket-crumb"
                  aria-label={name}
                  title={name}
                  onClick={() => onNavigate(reference)}
                >
                  {ancestor?.title ?? reference}
                </button>
              </Fragment>
            );
          })}
        </span>
        {ancestorMenu.menu}
        <span aria-hidden="true">/</span>
        <span className="ticket-ref ticket-crumb-current" aria-current="page">
          {committed.ref}
        </span>
        {inTrash ? (
          <span className="chip">Trash</span>
        ) : (
          <>
            <TicketWorkGroupResult reference={committed.ref} />
            <QueuedChip status={queued} />
            {relationshipView.ready ? (
              <span className="chip success">Ready</span>
            ) : (
              relationshipView.unmet_blocker_refs.length > 0 && (
                <span className="chip warning">Blocked · {relationshipView.unmet_blocker_refs.length}</span>
              )
            )}
          </>
        )}
      </>,
      barSlot,
    );

  if (ticket.trashed_at || committed.trashed_at) {
    return (
      <>
        {trail}
        <TrashedTicketView
          ticket={ticket.trashed_at ? ticket : committed}
          api={api}
          containerRef={detailRef}
          attachments={attachmentSection}
        >
          <TicketTrashAction trash={editing.trash} />
          {commentSection}
        </TrashedTicketView>
      </>
    );
  }

  return (
    <article ref={detailRef} className="ticket-page ticket-editor" onKeyDown={handleKeyDown} tabIndex={-1}>
      {dragOver && (
        <div className="ticket-drop-overlay" role="status" aria-live="polite">
          <div className="ticket-drop-overlay-card">
            <strong>Drop to attach</strong>
            <span>Files will be attached to {committed.ref}</span>
          </div>
        </div>
      )}
      {trail}
      <CommentPageError comments={comments} />
      <label className="sr-only" htmlFor={`title-${committed.ref}`}>
        Title
      </label>
      <h2 className="ticket-title-heading" aria-label={title}>
        <input
          className="ticket-title-input"
          ref={titleRef}
          id={`title-${committed.ref}`}
          aria-label="Title"
          value={title}
          disabled={readOnly}
          onChange={(event) => editing.edit({ title: event.target.value })}
        />
      </h2>
      <aside className="ticket-sidebar" aria-label="Ticket properties">
        <div className="ticket-properties">
          <div className="ticket-edit-fields">
            <div className="ticket-property-row">
              <label htmlFor={`stage-${committed.ref}`}>Stage</label>
              <select
                className="input"
                ref={stageRef}
                id={`stage-${committed.ref}`}
                aria-label="Stage"
                value={stage}
                disabled={readOnly}
                onChange={(event) => editing.edit({ stage: event.target.value as Stage })}
              >
                {stageOptions.map((option) => (
                  <option key={option.value} value={option.value}>
                    {option.label}
                  </option>
                ))}
              </select>
            </div>
            <div className="ticket-property-row">
              <label htmlFor={`parent-${committed.ref}`}>Parent</label>
              <select
                className="input"
                id={`parent-${committed.ref}`}
                aria-label="Parent ticket"
                value={parentRef}
                disabled={readOnly}
                onChange={(event) => editing.edit({ parentRef: event.target.value })}
              >
                <option value="">Top-level ticket</option>
                {tickets
                  .filter((candidate) => candidate.ref !== committed.ref)
                  .map((candidate) => (
                    <option key={candidate.ref} value={candidate.ref}>
                      {candidate.ref} · {candidate.title}
                    </option>
                  ))}
              </select>
            </div>
          </div>
          <div className="ticket-label-property">
            <span>Labels</span>
            <details className="label-chooser" open={unknownLabelIds.length ? true : undefined}>
              <summary className="quiet-action" aria-label="Edit ticket labels">
                {labelIds.length
                  ? labelIds.map((id) => labels.find((label) => label.id === id)?.name ?? id).join(' · ')
                  : 'None'}{' '}
                {!readOnly && <Icon name="plus" />}
              </summary>
              <fieldset disabled={readOnly} aria-label="Ticket labels">
                {labels.map((label) => (
                  <label key={label.id}>
                    <Checkbox
                      checked={labelIds.includes(label.id)}
                      onChange={() =>
                        editing.edit({
                          labelIds: labelIds.includes(label.id)
                            ? labelIds.filter((id) => id !== label.id)
                            : [...labelIds, label.id],
                        })
                      }
                    />
                    {label.name}
                  </label>
                ))}
                {!labels.length && !unknownLabelIds.length && <p className="empty-state">No project labels.</p>}
                {unknownLabelIds.map((id) => (
                  <div className="callout danger label-validation" role="alert" key={id}>
                    <span>
                      {id} is no longer available in this project. Refresh labels or clear the stale assignment before
                      saving.
                    </span>
                    <button
                      className="text-button"
                      onClick={() => editing.edit({ labelIds: labelIds.filter((labelId) => labelId !== id) })}
                    >
                      Clear unavailable label {id}
                    </button>
                  </div>
                ))}
              </fieldset>
            </details>
          </div>
        </div>

        <div className="ticket-relationships">
          <section className="dependencies" aria-label="Dependencies">
            <DependencyColumn
              heading="Blocked by"
              references={relationshipView.blocker_refs}
              unmetCount={relationshipView.unmet_blocker_refs.length}
              currentRef={committed.ref}
              relationships={relationships}
              selected={blockedByRef}
              addLabel="Add blocker"
              disabled={!editing.canChangeDependency}
              onSelected={setBlockedByRef}
              onAdd={(reference) => changeDependency('add', reference, committed.ref)}
              onRemove={(reference) => changeDependency('remove', reference, committed.ref)}
              onNavigate={onNavigate}
            />
            <DependencyColumn
              heading="Blocks"
              references={relationshipView.dependent_refs}
              currentRef={committed.ref}
              relationships={relationships}
              selected={blocksRef}
              addLabel="Add dependent"
              disabled={!editing.canChangeDependency}
              onSelected={setBlocksRef}
              onAdd={(reference) => changeDependency('add', committed.ref, reference)}
              onRemove={(reference) => changeDependency('remove', committed.ref, reference)}
              onNavigate={onNavigate}
            />
            {(dependencyChange?.phase === 'uncertain' || dependencyChange?.phase === 'refresh-needed') && (
              <div className="callout warning" role="alert">
                <strong>
                  {dependencyChange.phase === 'refresh-needed'
                    ? 'Dependency refresh needed'
                    : 'Dependency outcome not confirmed'}
                </strong>
                <span>{dependencyChange.note}</span>
                <button
                  className="text-button"
                  disabled={readOnly}
                  onClick={() => void onRetryDependency(committed.ref)}
                >
                  {dependencyChange.phase === 'refresh-needed' ? 'Retry refresh' : 'Retry same request'}
                </button>
              </div>
            )}
            {(dependencyChange?.phase === 'failed' ||
              (dependencyChange?.phase === 'complete' && phase !== 'conflict')) && (
              <p className="edit-state" role="status">
                {dependencyChange.note}
              </p>
            )}
          </section>

          <section className="subtickets" aria-labelledby={`subtickets-${committed.ref}`}>
            <header className="detail-section-heading">
              <h3 id={`subtickets-${committed.ref}`}>
                Subtickets <span>{committed.direct_subticket_count}</span>
              </h3>
              <details className="subticket-sort">
                <summary className="quiet-action" aria-label="Subticket sorting">
                  Sort
                </summary>
                <div className="menu">
                  <select
                    className="input"
                    aria-label="Sort subtickets by"
                    value={sortField}
                    onChange={(event) => setSortField(event.target.value as SortField)}
                  >
                    <option value="created">Created</option>
                    <option value="updated">Updated</option>
                    <option value="title">Title</option>
                    <option value="stage">Stage</option>
                  </select>
                  <select
                    className="input"
                    aria-label="Sort direction"
                    value={sortDirection}
                    onChange={(event) => setSortDirection(event.target.value as SortDirection)}
                  >
                    <option value="asc">Ascending</option>
                    <option value="desc">Descending</option>
                  </select>
                </div>
              </details>
              <button
                className="quiet-action"
                aria-label="Add subticket"
                disabled={!editing.canNewSubticket}
                onClick={(event) => onNewSubticket(committed.ref, event.currentTarget)}
              >
                <Icon name="plus" /> Add
              </button>
            </header>
            {childrenByParent.has(committed.ref) ? (
              <SubticketTree
                parentRef={committed.ref}
                childrenByParent={childrenByParent}
                blockerCounts={blockerCounts}
                field={sortField === 'created' ? 'created_at' : sortField === 'updated' ? 'updated_at' : sortField}
                direction={sortDirection}
                onNavigate={onNavigate}
              />
            ) : (
              <p className="empty-state">No subtickets yet</p>
            )}
          </section>

          <section className="ticket-metadata" aria-label="Ticket timestamps">
            <p>
              Created <time dateTime={committed.created_at}>{new Date(committed.created_at).toLocaleString()}</time>
              <br />
              Updated <time dateTime={committed.updated_at}>{new Date(committed.updated_at).toLocaleString()}</time>
            </p>
          </section>
        </div>
        {attachmentSection}
      </aside>

      <div className="ticket-main">
        <section className="description-editor" aria-labelledby={`description-label-${committed.ref}`}>
          <div className="description-heading">
            <span id={`description-label-${committed.ref}`}>Description · Markdown</span>
            <div className="tabs description-tabs" role="tablist" aria-label="Description mode">
              <button
                id={`description-write-tab-${committed.ref}`}
                role="tab"
                tabIndex={descriptionTab === 'write' ? 0 : -1}
                aria-selected={descriptionTab === 'write'}
                aria-controls={`description-write-${committed.ref}`}
                onKeyDown={handleDescriptionTabKeyDown}
                onClick={() => selectDescriptionTab('write')}
              >
                Write
              </button>
              <button
                id={`description-preview-tab-${committed.ref}`}
                role="tab"
                tabIndex={descriptionTab === 'preview' ? 0 : -1}
                aria-selected={descriptionTab === 'preview'}
                aria-controls={`description-preview-${committed.ref}`}
                onKeyDown={handleDescriptionTabKeyDown}
                onClick={() => selectDescriptionTab('preview')}
              >
                Preview
              </button>
            </div>
          </div>
          <div
            id={`description-write-${committed.ref}`}
            role="tabpanel"
            aria-labelledby={`description-write-tab-${committed.ref}`}
            hidden={descriptionTab !== 'write'}
          >
            <textarea
              className="input"
              aria-label="Description Markdown"
              value={description}
              disabled={readOnly}
              onChange={(event) => editing.edit({ description: event.target.value })}
            />
          </div>
          <div
            id={`description-preview-${committed.ref}`}
            role="tabpanel"
            aria-labelledby={`description-preview-tab-${committed.ref}`}
            hidden={descriptionTab !== 'preview'}
          >
            <MarkdownPreview source={description} api={api} />
          </div>
        </section>

        {phase === 'saving' && (
          <p className="edit-state" role="status">
            Saving… You can keep editing.
          </p>
        )}
        {phase === 'saved' && (
          <p className="edit-state saved" role="status">
            Saved
          </p>
        )}
        {phase === 'newer' && (
          <div className="callout" role="status">
            <strong>Newer draft retained</strong>
            <span>{note}</span>
          </div>
        )}
        {phase === 'failed' && (
          <div className="callout danger" role="alert">
            <strong>Save failed</strong>
            <span>{note}</span>
          </div>
        )}
        {phase === 'uncertain' && (
          <div className="callout warning" role="alert">
            <strong>Outcome not confirmed</strong>
            <span>{note}</span>
          </div>
        )}
        {phase === 'conflict' && conflict && (
          <div className="callout warning conflict-review" role="alert">
            <strong>{conflict.source === 'refresh' ? 'Review refreshed ticket' : 'Review current ticket'}</strong>
            <p>{note}</p>
            <dl>
              <div>
                <dt>Current title</dt>
                <dd>{conflict.current.title}</dd>
              </div>
              <div>
                <dt>Current stage</dt>
                <dd>{stageOptions.find((option) => option.value === conflict.current.stage)?.label}</dd>
              </div>
              <div>
                <dt>Current parent</dt>
                <dd>{conflict.current.parent_ref ?? 'Top-level ticket'}</dd>
              </div>
              <div>
                <dt>Current labels</dt>
                <dd>{conflict.current.labels.map((label) => label.name).join(' · ') || 'None'}</dd>
              </div>
              <div>
                <dt>Description</dt>
                <dd>{conflict.current.description ?? 'None'}</dd>
              </div>
            </dl>
            <button className="secondary-button" onClick={keepEditedFields}>
              Keep my edited fields
            </button>
          </div>
        )}

        {!readOnly && (
          <div className="ticket-save-strip">
            <span className="save-strip-state">{dirty ? 'Unsaved changes' : 'No changes'}</span>
            <div className="ticket-edit-actions">
              <button className="secondary-button" disabled={!editing.canDiscard} onClick={discard}>
                Discard
              </button>
              {phase === 'uncertain' ? (
                <button className="primary-button" onClick={() => void editing.retry()}>
                  Retry same request
                </button>
              ) : (
                <button className="primary-button" disabled={!editing.canSave} onClick={save} aria-label="Save changes">
                  Save <kbd>⌘ ↵</kbd>
                </button>
              )}
            </div>
          </div>
        )}

        <TicketTrashAction trash={editing.trash} />
        {commentSection}
      </div>
    </article>
  );
}
