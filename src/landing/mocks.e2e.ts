import { expect, test } from '@playwright/test';
import { openPage, stepButton } from './filmHelpers';

test.use({ viewport: { width: 1440, height: 900 } });

test('the keyboard reaches the film steps, Pause and Copy, and never lands inside a mock', async ({
  page,
  browserName,
}) => {
  await page.goto('/');
  // Paused, so the page does not change while the keyboard walks it.
  await stepButton(page, 'Pause').click();
  await page.evaluate(() => (document.activeElement as HTMLElement).blur());
  const focusables = await page.locator('a[href], button:not([disabled]), input, select, textarea').count();
  const reached = new Set<string>();
  for (let index = 0; index < focusables + 2; index++) {
    // WebKit reaches links and buttons with Option-Tab unless macOS keyboard navigation is on.
    await page.keyboard.press(browserName === 'webkit' ? 'Alt+Tab' : 'Tab');
    const focused = await page.evaluate(() => ({
      name: document.activeElement?.textContent ?? '',
      inside: !!document.activeElement?.closest('[inert]'),
    }));
    expect(focused.inside).toBe(false);
    reached.add(focused.name);
  }
  for (const name of ['Write', 'Queue', 'Work', 'Ask', 'Land', 'Play', 'Copy']) expect(reached).toContain(name);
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
  const terminal = page.locator('#cli .term');
  await terminal.scrollIntoViewIfNeeded();
  await expect(terminal).toContainText('"ok": true');
  // Only a To-do ticket can be ready.
  await expect(terminal).toContainText('"stage": "to-do", "ready": true');
  expect(await page.evaluate(() => (window as unknown as { typingTimers: () => number }).typingTimers())).toBe(0);
});

test('the handbook has seven numbered chapters, each with a hidden mock, and a table of contents beside them', async ({
  page,
}) => {
  await page.goto('/');
  const titles = ['Tickets', 'Workflows', 'Work groups', 'Queue and pause', 'Reviews', 'Git', 'The forge CLI'];
  const chapters = page.locator('#handbook article.landing-chapter');
  await expect(chapters.locator('> div:not([inert]) > h2')).toHaveText(titles);
  await expect(chapters.locator('.chapter-number')).toHaveText(['01', '02', '03', '04', '05', '06', '07']);
  await expect(chapters.locator('> .landing-mock[inert]')).toHaveCount(7);
  // The chapter's heading size stays out of the app markup in its mock.
  await expect(page.locator('#work-groups .run-header h2')).toHaveCSS('font-size', '13px');
  const contents = page.getByRole('navigation', { name: 'Chapters' });
  await expect(contents.getByRole('link')).toHaveText(titles);
  await contents.getByRole('link', { name: 'Reviews' }).click();
  await expect(page.locator('#reviews h2')).toBeInViewport();
  // Sticky: still there beside a later chapter.
  await expect(contents).toBeInViewport();
});

test('below 900px the table of contents is hidden and each chapter is one column', async ({ page }) => {
  await page.setViewportSize({ width: 899, height: 900 });
  await openPage(page);
  await expect(page.getByRole('navigation', { name: 'Chapters' })).toBeHidden();
  for (const chapter of await page.locator('.landing-chapter').all()) {
    const text = (await chapter.locator('> div').first().boundingBox())!;
    const mock = (await chapter.locator('> .landing-mock').boundingBox())!;
    expect(mock.y).toBeGreaterThanOrEqual(text.y + text.height);
  }
});

for (const width of [320, 390, 768, 1050, 1440]) {
  test(`at ${width}px the workflow graph fits its column without a scrollbar or stacked labels`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await page.goto('/');
    const column = (await page.locator('#workflows .landing-mock').boundingBox())!;
    const graph = page.locator('#workflows .workflow-spine');
    const box = (await graph.boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(column.x);
    expect(box.x + box.width).toBeLessThanOrEqual(column.x + column.width + 1);
    expect(await graph.evaluate((el) => getComputedStyle(el).overflowX)).toBe('visible');
    // Every node, label and route is drawn inside the column, in the order of the built-in workflow.
    await expect(graph.locator('.spine-node strong:visible')).toHaveText([
      'Verify',
      'Repair',
      'Review',
      'Ponytail',
      'Fix',
    ]);
    const drawn = await graph
      .locator('.spine-node:visible, .spine-label:visible, svg > path:visible')
      .evaluateAll((nodes) => nodes.map((node) => node.getBoundingClientRect().toJSON() as DOMRect));
    for (const { left, right } of drawn) {
      expect(left).toBeGreaterThanOrEqual(column.x - 1);
      expect(right).toBeLessThanOrEqual(column.x + column.width + 1);
    }
    const labels = await graph
      .locator('.spine-label:visible')
      .evaluateAll((nodes) => nodes.map((node) => node.getBoundingClientRect().toJSON() as DOMRect));
    expect(labels.length).toBeGreaterThan(2);
    for (const [i, a] of labels.entries())
      for (const b of labels.slice(i + 1))
        expect(
          a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom,
          `labels ${JSON.stringify(a)} and ${JSON.stringify(b)} overlap`,
        ).toBe(false);
  });
}

test('the mocks show named workflows, a paused group beside the queue, and an agent per reviewer', async ({ page }) => {
  await page.goto('/');
  await expect(page.locator('#workflows .landing-rows strong')).toHaveText(['Standard', 'Small fix', 'Design spike']);
  const queue = page.locator('#queue');
  await expect(queue.locator('.group-card .chip').first()).toHaveText('Paused');
  // A paused group keeps its place in the limit, and the queue says so.
  await expect(queue.locator('.queue-meter-count')).toHaveText('2 of 2 working or paused');
  await expect(queue.locator('.queue-next')).toHaveText(
    'ATL-50 starts when a place is free. ATL-41 (paused) still takes a place.',
  );
  await expect(page.locator('#reviews .landing-rows small')).toHaveText([
    'Claude Code · Sonnet · medium',
    'Pi · step default',
    'Claude Code · Opus · high',
  ]);
});

test('chapters move into place once as they are reached, and the workflow graph draws its routes', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto('/');
  const mock = page.locator('#workflows .landing-mock');
  await expect(mock).toHaveCSS('opacity', '0');
  const route = mock.locator('.workflow-spine svg > path').last();
  await expect(route).not.toHaveCSS('stroke-dashoffset', '0px');
  await mock.scrollIntoViewIfNeeded();
  await expect(mock).toHaveCSS('opacity', '1');
  await expect(mock).toHaveCSS('transform', 'none');
  await expect(route).toHaveCSS('stroke-dashoffset', '0px');
});

test('under reduced motion every chapter shows its final state and nothing animates', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await openPage(page);
  for (const part of await page.locator('[data-reveal]').all()) {
    await expect(part).toHaveCSS('opacity', '1');
    await expect(part).toHaveCSS('transform', 'none');
  }
  await expect(page.locator('#cli .term')).toContainText('"ok": true');
  await expect(page.locator('#workflows .workflow-spine svg > path').last()).toHaveCSS('stroke-dashoffset', '0px');
  await page.locator('#cli').scrollIntoViewIfNeeded();
  expect(await page.evaluate(() => document.getAnimations().length)).toBe(0);
});
