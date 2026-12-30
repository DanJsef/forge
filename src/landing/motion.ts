import { useEffect, useState, type RefObject } from 'react';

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

// Scroll progress (0..1) of a tall section past the viewport, written to its --p for CSS, once per frame.
// Returns which of `steps` equal slices the progress is in; React skips renders while it is unchanged.
export function useScrollSteps(ref: RefObject<HTMLElement | null>, steps: number) {
  const [step, setStep] = useState(0);
  useEffect(() => {
    let pending = 0;
    const update = () => {
      pending = 0;
      const element = ref.current;
      if (!element) return;
      const rect = element.getBoundingClientRect();
      const range = rect.height - window.innerHeight;
      const progress = Math.min(1, Math.max(0, range > 0 ? -rect.top / range : 0));
      element.style.setProperty('--p', progress.toFixed(4));
      setStep(Math.min(steps - 1, Math.floor(progress * steps)));
    };
    const schedule = () => {
      if (!pending) pending = requestAnimationFrame(update);
    };
    schedule();
    window.addEventListener('scroll', schedule, { passive: true });
    window.addEventListener('resize', schedule);
    return () => {
      cancelAnimationFrame(pending);
      window.removeEventListener('scroll', schedule);
      window.removeEventListener('resize', schedule);
    };
  }, [ref, steps]);
  return step;
}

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

// Tracks a media query, e.g. the narrow-screen breakpoint.
export function useMedia(query: string) {
  const [matches, setMatches] = useState(() => window.matchMedia(query).matches);
  useEffect(() => {
    const list = window.matchMedia(query);
    const change = () => setMatches(list.matches);
    change();
    list.addEventListener('change', change);
    return () => list.removeEventListener('change', change);
  }, [query]);
  return matches;
}
