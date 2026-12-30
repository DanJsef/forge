import { useEffect, useRef, useState, type PointerEvent } from 'react';

type Drag = {
  ref: string;
  /** The entry it lands before, null for the end; undefined where dropping changes nothing. */
  before?: string | null;
};

/** Dragging a queue entry by its grip. Pointer events, because the webview reserves native drag and drop for files. */
export function useQueueDrag(onDrop: (ref: string, before: string | null) => void) {
  const listRef = useRef<HTMLOListElement>(null);
  const [drag, setDrag] = useState<Drag>();
  const cancel = useRef<() => void>(undefined);
  useEffect(() => () => cancel.current?.(), []);

  function start(ref: string, event: PointerEvent) {
    if (event.button !== 0) return;
    cancel.current?.();
    const { pointerId } = event;
    let y = event.clientY;
    let frame = 0;
    const landing = () => {
      const rows = [...(listRef.current?.children ?? [])] as HTMLElement[];
      const from = rows.findIndex((row) => row.dataset.entry === ref);
      const below = rows.findIndex((row) => {
        const box = row.getBoundingClientRect();
        return y < box.top + box.height / 2;
      });
      const to = below < 0 ? rows.length : below;
      return from < 0 || to === from || to === from + 1 ? undefined : (rows[to]?.dataset.entry ?? null);
    };
    // The list scrolls when docked, the page when it is not.
    const scroll = () => {
      const list = listRef.current;
      if (!list) return;
      const box = list.getBoundingClientRect();
      const edge = 32;
      const amount = y < Math.max(box.top, 0) + edge ? -8 : y > Math.min(box.bottom, window.innerHeight) - edge ? 8 : 0;
      if (amount) {
        (list.scrollHeight > list.clientHeight ? list : window).scrollBy(0, amount);
        setDrag({ ref, before: landing() });
      }
      frame = requestAnimationFrame(scroll);
    };
    const listeners = new AbortController();
    const end = () => {
      listeners.abort();
      cancelAnimationFrame(frame);
      cancel.current = undefined;
      setDrag(undefined);
    };
    const { signal } = listeners;
    window.addEventListener(
      'pointermove',
      (move) => {
        if (move.pointerId !== pointerId) return;
        y = move.clientY;
        frame ||= requestAnimationFrame(scroll);
        setDrag({ ref, before: landing() });
      },
      { signal },
    );
    window.addEventListener(
      'pointerup',
      (up) => {
        if (up.pointerId !== pointerId) return;
        y = up.clientY;
        const before = landing();
        end();
        if (before !== undefined) onDrop(ref, before);
      },
      { signal },
    );
    window.addEventListener(
      'keydown',
      (key) => {
        if (key.key !== 'Escape') return;
        key.preventDefault();
        end();
      },
      { signal },
    );
    window.addEventListener('pointercancel', end, { signal });
    window.addEventListener('blur', end, { signal });
    cancel.current = end;
  }

  return { listRef, drag, start };
}
