import { expect, type Page } from '@playwright/test';

// The film's captions as written, an independent check on the story the page renders.
export const captions = [
  'Write the ticket.',
  'Queue it. Forge starts it when there is room.',
  'Read along as agents work.',
  'One asks. The others keep going.',
  'Checked and reviewed. Then it lands.',
];
export const steps = ['Write', 'Queue', 'Work', 'Ask', 'Land'];

export const film = (page: Page) => page.locator('.landing-film');
export const stepButton = (page: Page, name: string) => film(page).getByRole('button', { name, exact: true });
export const installs = (page: Page) => page.locator('.landing-install');

// React renders after the load event, so wait for it before reading the page without a retrying assertion.
export async function openPage(page: Page) {
  await page.goto('/');
  await expect(film(page)).toBeAttached();
}

export async function expectStep(page: Page, step: number) {
  await expect(film(page).locator('.film-captions li[aria-current="step"] h2')).toHaveText(captions[step]);
  await expect(stepButton(page, steps[step])).toHaveAttribute('aria-current', 'step');
  await expect(film(page).locator('.film-steps button[aria-current]')).toHaveCount(1);
}

// The step's clock is its bar's animation; ending it stands for waiting out the 6 seconds.
export const stepClocks = (page: Page) =>
  page.evaluate(() =>
    document
      .getAnimations()
      .filter((animation) => (animation as CSSAnimation).animationName === 'film-step')
      .map((animation) => ({ state: animation.playState, duration: animation.effect!.getTiming().duration })),
  );
export const finishStep = (page: Page) =>
  page.evaluate(() => {
    for (const animation of document.getAnimations())
      if ((animation as CSSAnimation).animationName === 'film-step') animation.finish();
  });
