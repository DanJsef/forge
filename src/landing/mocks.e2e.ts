import { expect, test } from '@playwright/test';

test.use({ viewport: { width: 1440, height: 900 } });

test('keyboard Tab never lands inside the film or any inert mock', async ({ page }) => {
  await page.goto('/');
  const focusables = await page.locator('a[href], button:not([disabled]), input, select, textarea').count();
  for (let index = 0; index < focusables + 2; index++) {
    await page.keyboard.press('Tab');
    const inside = await page.evaluate(() => !!document.activeElement?.closest('.landing-film, [inert]'));
    expect(inside).toBe(false);
  }
});

test('the terminal stops its typing timer once the command is typed', async ({ page }) => {
  // Counts live 32ms intervals, the terminal's typing cadence.
  await page.addInitScript(() => {
    const live = new Set<number>();
    const set = window.setInterval.bind(window);
    const clear = window.clearInterval.bind(window);
    window.setInterval = ((handler: TimerHandler, ms?: number, ...rest: unknown[]) => {
      const id = set(handler, ms, ...rest);
      if (ms === 32) live.add(id);
      return id;
    }) as typeof window.setInterval;
    window.clearInterval = (id?: number) => {
      if (id !== undefined) live.delete(id);
      clear(id);
    };
    (window as unknown as { typingTimers: () => number }).typingTimers = () => live.size;
  });
  await page.goto('/');
  const terminal = page.locator('#features .term');
  await terminal.scrollIntoViewIfNeeded();
  await expect(terminal).toContainText('"ok": true');
  expect(await page.evaluate(() => (window as unknown as { typingTimers: () => number }).typingTimers())).toBe(0);
});
