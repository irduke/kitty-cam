import type { Page } from '@playwright/test';
import { seesMovingPicture } from './moving-picture';
import { readsNotice } from './notice';
import { expect, Phone, test } from './server';

const liveVideo = (page: Page) => page.getByLabel('Live camera');

test('a moving picture appears within 2 seconds of opening the page', async ({ phone: { page } }) => {
  const opened = Date.now();
  await page.goto('/');
  await seesMovingPicture(page, 2000);
  expect(Date.now() - opened).toBeLessThan(2000);
});

test('the video keeps playing', async ({ phone: { page } }) => {
  await page.goto('/');
  await seesMovingPicture(page, 5000);
  const time = () => liveVideo(page).evaluate((video: HTMLVideoElement) => video.currentTime);
  const before = await time();
  await page.waitForTimeout(3000); // longer than one loop of the test pattern
  expect((await time()) - before).toBeGreaterThan(2);
});

test('two phones can watch at once', async ({ server, phone, browser }) => {
  const second = await Phone.another(browser);
  await second.pair(server, 'Second iPhone');
  await seesMovingPicture(phone.page, 5000);
  await seesMovingPicture(second.page, 5000);
});

test('the video fills the screen', async ({ phone: { page } }) => {
  await page.goto('/');
  await expect(liveVideo(page)).toBeVisible();
  const box = await liveVideo(page).boundingBox();
  expect(box).toEqual({ x: 0, y: 0, ...page.viewportSize()! });
});

test('says so when the video cannot start, also on a small phone', async ({ phone: { page } }) => {
  await page.route('**/api/stream*', (route) => route.abort());
  await page.goto('/');
  await readsNotice(page, 'Can’t reach the camera', 'Still trying. No need to refresh.');
  for (const [width, height] of [[320, 568], [568, 320]] as const) {
    await page.setViewportSize({ width, height });
    await readsNotice(page, 'Can’t reach the camera', 'Still trying. No need to refresh.');
  }
});

test('an iPhone may play the video by itself, inside the page', async ({ phone: { page } }) => {
  // Safari on iPhone needs both of these. Without them it shows its own full screen player.
  await expect(liveVideo(page)).toHaveJSProperty('muted', true);
  await expect(liveVideo(page)).toHaveAttribute('playsinline');
});

test('a video that was paused in the background plays again', async ({ phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  const becomes = (state: DocumentVisibilityState) =>
    page.evaluate((visibilityState) => {
      Object.defineProperty(document, 'visibilityState', { value: visibilityState, configurable: true });
      document.dispatchEvent(new Event('visibilitychange'));
    }, state);
  await becomes('hidden');
  await liveVideo(page).evaluate((video: HTMLVideoElement) => video.pause());
  await page.waitForTimeout(1500); // Longer than the player waits before it plays again by itself.
  await expect(liveVideo(page)).toHaveJSProperty('paused', true);
  await becomes('visible');
  await seesMovingPicture(page, 2000);
});
