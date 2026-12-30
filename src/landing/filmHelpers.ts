import type { Page } from '@playwright/test';
import { frames } from './story';

// The film's captions as written, an independent check on the story data the page renders.
export const captions = [
  'Write the ticket.',
  'Start a work group.',
  'Agents work. One needs you.',
  'Answer, and work continues.',
  'Checked and reviewed. Then it lands.',
];

export const film = (page: Page) => page.getByRole('region', { name: 'How a work group runs' });

// Scrolls so the film's progress sits in the middle of `step`'s slice.
export async function scrollToStep(page: Page, step: number) {
  await page.evaluate(
    ([step, steps]) => {
      const film = document.querySelector<HTMLElement>('.landing-film')!;
      const top = film.getBoundingClientRect().top + window.scrollY;
      window.scrollTo(0, top + (film.offsetHeight - window.innerHeight) * ((step + 0.5) / steps));
    },
    [step, frames.length],
  );
}
