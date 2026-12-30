import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type FormEvent } from 'react';
import { type ForgeApi, UncertainOutcome } from './api';
import type {
  CreateLabel,
  DeleteLabel,
  Label,
  LabelDeletionPreview,
  LabelRequirement,
  LabelSettings,
  RenameLabel,
  TicketAction,
} from './generated/contracts';
import { errorMessage } from './errorMessage';
import { useDraftGuard } from './DraftGuard';
import { Checkbox } from './Checkbox';
import { Icon } from './Icon';
import { Skeleton, SkeletonBlock, SkeletonLine } from './Skeleton';
import { useLatest } from './useLatest';

type Pending =
  | { kind: 'create'; request: CreateLabel }
  | { kind: 'rename'; request: RenameLabel }
  | { kind: 'delete'; request: DeleteLabel };

/** A typed name: for the label with this ID, or for a new label without one. */
type NameDraft = { id?: string; name: string };

/** What the last action came to; without a tone it succeeded. */
type Message = { text: string; tone?: 'warning' | 'danger' };

const actionNames: Record<TicketAction, string> = { queue_work_group: 'Queue work groups' };

/** The store's reason for keeping a label that an action requires. */
function requiredReason(error: unknown) {
  const { code, details } = error as { code?: string; details?: { required_by?: TicketAction } };
  return code === 'domain_restriction' && details?.required_by
    ? errorMessage(error, 'An action requires this label.')
    : undefined;
}

/** Approximates the store's case folding, which also matches ß with SS. */
const nameKey = (name: string) => name.trim().toLowerCase().toUpperCase();

/** Project settings' Labels section: the project's labels, and the selected one's name, use, requirements and deletion. */
export function LabelManager({
  projectPrefix,
  labels,
  api,
  visible,
  pendingMutationRefs,
  onChanged,
  readOnly,
}: {
  projectPrefix: string;
  labels: Label[];
  api: ForgeApi;
  visible: boolean;
  pendingMutationRefs: ReadonlySet<string>;
  onChanged(labels: Label[]): void;
  readOnly: boolean;
}) {
  const id = useId();
  const [selectedId, setSelectedId] = useState<string>();
  const [draft, setDraft] = useState<NameDraft>();
  const [deletePreview, setDeletePreview] = useState<LabelDeletionPreview>();
  const [refusal, setRefusal] = useState<{ id: string; reason: string }>();
  const [previewing, setPreviewing] = useState(false);
  const [pending, setPending] = useState<Pending>();
  const [message, setMessage] = useState<Message>();
  /** Undefined until read since the section opened, or when the last read failed. */
  const [settings, setSettings] = useState<LabelSettings>();
  const [readFailure, setReadFailure] = useState<string>();
  const [requiring, setRequiring] = useState(false);

  const selected = labels.find((label) => label.id === selectedId);
  const creating = !readOnly && !!draft && draft.id === undefined;
  const rename = selected && draft?.id === selected.id ? draft : undefined;
  const hasDraft = creating ? Boolean(draft.name) : Boolean(rename && rename.name !== selected?.name);
  const deletion = deletePreview?.label.id === selected?.id ? deletePreview : undefined;
  const refused = refusal && refusal.id === selected?.id ? refusal : undefined;
  useDraftGuard(`labels-${projectPrefix}`, hasDraft, Boolean(pending && message));

  const [wasVisible, setWasVisible] = useState(visible);
  if (visible !== wasVisible) {
    setWasVisible(visible);
    if (visible) {
      setSettings(undefined);
      setReadFailure(undefined);
      setRefusal(undefined);
      // Opening the section selects anew, unless that would drop unfinished work.
      if (!hasDraft && !pending && !deletion) {
        setSelectedId(undefined);
        setDraft(undefined);
      }
    } else if (!pending) {
      // Cleared on leaving, not on opening, so a failure that arrives while hidden is still seen.
      setMessage(undefined);
    }
  } else if (!selected && (settings || readFailure)) {
    // Keeps the selection on one label by ID. Without one, or when it is gone, selects the required label, else the first.
    const required = labels.find((label) => settings?.requirements.some(({ label_id }) => label_id === label.id));
    const next = (required ?? labels[0])?.id;
    if (next !== selectedId) setSelectedId(next);
  }

  const latest = useLatest({ draft, selectedId });

  const latestRead = useRef(0);
  /** Only the latest read counts, so an answer from before a change never shows after it. */
  const readSettings = useCallback(async () => {
    const read = ++latestRead.current;
    try {
      const value = await api.labelSettings(projectPrefix);
      if (read !== latestRead.current) return;
      setSettings(value);
      // A refusal ends with its requirement.
      setRefusal((held) => (value.requirements.some(({ label_id }) => label_id === held?.id) ? held : undefined));
      setReadFailure(undefined);
    } catch (error) {
      if (read !== latestRead.current) return;
      setSettings(undefined);
      setReadFailure(errorMessage(error, 'The label settings could not be loaded.'));
    }
  }, [api, projectPrefix]);
  // Every refresh of the project hands over a new list, so the counts and requirements follow it.
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- it sets state only once the read has answered.
    if (visible) void readSettings();
  }, [readSettings, labels, visible]);

  // A control that disappears or is disabled by its own action hands its focus on; focus elsewhere is left alone.
  const nextFocus = useRef<'row' | 'name' | 'delete' | 'new' | TicketAction>(undefined);
  useLayoutEffect(() => {
    const target = nextFocus.current;
    if (!target) return;
    nextFocus.current = undefined;
    const active = document.activeElement;
    if (!visible || (active && active !== document.body && !active.matches(':disabled'))) return;
    const element = document.getElementById(target === 'row' ? `${id}-row-${selectedId}` : `${id}-${target}`);
    (element ?? document.getElementById(`${id}-new`))?.focus();
  });

  function select(label: Label) {
    setSelectedId(label.id);
    setDraft(undefined);
    closeDeletion();
  }

  function closeDeletion() {
    setDeletePreview(undefined);
    setRefusal(undefined);
    if (!pending) setMessage(undefined);
  }

  /** Shows why the label is kept, with the requirement that keeps it; returns whether that was the error. */
  function refuseDeletion(labelId: string, error: unknown) {
    const reason = requiredReason(error);
    if (!reason) return false;
    setDeletePreview(undefined);
    setRefusal({ id: labelId, reason });
    void readSettings();
    return true;
  }

  async function previewDeletion(label: Label, changed = false) {
    setPreviewing(true);
    setMessage(undefined);
    try {
      const preview = await api.previewDeleteLabel(projectPrefix, label.id, label.revision);
      if (latest.current.selectedId !== label.id) return;
      setDeletePreview(preview);
      if (changed)
        setMessage({
          text: 'The affected tickets changed. Review the refreshed scope before confirming again.',
          tone: 'warning',
        });
    } catch (error) {
      if (latest.current.selectedId !== label.id) return;
      if (refuseDeletion(label.id, error)) return;
      nextFocus.current = 'delete';
      setMessage({ text: errorMessage(error, 'The deletion scope could not be loaded.'), tone: 'danger' });
    } finally {
      setPreviewing(false);
    }
  }

  /** Reads the labels after a committed change; returns why that failed, if it did. */
  async function refreshLabels(): Promise<Message | undefined> {
    try {
      onChanged(await api.listLabels(projectPrefix));
    } catch (error) {
      return {
        text: `The label change committed, but current labels could not be refreshed. ${errorMessage(error, 'Retry refresh.')}`,
        tone: 'danger',
      };
    }
  }

  async function send(submission: Pending) {
    setPending(submission);
    setMessage(undefined);
    try {
      if (submission.kind === 'delete') {
        await api.deleteLabel(submission.request);
        setDeletePreview(undefined);
        const failure = await refreshLabels();
        nextFocus.current = 'row';
        setPending(undefined);
        setMessage(failure ?? { text: 'Label deleted.' });
        return;
      }

      const creation = submission.kind === 'create';
      const { label, changed } = creation
        ? await api.createLabel(submission.request)
        : await api.renameLabel(submission.request);
      const failure = await refreshLabels();
      const typed = latest.current.draft;
      const own = typed && typed.id === (creation ? undefined : label.id);
      const newer = own && typed.name !== submission.request.input.name;
      if (own && !newer) setDraft(undefined);
      // A name typed for another label meanwhile keeps that label selected.
      if (creation && (own || !typed)) setSelectedId(label.id);
      if (!newer) nextFocus.current = creation ? 'row' : 'name';
      setPending(undefined);
      setMessage(
        failure ?? {
          text: newer
            ? 'The submitted label was saved. Your newer label draft is still here.'
            : changed
              ? 'Label saved.'
              : 'Label was already up to date.',
        },
      );
    } catch (error) {
      if (error instanceof UncertainOutcome) {
        setMessage({ text: error.message, tone: 'warning' });
        return;
      }
      setPending(undefined);
      if (submission.kind === 'delete' && refuseDeletion(submission.request.id, error)) return;
      if (submission.kind === 'delete' && (error as { code?: string }).code === 'revision_conflict') {
        setDeletePreview(undefined);
        const apiError = error as { details?: { current?: Label } };
        const current = apiError.details?.current ?? labels.find((label) => label.id === submission.request.id);
        if (current) await previewDeletion(current, true);
        return;
      }
      if (submission.kind !== 'delete') nextFocus.current = 'name';
      setMessage({ text: errorMessage(error, 'The label could not be changed.'), tone: 'danger' });
    }
  }

  async function saveRequirement(action: TicketAction, labelId: string | null) {
    setRequiring(true);
    setMessage(undefined);
    let failure: string | undefined;
    try {
      await api.setLabelRequirement({ project_prefix: projectPrefix, action, label_id: labelId });
    } catch (error) {
      failure =
        error instanceof UncertainOutcome
          ? 'Forge could not confirm whether the requirement changed. Check what is required now.'
          : errorMessage(error, 'The requirement could not be changed.');
    }
    await readSettings();
    nextFocus.current = action;
    setRequiring(false);
    if (failure) setMessage({ text: failure, tone: 'danger' });
  }

  const busy = Boolean(pending) || previewing || requiring;
  const name = creating ? draft.name : (rename?.name ?? selected?.name ?? '');
  // While a request is out, the list may already hold the very name it asked for.
  const taken =
    !pending &&
    labels.some((label) => (creating || label.id !== selected?.id) && nameKey(label.name) === nameKey(name));
  const canSubmit = Boolean(name.trim()) && !taken && !busy && (creating || name !== selected?.name);

  function submitName(event: FormEvent) {
    event.preventDefault();
    if (!canSubmit) return;
    const common = { request_key: crypto.randomUUID(), project_prefix: projectPrefix, input: { name } };
    if (creating) void send({ kind: 'create', request: common });
    else if (selected)
      void send({
        kind: 'rename',
        request: { ...common, id: selected.id, expected_revision: selected.revision },
      });
  }

  const pendingAffectedRefs =
    deletion?.scope.affected_refs.filter((reference) => pendingMutationRefs.has(reference)) ?? [];
  const count = settings?.labels.find(({ label }) => label.id === selected?.id)?.ticket_count;
  const usage =
    count === 0
      ? 'Not used by any ticket.'
      : `Used by ${count} ${count === 1 ? 'ticket' : 'tickets'}, including tickets in Trash.`;

  // Also stands in for the count of a label that is newer than the settings.
  const loading = !readFailure && (
    <Skeleton label="Loading label settings">
      <SkeletonLine width="45%" />
      {!settings && (
        <SkeletonBlock>
          <SkeletonLine width="80px" tall />
          <SkeletonLine width="60%" />
        </SkeletonBlock>
      )}
    </Skeleton>
  );

  function requirement({ action, label_id }: LabelRequirement, label: Label) {
    const required = label_id === label.id;
    const other = settings?.labels.find((usage) => usage.label.id === label_id)?.label.name;
    const now = required
      ? `A ticket needs this label now.${readOnly ? '' : ' Clear this so that no label is needed.'}`
      : other
        ? `A ticket needs ${other} now.${readOnly ? '' : ' Checking this replaces it.'}`
        : 'No label is needed now.';
    return (
      <div key={action} className="label-requirement">
        <Checkbox
          id={`${id}-${action}`}
          aria-describedby={`${id}-${action}-now`}
          disabled={readOnly || busy}
          checked={required}
          onChange={() => void saveRequirement(action, required ? null : label.id)}
        />
        <div>
          <label htmlFor={`${id}-${action}`}>{actionNames[action]}</label>
          <span id={`${id}-${action}-now`} className="settings-description">
            {now}
          </span>
        </div>
      </div>
    );
  }

  const nameForm = (
    // Keyed so that a new label's field takes the focus instead of reusing the selected label's.
    <form key={creating ? 'new' : selected?.id} className="label-name" onSubmit={submitName}>
      <div className="field">
        <label htmlFor={`${id}-name`}>Name</label>
        <input
          id={`${id}-name`}
          autoFocus={creating}
          autoComplete="off"
          placeholder="Backend"
          aria-invalid={taken}
          aria-describedby={taken ? `${id}-taken` : undefined}
          value={name}
          onChange={({ target }) => setDraft({ id: creating ? undefined : selected?.id, name: target.value })}
        />
      </div>
      <button className="secondary-button" disabled={!canSubmit}>
        {creating ? 'Create label' : 'Rename'}
      </button>
      {(creating || hasDraft) && (
        <button
          type="button"
          className="secondary-button"
          disabled={Boolean(pending)}
          onClick={() => {
            nextFocus.current = creating ? 'new' : 'name';
            setDraft(undefined);
            setMessage(undefined);
          }}
        >
          Cancel
        </button>
      )}
      {taken && (
        <p id={`${id}-taken`} className="danger-text" role="alert">
          A label with that name already exists in this project.
        </p>
      )}
    </form>
  );

  return (
    <>
      {readFailure && (
        <p className="callout danger label-read-failure" role="alert">
          {readFailure}
        </p>
      )}
      {settings?.requirements
        .filter(({ label_id }) => !label_id)
        .map(({ action }) => (
          <p key={action} className="settings-description label-none-needed">
            No label is needed to {actionNames[action].toLowerCase()}.
          </p>
        ))}
      <div className="label-settings">
        <section className="pane pane-sidebar" aria-labelledby={`${id}-list`}>
          <header>
            <h3 id={`${id}-list`}>Project labels</h3>
            {!readOnly && (
              <button
                id={`${id}-new`}
                className="quiet-action"
                aria-label="New label"
                disabled={busy || creating}
                onClick={() => {
                  setDraft({ name: '' });
                  closeDeletion();
                }}
              >
                <Icon name="plus" /> New
              </button>
            )}
          </header>
          {labels.map((label) => (
            <button
              key={label.id}
              id={`${id}-row-${label.id}`}
              className="list-row"
              aria-current={!creating && label.id === selected?.id ? 'true' : undefined}
              onClick={() => select(label)}
            >
              <span className="label-row-name">{label.name}</span>
              {settings?.requirements.some(({ label_id }) => label_id === label.id) && (
                <>
                  {' '}
                  <span className="chip">Required</span>
                </>
              )}
            </button>
          ))}
          {!labels.length && <p className="empty-state">No labels yet.</p>}
        </section>
        <section
          className="pane label-details"
          aria-label={creating ? 'New label' : (selected?.name ?? 'Label details')}
        >
          {creating ? (
            <>
              <h3 className="item-title">New label</h3>
              {nameForm}
            </>
          ) : selected ? (
            <>
              {readOnly ? <h3 className="item-title">{selected.name}</h3> : nameForm}
              {count === undefined ? loading : <p className="settings-description">{usage}</p>}
              {settings && (
                <fieldset className="label-requirements">
                  <legend className="item-title">Required to</legend>
                  {settings.requirements.map((entry) => requirement(entry, selected))}
                </fieldset>
              )}
              {!readOnly && !deletion && !refused && (
                <button
                  id={`${id}-delete`}
                  className="secondary-button danger-text"
                  disabled={busy}
                  onClick={() => void previewDeletion(selected)}
                >
                  Delete label
                </button>
              )}
            </>
          ) : labels.length || !(settings || readFailure) ? (
            loading
          ) : (
            <p className="empty-state">
              {readOnly ? 'This project has no labels.' : 'Create a label to categorize tickets.'}
            </p>
          )}
          {!readOnly && !creating && selected && refused && (
            <div className="callout warning" role="alert">
              <strong>{selected.name} cannot be deleted yet</strong>
              <p>{refused.reason}</p>
              <div className="callout-actions">
                <button
                  className="secondary-button"
                  autoFocus
                  onClick={() => {
                    nextFocus.current = 'delete';
                    closeDeletion();
                  }}
                >
                  Close
                </button>
              </div>
            </div>
          )}
          {!readOnly && !creating && deletion && (
            <div className="callout danger" role="alertdialog" aria-label={`Delete ${deletion.label.name}`}>
              <strong>Delete {deletion.label.name}?</strong>
              <p>
                {deletion.affected_count} {deletion.affected_count === 1 ? 'ticket uses' : 'tickets use'} this label,
                including tickets in Trash.
              </p>
              <p>Affected: {deletion.scope.affected_refs.join(', ') || 'none'}</p>
              <p>The label and its assignments will be removed. No ticket will be deleted.</p>
              {pendingAffectedRefs.length > 0 && (
                <p className="danger-text" role="alert">
                  Retry or resolve the pending ticket request before deleting this label:{' '}
                  {pendingAffectedRefs.join(', ')}.
                </p>
              )}
              <div className="callout-actions">
                <button
                  className="secondary-button danger-text"
                  disabled={busy || pendingAffectedRefs.length > 0}
                  onClick={() =>
                    void send({
                      kind: 'delete',
                      request: {
                        request_key: crypto.randomUUID(),
                        project_prefix: projectPrefix,
                        id: deletion.label.id,
                        expected_revision: deletion.label.revision,
                        expected_scope: deletion.scope,
                      },
                    })
                  }
                >
                  Confirm label deletion
                </button>
                <button
                  className="secondary-button"
                  autoFocus
                  disabled={Boolean(pending)}
                  onClick={() => {
                    nextFocus.current = 'delete';
                    closeDeletion();
                  }}
                >
                  Cancel
                </button>
              </div>
            </div>
          )}
          {!readOnly && pending && message && (
            <div className="callout warning" role="alert">
              <span>{message.text}</span>
              <button className="text-button" onClick={() => void send(pending)}>
                Retry same request
              </button>
            </div>
          )}
          {!readOnly && !pending && message && (
            <p
              className={message.tone ? `callout ${message.tone}` : 'edit-state'}
              role={message.tone ? 'alert' : 'status'}
            >
              {message.text}
            </p>
          )}
        </section>
      </div>
    </>
  );
}
