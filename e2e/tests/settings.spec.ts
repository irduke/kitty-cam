import type { Page } from '@playwright/test';
import { seesMovingPicture, watchClosely } from './moving-picture';
import { expect, test } from './server';
import { canReceivePush, changesSettings } from './push';
import { openSettings, settingsSheet as sheet } from './settings';

const visits = (page: Page) => page.getByRole('dialog', { name: 'Cat visits' });
const saver = (page: Page) => page.getByRole('switch', { name: 'Data saver' });
const bell = (page: Page) => page.getByRole('switch', { name: 'Notifications' });
const close = (page: Page) => sheet(page).getByRole('button', { name: 'Close' });
const BLOCKED = 'Notifications are blocked. Allow them in the iPhone’s Settings > Notifications > kitty-cam.';
// Nothing is sent to it.
const NOWHERE = 'http://localhost:9/phone';

/** As when another app is opened, or this one again. */
const goesTo = (page: Page, place: 'background' | 'foreground') =>
  page.evaluate((isHidden) => {
    Object.defineProperty(document, 'hidden', { configurable: true, value: isHidden });
    Object.defineProperty(document, 'visibilityState', { configurable: true, value: isHidden ? 'hidden' : 'visible' });
    document.dispatchEvent(new Event('visibilitychange'));
  }, place === 'background');

async function expectDock(page: Page, names: string[]) {
  const buttons = page.locator('#controls button:visible');
  await expect(buttons).toHaveCount(names.length);
  for (const [index, name] of names.entries()) await expect(buttons.nth(index)).toHaveAccessibleName(name);
}

test.describe('when the server looks for cats all day', () => {
  test.use({ catDetection: 'all-day' });

  test('the dock has three buttons', async ({ phone: { page } }) => {
    await expectDock(page, ['Visits', 'Take a snapshot', 'Settings']);
  });

  test('a link to the visits takes the place of the settings', async ({ phone: { page } }) => {
    await openSettings(page);
    await expect(sheet(page)).toBeVisible();
    await page.evaluate(() => { location.hash = 'visits'; });
    await expect(visits(page)).toBeVisible();
    await expect(sheet(page)).toBeHidden();
    await visits(page).getByRole('button', { name: 'Close' }).click();
    await expect(visits(page)).toBeHidden();
  });

  test('the settings stay open while the app is in the background, unlike the visits', async ({ server, newPhone }) => {
    const { page } = newPhone;
    await canReceivePush(page, NOWHERE);
    await newPhone.pair(server, 'My iPhone');
    await page.getByRole('button', { name: 'Visits' }).click();
    await expect(visits(page)).toBeVisible();
    await goesTo(page, 'background');
    await expect(visits(page)).toBeHidden();
    await goesTo(page, 'foreground');

    await openSettings(page);
    await bell(page).click();
    await expect(bell(page)).toBeChecked();
    await goesTo(page, 'background');
    // As in the iPhone's Settings, where the bell's message sends people.
    await page.evaluate(() => localStorage.setItem('push-permission', 'denied'));
    await goesTo(page, 'foreground');
    await expect(bell(page)).not.toBeChecked();
    await expect(sheet(page)).toBeVisible();
  });
});

test('the dock has no button for visits where there are none', async ({ phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  await expectDock(page, ['Take a snapshot', 'Settings']);
});

test('both switches work in the settings, while the video goes on', async ({ server, newPhone }) => {
  const { page } = newPhone;
  await canReceivePush(page, NOWHERE);
  await newPhone.pair(server, 'My iPhone');
  await seesMovingPicture(page, 5000);
  await openSettings(page);
  await expect(saver(page)).toHaveAccessibleDescription('Smaller video, uses less data');
  await expect(bell(page)).toHaveAccessibleDescription('Sent to this phone');

  const video = await watchClosely(page);
  await bell(page).click();
  await expect(bell(page)).toBeChecked();
  await sheet(page).getByText('Sent to this phone').click(); // The words are part of the switch.
  await expect(bell(page)).not.toBeChecked();
  expect((await video.sinceThen()).longestStill, 'milliseconds without a new picture').toBeLessThan(1000);

  await saver(page).click();
  await expect(saver(page)).toBeChecked();
  await expect(page.getByLabel('Live camera')).toHaveJSProperty('videoWidth', 640, { timeout: 8000 });
  await seesMovingPicture(page, 5000);
  await expect(sheet(page)).toBeVisible();
});

test('the settings fit small screens and large text', async ({ server, newPhone }) => {
  const { page } = newPhone;
  await canReceivePush(page, NOWHERE);
  await newPhone.pair(server, 'My iPhone');
  await seesMovingPicture(page, 5000);
  await changesSettings(page, 'denied');
  for (const [width, height] of [[320, 568], [568, 320]] as const) {
    await page.setViewportSize({ width, height });
    await openSettings(page);
    await bell(page).click();
    const message = sheet(page).getByText(BLOCKED);
    await expect(message).toBeVisible();
    // The largest text that iOS offers, after the usual one.
    for (const fontSize of ['', '53px']) {
      await page.evaluate((fontSize) => { document.documentElement.style.fontSize = fontSize; }, fontSize);
      await expect(sheet(page)).toBeInViewport({ ratio: 1 });
      const overflows = await sheet(page).evaluate((sheet) =>
        [...sheet.querySelectorAll('header, .body, .body *')]
          .filter((part) => part.scrollWidth > part.clientWidth && part.clientWidth > 0)
          .map((part) => part.outerHTML));
      expect(overflows, 'cut off sideways').toEqual([]);
      for (const part of [saver(page), bell(page), message]) {
        await part.scrollIntoViewIfNeeded();
        await expect(part).toBeInViewport();
        await part.click({ trial: true }); // Fails if something covers it.
        await expect(close(page), 'stays while the rest scrolls').toBeInViewport({ ratio: 1 });
      }
      for (const control of [saver(page), bell(page), close(page)]) {
        const size = (await control.boundingBox())!;
        expect(Math.min(size.width, size.height), 'pixels for a finger').toBeGreaterThanOrEqual(44);
      }
    }
    await page.evaluate(() => { document.documentElement.style.fontSize = ''; });
    await page.mouse.click(2, 2);
    await expect(sheet(page), 'a tap outside').toBeHidden();
  }
});
