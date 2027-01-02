import type { Locator, Page } from '@playwright/test';
import { expect, test } from './server';
import { openSettings, settingsSheet } from './settings';
import { swipes } from './swipe';

test.use({ catDetection: 'all-day' });

const visits = (page: Page) => page.getByRole('dialog', { name: 'Cat visits' });
const openVisits = (page: Page) => page.getByRole('button', { name: 'Visits' }).click();
const top = async (part: Locator) => (await part.boundingBox())!.y;

/** Once the sheet has risen. */
async function middleOf(part: Locator) {
  await part.evaluate((part) => Promise.all(
    part.closest('dialog')!.getAnimations().map(({ finished }) => finished)));
  const { x, y, width, height } = (await part.boundingBox())!;
  return { x: x + width / 2, y: y + height / 2 };
}

test('a swipe down on a switch closes the settings and leaves the switch', async ({ phone: { page } }) => {
  const sheet = settingsSheet(page);
  const saver = page.getByRole('switch', { name: 'Data saver' });
  await openSettings(page);
  const from = await middleOf(saver);
  const inPlace = await top(sheet);

  for (const [way, by] of Object.entries({ 'a little down': { y: 60 }, up: { y: -100 }, sideways: { x: 120, y: 60 } })) {
    await swipes(page, { from, ...by, rests: true });
    await expect.poll(() => top(sheet), way).toBe(inPlace);
    await expect(sheet, way).toBeVisible();
  }

  const lift = await swipes(page, { from, x: 30, y: 100, rests: true, lifts: false });
  const { x, y } = await middleOf(saver);
  // From where it became a swipe on.
  expect(y - from.y, 'the sheet follows the finger').toBeCloseTo(90, 0);
  expect(x, 'only downwards').toBeCloseTo(from.x, 0);
  await lift();
  await expect(sheet).toBeHidden();

  // The next time it is back in its place, and still listens to taps.
  await openSettings(page);
  await middleOf(saver);
  expect(await top(sheet)).toBe(inPlace);
  await expect(saver).not.toBeChecked();
  await page.touchscreen.tap(from.x, from.y);
  await expect(saver).toBeChecked();
});

test('a swipe down scrolls the visits back to the top, and only from there closes them', async ({ phone: { page } }) => {
  const now = Math.floor(Date.now() / 1000);
  const list = Array.from({ length: 60 }, (_, index) => {
    const start = now - (index + 1) * 3600;
    return { start, end: start + 700, isOngoing: false };
  });
  await page.route('**/api/visits', (route) => route.fulfill({ json: { visits: list } }));
  const sheet = visits(page);
  const days = sheet.locator('.days');
  const scrolled = () => days.evaluate(({ scrollTop }) => scrollTop);
  await openVisits(page);
  await expect(sheet.getByRole('listitem')).toHaveCount(60);
  const from = await middleOf(days);
  const inPlace = await top(sheet);

  await swipes(page, { from, y: -200, rests: true });
  await expect.poll(scrolled, 'a swipe up scrolls').toBeGreaterThan(100);
  // Further than the list can go, so that it ends at the top.
  await swipes(page, { from, y: 300, rests: true });
  await expect.poll(scrolled).toBe(0);
  await expect(sheet).toBeVisible();
  expect(await top(sheet)).toBe(inPlace);

  // One flick too many on the way to the top.
  await days.evaluate((days) => { days.scrollTop = 40; });
  await swipes(page, { from, y: 200, steps: 4 });
  await expect.poll(scrolled).toBe(0);
  await page.waitForTimeout(200); // Until then Chromium itself takes it for the same scrolling.
  await swipes(page, { from, y: 200, steps: 4 });
  await page.waitForTimeout(600); // Longer than the sheet would take to slide away, and than it waits after scrolling.
  await expect(sheet).toBeVisible();
  expect(await top(sheet)).toBe(inPlace);

  await swipes(page, { from, y: 200, rests: true });
  await expect(sheet).toBeHidden();

  // By the header also when the list is further down.
  await openVisits(page);
  await expect(sheet.getByRole('listitem')).toHaveCount(60);
  const header = await middleOf(sheet.getByRole('heading', { name: 'Cat visits' }));
  await days.evaluate((days) => { days.scrollTop = 200; });
  await swipes(page, { from: header, y: 200, rests: true });
  await expect(sheet).toBeHidden();
});

test('a sheet that was swiped away does not show again as it closes', async ({ phone: { page } }) => {
  await openSettings(page);
  const from = await middleOf(page.getByRole('switch', { name: 'Data saver' }));
  const seen = await settingsSheet(page).evaluateHandle((sheet: HTMLDialogElement) => {
    const seen: number[] = [];
    const look = () => {
      if (!sheet.open && sheet.checkVisibility({ visibilityProperty: true, opacityProperty: true })) {
        seen.push(sheet.getBoundingClientRect().y);
      }
      requestAnimationFrame(look);
    };
    look();
    return seen;
  });
  await swipes(page, { from, y: 150, rests: true });
  await expect(settingsSheet(page)).toBeHidden();
  await page.waitForTimeout(400); // Longer than a sheet takes to fade.
  expect(await seen.evaluate((seen) => seen)).toEqual([]);

  await openSettings(page);
  await expect(page.getByRole('switch', { name: 'Data saver' })).toBeVisible();
});

test('a sheet is where the finger is at every move', async ({ phone: { page } }) => {
  const sheet = settingsSheet(page);
  await openSettings(page);
  const from = await middleOf(page.getByRole('switch', { name: 'Data saver' }));
  const gaps = await sheet.evaluateHandle((sheet) => {
    const gaps: number[] = [];
    const inPlace = sheet.getBoundingClientRect().y;
    let start: number | undefined;
    addEventListener('pointermove', ({ clientY }) => {
      if (!('pulled' in sheet.dataset)) return;
      start ??= clientY;
      gaps.push(Math.abs(sheet.getBoundingClientRect().y - inPlace - (clientY - start)));
    });
    return gaps;
  });
  await swipes(page, { from, y: 150 });
  const pixels = await gaps.evaluate((gaps) => gaps);
  expect(pixels.length).toBeGreaterThan(5);
  expect(Math.max(...pixels), 'pixels behind the finger').toBeLessThan(1);
});
