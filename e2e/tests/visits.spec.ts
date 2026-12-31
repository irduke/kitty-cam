import type { Page } from '@playwright/test';
import { seesMovingPicture, watchClosely } from './moving-picture';
import { expect, test as base } from './server';
import { canReceivePush, type PushService, startPushService } from './push';

const test = base.extend<{ pushService: PushService }>({
  pushService: async ({}, use) => {
    const service = await startPushService();
    await use(service);
    service.stop();
  },
});

const button = (page: Page) => page.getByRole('button', { name: 'Visits' });
const sheet = (page: Page) => page.getByRole('dialog', { name: 'Cat visits' });
const close = (page: Page) => sheet(page).getByRole('button', { name: 'Close' });
const logIn = (page: Page) => page.getByRole('button', { name: 'Open with Face ID' });
const ongoing = /^\d{1,2}:\d\d\s[AP]M here now$/;

/** From now on, the server's list is one visit every hour of the last few days. */
async function pretendsManyVisits(page: Page) {
  const now = Math.floor(Date.now() / 1000);
  const visits = Array.from({ length: 60 }, (_, index) => {
    const start = now - (index + 1) * 3600;
    return { start, end: start + 700, isOngoing: false };
  });
  await page.route('**/api/visits', (route) => route.fulfill({ json: { visits } }));
}

test.describe('when the server looks for cats all day', () => {
  test.use({ catDetection: 'all-day' });

  test('the pretend cat’s visit is in the sheet, and a wrap-up tells of it once', async ({ server, newPhone, pushService }) => {
    const { page } = newPhone;
    await canReceivePush(page, pushService.addressOf('mine'));
    await newPhone.pair(server, 'My iPhone');
    await button(page).click();
    await expect(sheet(page).getByRole('heading', { name: 'Today' })).toBeVisible();
    // Fetched afresh on every opening, until the cat has been seen long enough.
    await expect(async () => {
      await close(page).click();
      await button(page).click();
      await expect(sheet(page).getByRole('listitem')).toHaveText([ongoing], { timeout: 500 });
    }).toPass();
    await close(page).click();
    await expect(sheet(page)).toBeHidden();

    const bell = page.getByRole('switch', { name: 'Notifications' });
    await bell.click();
    await expect(bell).toBeChecked();
    pushService.takeReceived();
    expect(await server.command('wrap-up', '--silent')).toContain('accepted for 1 of 1 phone');
    expect(pushService.takeReceived()).toEqual(['mine']);
    expect(await server.command('wrap-up')).toContain('No visits');
    expect(pushService.takeReceived()).toEqual([]);
  });

  test('the link of the wrap-up opens the sheet once the phone is logged in', async ({ phone: { page } }) => {
    await expect(button(page)).toBeVisible();
    await page.context().clearCookies();
    await page.goto('about:blank');
    await page.goto('/#visits');
    await expect(logIn(page)).toBeVisible();
    await expect(sheet(page)).toBeHidden();
    await logIn(page).click();
    await expect(sheet(page)).toBeVisible();
    await close(page).click();
    await expect.poll(() => new URL(page.url()).hash).toBe('');
    await seesMovingPicture(page, 5000);

    // As when the notification is tapped while the app is open: no new page is loaded.
    await page.evaluate(() => {
      Object.assign(window, { wasHere: true });
      location.hash = 'visits';
    });
    await expect(sheet(page)).toBeVisible();
    expect(await page.evaluate(() => 'wasHere' in window)).toBe(true);

    // The next notification, or coming back to the app, brings the list up to date.
    const pretendsVisits = (count: number) => page.route('**/api/visits', (route) => {
      const visits = Array.from({ length: count }, () => ({ start: Date.now() / 1000, isOngoing: false }));
      return route.fulfill({ json: { visits } });
    });
    await pretendsVisits(3);
    await page.evaluate(() => { location.hash = 'visits'; });
    await expect(sheet(page).getByRole('listitem')).toHaveCount(3);
    await pretendsVisits(4);
    await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
    await expect(sheet(page).getByRole('listitem')).toHaveCount(4);
    await page.goBack();
    expect(await page.evaluate(() => 'wasHere' in window), 'the video goes on').toBe(true);
  });

  test('a link that cannot load the visits says so at once, and not some time later', async ({ phone: { page } }) => {
    await expect(button(page)).toBeVisible();
    await page.route('**/api/visits', (route) => route.abort());
    await page.evaluate(() => { location.hash = 'visits'; });
    await expect(sheet(page)).toContainText('Couldn’t load the visits.');
    await page.unroute('**/api/visits');
    await close(page).click();
    await page.getByRole('switch', { name: 'Data saver' }).click(); // Connects again.
    await expect(page.getByLabel('Live camera')).toHaveJSProperty('videoWidth', 640, { timeout: 8000 });
    await expect(sheet(page)).toBeHidden();
  });

  test('a cat that stays past midnight is not missing today', async ({ phone: { page } }) => {
    await expect(button(page)).toBeVisible();
    const start = Date.now() / 1000 - 24 * 60 * 60;
    let isOngoing = true;
    await page.route('**/api/visits', (route) => route.fulfill({ json: { visits: [{ start, isOngoing }] } }));
    await button(page).click();
    await expect(sheet(page)).toContainText('Still here from before midnight.');
    await expect(sheet(page)).not.toContainText('No cats today');
    isOngoing = false;
    await close(page).click();
    await button(page).click();
    await expect(sheet(page)).toContainText('No cats today');
  });

  test('a login that has ended is asked for again, and then the sheet opens', async ({ phone: { page } }) => {
    await expect(button(page)).toBeVisible();
    await page.context().clearCookies();
    await button(page).click();
    await expect(logIn(page)).toBeVisible();
    await expect(sheet(page)).toBeHidden();
    await logIn(page).click();
    await expect(sheet(page)).toBeVisible();
    await expect(sheet(page).getByRole('heading', { name: 'Today' })).toBeVisible();
  });

  test('the sheet makes way for the login form, and comes back after it', async ({ server, phone: { page } }) => {
    await button(page).click();
    await expect(sheet(page)).toBeVisible();
    await page.context().clearCookies();
    await server.switchOff(); // The video is lost, and the next one needs a login.
    await server.switchOn();
    await expect(logIn(page)).toBeVisible({ timeout: 15_000 });
    await expect(sheet(page)).toBeHidden();
    await logIn(page).click();
    await expect(sheet(page)).toBeVisible();
  });

  test('the sheet says so when the visits cannot be loaded', async ({ phone: { page } }) => {
    await expect(button(page)).toBeVisible();
    await page.route('**/api/visits', (route) => route.fulfill({ status: 500 }));
    await button(page).click();
    await expect(sheet(page)).toContainText('Couldn’t load the visits.');
  });

  test('a long list scrolls in the sheet on small screens, while the video goes on', async ({ phone: { page } }) => {
    await seesMovingPicture(page, 5000);
    await expect(button(page)).toBeVisible();
    await pretendsManyVisits(page);
    const video = await watchClosely(page);
    for (const [width, height] of [[320, 568], [568, 320]] as const) {
      await page.setViewportSize({ width, height });
      for (const control of await page.locator('#controls button:visible').all()) {
        await expect(control).toBeInViewport({ ratio: 1 });
        expect((await control.boundingBox())!.width, 'pixels for a finger').toBeGreaterThanOrEqual(44);
      }
      await button(page).click();
      await expect(sheet(page)).toBeInViewport({ ratio: 1 });
      await expect(close(page)).toBeInViewport({ ratio: 1 });
      const size = (await close(page).boundingBox())!;
      expect(Math.min(size.width, size.height), 'pixels for a finger').toBeGreaterThanOrEqual(44);
      const last = sheet(page).getByRole('listitem').last();
      await expect(last).not.toBeInViewport();
      await last.scrollIntoViewIfNeeded();
      await expect(last).toBeInViewport();
      await expect(close(page), 'stays while the list scrolls').toBeInViewport({ ratio: 1 });
      await close(page).click();
      await expect(sheet(page)).toBeHidden();

      await button(page).click();
      await page.keyboard.press('Escape');
      await expect(sheet(page)).toBeHidden();

      await button(page).click();
      await sheet(page).getByRole('heading', { name: 'Cat visits' }).click();
      await expect(sheet(page), 'a tap inside').toBeVisible();
      await page.mouse.click(2, 2);
      await expect(sheet(page)).toBeHidden();
    }
    const { longestStill } = await video.sinceThen();
    expect(longestStill, 'milliseconds without a new picture').toBeLessThan(1000);
  });
});

test('there is no button for visits while the server does not look for cats all day', async ({ server, newPhone }) => {
  const { page } = newPhone;
  // Asked once the phone is logged in.
  const answered = page.waitForResponse((response) =>
    response.url().endsWith('/api/visits') && response.status() !== 401);
  await newPhone.pair(server, 'My iPhone');
  expect((await answered).status()).toBe(404);
  await seesMovingPicture(page, 5000);
  await expect(button(page)).toBeHidden();
  await page.goto('/#visits');
  await seesMovingPicture(page, 5000);
  await expect(sheet(page)).toBeHidden();
  await expect.poll(() => new URL(page.url()).hash).toBe('');
});
