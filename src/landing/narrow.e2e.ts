import { expect, test, type Page } from '@playwright/test';
import { unknownInertClasses } from './classGuard';
import { captions, film, scrollToStep } from './filmHelpers';

const noOverflow = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);

for (const width of [320, 390, 768]) {
  test.describe(`at ${width}px`, () => {
    test.use({ viewport: { width, height: 800 } });

    test('the film is unpinned: five stacked steps, each with caption, detail and a window that fits', async ({
      page,
    }) => {
      await page.goto('/');
      const steps = film(page).locator('.film-captions > li');
      await expect(steps.locator('> h2')).toHaveText(captions);
      for (const step of await steps.all()) {
        await expect(step.locator('> h2')).toBeVisible();
        await expect(step.locator('> p')).toBeVisible();
        const box = (await step.locator('.pw').boundingBox())!;
        expect(box.x).toBeGreaterThanOrEqual(0);
        expect(box.x + box.width).toBeLessThanOrEqual(width);
        expect(await step.locator('.pw').getAttribute('inert')).not.toBeNull();
      }
      // Scaled to fit the width: the window spans the stage's content box (16px padding each side).
      const first = (await steps.first().locator('.pw').boundingBox())!;
      expect(first.width).toBeGreaterThanOrEqual(width - 2 * 16 - 1);
      await expect(steps.nth(2).locator('.scope-attention')).toContainText('ATL-45 · Implement needs attention:');
      await expect(steps.nth(4).locator('.scope-section')).toContainText('ATL-41 · Ponytail · ship');
      await expect(film(page).locator('.film-stage')).toHaveCSS('position', 'static');
    });

    test('tiles are one column, headline and statement fit, and nothing scrolls sideways', async ({ page }) => {
      await page.goto('/');
      const tiles = page.locator('.landing-grid > article');
      const xs = new Set<number>();
      for (const tile of await tiles.all()) xs.add(Math.round((await tile.boundingBox())!.x));
      expect(xs.size).toBe(1);
      for (const selector of ['.landing-hero h1', '.landing-statement p', '.landing-cta h2']) {
        const fits = await page.locator(selector).evaluate((el) => el.scrollWidth <= el.clientWidth);
        expect(fits, selector).toBe(true);
      }
      for (let y = 0; y < 30000; y += 2000) {
        await page.evaluate((y) => window.scrollTo(0, y), y);
        expect(await noOverflow(page)).toBe(true);
      }
      expect(await unknownInertClasses(page)).toEqual([]);
      await expect(tiles.first()).toHaveCSS('padding-top', '32px');
    });

    test('the palette keeps only Tickets and Work groups, and the workflow drawing stays inside its tile', async ({
      page,
    }) => {
      await page.goto('/');
      const headings = page.locator('#features .command-section h3:visible');
      await expect(headings).toHaveText([/^Tickets/, /^Work groups/]);
      const crop = page.locator('#features .spine-crop');
      const tile = (await page.locator('#features .split').boundingBox())!;
      const box = (await crop.boundingBox())!;
      expect(box.x + box.width).toBeLessThanOrEqual(tile.x + tile.width);
      // The drawing is 640px wide: only phones need the sideways scroll.
      if (width < 700) expect(await crop.evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(true);
      expect(await noOverflow(page)).toBe(true);
    });

    test('the terminal tile wraps its JSON reply instead of cutting it off', async ({ page }) => {
      await page.goto('/');
      const output = page.locator('#features .term pre');
      await output.scrollIntoViewIfNeeded();
      await expect(output).toContainText('"ok": true');
      expect(await output.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    });
  });
}

for (const width of [320, 375]) {
  test(`at ${width}px every visible nav item lies inside the viewport`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await page.goto('/');
    const items = page.locator('.landing-nav > *, .landing-nav nav > a');
    for (const item of await items.all()) {
      if (!(await item.isVisible())) continue;
      const box = (await item.boundingBox())!;
      expect(box.x, await item.innerText()).toBeGreaterThanOrEqual(0);
      expect(box.x + box.width, await item.innerText()).toBeLessThanOrEqual(width);
    }
  });
}

test('under reduced motion the narrow layout stays stacked and nothing animates', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 800 });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.goto('/');
  await expect(film(page).locator('.film-captions > li > h2')).toHaveText(captions);
  await film(page).locator('.film-captions > li').last().scrollIntoViewIfNeeded();
  expect(await page.evaluate(() => document.getAnimations().length)).toBe(0);
});

test('at 390px every window keeps the desktop rail divider on the right', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 800 });
  await page.goto('/');
  const rail = film(page).locator('.pw .project-rail').first();
  await expect(rail).toHaveCSS('border-right-style', 'solid');
  await expect(rail).toHaveCSS('border-bottom-width', '0px');
});

test('at 900px the film is pinned again with one window', async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 900 });
  await page.goto('/');
  await expect(film(page).locator('.film-stage')).toHaveCSS('position', 'sticky');
  await expect(film(page).locator('.pw')).toHaveCount(1);
});

// Between 900 and 1050px the app's own narrow-viewport rules apply; the pinned window must still be the desktop app.
for (const width of [900, 1024, 1050]) {
  test(`at ${width}px the pinned window is unclipped and shows Needs attention and the combined runs`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height: 900 });
    await page.goto('/');
    const productWindow = film(page).locator('.film-window .pw');
    await scrollToStep(page, 2);
    await expect(productWindow.locator('.attention-label')).toBeVisible();
    await expect(productWindow.locator('.attention-label')).toHaveText('Needs attention');
    const frame = (await productWindow.boundingBox())!;
    const screen = (await productWindow.locator('.pw-screen').boundingBox())!;
    expect(frame.x).toBeGreaterThanOrEqual(0);
    expect(frame.x + frame.width).toBeLessThanOrEqual(width);
    expect(screen.x + screen.width).toBeLessThanOrEqual(frame.x + frame.width);
    await scrollToStep(page, 4);
    await expect(productWindow.locator('.scope-section')).toContainText('ATL-41 · Ponytail · ship');
    await expect(productWindow.locator('.workspace-topbar .chip')).toHaveText('Completed');
  });
}
