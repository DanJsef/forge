import { useCallback, useEffect, useRef, useState } from 'react';
import type { ForgeApi } from './api';
import type { Attachment } from './generated/contracts';
import { errorMessage } from './errorMessage';

export type AttachmentAddError = {
  fileName: string;
  message: string;
};

type State = {
  attachments: Attachment[];
  loaded: boolean;
  reading: boolean;
  readError?: string;
  addingCount: number;
  addErrors: AttachmentAddError[];
  removing: boolean;
  removeError?: string;
};

const initial: State = {
  attachments: [],
  loaded: false,
  reading: false,
  addingCount: 0,
  addErrors: [],
  removing: false,
};

function compare(left: Attachment, right: Attachment) {
  return right.created_at.localeCompare(left.created_at) || right.id.localeCompare(left.id);
}

function merge(existing: Attachment[], incoming: Attachment[]) {
  const byId = new Map<string, Attachment>();
  for (const item of existing) byId.set(item.id, item);
  for (const item of incoming) byId.set(item.id, item);
  return [...byId.values()].sort(compare);
}

export function useAttachments(
  api: ForgeApi,
  ticketRef: string,
  includeTrash: boolean,
  refreshVersion: number,
  readOnly: boolean,
) {
  const [state, setState] = useState<State>(initial);
  const readGeneration = useRef(0);
  const removingRef = useRef(false);

  const refresh = useCallback(async () => {
    const generation = ++readGeneration.current;
    setState((s) => ({ ...s, reading: true, readError: undefined }));
    try {
      const list = await api.listAttachments({ ticket_ref: ticketRef, include_trash: includeTrash });
      if (generation !== readGeneration.current) return;
      setState((s) => ({
        ...s,
        attachments: [...list].sort(compare),
        loaded: true,
        reading: false,
        readError: undefined,
      }));
    } catch (error) {
      if (generation !== readGeneration.current) return;
      setState((s) => ({
        ...s,
        reading: false,
        readError: errorMessage(error, 'Attachments could not be read.'),
      }));
    }
  }, [api, ticketRef, includeTrash]);

  useEffect(() => {
    void refresh();
    /* eslint-disable react-hooks/exhaustive-deps -- bumping the live read counter invalidates stale in-flight reads. */
    return () => {
      readGeneration.current++;
    };
    /* eslint-enable react-hooks/exhaustive-deps */
  }, [refresh, refreshVersion]);

  const addPaths = useCallback(
    async (paths: string[]) => {
      if (readOnly || paths.length === 0) return;
      const items = paths.map((source_path) => ({
        request_key: crypto.randomUUID(),
        source_path,
      }));
      setState((s) => ({ ...s, addingCount: s.addingCount + items.length, addErrors: [] }));
      try {
        const outcomes = await api.addAttachments({ ticket_ref: ticketRef, items });
        const added: Attachment[] = [];
        const failed: AttachmentAddError[] = [];
        for (const outcome of outcomes) {
          if (outcome.status === 'added') added.push(outcome.attachment);
          else failed.push({ fileName: outcome.file_name, message: outcome.message });
        }
        if (added.length > 0) readGeneration.current++;
        setState((s) => ({
          ...s,
          attachments: added.length > 0 ? merge(s.attachments, added) : s.attachments,
          addingCount: Math.max(0, s.addingCount - items.length),
          addErrors: failed,
        }));
        if (added.length > 0) void refresh();
      } catch (error) {
        setState((s) => ({
          ...s,
          addingCount: Math.max(0, s.addingCount - items.length),
          addErrors: [{ fileName: 'Attachments', message: errorMessage(error, 'Could not attach files.') }],
        }));
      }
    },
    [api, readOnly, refresh, ticketRef],
  );

  const pickAndAdd = useCallback(async () => {
    if (readOnly) return;
    try {
      const paths = await api.pickAttachmentFiles();
      if (paths.length > 0) await addPaths(paths);
    } catch (error) {
      setState((s) => ({
        ...s,
        addErrors: [{ fileName: 'File picker', message: errorMessage(error, 'Could not open file picker.') }],
      }));
    }
  }, [addPaths, api, readOnly]);

  const remove = useCallback(
    async (attachment: Attachment) => {
      if (readOnly || removingRef.current) return;
      removingRef.current = true;
      readGeneration.current++;
      setState((s) => ({ ...s, removing: true, removeError: undefined }));
      try {
        await api.removeAttachment({
          request_key: crypto.randomUUID(),
          ticket_ref: ticketRef,
          name: attachment.name,
          confirm: true,
        });
        readGeneration.current++;
        setState((s) => ({
          ...s,
          attachments: s.attachments.filter((item) => item.id !== attachment.id),
          removing: false,
        }));
        void refresh();
      } catch (error) {
        setState((s) => ({
          ...s,
          removing: false,
          removeError: errorMessage(error, 'Could not remove attachment.'),
        }));
      } finally {
        removingRef.current = false;
      }
    },
    [api, readOnly, refresh, ticketRef],
  );

  return {
    ...state,
    refresh,
    addPaths,
    pickAndAdd,
    remove,
  };
}

export type AttachmentsController = ReturnType<typeof useAttachments>;
