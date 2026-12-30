import { useEffect, useState, type CSSProperties, type RefObject } from 'react';

// Sets data-in once on every [data-reveal] inside root when 15% of it is in view; CSS does the rest.
export function useReveal(root: RefObject<HTMLElement | null>) {
  useEffect(() => {
    const observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (!entry.isIntersecting) continue;
          (entry.target as HTMLElement).dataset.in = 'true';
          observer.unobserve(entry.target);
        }
      },
      { threshold: 0.15 },
    );
    root.current?.querySelectorAll('[data-reveal]').forEach((target) => observer.observe(target));
    return () => observer.disconnect();
  }, [root]);
}

/** Holds a [data-reveal] element back, so it follows the one before it. */
export const revealDelay = (ms: number) => ({ '--d': `${ms}ms` }) as CSSProperties;

export const reducedMotion = () => window.matchMedia('(prefers-reduced-motion: reduce)').matches;

// True once 30% of the element has been on screen.
export function useInView(ref: RefObject<HTMLElement | null>) {
  const [seen, setSeen] = useState(false);
  useEffect(() => {
    const observer = new IntersectionObserver(([entry]) => entry.isIntersecting && setSeen(true), { threshold: 0.3 });
    if (ref.current) observer.observe(ref.current);
    return () => observer.disconnect();
  }, [ref]);
  return seen;
}
