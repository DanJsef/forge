import { expect, test, type Page } from '@playwright/test';
import { unknownInertClasses } from './classGuard';
import { captions, film, scrollToStep } from './filmHelpers';

const shownCaption = (page: Page) => film(page).locator('.film-captions li[aria-current="step"] h2');

test.use({ viewport: { width: 1440, height: 900 } });

test('scrolling forward shows the five captions in order and scrolling back reverses them', async ({ page }) => {
  await page.goto('/');
  const bar = film(page).locator('.film-steps li');
  for (const [step, caption] of captions.entries()) {
    await scrollToStep(page, step);
    await expect(shownCaption(page)).toHaveText(caption);
    await expect(shownCaption(page)).toBeVisible();
    await expect(bar.nth(step)).toHaveAttribute('aria-current', 'step');
    await expect(film(page).locator('.film-steps li[aria-current]')).toHaveCount(1);
  }
  for (let step = captions.length - 1; step >= 0; step--) {
    await scrollToStep(page, step);
    await expect(shownCaption(page)).toHaveText(captions[step]);
  }
});

for (const [width, height] of [
  [1366, 650],
  [1280, 720],
]) {
  test(`at ${width}x${height} the shown caption and the step bar sit inside the stage on every step`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height });
    await page.goto('/');
    const stage = film(page).locator('.film-stage');
    for (const [step, caption] of captions.entries()) {
      await scrollToStep(page, step);
      await expect(shownCaption(page)).toHaveText(caption);
      const box = (await stage.boundingBox())!;
      for (const part of [
        film(page).locator('.film-captions li[aria-current="step"]'),
        film(page).locator('.film-steps'),
      ]) {
        const inner = (await part.boundingBox())!;
        expect(inner.y, `step ${step} top`).toBeGreaterThanOrEqual(box.y);
        expect(inner.y + inner.height, `step ${step} bottom`).toBeLessThanOrEqual(box.y + box.height);
      }
    }
  });
}

test('the shown caption, not a hidden one stacked over it, takes the pointer', async ({ page }) => {
  await page.goto('/');
  await scrollToStep(page, 0);
  const box = (await shownCaption(page).boundingBox())!;
  const hit = await page.evaluate(
    ([x, y]) => document.elementFromPoint(x, y)?.closest('li')?.getAttribute('aria-current'),
    [box.x + box.width / 2, box.y + box.height / 2],
  );
  expect(hit).toBe('step');
});

test('the window tilts up to flat and its frames change with the story', async ({ page }) => {
  await page.goto('/');
  const productWindow = film(page).locator('.film-window');
  await page.evaluate(() => window.scrollTo(0, document.querySelector<HTMLElement>('.landing-film')!.offsetTop - 300));
  await page.waitForTimeout(100);
  const tilted = (await productWindow.boundingBox())!.height;
  await scrollToStep(page, 0);
  await expect(productWindow.locator('.project-page')).toBeVisible();
  await scrollToStep(page, 2);
  await page.waitForTimeout(100);
  expect((await productWindow.boundingBox())!.height).toBeGreaterThan(tilted * 1.1);
  await expect(productWindow.locator('.scope-attention')).toContainText('ATL-45 · Implement needs attention:');
  await expect(productWindow.getByText('Needs attention').first()).toBeVisible();
  // The rail counts the group needing attention on the project and on Work groups.
  await expect(productWindow.locator('.pw-rail .count-badge')).toHaveText(['1', '1']);
  await scrollToStep(page, 4);
  await expect(productWindow.locator('.scope-section small')).toHaveText([
    'ATL-41 · Verify · passed',
    'ATL-41 · Review · approved',
    'ATL-41 · Ponytail · ship',
  ]);
  await expect(productWindow.locator('.workspace-topbar .chip')).toHaveText('Completed');
  await expect(productWindow.locator('.assignment-reports')).toContainText('Outcome: ship');
  await expect(productWindow.locator('.pw-rail .count-badge')).toHaveCount(0);
});

test("the conversation's messages share one left edge inside the pane on every workbench frame", async ({ page }) => {
  await page.goto('/');
  for (const step of [1, 2, 3, 4]) {
    await scrollToStep(page, step);
    await expect(shownCaption(page)).toHaveText(captions[step]);
    const pane = film(page).locator('.film-window .pw-conversation');
    const left = (await pane.boundingBox())!.x;
    const edges = await pane
      .locator('.conversation-message')
      .evaluateAll((messages) => messages.map((message) => Math.round(message.getBoundingClientRect().x)));
    expect(new Set(edges).size, `step ${step}`).toBe(1);
    expect(edges[0] - left, `step ${step}`).toBeLessThan(40);
  }
});

test('all five captions are an ordered list, only the active one shows, and the window is inert', async ({ page }) => {
  await page.goto('/');
  const list = film(page).getByRole('list').first();
  await expect(list.getByRole('listitem')).toHaveText(
    captions.map((caption) => new RegExp(`^${caption.replace(/\./g, '\\.')}`)),
  );
  expect(await list.evaluate((element) => element.tagName)).toBe('OL');
  await expect(page.locator('[aria-live]')).toHaveCount(0);
  await scrollToStep(page, 1);
  for (const [step] of captions.entries())
    await expect(list.locator('li').nth(step)).toHaveCSS('opacity', step === 1 ? '1' : '0');
  await expect(film(page).locator('.film-window > [inert]')).toHaveCount(1);
});

test('the class-name guard passes on every frame of the window', async ({ page }) => {
  await page.goto('/');
  for (const step of captions.keys()) {
    await scrollToStep(page, step);
    await expect(shownCaption(page)).toHaveText(captions[step]);
    expect(await unknownInertClasses(page)).toEqual([]);
  }
});

test('the story uses the glossary terms', async ({ page }) => {
  await page.goto('/');
  const text = await page.locator('.landing-film').textContent();
  for (const term of [
    'ticket',
    'subticket',
    'work group',
    'Needs attention',
    'operator request',
    'steering message',
    'combined',
  ])
    expect(text!.toLowerCase()).toContain(term.toLowerCase());
  expect((await page.locator('body').textContent())!.toLowerCase()).not.toContain('final review');
});

test("the statement's words light up after scrolling past, keep 3:1 contrast unlit, and read in full", async ({
  page,
}) => {
  await page.goto('/');
  const statement = page.locator('.landing-statement p');
  await expect(statement).toHaveText(
    'Forge runs your own Claude Code and Pi, with your CLAUDE.md, skills and hooks. It never touches their credentials. Your tickets stay in one SQLite file on your Mac.',
  );
  const contrast = await statement.evaluate((p) => {
    const rgb = (value: string) =>
      value
        .match(/[\d.]+/g)!
        .slice(0, 3)
        .map(Number);
    const luminance = (channels: number[]) => {
      const [r, g, b] = channels.map((c) => {
        const s = c / 255;
        return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
      });
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    };
    const word = p.querySelector('span:last-child')!;
    const alpha = Number(getComputedStyle(word).opacity);
    const text = rgb(getComputedStyle(p).color);
    const ground = rgb(getComputedStyle(document.documentElement).backgroundColor);
    const blended = text.map((c, i) => c * alpha + ground[i] * (1 - alpha));
    const [light, dark] = [luminance(blended), luminance(ground)].sort((a, b) => b - a);
    return (light + 0.05) / (dark + 0.05);
  });
  expect(contrast).toBeGreaterThanOrEqual(3);
  await page.evaluate(() => {
    const section = document.querySelector<HTMLElement>('.landing-statement')!;
    window.scrollTo(0, section.getBoundingClientRect().top + window.scrollY + section.offsetHeight);
  });
  await expect(statement.locator('span').last()).toHaveCSS('opacity', '1');
});

test('only the pinned window sets will-change, and blur runs only on the hero intro and caption swaps', async ({
  page,
}) => {
  await page.goto('/');
  const willChange = await page.evaluate(() =>
    Array.from(document.querySelectorAll('*'))
      .filter((element) => getComputedStyle(element).willChange !== 'auto')
      .map((element) => element.className),
  );
  expect(willChange).toEqual(['film-window']);
  const blur = await page.evaluate(() => {
    const rules: CSSRule[] = [];
    const collect = (list: CSSRuleList) => {
      for (const rule of Array.from(list)) {
        rules.push(rule);
        if ('cssRules' in rule && !(rule instanceof CSSKeyframesRule)) collect((rule as CSSGroupingRule).cssRules);
      }
    };
    for (const sheet of Array.from(document.styleSheets)) collect(sheet.cssRules);
    const names = rules
      .filter((rule): rule is CSSKeyframesRule => rule instanceof CSSKeyframesRule && rule.cssText.includes('blur'))
      .map((rule) => rule.name);
    const users = rules
      .filter((rule): rule is CSSStyleRule => rule instanceof CSSStyleRule)
      .filter((rule) =>
        names.some((name) => new RegExp(`\\b${name}\\b`).test(rule.style.animation || rule.style.animationName)),
      )
      .map((rule) => rule.selectorText);
    return { names: names.sort(), users: users.sort() };
  });
  expect(blur.names).toEqual(['rise', 'swap']);
  for (const selector of blur.users)
    expect(selector).toMatch(/landing-hero|landing-lede|landing-actions|film-captions/);
});

test('on scroll the film and statement only transition transform and opacity', async ({ page }) => {
  await page.goto('/');
  const properties = await page.evaluate(() =>
    Array.from(document.querySelectorAll('.landing-film *, .landing-statement *')).flatMap((element) => {
      const style = getComputedStyle(element);
      const durations = style.transitionDuration.split(', ');
      return style.transitionProperty
        .split(', ')
        .filter((_, index) => parseFloat(durations[index] ?? durations[0]) > 0);
    }),
  );
  for (const property of properties) expect(['opacity', 'transform']).toContain(property);
});

test.describe('under reduced motion', () => {
  test.use({ reducedMotion: 'reduce' });
  test('the film stays pinned, frames swap instantly, the window is flat and the statement fully lit', async ({
    page,
  }) => {
    await page.goto('/');
    const stage = page.locator('.film-stage');
    for (const step of [0, 2, 4]) {
      await scrollToStep(page, step);
      await expect(shownCaption(page)).toHaveText(captions[step]);
      expect(Math.round((await stage.boundingBox())!.y)).toBe(52);
      expect(await page.evaluate(() => document.getAnimations().length)).toBe(0);
    }
    await expect(page.locator('.film-window')).toHaveCSS('transform', 'none');
    await expect(page.locator('.film-window')).toHaveCSS('opacity', '1');
    await expect(page.locator('.landing-statement span').first()).toHaveCSS('opacity', '1');
  });
});
