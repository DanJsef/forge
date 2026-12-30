import { expect, test } from '@playwright/test';
import { unknownInertClasses } from './classGuard';
import { captions, expectStep, film, finishStep, stepButton, stepClocks, steps } from './filmHelpers';

test.use({ viewport: { width: 1440, height: 900 } });

test('the film plays its five steps by itself, 6 seconds each, and returns from Land to Write', async ({ page }) => {
  await page.goto('/');
  for (const step of captions.keys()) {
    await expectStep(page, step);
    expect(await stepClocks(page)).toEqual([{ state: 'running', duration: 6000 }]);
    await finishStep(page);
  }
  await expectStep(page, 0);
});

test('clicking a step shows it at once and the film carries on from there', async ({ page }) => {
  await page.goto('/');
  await stepButton(page, 'Ask').click();
  await expectStep(page, 3);
  await finishStep(page);
  await expectStep(page, 4);
});

test('Pause holds the step until Play', async ({ page }) => {
  await page.goto('/');
  await stepButton(page, 'Queue').click();
  await stepButton(page, 'Pause').click();
  await expect(stepButton(page, 'Pause')).toHaveCount(0);
  const [clock] = await stepClocks(page);
  expect(clock.state).toBe('paused');
  // A step clicked while paused is held too.
  await stepButton(page, 'Work').click();
  await expectStep(page, 2);
  expect((await stepClocks(page)).map(({ state }) => state)).toEqual(['paused']);
  await stepButton(page, 'Play').click();
  expect((await stepClocks(page)).map(({ state }) => state)).toEqual(['running']);
  await finishStep(page);
  await expectStep(page, 3);
});

for (const width of [320, 390, 768, 900, 1050, 1440]) {
  test(`at ${width}px the hero keeps its height on every step and its one window fits`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height: 900 });
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await page.goto('/');
    const heights = new Set<number>();
    for (const [index, name] of steps.entries()) {
      await stepButton(page, name).click();
      await expectStep(page, index);
      heights.add((await page.locator('.landing-hero').boundingBox())!.height);
      await expect(film(page).locator('.pw')).toHaveCount(1);
      const frame = (await film(page).locator('.pw').boundingBox())!;
      const screen = (await film(page).locator('.pw-screen').boundingBox())!;
      expect(frame.x).toBeGreaterThanOrEqual(0);
      expect(frame.x + frame.width).toBeLessThanOrEqual(width);
      // Unclipped: the whole desktop screen lies inside the frame.
      expect(screen.x + screen.width).toBeLessThanOrEqual(frame.x + frame.width + 1);
      await page.locator('.landing-hero').screenshot({ path: testInfo.outputPath(`film-${width}-${name}.png`) });
    }
    expect(heights.size).toBe(1);
  });

  test(`at ${width}px the window keeps the desktop layout of each screen`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await page.goto('/');
    const box = async (selector: string) => (await film(page).locator(selector).first().boundingBox())!;
    await expect(film(page).locator('.project-rail')).toHaveCSS('border-right-style', 'solid');
    // The sort control stays at the right edge, apart from the filters.
    const filter = await box('.ticket-query > select');
    const sort = await box('.query-sort');
    expect(sort.x - filter.x - filter.width).toBeGreaterThan(filter.width);
    await stepButton(page, 'Queue').click();
    const cards = await box('.work-groups-section');
    const queue = await box('.queue-panel');
    expect(queue.x).toBeGreaterThanOrEqual(cards.x + cards.width);
    expect(
      Math.abs(queue.y - (await box('.workspace-topbar')).y - (await box('.workspace-topbar')).height),
    ).toBeLessThan(2);
    await stepButton(page, 'Work').click();
    const runs = await box('.workbench-runs');
    const run = await box('.assignment-inspector');
    expect(run.x).toBeGreaterThanOrEqual(runs.x + runs.width - 1);
  });
}

test('the window shows the ticket list, the queue, a running group, a question and a finished group', async ({
  page,
}) => {
  await page.goto('/');
  const shown = film(page).locator('.pw');
  await expect(film(page).locator('.film-window')).toHaveCSS('transform', 'none');
  await expect(shown.locator('.ticket-workspace')).toContainText('Offline ticket drafts');
  await stepButton(page, 'Queue').click();
  await expect(shown.locator('.group-card')).toHaveCount(2);
  await expect(shown.locator('.queue-meter-count')).toHaveText('2 of 2 working');
  await expect(shown.locator('.queue-entry')).toHaveCount(3);
  await stepButton(page, 'Work').click();
  await expect(shown.locator('.workspace-topbar .chip')).toHaveText('Running');
  await expect(shown.locator('.tool-fold')).not.toHaveCount(0);
  await expect(shown.locator('.tool-diff')).toBeVisible();
  await stepButton(page, 'Ask').click();
  await expect(shown.locator('.workspace-topbar .chip')).toHaveText('Needs attention');
  await expect(shown.locator('.answer-box')).toContainText('Needs your answer');
  // The rail counts the group needing attention on the project and on Work groups.
  await expect(shown.locator('.pw-rail .count-badge')).toHaveText(['1', '1']);
  await stepButton(page, 'Land').click();
  await expect(shown.locator('.workspace-topbar .chip')).toHaveText('Completed');
  await expect(shown.locator('.chat-report')).toContainText('Ship');
  await expect(shown.locator('.pw-rail .count-badge')).toHaveCount(0);
});

test('the ticket list matches the app: its stages in order, their totals and what is ready', async ({ page }) => {
  await page.goto('/');
  const shown = film(page).locator('.pw');
  await expect(shown.locator('.stage-heading h3')).toHaveText(['Backlog', 'To-do', 'In-progress', 'Done', 'Canceled']);
  await expect(shown.locator('.stage-count')).toHaveText(['0', '5', '1', '14', '0']);
  await expect(shown.locator('.workspace-topbar p')).toHaveText('20 tickets · Grouped by stage · 5 ready');
  // The rail counts unfinished tickets.
  await expect(shown.locator('.project-link small').first()).toHaveText('6');
  // Every To-do ticket is unblocked, so each is Ready.
  await expect(shown.locator('.stage-group').nth(1).locator('.ticket-row .chip')).toHaveText(Array(5).fill('Ready'));
  await expect(shown.locator('.stage-group:has(.stage-chevron.collapsed) h3')).toHaveText(['Done', 'Canceled']);
  await expect(shown.locator('.ticket-query select')).toHaveCount(2);
  await expect(shown.locator('.stage-group-controls > button:not(.stage-heading)')).toHaveCount(5);
});

test('the integrated count never drops from Queue to Land', async ({ page }) => {
  await page.goto('/');
  const counts: string[] = [];
  for (const name of ['Queue', 'Work', 'Ask', 'Land']) {
    await stepButton(page, name).click();
    const progress = film(page).locator('.group-card-progress, .run-list-progress').first();
    counts.push((await progress.textContent())!.match(/\d of 3 integrated/)![0]);
  }
  expect(counts).toEqual(['0 of 3 integrated', '0 of 3 integrated', '1 of 3 integrated', '3 of 3 integrated']);
});

test('every film button uses the shared quiet action', async ({ page }) => {
  await page.goto('/');
  await expect(film(page).locator('.film-steps button')).toHaveCount(6);
  await expect(film(page).locator('.film-steps button.quiet-action')).toHaveCount(6);
});

test('the captions are one ordered list, only the current one shows, and the window is hidden and inert', async ({
  page,
}) => {
  await page.goto('/');
  const list = film(page).getByRole('list').first();
  await expect(list.locator('h2')).toHaveText(captions);
  await expect(list.getByRole('listitem')).toHaveCount(5);
  expect(await list.evaluate((element) => element.tagName)).toBe('OL');
  await stepButton(page, 'Queue').click();
  for (const step of captions.keys())
    await expect(list.locator('li').nth(step)).toHaveCSS('opacity', step === 1 ? '1' : '0');
  await expect(film(page).locator('.film-window > [inert][aria-hidden="true"]')).toHaveCount(1);
  // A hidden caption stacked over the shown one lets the pointer through.
  // The click may have scrolled it off the screen, where nothing can be hit.
  await list.locator('li').nth(1).scrollIntoViewIfNeeded();
  const box = (await list.locator('li').nth(1).locator('h2').boundingBox())!;
  const hit = await page.evaluate(
    ([x, y]) => document.elementFromPoint(x, y)?.closest('li')?.getAttribute('aria-current'),
    [box.x + box.width / 2, box.y + box.height / 2],
  );
  expect(hit).toBe('step');
});

test('the class-name guard passes on every step of the film and every mock', async ({ page }) => {
  await page.goto('/');
  for (const [index, name] of steps.entries()) {
    await stepButton(page, name).click();
    await expectStep(page, index);
    expect(await unknownInertClasses(page)).toEqual([]);
  }
});

test('the page uses the glossary terms', async ({ page }) => {
  await page.goto('/');
  let text = '';
  for (const name of steps) {
    await stepButton(page, name).click();
    text += (await film(page).textContent())!.toLowerCase();
  }
  for (const term of ['ticket', 'subticket', 'work group', 'needs attention', 'queue', 'combined'])
    expect(text).toContain(term);
  expect((await page.locator('body').textContent())!.toLowerCase()).not.toContain('final review');
});

test('under reduced motion the film waits on Write for a click and offers no Pause', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.goto('/');
  await expectStep(page, 0);
  expect(await page.evaluate(() => document.getAnimations().length)).toBe(0);
  await expect(film(page).getByRole('button', { name: 'Pause' })).toHaveCount(0);
  await stepButton(page, 'Land').click();
  await expectStep(page, 4);
  expect(await page.evaluate(() => document.getAnimations().length)).toBe(0);
});
