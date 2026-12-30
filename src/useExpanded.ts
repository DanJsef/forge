import { useState } from 'react';

/** What the operator expanded, by key. It outlives the blocks, which move when older messages load. */
export type Expanded = {
  open: ReadonlySet<string>;
  /** Open when any of its keys was opened: a folded line's first call changes as calls join it. */
  isOpen(...keys: string[]): boolean;
  toggle(...keys: string[]): void;
};

/** Keys are only unique within their `scope`, such as a run. */
export function useExpanded(scope: string): Expanded {
  const [open, setOpen] = useState<ReadonlySet<string>>(new Set());
  const scoped = (keys: string[]) => keys.map((key) => `${scope}/${key}`);
  const isOpen = (...keys: string[]) => scoped(keys).some((key) => open.has(key));
  return {
    open,
    isOpen,
    toggle: (...keys) => {
      const own = scoped(keys);
      const close = isOpen(...keys);
      setOpen((open) => (close ? new Set([...open].filter((key) => !own.includes(key))) : new Set([...open, own[0]])));
    },
  };
}
