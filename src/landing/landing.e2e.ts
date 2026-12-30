import { expect, test } from '@playwright/test';
import { unknownInertClasses } from './classGuard';

test('the call to action is a disabled "Coming soon" button in the nav, the hero and the closing section', async ({
  page,
}) => {
  await page.goto('/');
  const ctas = page.getByRole('button', { name: 'Coming soon' });
  await expect(ctas).toHaveCount(3);
  for (const cta of await ctas.all()) await expect(cta).toBeDisabled();
  await expect(page.getByRole('banner').getByRole('button', { name: 'Coming soon' })).toBeVisible();
  await expect(page.locator('.landing-hero').getByRole('button', { name: 'Coming soon' })).toBeVisible();
});

test('the hero\'s "See the features" link goes to the features section', async ({ page }) => {
  await page.goto('/');
  await page.locator('.landing-hero').getByRole('link', { name: 'See the features' }).click();
  await expect(page).toHaveURL(/#features$/);
  await expect(page.locator('#features')).toBeInViewport();
});

test('the class-name guard flags an inert element whose class no loaded stylesheet defines', async ({ page }) => {
  await page.goto('/');
  await page.evaluate(() => {
    const mock = Object.assign(document.createElement('div'), {
      inert: true,
      innerHTML: '<span class="card">x</span>',
    });
    mock.firstElementChild!.classList.add('no-such-class');
    document.body.append(mock);
  });
  expect(await unknownInertClasses(page)).toEqual(['no-such-class']);
});

test('the class-name guard flags an inert class that only a landing override of app markup names', async ({ page }) => {
  await page.goto('/');
  await page.evaluate(() => {
    document.head.append(Object.assign(document.createElement('style'), { textContent: '.pw .only-overridden {}' }));
    const mock = Object.assign(document.createElement('div'), {
      inert: true,
      innerHTML: '<span class="only-overridden">x</span>',
    });
    document.body.append(mock);
  });
  expect(await unknownInertClasses(page)).toEqual(['only-overridden']);
});

test('the static page carries its title, description, OG image, favicon and noindex', async ({ page }) => {
  await page.goto('/');
  await expect(page).toHaveTitle('Forge: plan the work, agents carry it out');
  const meta = (selector: string) => page.locator(selector).getAttribute('content');
  expect(await meta('meta[name="robots"]')).toBe('noindex');
  expect(await meta('meta[name="description"]')).toContain('local-first project manager for macOS');
  expect(await meta('meta[property="og:image"]')).toBe('https://forge.danieljosef.dev/og.png');
  expect(await meta('meta[property="og:image:width"]')).toBe('1200');
  expect(await meta('meta[property="og:image:height"]')).toBe('630');
  const og = await page.request.get('/og.png');
  expect(og.headers()['content-type']).toBe('image/png');
  const icon = await page.locator('link[rel="icon"]').getAttribute('href');
  expect((await page.request.get(icon!)).headers()['content-type']).toContain('image/svg+xml');
});

test('the page makes no request to any origin but its own', async ({ page, baseURL }) => {
  const origins = new Set<string>();
  page.on('request', (request) => origins.add(new URL(request.url()).origin));
  await page.goto('/');
  await page.mouse.wheel(0, 10000);
  await page.waitForLoadState('networkidle');
  expect([...origins].filter((origin) => origin !== new URL(baseURL!).origin && origin !== 'null')).toEqual([]);
});

test('the hero, closing headline and requirements line read as written', async ({ page }) => {
  await page.goto('/');
  await expect(page.getByRole('heading', { level: 1 })).toHaveText(
    'Plan the work.Agents carry it out.You decide what lands.',
  );
  await expect(page.getByText('Apple Silicon · macOS 27 or newer', { exact: true })).toBeVisible();
});

test('the closing section reveals once as it scrolls into view', async ({ page }) => {
  await page.goto('/');
  const closing = page.locator('#get [data-reveal]');
  await expect(closing).toHaveCSS('opacity', '0');
  await closing.scrollIntoViewIfNeeded();
  await expect(closing).toHaveCSS('opacity', '1');
  await page.evaluate(() => window.scrollTo(0, 0));
  await expect(closing).toHaveAttribute('data-in', 'true');
  await expect(closing).toHaveCSS('opacity', '1');
});

test("with motion allowed the hero mark's spark pixels flicker", async ({ page }) => {
  await page.goto('/');
  const sparks = await page.evaluate(
    () => document.getAnimations().filter((a) => (a as CSSAnimation).animationName === 'spark').length,
  );
  expect(sparks).toBeGreaterThan(0);
});

test('under reduced motion nothing animates and revealed content shows at once', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.goto('/');
  await expect(page.locator('#get [data-reveal]')).toHaveCSS('opacity', '1');
  expect(await page.evaluate(() => document.getAnimations().length)).toBe(0);
  await page.locator('#get').scrollIntoViewIfNeeded();
  expect(await page.evaluate(() => document.getAnimations().length)).toBe(0);
});

test.describe('with JavaScript disabled', () => {
  test.use({ javaScriptEnabled: false });
  test('a notice explains the page needs JavaScript', async ({ page }) => {
    await page.goto('/');
    // Locators skip <noscript>, so read what the body renders.
    expect(await page.locator('body').innerText()).toContain(
      "Forge's page needs JavaScript. Turn it on to see how Forge works.",
    );
  });
});

for (const width of [320, 390, 768, 1050, 1440]) {
  test(`screenshot at ${width}px for a person to inspect`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height: 900 });
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await page.goto('/');
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
    await page.screenshot({ path: testInfo.outputPath(`landing-${width}.png`), fullPage: true });
  });
}

test.describe('feature tiles', () => {
  test.use({ viewport: { width: 1440, height: 900 } });

  test('the eight tiles reveal as they scroll into view', async ({ page }) => {
    await page.goto('/');
    const features = page.locator('#features');
    await expect(page.locator('#features-title')).toHaveText('Everything the loop needs.');
    const tiles = features.locator('.landing-grid > article');
    await expect(tiles.locator('> h3')).toHaveText([
      'The forge CLI',
      'Bulk changes',
      'Your workflow, step by step',
      'Needs attention, earned',
      'Never lose work',
      'Many groups, parallel worktrees',
      'Git, built in',
      'Command palette',
    ]);
    await expect(tiles.first()).toHaveCSS('opacity', '0');
    for (const tile of await tiles.all()) {
      await tile.scrollIntoViewIfNeeded();
      await expect(tile).toHaveCSS('opacity', '1');
    }
  });

  test('the terminal types its command once in view, then shows the JSON envelope', async ({ page }) => {
    await page.goto('/');
    const terminal = page.locator('#features .term');
    await expect(terminal).not.toContainText('forge ticket get ATL-41');
    await terminal.scrollIntoViewIfNeeded();
    await expect(terminal).toContainText('$ forge ticket get ATL-41');
    await expect(terminal).toContainText('"ok": true');
  });

  test('under reduced motion the tiles and terminal show their final state with nothing running', async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await page.goto('/');
    await expect(page.locator('#features article').first()).toHaveCSS('opacity', '1');
    await expect(page.locator('#features .term')).toContainText('"ok": true');
    await page.locator('#features .command-palette').scrollIntoViewIfNeeded();
    expect(await page.evaluate(() => document.getAnimations().length)).toBe(0);
  });

  for (const width of [1440, 1050, 960]) {
    test(`at ${width}px tiles in a row share top and height; workflow and palette span the grid`, async ({ page }) => {
      await page.setViewportSize({ width, height: 900 });
      await page.goto('/');
      const grid = (await page.locator('#features .landing-grid').boundingBox())!;
      const boxes = await page
        .locator('#features .landing-grid > article')
        .evaluateAll((tiles) => tiles.map((tile) => tile.getBoundingClientRect().toJSON() as DOMRect));
      for (const [a, b] of [
        [0, 1],
        [3, 4],
        [5, 6],
      ]) {
        expect(Math.round(boxes[a].top), `tiles ${a} and ${b} top`).toBe(Math.round(boxes[b].top));
        expect(Math.round(boxes[a].height), `tiles ${a} and ${b} height`).toBe(Math.round(boxes[b].height));
      }
      for (const full of [2, 7]) expect(Math.round(boxes[full].width), `tile ${full}`).toBe(Math.round(grid.width));
      // The workflow tile's copy must not shrink to a thin strip beside the 640px drawing.
      const copy = (await page.locator('#features .split > p').first().boundingBox())!;
      expect(copy.width, 'workflow copy width').toBeGreaterThanOrEqual(280);
    });
  }

  test('the workflow tile draws the Combined band with readable, separate route labels', async ({ page }) => {
    await page.goto('/');
    const tile = page.locator('#features .split');
    await tile.scrollIntoViewIfNeeded();
    for (const name of ['Verify', 'Review', 'Ponytail', 'Fix', 'Repair', 'Combined done'])
      await expect(tile.locator('.spine-crop').getByText(name, { exact: true }).first()).toBeVisible();
    // The spine's own route labels: no two boxes may intersect (they stacked at shared curve midpoints before FG-313).
    const labels = await tile.locator('.spine-crop .spine-label').evaluateAll((nodes) =>
      nodes
        .map((node) => node.getBoundingClientRect())
        .filter((box) => box.width > 0)
        .map(({ left, right, top, bottom }) => ({ left, right, top, bottom })),
    );
    expect(labels.length).toBeGreaterThan(2);
    for (const [i, a] of labels.entries())
      for (const b of labels.slice(i + 1))
        expect(
          a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom,
          `labels ${JSON.stringify(a)} and ${JSON.stringify(b)} overlap`,
        ).toBe(false);
    const crop = tile.locator('.spine-crop');
    expect(await crop.evaluate((el) => el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight)).toBe(
      true,
    );
  });

  test('the bulk changes tile shows 3 selected, its actions and three of four rows checked', async ({ page }) => {
    await page.goto('/');
    const bulk = page.locator('#features .landing-bulk');
    await expect(bulk).toContainText('3 selected');
    for (const action of ['Move to', 'Labels', 'Trash']) await expect(bulk.getByText(action)).toBeVisible();
    await expect(bulk.locator('input[type="checkbox"]')).toHaveCount(4);
    await expect(bulk.locator('input[type="checkbox"]:checked')).toHaveCount(3);
  });

  test('the palette tile shows its five sections', async ({ page }) => {
    await page.goto('/');
    await expect(page.locator('#features .command-section h3')).toHaveText([
      /^Projects/,
      /^Modules/,
      /^Tickets/,
      /^Actions/,
      /^Work groups/,
    ]);
  });

  test('the nav "Features" link reaches the section', async ({ page }) => {
    await page.goto('/');
    await page.getByRole('navigation', { name: 'Sections' }).getByRole('link', { name: 'Features' }).click();
    await expect(page).toHaveURL(/#features$/);
    await expect(page.locator('#features-title')).toBeInViewport();
  });

  test('tile padding comes from the landing token', async ({ page }) => {
    await page.goto('/');
    await expect(page.locator('#features article').first()).toHaveCSS('padding-top', '32px');
  });
});
