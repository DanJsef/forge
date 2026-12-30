import { useCallback, useEffect, useRef, useState } from 'react';
import { type ForgeApi, UncertainOutcome } from './api';
import type { AddComment, Comment, DeleteComment, UpdateComment } from './generated/contracts';
import { errorMessage } from './errorMessage';
import { useDraftGuard } from './DraftGuard';

type EditDraft = { body: string; original: string; revision: string; version: number };
type Pending =
  | { kind: 'add'; request: AddComment; draftVersion: number }
  | { kind: 'update'; request: UpdateComment; draftVersion: number }
  | { kind: 'delete'; request: DeleteComment };
type State = {
  comments: Comment[];
  cursor: string | null;
  loaded: boolean;
  reading: boolean;
  readError?: string;
  paging: boolean;
  pageError?: string;
  body: string;
  bodyVersion: number;
  edits: Record<string, EditDraft>;
  pending?: Pending;
  phase: 'idle' | 'saving' | 'uncertain';
  mutationError?: string;
};
const initial: State = {
  comments: [],
  cursor: null,
  loaded: false,
  reading: false,
  paging: false,
  body: '',
  bodyVersion: 0,
  edits: {},
  phase: 'idle',
};
function compare(left: Comment, right: Comment) {
  return right.created_at.localeCompare(left.created_at) || right.id.localeCompare(left.id);
}
function merge(comments: Comment[], comment: Comment) {
  return [...comments.filter((item) => item.id !== comment.id), comment].sort(compare);
}

export function useComments(
  api: ForgeApi,
  ticketRef: string,
  includeTrash: boolean,
  refreshVersion: number,
  readOnly: boolean,
) {
  const [state, setState] = useState<State>(initial);
  const current = useRef(state);
  current.current = state;
  const readGeneration = useRef(0);
  const busy = useRef(false);
  const dirty = Boolean(state.body || Object.values(state.edits).some((draft) => draft.body !== draft.original));
  useDraftGuard(`comments-${ticketRef}`, dirty || state.phase === 'saving', state.phase === 'uncertain');

  const refresh = useCallback(async () => {
    const generation = ++readGeneration.current;
    const boundary = current.current.comments.at(-1);
    setState((s) => ({ ...s, reading: true, paging: false, readError: undefined }));
    try {
      // Re-read the retained window, not just the first page. New notes cannot push
      // already displayed history out of view. No draft state is replaced here.
      let comments: Comment[] = [];
      let cursor: string | null = null;
      do {
        const page = await api.listComments({ ticket_ref: ticketRef, include_trash: includeTrash, cursor, limit: 10 });
        comments = [...comments, ...page.comments];
        cursor = page.next_cursor;
        if (generation !== readGeneration.current) return;
      } while (cursor && boundary && (!comments.length || compare(comments.at(-1)!, boundary) < 0));
      if (generation === readGeneration.current)
        setState((s) => ({
          ...s,
          comments,
          cursor,
          loaded: true,
          reading: false,
          readError: undefined,
          pageError: undefined,
        }));
    } catch (error) {
      if (generation === readGeneration.current)
        setState((s) => ({
          ...s,
          reading: false,
          readError: errorMessage(error, 'Comments could not be read. Your drafts are retained.'),
        }));
    }
  }, [api, ticketRef, includeTrash]);
  useEffect(() => {
    void refresh();
    /* eslint-disable react-hooks/exhaustive-deps -- bumping the live read counter is the point; it is not a DOM ref. */
    return () => {
      readGeneration.current++;
    };
    /* eslint-enable react-hooks/exhaustive-deps */
  }, [refresh, refreshVersion]);

  async function more() {
    if (!state.cursor || state.reading) return;
    const cursor = state.cursor;
    const generation = ++readGeneration.current;
    setState((s) => ({ ...s, reading: true, paging: true }));
    try {
      const page = await api.listComments({ ticket_ref: ticketRef, include_trash: includeTrash, cursor, limit: 10 });
      if (generation !== readGeneration.current) return;
      setState((s) => ({
        ...s,
        comments: page.comments.reduce(merge, s.comments),
        cursor: page.next_cursor,
        reading: false,
        paging: false,
        pageError: undefined,
      }));
    } catch (error) {
      if (generation === readGeneration.current)
        setState((s) => ({
          ...s,
          reading: false,
          paging: false,
          pageError: errorMessage(error, 'Earlier comments could not be read.'),
        }));
    }
  }
  async function submit(pending: Pending) {
    if (busy.current) return;
    busy.current = true;
    // Invalidate older reads so they cannot overwrite the just-committed entry.
    readGeneration.current++;
    setState((s) => ({ ...s, phase: 'saving', pending, mutationError: undefined, reading: false, paging: false }));
    try {
      const result =
        pending.kind === 'add'
          ? await api.addComment(pending.request)
          : pending.kind === 'update'
            ? await api.updateComment(pending.request)
            : await api.deleteComment(pending.request);
      readGeneration.current++;
      setState((s) => {
        const edits = { ...s.edits };
        let body = s.body;
        if (pending.kind === 'add' && s.bodyVersion === pending.draftVersion && body === pending.request.input.body)
          body = '';
        if (pending.kind === 'update') {
          const draft = edits[pending.request.id];
          if (draft?.version === pending.draftVersion && draft.body === pending.request.input.body)
            delete edits[pending.request.id];
          else if (draft)
            edits[pending.request.id] = { ...draft, revision: result.comment.revision, original: result.comment.body };
        }
        if (pending.kind === 'delete') delete edits[pending.request.id];
        return {
          ...s,
          body,
          edits,
          comments:
            pending.kind === 'delete'
              ? s.comments.filter((c) => c.id !== pending.request.id)
              : merge(s.comments, result.comment),
          phase: 'idle',
          pending: undefined,
        };
      });
      // The write is confirmed. Any read failure now offers read recovery only.
      void refresh();
    } catch (error) {
      setState((s) => ({
        ...s,
        phase: error instanceof UncertainOutcome ? 'uncertain' : 'idle',
        pending: error instanceof UncertainOutcome ? pending : undefined,
        mutationError: errorMessage(
          error,
          'The comment change failed. Your draft is retained. Review the latest comment before retrying a stale edit.',
        ),
      }));
    } finally {
      busy.current = false;
    }
  }
  function post() {
    if (readOnly || !state.body.trim() || state.phase !== 'idle') return;
    void submit({
      kind: 'add',
      draftVersion: state.bodyVersion,
      request: { request_key: crypto.randomUUID(), ticket_ref: ticketRef, input: { body: state.body } },
    });
  }
  function save(id: string) {
    const draft = state.edits[id];
    if (readOnly || !draft?.body.trim() || state.phase !== 'idle') return;
    void submit({
      kind: 'update',
      draftVersion: draft.version,
      request: {
        request_key: crypto.randomUUID(),
        ticket_ref: ticketRef,
        id,
        expected_revision: draft.revision,
        input: { body: draft.body },
      },
    });
  }
  function remove(comment: Comment) {
    if (readOnly || state.phase !== 'idle') return;
    void submit({
      kind: 'delete',
      request: {
        request_key: crypto.randomUUID(),
        ticket_ref: ticketRef,
        id: comment.id,
        expected_revision: comment.revision,
        confirm: true,
      },
    });
  }
  function edit(comment: Comment) {
    setState((s) => ({
      ...s,
      edits: {
        ...s.edits,
        [comment.id]: s.edits[comment.id] ?? {
          body: comment.body,
          original: comment.body,
          revision: comment.revision,
          version: 0,
        },
      },
    }));
  }
  function editBody(id: string, body: string) {
    setState((s) => ({
      ...s,
      edits: { ...s.edits, [id]: { ...s.edits[id], body, version: s.edits[id].version + 1 } },
    }));
  }
  function cancel(id: string) {
    if (state.phase !== 'idle') return;
    setState((s) => {
      const edits = { ...s.edits };
      delete edits[id];
      return { ...s, edits };
    });
  }
  function reconcile(comment: Comment) {
    // Explicit reconciliation only; external refresh never adopts a revision for a draft.
    setState((s) => ({
      ...s,
      edits: {
        ...s.edits,
        [comment.id]: { ...s.edits[comment.id], original: comment.body, revision: comment.revision },
      },
      mutationError: undefined,
    }));
  }
  return {
    ...state,
    dirty,
    setBody: (body: string) => setState((s) => ({ ...s, body, bodyVersion: s.bodyVersion + 1 })),
    refresh,
    more,
    post,
    save,
    remove,
    edit,
    editBody,
    cancel,
    reconcile,
    retry: () => state.pending && void submit(state.pending),
  };
}
export type CommentsController = ReturnType<typeof useComments>;
