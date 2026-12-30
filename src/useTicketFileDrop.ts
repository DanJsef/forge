import { type RefObject, useEffect, useState } from 'react';
import type { FileDropPosition, ForgeApi } from './api';
import { hasVisibleDialog } from './keyboard';
import { useLatest } from './useLatest';

function isInsideContainer(container: HTMLElement | null, position: FileDropPosition): boolean {
  if (!container) return false;
  if (container.closest('[hidden], [inert]')) return false;
  if (hasVisibleDialog()) return false;
  const rect = container.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) return false;
  return position.x >= rect.left && position.x <= rect.right && position.y >= rect.top && position.y <= rect.bottom;
}

export function useTicketFileDrop({
  api,
  ticketRef,
  containerRef,
  readOnly,
  inTrash,
  onDropPaths,
}: {
  api: ForgeApi;
  ticketRef: string;
  containerRef: RefObject<HTMLElement | null>;
  readOnly: boolean;
  inTrash: boolean;
  onDropPaths(paths: string[]): void;
}) {
  const scopeKey = `${ticketRef}:${readOnly ? 'ro' : 'rw'}:${inTrash ? 'trash' : 'active'}`;
  const [dragOverKey, setDragOverKey] = useState<string>();
  const [dropNoticeState, setDropNoticeState] = useState<{ key: string; message: string }>();
  const latest = useLatest({ scopeKey, readOnly, inTrash, onDropPaths });

  useEffect(() => {
    let current = true;
    let unlisten: (() => void) | undefined;
    void api
      .onFileDrop((event) => {
        if (!current) return;
        const { scopeKey: key, readOnly: isReadOnly, inTrash: isTrashed, onDropPaths: handleDrop } = latest.current;
        if (event.type === 'leave') {
          setDragOverKey(undefined);
          return;
        }
        const inside = isInsideContainer(containerRef.current, event.position);
        if (event.type === 'enter' || event.type === 'over') {
          setDragOverKey(!isReadOnly && !isTrashed && inside ? key : undefined);
          return;
        }
        setDragOverKey(undefined);
        if (!inside || event.paths.length === 0) return;
        if (isTrashed) {
          setDropNoticeState({
            key,
            message: 'Attachments on a ticket in Trash are read-only. Restore the ticket to attach files.',
          });
          return;
        }
        if (isReadOnly) {
          setDropNoticeState({
            key,
            message: 'This project is archived. Restore the project to attach files.',
          });
          return;
        }
        setDropNoticeState(undefined);
        handleDrop(event.paths);
      })
      .then((stop) => {
        if (current) unlisten = stop;
        else stop();
      })
      .catch(() => {});

    return () => {
      current = false;
      unlisten?.();
    };
  }, [api, containerRef, latest]);

  return {
    dragOver: dragOverKey === scopeKey,
    dropNotice: dropNoticeState?.key === scopeKey ? dropNoticeState.message : undefined,
  };
}
