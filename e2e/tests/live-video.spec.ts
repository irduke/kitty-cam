import type { Page } from '@playwright/test';
import { seesMovingPicture } from './moving-picture';
import { expect, Phone, test } from './pi';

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

test('two phones can watch at once', async ({ pi, phone, browser }) => {
  const second = await Phone.another(browser);
  await second.pair(pi, 'Second iPhone');
  await seesMovingPicture(phone.page, 5000);
  await seesMovingPicture(second.page, 5000);
});

test('the video fills the screen', async ({ phone: { page } }) => {
  await page.goto('/');
  await expect(liveVideo(page)).toBeVisible();
  const box = await liveVideo(page).boundingBox();
  expect(box).toEqual({ x: 0, y: 0, ...page.viewportSize()! });
});

test('says so when the video cannot start', async ({ phone: { page } }) => {
  await page.route('**/api/stream', (route) => route.abort());
  await page.goto('/');
  await expect(page.getByRole('alert')).toHaveText('Video unavailable');
});
