import { useLayoutEffect, useState } from 'react';

export function useOptionSelection(ids: string[], query: string) {
  const [anchor, setAnchor] = useState<{ id?: string; index: number; query: string }>();
  const found = anchor?.id === undefined ? -1 : ids.indexOf(anchor.id);
  const index =
    !anchor || anchor.query !== query ? 0 : found >= 0 ? found : Math.min(anchor.index, Math.max(0, ids.length - 1));
  const id = ids[index];
  useLayoutEffect(() => {
    if (!anchor) return; // Until the operator moves, the first (contextual) command takes priority.
    // eslint-disable-next-line react-hooks/set-state-in-effect -- the anchor resets on a new query; deriving it would revive an old anchor when the query returns.
    if (anchor.query !== query) setAnchor(undefined);
    else if (anchor.id !== id || anchor.index !== index) setAnchor({ query, id, index });
  }, [anchor, query, id, index]);
  return [index, (next: number) => setAnchor({ query, index: next, id: ids[next] })] as const;
}
