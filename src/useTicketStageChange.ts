import { useRef, useState } from 'react';
import { type ForgeApi, UncertainOutcome } from './api';
import type { Stage, TicketListItem, UpdateTicket } from './generated/contracts';
import { errorMessage } from './errorMessage';
import { stageOptions } from './ticketStages';
import { useLatest } from './useLatest';

export type StageGesture = Pick<TicketListItem, 'ref' | 'revision' | 'stage' | 'project_prefix'>;
type Move = { request: UpdateTicket; stage: Stage; running: boolean; uncertain: boolean; note?: string };

/** Owns stage-only requests across list/detail navigation, including identical uncertain retries. */
export function useTicketStageChange({
  api,
  eligible,
  currentTicket,
  onCommitted,
  onRefresh,
}: {
  api: ForgeApi;
  eligible(reference: string): string | undefined;
  currentTicket(reference: string): TicketListItem | undefined;
  onCommitted(ticket: TicketListItem): void;
  onRefresh(): void;
}) {
  const moves = useRef<Record<string, Move>>({});
  const [, setVersion] = useState(0);
  const [message, setMessage] = useState<string>();
  const callbacks = useLatest({ eligible, currentTicket, onCommitted, onRefresh });
  const publish = () => setVersion((current) => current + 1);
  const stageLabel = (stage: Stage) => stageOptions.find((option) => option.value === stage)!.label;

  async function send(move: Move) {
    if (move.running) return;
    move.running = true;
    move.note = undefined;
    publish();
    let result: Awaited<ReturnType<ForgeApi['updateTicket']>>;
    try {
      result = await api.updateTicket(move.request);
    } catch (error) {
      move.running = false;
      if (error instanceof UncertainOutcome) {
        move.uncertain = true;
        move.note = error.message;
      } else {
        delete moves.current[move.request.reference];
        const conflict = (error as { code?: string })?.code === 'revision_conflict';
        setMessage(
          conflict
            ? `${move.request.reference} changed concurrently. Refreshing current state; start a fresh drag after reviewing it.`
            : `${move.request.reference} could not move. ${errorMessage(error, 'Check the ticket and try again.')}`,
        );
        if (conflict) callbacks.current.onRefresh();
      }
      publish();
      return;
    }
    // Resolve the write before refreshing. A failed read must never offer another write.
    delete moves.current[move.request.reference];
    publish();
    if (
      !result.replayed ||
      callbacks.current.currentTicket(result.ticket.ref)?.revision === move.request.expected_revision
    ) {
      callbacks.current.onCommitted(result.ticket);
    }
    callbacks.current.onRefresh();
    setMessage(`${move.request.reference} moved to ${stageLabel(move.stage)}.`);
  }

  function submit(gesture: StageGesture, stage: Stage) {
    const current = callbacks.current.currentTicket(gesture.ref);
    if (
      moves.current[gesture.ref] ||
      callbacks.current.eligible(gesture.ref) ||
      !current ||
      current.project_prefix !== gesture.project_prefix
    )
      return;
    if (current.revision !== gesture.revision || current.stage !== gesture.stage) {
      setMessage(`${gesture.ref} changed during the drag. Start a fresh drag from its current stage.`);
      return;
    }
    if (stage === gesture.stage) return;
    const move: Move = {
      request: {
        request_key: crypto.randomUUID(),
        reference: gesture.ref,
        expected_revision: gesture.revision,
        input: { title: null, stage },
      },
      stage,
      running: false,
      uncertain: false,
    };
    moves.current[gesture.ref] = move;
    setMessage(undefined);
    void send(move);
  }

  // eslint-disable-next-line react-hooks/refs -- moves are mutable records published by re-render; making them state would redesign retries.
  const current = moves.current;
  return {
    submit,
    message,
    pendingRefs: new Set(Object.keys(current)),
    pending: Object.values(current).map((move) => ({
      reference: move.request.reference,
      uncertain: move.uncertain,
      running: move.running,
      message: move.uncertain
        ? `${move.request.reference}: stage outcome not confirmed. ${move.note ?? ''}`
        : `Moving ${move.request.reference} to ${stageLabel(move.stage)}…`,
      /* eslint-disable react-hooks/refs -- retry resends the same mutable move record; see above. */
      retry: () => {
        if (move.uncertain) void send(move);
      },
      /* eslint-enable react-hooks/refs */
    })),
  };
}
