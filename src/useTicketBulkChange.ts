import { useEffect, useState } from 'react';
import { type ForgeApi, UncertainOutcome } from './api';
import type { BulkChange, BulkTrashPreview, Label, Stage, TicketListItem } from './generated/contracts';
import { errorMessage } from './errorMessage';
import { stageOptions } from './ticketStages';
import { useLatest } from './useLatest';

/** What a bulk change says about itself: while it runs, when done (from the changed count), and when it changes nothing. */
type Wording = { progress: string; done(count: number): string; failed: string; keepSelection: boolean };
type Pending = {
  refs: string[];
  /** e.g. "Moving 3 tickets to Done". */
  label: string;
  /** What the operator reads when the change is refused, e.g. "Nothing moved". */
  refused: string;
  /** Keeps the checked tickets after success, e.g. for label changes. */
  keepSelection?: boolean;
  /** Sends the same request every time; resolves to the success status, or undefined when it needs the operator again. */
  run(): Promise<string | undefined>;
  running: boolean;
  uncertain: boolean;
  note?: string;
};
type TrashConfirmation = { tickets: { ref: string; expected_revision: string }[]; preview?: BulkTrashPreview };

const stageLabel = (stage: Stage) => stageOptions.find((option) => option.value === stage)!.label;
export const plural = (count: number) => `${count} ${count === 1 ? 'ticket' : 'tickets'}`;

const isRevisionConflict = (error: unknown) => (error as { code?: string })?.code === 'revision_conflict';

/** The status line for a refused Bulk change; a revision conflict names the changed tickets. */
export function refusalMessage(refused: string, error: unknown): string {
  if (!isRevisionConflict(error))
    return `${refused}. ${errorMessage(error, 'Check the selected tickets and try again.')}`;
  const raw = (error as { details?: { conflicting_refs?: unknown } })?.details?.conflicting_refs;
  const refs = Array.isArray(raw) ? raw.filter((ref): ref is string => typeof ref === 'string') : [];
  return `${refused}: ${refs.length ? refs.join(', ') : 'some selected tickets'} changed since loaded. The list is refreshing; the selection is kept.`;
}

/**
 * Checked tickets of one project's active list and the one Bulk change that may be in flight for them.
 * `visibleRefs` prunes the selection while `pruning`: tickets no longer loaded (search or filter misses) are unchecked; collapsed stages keep theirs.
 */
export function useTicketBulkChange({
  api,
  tickets,
  visibleRefs,
  pruning,
  onCommitted,
  onRefresh,
}: {
  api: ForgeApi;
  tickets: TicketListItem[];
  visibleRefs: ReadonlySet<string>;
  pruning: boolean;
  onCommitted(ticket: TicketListItem): void;
  onRefresh(): void;
}) {
  const [checked, setChecked] = useState<ReadonlySet<string>>(() => new Set());
  const [pending, setPending] = useState<Pending>();
  const [message, setMessage] = useState<string>();
  const [trash, setTrash] = useState<TrashConfirmation>();
  const callbacks = useLatest({ onCommitted, onRefresh });

  useEffect(() => {
    if (!pruning) return;
    setChecked((current) => {
      const next = new Set([...current].filter((reference) => visibleRefs.has(reference)));
      return next.size === current.size ? current : next;
    });
  }, [pruning, visibleRefs]);
  // A confirmation names the selection it was opened for; any change to the selection voids it.
  useEffect(() => setTrash(undefined), [checked]);

  // The last row toggled one at a time: the other end of a shift-click range.
  const [anchor, setAnchor] = useState<string>();

  function setMany(references: readonly string[], value: boolean) {
    setChecked((current) => {
      const next = new Set(current);
      for (const reference of references) {
        if (value) next.add(reference);
        else next.delete(reference);
      }
      return next;
    });
    setMessage(undefined);
  }

  function toggle(reference: string, value = !checked.has(reference)) {
    setMany([reference], value);
    setAnchor(reference);
  }

  async function send(attempt: Pending) {
    setPending({ ...attempt, running: true, note: undefined });
    setMessage(undefined);
    let status: string | undefined;
    try {
      status = await attempt.run();
    } catch (error) {
      if (error instanceof UncertainOutcome) {
        setPending({ ...attempt, running: false, uncertain: true, note: error.message });
        return;
      }
      setPending(undefined);
      setTrash(undefined);
      setMessage(refusalMessage(attempt.refused, error));
      if (isRevisionConflict(error)) callbacks.current.onRefresh();
      return;
    }
    setPending(undefined);
    if (status === undefined) return;
    callbacks.current.onRefresh();
    if (!attempt.keepSelection) setChecked(new Set());
    setMessage(status);
  }

  const selection = () =>
    tickets
      .filter((ticket) => checked.has(ticket.ref))
      .map((ticket) => ({ ref: ticket.ref, expected_revision: ticket.revision }));

  function change(change: BulkChange, wording: Wording) {
    if (pending || !checked.size) return;
    const request = { request_key: crypto.randomUUID(), tickets: selection(), change };
    void send({
      refs: request.tickets.map((ticket) => ticket.ref),
      label: wording.progress,
      refused: wording.failed,
      keepSelection: wording.keepSelection,
      run: async () => {
        const result = await api.bulkChangeTickets(request);
        // A replay reports an earlier commit; the refresh brings the current state.
        if (!result.replayed) for (const ticket of result.tickets) callbacks.current.onCommitted(ticket);
        return wording.done(result.changed_refs.length);
      },
      running: false,
      uncertain: false,
    });
  }

  async function previewTrash() {
    if (pending || trash || !checked.size) return;
    const selected = selection();
    setMessage(undefined);
    setTrash({ tickets: selected });
    try {
      const preview = await api.previewTrashTickets(selected);
      setTrash((current) => (current?.tickets === selected ? { tickets: selected, preview } : current));
    } catch (error) {
      setTrash(undefined);
      setMessage(refusalMessage('Nothing trashed', error));
      if (isRevisionConflict(error)) callbacks.current.onRefresh();
    }
  }

  function confirmTrash() {
    const confirmed = trash;
    if (pending || !confirmed?.preview) return;
    const request = {
      request_key: crypto.randomUUID(),
      // The rows as shown now: a label change since the preview bumps revisions; the core still checks the scope.
      tickets: selection(),
      expected_scope: confirmed.preview.scope,
    };
    const total = confirmed.preview.scope.affected_refs.length;
    void send({
      refs: request.tickets.map((ticket) => ticket.ref),
      label: `Trashing ${plural(total)}`,
      refused: 'Nothing trashed',
      run: async () => {
        try {
          await api.trashTickets(request);
        } catch (error) {
          const current = (error as { details?: { current?: BulkTrashPreview } })?.details?.current;
          if (!isRevisionConflict(error) || !current) throw error;
          // The scope changed since the preview: show the new one for the operator to confirm again.
          setTrash({ tickets: request.tickets, preview: current });
          return undefined;
        }
        setTrash(undefined);
        return `Trashed ${plural(total)}. Restore them from Trash.`;
      },
      running: false,
      uncertain: false,
    });
  }

  function moveTo(stage: Stage) {
    const count = plural(checked.size);
    change(
      { kind: 'set-stage', stage },
      {
        progress: `Moving ${count} to ${stageLabel(stage)}`,
        done: (changed) => `Moved ${plural(changed)} to ${stageLabel(stage)}.`,
        failed: 'Nothing moved',
        keepSelection: false,
      },
    );
  }

  /** Adds the label to every checked ticket, or removes it from every one; the selection is kept. */
  function setLabel(label: Label, add: boolean) {
    const count = plural(checked.size);
    change(add ? { kind: 'add-label', label_id: label.id } : { kind: 'remove-label', label_id: label.id }, {
      progress: add ? `Adding ${label.name} to ${count}` : `Removing ${label.name} from ${count}`,
      done: (changed) =>
        add ? `Added ${label.name} to ${plural(changed)}.` : `Removed ${label.name} from ${plural(changed)}.`,
      failed: 'Nothing changed',
      keepSelection: true,
    });
  }

  return {
    checked,
    toggle,
    setMany,
    anchor,
    clear: () => setChecked(new Set()),
    moveTo,
    trash: trash && {
      preview: trash.preview,
      confirm: confirmTrash,
      cancel: () => setTrash(undefined),
    },
    previewTrash: () => void previewTrash(),
    setLabel,
    message,
    pendingRefs: new Set(pending?.refs),
    pending: pending && {
      running: pending.running,
      uncertain: pending.uncertain,
      message: pending.uncertain
        ? `${pending.label}: outcome not confirmed. ${pending.note ?? ''}`
        : `${pending.label}…`,
      retry: () => {
        if (pending.uncertain && !pending.running) void send(pending);
      },
    },
  };
}
