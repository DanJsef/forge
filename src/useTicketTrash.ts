import { useEffect, useRef, useState } from 'react';
import { type ForgeApi, UncertainOutcome } from './api';
import type { TicketDetails, TrashPreview, TrashResult, TrashScope, TrashTicket } from './generated/contracts';
import { errorMessage } from './errorMessage';
import { useLatest } from './useLatest';

type TrashState = {
  phase: 'idle' | 'previewing' | 'preview' | 'running' | 'uncertain' | 'complete' | 'failed';
  preview?: TrashPreview;
  request?: TrashTicket;
  note?: string;
  uncertain: boolean;
};
type ApiError = { code?: string; details?: { current_revision?: string } };

export function trashScopeReferences(scope?: TrashScope): string[] {
  return scope
    ? [...scope.affected_refs, ...scope.removed_links.flatMap((link) => [link.blocker_ref, link.dependent_ref])]
    : [];
}

function scopeHasPending(state: TrashState, pendingMutationRefs?: Set<string>) {
  return trashScopeReferences(state.preview?.scope).some((reference) => pendingMutationRefs?.has(reference));
}

// Internal composition of retained Ticket editing: no presentation-owned lifecycle or gates.
export function useTicketTrash({
  ticket,
  api,
  readOnly,
  mutationsPending,
  pendingMutationRefs,
  onTrashed,
}: {
  ticket: TicketDetails;
  api: ForgeApi;
  readOnly: boolean;
  mutationsPending: boolean;
  pendingMutationRefs?: Set<string>;
  onTrashed?(result: TrashResult): void;
}) {
  const [state, setState] = useState<TrashState>({ phase: 'idle', uncertain: false });
  const stateRef = useRef(state);
  const context = useLatest({ ticket, readOnly, mutationsPending, pendingMutationRefs, onTrashed });
  const scopePending = () => scopeHasPending(stateRef.current, context.current.pendingMutationRefs);
  const previewGeneration = useRef(0);
  function transition(next: TrashState) {
    stateRef.current = next;
    setState(next);
  }

  useEffect(() => {
    if (!readOnly) return;
    previewGeneration.current += 1;
    if (!stateRef.current.request) {
      transition({
        ...stateRef.current,
        preview: undefined,
        phase: stateRef.current.phase === 'failed' ? 'failed' : 'idle',
      });
    }
  }, [readOnly]);

  async function loadPreview(revision = context.current.ticket.revision, scopeChanged = false) {
    if (
      context.current.readOnly ||
      context.current.mutationsPending ||
      stateRef.current.request ||
      stateRef.current.phase === 'previewing'
    )
      return;
    const generation = ++previewGeneration.current;
    transition({ phase: 'previewing', uncertain: false });
    try {
      const preview = await api.previewTrashTicket(ticket.ref, revision);
      if (generation !== previewGeneration.current || context.current.readOnly) return;
      transition({
        phase: 'preview',
        preview,
        uncertain: false,
        note: scopeChanged
          ? 'The affected tickets or links changed. Review the refreshed scope before confirming again.'
          : undefined,
      });
    } catch (error) {
      if (generation !== previewGeneration.current || context.current.readOnly) return;
      transition({
        phase: 'failed',
        uncertain: false,
        note: errorMessage(error, 'The trash scope could not be previewed.'),
      });
    }
  }

  async function send(request: TrashTicket) {
    transition({ ...stateRef.current, request, phase: 'running', note: undefined });
    let result: TrashResult;
    try {
      result = await api.trashTicket(request);
    } catch (error) {
      if (error instanceof UncertainOutcome) {
        transition({ ...stateRef.current, phase: 'uncertain', uncertain: true, note: error.message });
        return;
      }
      transition({
        phase: 'failed',
        uncertain: false,
        note: errorMessage(error, 'The ticket could not be moved to trash.'),
      });
      const apiError = error as ApiError;
      if (apiError?.code === 'revision_conflict' && !context.current.readOnly) {
        await loadPreview(apiError.details?.current_revision ?? context.current.ticket.revision, true);
      }
      return;
    }
    // A confirmed write is resolved before read reconciliation. Read failures never retain a write to retry.
    transition({ phase: 'complete', uncertain: false });
    context.current.onTrashed?.(result);
  }

  function confirm() {
    const current = stateRef.current;
    if (
      context.current.readOnly ||
      context.current.mutationsPending ||
      current.phase !== 'preview' ||
      !current.preview ||
      current.request ||
      scopePending()
    )
      return;
    const request: TrashTicket = {
      request_key: crypto.randomUUID(),
      reference: ticket.ref,
      expected_revision: current.preview.root.revision,
      expected_scope: structuredClone(current.preview.scope),
    };
    transition({ ...current, preview: structuredClone(current.preview) });
    return send(request);
  }
  function retry() {
    const current = stateRef.current;
    if (current.phase !== 'uncertain' || !current.request) return;
    return send(current.request);
  }
  function cancel() {
    if (stateRef.current.request) return;
    previewGeneration.current += 1;
    transition({ phase: 'idle', uncertain: false });
  }

  return {
    ...state,
    pending: Boolean(state.request),
    busy: state.phase === 'running' || state.phase === 'previewing',
    available: !readOnly || Boolean(state.request || state.note),
    canPreview: !readOnly && !mutationsPending && !state.request && state.phase !== 'previewing',
    canConfirm:
      !readOnly && !mutationsPending && state.phase === 'preview' && !scopeHasPending(state, pendingMutationRefs),
    canCancel: !state.request,
    canRetry: state.phase === 'uncertain',
    loadPreview: () => loadPreview(),
    confirm,
    retry,
    cancel,
  };
}
