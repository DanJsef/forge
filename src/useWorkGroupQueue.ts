import { useEffect, useRef, useState } from 'react';
import type { WorkGroupsApi } from './api';
import type { GroupSnapshot, QueueEntry, QueueSnapshot } from './generated/orchestration';
import { errorMessage } from './errorMessage';

/**
 * The project's queue while `shown`, reread after saved changes and each observation of its `groups`, which follows
 * the runtime's hints. A failed read keeps the last queue. A new limit or order
 * shows while it is being saved; a hold shows once it is saved.
 */
export function useWorkGroupQueue(
  api: WorkGroupsApi,
  projectPrefix: string,
  refreshVersion: number,
  groups: GroupSnapshot[] | undefined,
  shown: boolean,
) {
  const [queue, setQueue] = useState<QueueSnapshot>();
  const [failure, setFailure] = useState<string>();
  const [observation, setObservation] = useState(0);
  const pending = useRef<ReturnType<typeof setTimeout>>(undefined);
  // Groups are observed for every agent message, and each queue read opens the data file.
  useEffect(() => {
    if (!shown) return;
    pending.current ??= setTimeout(() => {
      pending.current = undefined;
      setObservation((n) => n + 1);
    }, 300);
  }, [groups, shown]);
  useEffect(
    () => () => {
      clearTimeout(pending.current);
      pending.current = undefined;
    },
    [],
  );
  useEffect(() => {
    if (!shown) return;
    let current = true;
    api.workGroupQueue(projectPrefix).then(
      (value) => {
        if (!current) return;
        setQueue(value);
        setFailure(undefined);
      },
      (cause) => {
        if (current) setFailure(errorMessage(cause, 'The queue could not be read.'));
      },
    );
    return () => {
      current = false;
    };
  }, [api, projectPrefix, refreshVersion, observation, shown]);
  const [changing, setChanging] = useState<{ limit: number }>();
  const [moves, setMoves] = useState<Move[]>([]);
  const [changeFailure, setChangeFailure] = useState<string>();
  const saves = useRef(Promise.resolve());
  /** One save at a time, so the last change wins. `settled` drops what was shown while it was being saved. */
  function save(change: () => Promise<QueueSnapshot>, fallback: string, settled?: () => void) {
    setChangeFailure(undefined);
    saves.current = saves.current.then(change).then(
      (value) => {
        setQueue(value);
        settled?.();
      },
      (cause) => {
        setChangeFailure(errorMessage(cause, fallback));
        settled?.();
      },
    );
  }
  function changeLimit(limit: number) {
    const change = { limit };
    setChanging(change);
    save(
      () => api.setWorkGroupLimit(projectPrefix, limit),
      'The work group limit could not be saved.',
      () => setChanging((latest) => (latest === change ? undefined : latest)),
    );
  }
  const saveAnswerWindow = async (minutes: number) => setQueue(await api.setAnswerWindow(projectPrefix, minutes));
  function changeHeld(held: boolean) {
    save(() => api.setWorkGroupQueueHeld(projectPrefix, held), `The queue could not be ${held ? 'held' : 'resumed'}.`);
  }
  function moveEntry(ref: string, before: string | null) {
    const move = { ref, before };
    setMoves((current) => [...current, move]);
    save(
      () => api.moveQueued(projectPrefix, ref, before),
      'The queue order could not be saved.',
      () => setMoves((current) => current.filter((other) => other !== move)),
    );
  }
  function removeEntry(ref: string) {
    save(() => api.removeQueued(projectPrefix, ref), 'The work group could not be removed from the queue.');
  }
  function retryEntry(ref: string) {
    save(() => api.retryQueued(projectPrefix, ref), 'The work group could not be tried again.');
  }
  return {
    queue: queue && { ...queue, ...changing, entries: moves.reduce(applyMove, queue.entries) },
    failure: changeFailure ?? failure,
    changeLimit,
    saveAnswerWindow,
    changeHeld,
    moveEntry,
    removeEntry,
    retryEntry,
  };
}

/** What `read` returns, `initial` until then, reread on each observation of the live `groups`. */
export function useReread<T>(read: () => Promise<T>, groups: GroupSnapshot[] | undefined, initial: T) {
  const [value, setValue] = useState(initial);
  useEffect(() => {
    if (!groups) return;
    let current = true;
    // A failed read keeps the last value; the next observation reads again.
    read().then(
      (value) => {
        if (current) setValue(value);
      },
      () => {},
    );
    return () => {
      current = false;
    };
  }, [read, groups]);
  return value;
}

/** A queued ticket's entry goes before another ticket's, or to the end. */
type Move = { ref: string; before: string | null };

function applyMove(entries: QueueEntry[], { ref, before }: Move) {
  const entry = entries.find((other) => other.ticket_ref === ref);
  const rest = entries.filter((other) => other !== entry);
  const at = before === null ? rest.length : rest.findIndex((other) => other.ticket_ref === before);
  return entry && at >= 0 ? [...rest.slice(0, at), entry, ...rest.slice(at)] : entries;
}
