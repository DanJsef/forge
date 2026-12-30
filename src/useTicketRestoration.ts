import { useRef, useState } from 'react';
import { type ForgeApi, UncertainOutcome } from './api';
import type { Project, RestoreResult, RestoreTickets, TicketListItem } from './generated/contracts';
import { errorMessage } from './errorMessage';
import { useLatest } from './useLatest';

type MissingAncestor = { ref: string; title: string };

function missingAncestors(error: unknown): MissingAncestor[] {
  if (typeof error !== 'object' || !error || !('details' in error)) return [];
  const details = error.details;
  if (
    typeof details !== 'object' ||
    !details ||
    !('missing_ancestors' in details) ||
    !Array.isArray(details.missing_ancestors)
  )
    return [];
  return details.missing_ancestors.filter(
    (ancestor): ancestor is MissingAncestor =>
      typeof ancestor === 'object' &&
      ancestor !== null &&
      'ref' in ancestor &&
      typeof ancestor.ref === 'string' &&
      'title' in ancestor &&
      typeof ancestor.title === 'string',
  );
}

// One instance lives with each retained Project workspace, not its visible Trash page.
export function useTicketRestoration({
  project,
  api,
  onRestored,
}: {
  project: Pick<Project, 'archived'>;
  api: ForgeApi;
  onRestored(result: RestoreResult): void;
}) {
  const [selection, setSelection] = useState<Map<string, string>>(() => new Map());
  const [submission, setSubmission] = useState<RestoreTickets>();
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string>();
  const [missing, setMissing] = useState<MissingAncestor[]>([]);
  const [result, setResult] = useState<RestoreResult>();
  const writing = useRef(false);
  const onRestoredRef = useLatest(onRestored);
  const canSelect = !project.archived && !submission;
  const canSubmit = !project.archived && selection.size > 0 && !pending;

  // The last row selected one at a time: the other end of a shift-click range.
  const [anchor, setAnchor] = useState<string>();

  function update(change: (next: Map<string, string>) => void) {
    if (!canSelect || writing.current) return;
    setSelection((current) => {
      const next = new Map(current);
      change(next);
      return next;
    });
    setError(undefined);
    setMissing([]);
    setResult(undefined);
  }

  function selectMany(tickets: readonly Pick<TicketListItem, 'ref' | 'revision'>[], selected: boolean) {
    update((next) => {
      for (const ticket of tickets) {
        if (selected) next.set(ticket.ref, ticket.revision);
        else next.delete(ticket.ref);
      }
    });
  }

  function select(ticket: Pick<TicketListItem, 'ref' | 'revision'>, selected: boolean) {
    selectMany([ticket], selected);
    if (canSelect && !writing.current) setAnchor(ticket.ref);
  }

  async function submit() {
    if (!canSubmit || writing.current) return;
    const request = submission ?? {
      request_key: crypto.randomUUID(),
      tickets: [...selection].map(([reference, revision]) => ({ ref: reference, expected_revision: revision })),
    };
    writing.current = true;
    setSubmission(request);
    setPending(true);
    setError(undefined);
    setMissing([]);
    // A prior result remains visible until another selection intent or confirmation.
    try {
      const confirmed = await api.restoreTickets(request);
      onRestoredRef.current(confirmed);
      const affected = new Set(confirmed.affected_refs);
      setSelection((current) => new Map([...current].filter(([reference]) => !affected.has(reference))));
      setSubmission(undefined);
      setResult(confirmed);
    } catch (failure) {
      setError(errorMessage(failure, 'The selected tickets could not be restored.'));
      setMissing(missingAncestors(failure));
      if (!(failure instanceof UncertainOutcome)) setSubmission(undefined);
    } finally {
      writing.current = false;
      setPending(false);
    }
  }

  return {
    selectedCount: selection.size,
    checked: new Set(selection.keys()) as ReadonlySet<string>,
    anchor,
    canSelect,
    canSubmit,
    pending,
    // Preserve native protection timing: it is cleared during an explicit retry.
    uncertain: Boolean(submission && error),
    error,
    missing,
    result,
    select,
    selectMany,
    clear: () => update((next) => next.clear()),
    submit,
  };
}
