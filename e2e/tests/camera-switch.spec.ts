import type { Browser, Page } from '@playwright/test';
import { seesMovingPicture } from './moving-picture';
import { expect, Phone, type Server, test } from './server';
import { openSettings, settingsSheet } from './settings';

const cameraSwitch = (page: Page) => page.getByRole('switch', { name: 'Camera' });
const turnOn = (page: Page) => page.getByRole('button', { name: 'Turn on' });
const alert = (page: Page) => page.getByRole('alert');
const snapshot = (page: Page) => page.getByRole('button', { name: 'Take a snapshot' });
const video = (page: Page) => page.getByLabel('Live camera');
const FAILED = 'That did not work. Try again.';

async function turnOffInSettings(page: Page) {
  await openSettings(page);
  await cameraSwitch(page).click();
}

async function secondPhone(server: Server, browser: Browser) {
  const other = await Phone.another(browser);
  await other.pair(server, 'Other iPhone');
  return other.page;
}

async function isOff(page: Page, timeout = 5000) {
  await expect(alert(page)).toHaveText('Camera is off', { timeout });
  await expect(page.getByText('No video and no cat alerts.')).toBeVisible();
  await expect(turnOn(page)).toBeVisible();
  await expect(page.getByRole('main')).toHaveCSS('opacity', '1');
  await expect(video(page)).toHaveJSProperty('srcObject', null);
  await expect(page.getByRole('button', { name: 'Settings' })).toBeVisible();
  await expect(snapshot(page)).toBeHidden();
  await expect(page.locator('#live')).toBeHidden();
  await expect(page.locator('#viewers')).toBeHidden();
}

/** The picture is back, at its full size, and nothing of the way there is left. */
async function isOn(page: Page, timeout = 10_000) {
  await seesMovingPicture(page, timeout);
  await expect(alert(page)).toBeEmpty();
  await expect(page.getByRole('main')).toHaveCSS('opacity', '0');
  await expect(turnOn(page)).toBeHidden();
  await expect(snapshot(page)).toBeVisible();
  await expect.poll(() => video(page).evaluate((video) => video.getAnimations().length)).toBe(0);
  await expect(video(page)).toHaveCSS('transform', 'none');
  await expect(video(page)).toHaveCSS('clip-path', 'none');
}

/** Notes, at every frame from now on, each of the words that can be read on the screen. */
async function notesWords(page: Page) {
  const words = await page.evaluateHandle(() => {
    const read = new Set<string>();
    const look = () => {
      for (const element of document.querySelectorAll<HTMLElement>('[role=alert], #hint')) {
        const isSeen = element.checkVisibility({ visibilityProperty: true })
          && Number(getComputedStyle(element).opacity) > 0.05
          && Number(getComputedStyle(element.closest('main')!).opacity) > 0.05;
        if (isSeen && element.textContent) read.add(element.textContent);
      }
      requestAnimationFrame(look);
    };
    look();
    return read;
  });
  return () => words.evaluate((read) => [...read]);
}

test('the picture that goes into the eye is the last one, not a black one', async ({ phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  const seen = await page.evaluateHandle(() => {
    const video = document.querySelector('video')!;
    const context = Object.assign(document.createElement('canvas'), { width: 16, height: 9 })
      .getContext('2d', { willReadFrequently: true })!;
    const brightest: number[] = [];
    const look = () => {
      if (video.classList.contains('flying')) {
        context.clearRect(0, 0, 16, 9);
        context.drawImage(video, 0, 0, 16, 9);
        const pixels = context.getImageData(0, 0, 16, 9).data;
        brightest.push(Math.max(...pixels.filter((_, index) => index % 4 !== 3)));
      }
      requestAnimationFrame(look);
    };
    look();
    return brightest;
  });
  await turnOffInSettings(page);
  await isOff(page);
  const brightest = await seen.evaluate((brightest) => brightest);
  expect(brightest.length, 'frames of the flight').toBeGreaterThan(2);
  expect(Math.min(...brightest)).toBeGreaterThan(100);
});

test('one phone turns the camera off for all, and on again', async ({ server, phone: { page }, browser }) => {
  const other = await secondPhone(server, browser);
  await seesMovingPicture(page, 5000);
  await seesMovingPicture(other, 5000);
  const wordsOnOther = await notesWords(other);

  await openSettings(page);
  await expect(cameraSwitch(page)).toBeChecked();
  await expect(cameraSwitch(page)).toHaveAccessibleDescription('On or off for every phone');
  await cameraSwitch(page).click();

  // The other phone hears of it at once, long before it could notice that no video comes.
  await expect(alert(other)).toHaveText('Camera is off', { timeout: 2500 });
  await isOff(page);
  await expect(settingsSheet(page)).toBeHidden();
  await isOff(other);
  expect(await wordsOnOther()).not.toContain('Reconnecting…');

  await openSettings(other);
  await expect(cameraSwitch(other)).not.toBeChecked();
  await settingsSheet(other).getByRole('button', { name: 'Close' }).click();

  await turnOn(page).click();
  await expect(alert(page)).toHaveText(/^(Waking up…)?$/);
  await isOn(page);
  await isOn(other);
  await openSettings(page);
  await expect(cameraSwitch(page)).toBeChecked();
});

test('the switch turns it on too, and the sheet then closes', async ({ phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  await turnOffInSettings(page);
  await isOff(page);
  await openSettings(page);
  await expect(cameraSwitch(page)).not.toBeChecked();
  await cameraSwitch(page).click();
  await expect(settingsSheet(page)).toBeHidden();
  await isOn(page);
});

test('turning it on and off in quick succession ends well', async ({ phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  for (let round = 0; round < 2; round++) {
    await turnOffInSettings(page);
    await turnOn(page).click();
    await isOn(page);
  }
  // Off again before the video is back.
  await turnOffInSettings(page);
  await turnOn(page).click();
  await turnOffInSettings(page);
  await isOff(page);
  await page.waitForTimeout(1000); // Time for anything late to spoil it.
  await isOff(page);
});

test('it stays off when the server restarts, and the app says so when opened', async ({ server, phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  await turnOffInSettings(page);
  await isOff(page);
  await server.switchOff();
  await server.switchOn();

  await page.addInitScript(() => {
    const read: string[] = [];
    Object.assign(window, { read });
    new MutationObserver(() => {
      const words = document.querySelector('[role=alert]')?.textContent;
      if (words) read.push(words);
    }).observe(document, { childList: true, characterData: true, subtree: true });
  });
  await page.reload();
  await isOff(page);
  const read = await page.evaluate(() => (window as unknown as { read: string[] }).read);
  expect(read).not.toContain('Can’t reach the camera');
  expect(read).not.toContain('Reconnecting…');
  await openSettings(page);
  await expect(cameraSwitch(page)).not.toBeChecked();
  await page.mouse.click(2, 2);

  await openSettings(page);
  await page.getByRole('switch', { name: 'Data saver' }).click();
  await page.mouse.click(2, 2);
  await page.waitForTimeout(500); // It asks for the small video, and is refused.
  await isOff(page);
  await turnOn(page).click();
  await isOn(page);
  await expect(video(page)).toHaveJSProperty('videoWidth', 640);
});

test.describe('when the server looks for cats all day', () => {
  test.use({ catDetection: 'all-day' });

  test('the visits open while the camera is off, also from their link', async ({ phone: { page } }) => {
    await seesMovingPicture(page, 5000);
    await turnOffInSettings(page);
    await isOff(page);
    await page.goto('about:blank');
    await page.goto('/#visits');
    const visits = page.getByRole('dialog', { name: 'Cat visits' });
    await expect(visits.getByRole('heading', { name: 'Today' })).toBeVisible();
    await visits.getByRole('button', { name: 'Close' }).click();
    await isOff(page);
    await page.getByRole('button', { name: 'Visits' }).click();
    await expect(visits).toBeVisible();
  });
});

for (const [name, trouble] of [['is out of reach', 'abort'], ['fails', 500]] as const) {
  test(`the knob goes back, and the video goes on, when the server ${name}`, async ({ phone: { page } }) => {
    await seesMovingPicture(page, 5000);
    await page.route('**/api/camera', (route) =>
      trouble === 'abort' ? route.abort() : route.fulfill({ status: trouble }));
    await turnOffInSettings(page);
    await expect(settingsSheet(page).getByText(FAILED)).toBeVisible();
    await expect(cameraSwitch(page)).toBeChecked();
    await expect(settingsSheet(page), 'stays open, to say so').toBeVisible();
    await page.mouse.click(2, 2);
    await isOn(page);
  });
}

test('the cat goes back to sleep and says so when it cannot be woken', async ({ phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  await turnOffInSettings(page);
  await isOff(page);
  await page.route('**/api/camera', (route) => route.fulfill({ status: 500 }));
  await turnOn(page).click();
  await expect(alert(page)).toHaveText(FAILED);
  await expect(turnOn(page)).toBeVisible();
  await expect(turnOn(page)).toBeFocused();
  await page.unroute('**/api/camera');
  await turnOn(page).click();
  await isOn(page);
});

test('a login that has ended is asked for, and then the camera is turned off', async ({ phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  await page.context().clearCookies();
  await turnOffInSettings(page);
  const logIn = page.getByRole('button', { name: 'Open with Face ID' });
  await expect(logIn).toBeVisible();
  await expect(settingsSheet(page)).toBeHidden();
  await logIn.click();
  await isOff(page);
});

test('the screen of the camera that is off fits small screens and large text', async ({ phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  await turnOffInSettings(page);
  await isOff(page);
  for (const [width, height] of [[320, 568], [568, 320], [844, 390]] as const) {
    await page.setViewportSize({ width, height });
    // The largest text that iOS offers, after the usual one.
    for (const fontSize of ['', '53px']) {
      await page.evaluate((fontSize) => { document.documentElement.style.fontSize = fontSize; }, fontSize);
      const main = page.getByRole('main');
      await main.evaluate((main) => { main.scrollTop = main.scrollHeight; });
      await expect(turnOn(page)).toBeInViewport();
      const button = (await turnOn(page).boundingBox())!;
      const dock = (await page.locator('#controls').boundingBox())!;
      expect(button.y + button.height, 'ends above the dock').toBeLessThanOrEqual(dock.y);
      expect(await main.evaluate((main) => main.scrollWidth - main.clientWidth), 'pixels cut off').toBe(0);
      await main.evaluate((main) => { main.scrollTop = 0; });
      await expect(page.locator('#cat'), 'can be scrolled back to').toBeInViewport();
    }
  }
});

test('with reduced motion nothing moves', async ({ phone: { page } }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await seesMovingPicture(page, 5000);
  await turnOffInSettings(page);
  await isOff(page, 3000);
  expect(await page.evaluate(() => document.getAnimations().length)).toBe(0);
  await turnOn(page).click();
  await isOn(page);
  expect(await page.evaluate(() => document.getAnimations().length)).toBe(0);
});
