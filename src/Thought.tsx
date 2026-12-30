import { useLayoutEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import type { ForgeApi } from './api';
import { MarkdownPreview } from './MarkdownPreview';
import { More } from './ToolBlock';
import type { Expanded } from './useExpanded';

/** What the agent thought, where it thought it, cut off after the lines the stylesheet allows. */
export function Thought({
  id,
  text,
  expanded,
  markdownApi,
}: {
  id: string;
  text: string;
  expanded: Expanded;
  markdownApi: Pick<ForgeApi, 'openExternalUrl'>;
}) {
  const target = useRef<HTMLDivElement>(null);
  const open = expanded.isOpen(id);
  const [cut, setCut] = useState(open);
  useLayoutEffect(() => {
    const node = target.current;
    // An expanded thought hides nothing to measure, so it keeps its button.
    if (!node || open) return;
    // Fractional line heights can round one pixel apart.
    const measure = () => setCut(node.scrollHeight > node.clientHeight + 1);
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    return () => observer.disconnect();
  }, [open, text]);
  function toggle() {
    flushSync(() => expanded.toggle(id));
    // Collapsing a long thought can leave it far above what is on screen.
    if (open) target.current?.scrollIntoView?.({ block: 'nearest' });
  }
  // A link can take the keyboard focus where it is cut off, so the thought expands to show it.
  function reveal(link: HTMLElement) {
    if (open || !cut || link === target.current) return;
    toggle();
    link.scrollIntoView?.({ block: 'nearest' });
  }
  return (
    <div className="chat-thought" role="group" aria-label="Thought">
      <div ref={target} data-cut={!open} tabIndex={-1} onFocus={(event) => reveal(event.target)}>
        <MarkdownPreview source={text} api={markdownApi} />
      </div>
      <More cut={open || cut} label="Show more" open={open} onToggle={toggle} target={target} />
    </div>
  );
}
