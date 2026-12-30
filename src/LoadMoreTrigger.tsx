import { useEffect, useRef } from 'react';

/**
 * Sits at the end of a list and asks for the next page once the end is within about one screen of view,
 * more remain and no load is in flight. Hidden or inert lists never load. After a `failed` page it stops
 * loading on its own; scrolling near the end retries at most once every two seconds.
 */
export function LoadMoreTrigger({
  hasMore,
  loading,
  failed = false,
  onLoad,
}: {
  hasMore: boolean;
  loading: boolean;
  failed?: boolean;
  onLoad: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const load = useRef(onLoad);
  useEffect(() => {
    load.current = onLoad;
  });
  useEffect(() => {
    const target = ref.current;
    if (!target || !hasMore || loading) return;
    let near = false;
    let lastTry = Date.now();
    let asked = false;
    const tryLoad = () => {
      if (asked || !near || target.closest('[hidden], [inert]')) return;
      if (failed && Date.now() - lastTry < 2000) return;
      asked = true;
      lastTry = Date.now();
      load.current();
    };
    // A pane that scrolls on its own clips the window's root margin, so watch against the nearest one.
    let root = target.parentElement;
    while (root && !/auto|scroll/.test(getComputedStyle(root).overflowY)) root = root.parentElement;
    // A fresh observer reports at once, so a page that leaves the end in view asks for the next one.
    const observer = new IntersectionObserver(
      ([entry]) => {
        near = Boolean(entry?.isIntersecting);
        tryLoad();
      },
      { root, rootMargin: '100% 0px' },
    );
    observer.observe(target);
    const activity = { capture: true, passive: true };
    // Lifting `inert` changes no layout, so the observer stays quiet; scrolling re-checks the end.
    for (const event of ['scroll', 'wheel']) document.addEventListener(event, tryLoad, activity);
    return () => {
      observer.disconnect();
      for (const event of ['scroll', 'wheel']) document.removeEventListener(event, tryLoad, activity);
    };
  }, [hasMore, loading, failed]);
  return <div ref={ref} className="load-more-trigger" aria-hidden="true" />;
}
