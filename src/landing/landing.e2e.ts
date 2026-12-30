import { expect, test } from '@playwright/test';
import { unknownInertClasses } from './classGuard';
import { installs, openPage } from './filmHelpers';

const command = 'brew install --cask danjsef/tap/forge-app';
const lede =
  'Plan tickets. Queue them. Claude Code and Pi carry them out in parallel through your workflows, and you decide what lands.';
const guide = 'https://github.com/DanJsef/forge/blob/main/docs/installation.md';

test('Copy puts the Homebrew command on the clipboard and then reads "Copied"', async ({ page }) => {
  await page.addInitScript(() => {
    const written: string[] = [];
    Object.assign(window, { written });
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText: async (text: string) => void written.push(text) },
    });
  });
  await page.goto('/');
  await expect(installs(page)).toHaveCount(2);
  for (const install of await installs(page).all()) {
    await expect(install.locator('code')).toHaveText(command);
    await install.getByRole('button', { name: 'Copy', exact: true }).click();
    await expect(install.getByRole('button')).toHaveText('Copied');
  }
  expect(await page.evaluate(() => (window as unknown as { written: string[] }).written)).toEqual([command, command]);
});

for (const [refusal, clipboard] of [
  ['refuses', 'rejecting'],
  ['is missing', 'missing'],
]) {
  test(`when the clipboard ${refusal}, Copy stays and one click selects the whole command`, async ({ page }) => {
    const errors: Error[] = [];
    page.on('pageerror', (error) => errors.push(error));
    await page.addInitScript((clipboard) => {
      const value =
        clipboard === 'missing' ? undefined : { writeText: () => Promise.reject(new Error('NotAllowedError')) };
      Object.defineProperty(navigator, 'clipboard', { value });
    }, clipboard);
    await page.goto('/');
    const install = installs(page).first();
    await install.getByRole('button').click();
    await expect(install.getByRole('button')).toHaveText('Copy');
    await install.locator('code').click();
    expect(await page.evaluate(() => getSelection()!.toString().trim())).toBe(command);
    expect(errors).toEqual([]);
  });
}

test('the page links to the installation guide and the source, and offers no source build', async ({ page }) => {
  await page.goto('/');
  const link = (name: string) => page.getByRole('link', { name });
  await expect(link('Approve it once in System Settings')).toHaveAttribute('href', `${guide}#approve-forge-once`);
  await expect(link('Installation guide')).toHaveAttribute('href', guide);
  await expect(link('GitHub')).toHaveAttribute('href', 'https://github.com/DanJsef/forge');
  for (const gone of ['Build from source', 'Coming soon']) await expect(page.getByText(gone)).toHaveCount(0);
});

test('the navigation leads to what is new, the handbook and the install command', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto('/');
  for (const [name, target] of [
    ['New in 0.19', '#new-title'],
    ['Handbook', '#tickets h2'],
    ['Install', '#get .landing-install'],
  ]) {
    await page.getByRole('banner').getByRole('link', { name, exact: true }).click();
    await expect(page.locator(target)).toBeInViewport();
  }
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
  for (const description of ['meta[name="description"]', 'meta[property="og:description"]'])
    expect(await meta(description)).toBe(lede);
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

test('the hero, the news strip and the closing section read as written', async ({ page }) => {
  await page.goto('/');
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('The project manager your coding agents work from.');
  await expect(page.locator('.landing-lede')).toHaveText(lede);
  await expect(page.locator('.landing-hero .chip:not([inert] *)')).toHaveText([
    'Open source · MIT',
    '0.19',
    'Apple Silicon · macOS 27 or newer',
  ]);
  await expect(page.locator('#new li strong')).toHaveText([
    'Work groups read like a chat',
    'A queue per project',
    'Pause, quit, resume',
    'Named workflows',
    'An agent per target',
  ]);
  await expect(page.locator('#get h2')).toHaveText('Own the work.Let agents do it.');
  await expect(page.locator('#get .landing-muted')).toHaveText(
    'Apple Silicon · macOS 27 or newer · MIT licensed · Installation guide',
  );
});

test('at 1440x900 the next section starts within one screen', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto('/');
  expect((await page.locator('#new').boundingBox())!.y).toBeLessThan(900);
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

test("with motion allowed the closing mark's spark pixels flicker", async ({ page }) => {
  await openPage(page);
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
    await openPage(page);
    await page.screenshot({ path: testInfo.outputPath(`landing-${width}.png`), fullPage: true });
  });

  test(`at ${width}px nothing scrolls sideways and nothing leaves the screen`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await openPage(page);
    const height = await page.evaluate(() => document.documentElement.scrollHeight);
    for (let y = 0; y < height; y += 700) {
      await page.evaluate((y) => window.scrollTo(0, y), y);
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
    }
    // Measured at rest: a mock on its way in is tilted, and clipped at the screen's edge.
    await page.emulateMedia({ reducedMotion: 'reduce' });
    const parts = page.locator(
      '.landing-nav > *, .landing-nav nav > a, h1, h2, .landing-install > *, .film-steps button, .landing-mock > *',
    );
    for (const part of await parts.all()) {
      if (!(await part.isVisible())) continue;
      const box = (await part.boundingBox())!;
      const name = (await part.textContent())!.slice(0, 40);
      expect(box.x, name).toBeGreaterThanOrEqual(0);
      expect(box.x + box.width, name).toBeLessThanOrEqual(width);
      expect(await part.evaluate((el) => el.scrollWidth <= el.clientWidth + 1 || !el.clientWidth), name).toBe(true);
    }
  });
}
