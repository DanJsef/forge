import {
  type MouseEvent as ReactMouseEvent,
  type PointerEvent as ReactPointerEvent,
  useEffect,
  useRef,
  useState,
} from 'react';
import type { Stage } from './generated/contracts';
import type { StageGesture } from './useTicketStageChange';
import { useLatest } from './useLatest';

type Gesture = { ticket: StageGesture; originX: number; originY: number; active: boolean; pointerId: number };

/** Pointer presentation for the workspace list; persistence and eligibility stay with the caller. */
export function useTicketStageGesture({
  enabled,
  ineligibility,
  onDrop,
}: {
  enabled: boolean;
  ineligibility(reference: string): string | undefined;
  onDrop(ticket: StageGesture, stage: Stage): void;
}) {
  const listRef = useRef<HTMLDivElement>(null);
  const gesture = useRef<Gesture | undefined>(undefined);
  const position = useRef({ x: 0, y: 0 });
  const scrollFrame = useRef(0);
  const suppressClick = useRef(false);
  const [dragging, setDragging] = useState<StageGesture>();
  const [dropStage, setDropStage] = useState<Stage>();
  const callbacks = useLatest({ enabled, ineligibility, onDrop });

  function endGesture() {
    window.cancelAnimationFrame(scrollFrame.current);
    gesture.current = undefined;
    setDragging(undefined);
    setDropStage(undefined);
  }

  function targetAt(target: EventTarget | null, x: number, y: number): Stage | undefined {
    const element = document.elementFromPoint?.(x, y) ?? (target instanceof Element ? target : null);
    const section = element?.closest<HTMLElement>('[data-drop-stage]');
    return section && listRef.current?.contains(section) ? (section.dataset.dropStage as Stage) : undefined;
  }

  function scroll() {
    if (!gesture.current?.active) return;
    const { x, y } = position.current;
    const edge = 60;
    // The fixed ticket-list header publishes its height as scroll padding; the list's visible top starts below it.
    const top = parseFloat(getComputedStyle(document.documentElement).scrollPaddingTop) || 0;
    const amount = y < top + edge ? -12 : y > window.innerHeight - edge ? 12 : 0;
    if (amount) {
      window.scrollBy(0, amount);
      setDropStage(targetAt(null, x, y));
    }
    scrollFrame.current = window.requestAnimationFrame(scroll);
  }

  function move(event: globalThis.PointerEvent) {
    const current = gesture.current;
    if (!current || event.pointerId !== current.pointerId) return;
    if (!current.active && Math.hypot(event.clientX - current.originX, event.clientY - current.originY) < 6) return;
    if (!current.active) {
      if (!callbacks.current.enabled || callbacks.current.ineligibility(current.ticket.ref)) {
        endGesture();
        return;
      }
      current.active = true;
      suppressClick.current = true;
      setDragging(current.ticket);
      scrollFrame.current = window.requestAnimationFrame(scroll);
    }
    event.preventDefault();
    position.current = { x: event.clientX, y: event.clientY };
    setDropStage(targetAt(event.target, event.clientX, event.clientY));
  }

  function finish(event: globalThis.PointerEvent) {
    const current = gesture.current;
    if (!current || event.pointerId !== current.pointerId) return;
    if (current.active && callbacks.current.enabled) {
      event.preventDefault();
      const target = targetAt(event.target, event.clientX, event.clientY);
      if (target) callbacks.current.onDrop(current.ticket, target);
    }
    endGesture();
  }

  function escape(event: globalThis.KeyboardEvent) {
    if (event.key === 'Escape' && gesture.current) {
      event.preventDefault();
      endGesture();
    }
  }

  useEffect(() => {
    window.addEventListener('pointermove', move, { passive: false });
    window.addEventListener('pointerup', finish);
    window.addEventListener('pointercancel', endGesture);
    window.addEventListener('blur', endGesture);
    window.addEventListener('keydown', escape);
    return () => {
      window.cancelAnimationFrame(scrollFrame.current);
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', finish);
      window.removeEventListener('pointercancel', endGesture);
      window.removeEventListener('blur', endGesture);
      window.removeEventListener('keydown', escape);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- the listeners touch only refs and state setters, so the mount-time closures stay current.
  }, []);
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- ending a gesture also cancels its animation frame and pointer tracking outside React.
    endGesture();
  }, [enabled]);

  function start(ticket: StageGesture, event: ReactPointerEvent<HTMLButtonElement>) {
    if (!enabled || event.button !== 0 || event.pointerType === 'touch' || ineligibility(ticket.ref)) return;
    gesture.current = {
      ticket: {
        ref: ticket.ref,
        stage: ticket.stage,
        revision: ticket.revision,
        project_prefix: ticket.project_prefix,
      },
      originX: event.clientX,
      originY: event.clientY,
      active: false,
      pointerId: event.pointerId,
    };
  }

  return {
    listRef,
    dragging,
    dropStage,
    start,
    clickGuard: {
      onPointerDownCapture: () => {
        suppressClick.current = false;
      },
      onKeyDownCapture: () => {
        if (!gesture.current?.active) suppressClick.current = false;
      },
      onClickCapture: (event: ReactMouseEvent) => {
        if (suppressClick.current) {
          event.preventDefault();
          event.stopPropagation();
          suppressClick.current = false;
        }
      },
    },
  };
}
