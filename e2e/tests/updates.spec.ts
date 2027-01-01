import type { Page } from '@playwright/test';
import { seesMovingPicture } from './moving-picture';
import { expect, test } from './server';

/** Notes what the app is, so that a later page can be told from this one. */
const mark = (page: Page) => page.evaluate(() => { Object.assign(window, { isOld: true }); });
const isOld = (page: Page) => page.evaluate(() => 'isOld' in window);

/** From now on, the server has a newer version of the app. */
const update = (page: Page) =>
  page.route((url) => url.pathname === '/', async (route) => {
    const response = await route.fetch();
    await route.fulfill({ response, body: `${await response.text()}<!-- newer -->` });
  });

/** Opens the app again, and waits until it has asked for its newest version. */
async function comesBack(page: Page, hash = '') {
  const answered = page.waitForResponse((response) => new URL(response.url()).pathname === '/');
  await page.evaluate((hash) => {
    document.dispatchEvent(new Event('visibilitychange'));
    if (hash) location.hash = hash;
  }, hash);
  await (await answered).finished();
}

test('a newer version is loaded when the app is opened again, once', async ({ phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  await mark(page);
  await comesBack(page);
  await page.waitForTimeout(500);
  expect(await isOld(page), 'nothing is new yet').toBe(true);

  await update(page);
  await page.waitForTimeout(500);
  expect(await isOld(page), 'not while watching').toBe(true);
  await comesBack(page);
  await expect.poll(() => isOld(page).catch(() => true)).toBe(false);
  await seesMovingPicture(page, 5000);

  await mark(page);
  await comesBack(page);
  await page.waitForTimeout(500);
  expect(await isOld(page), 'it is the newest already').toBe(true);
});

test('a phone that is being paired keeps its code when there is a newer version', async ({ newPhone: { page }, server }) => {
  await page.goto(await server.pairingLink());
  await expect(page.locator('#pairing')).toBeVisible();
  await page.waitForLoadState('networkidle');
  await mark(page);
  await update(page);
  await comesBack(page);
  await page.waitForTimeout(500);
  expect(await isOld(page)).toBe(true);
  await expect(page.locator('#pairing')).toBeVisible();
});

test.describe('with a list of visits', () => {
  test.use({ catDetection: 'all-day' });

  test('a newer version does not close what a notification opened', async ({ phone: { page } }) => {
    await expect(page.getByRole('button', { name: 'Visits' })).toBeVisible();
    await mark(page);
    await update(page);
    await comesBack(page, 'visits');
    await page.waitForTimeout(500);
    await expect(page.getByRole('dialog', { name: 'Cat visits' })).toBeVisible();
  });
});
