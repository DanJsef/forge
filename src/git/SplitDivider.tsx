import type { KeyboardEvent, PointerEvent, RefObject } from 'react';
import { clamp } from './format';

export const SPLIT = { min: 15, max: 85, step: 5, initial: 45 };

/**
 * A horizontal divider between two stacked panes, dragged with the pointer or moved with ↑/↓.
 * `split` is the top pane's share of `container`, in percent.
 */
export function SplitDivider({
  label,
  split,
  container,
  onSplit,
}: {
  label: string;
  split: number;
  container: RefObject<HTMLElement | null>;
  onSplit(split: number): void;
}) {
  const moveByKey = (event: KeyboardEvent) => {
    const step = event.key === 'ArrowUp' ? -SPLIT.step : event.key === 'ArrowDown' ? SPLIT.step : 0;
    if (!step) return;
    event.preventDefault();
    onSplit(clamp(split + step, SPLIT.min, SPLIT.max));
  };
  const drag = (event: PointerEvent<HTMLDivElement>) => {
    const box = container.current?.getBoundingClientRect();
    if (!box?.height || !event.currentTarget.hasPointerCapture(event.pointerId)) return;
    onSplit(clamp(Math.round(((event.clientY - box.top) / box.height) * 100), SPLIT.min, SPLIT.max));
  };
  return (
    <div
      className="git-divider"
      role="separator"
      aria-orientation="horizontal"
      aria-label={label}
      aria-valuemin={SPLIT.min}
      aria-valuemax={SPLIT.max}
      aria-valuenow={split}
      tabIndex={0}
      onKeyDown={moveByKey}
      onPointerDown={(event) => event.currentTarget.setPointerCapture(event.pointerId)}
      onPointerMove={drag}
    />
  );
}
