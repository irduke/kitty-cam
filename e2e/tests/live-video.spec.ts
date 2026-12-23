import { expect, type Page, test } from '@playwright/test';

const liveVideo = (page: Page) => page.getByLabel('Live camera');

/** Resolves once two different, non-blank pictures have been shown. */
async function seesMovingPicture(page: Page, timeout: number) {
  await page.waitForFunction(
    () => {
      const video = document.querySelector('video');
      if (!video?.videoWidth) return false;
      const canvas = document.createElement('canvas');
      canvas.width = 64;
      canvas.height = 36;
      const context = canvas.getContext('2d')!;
      context.drawImage(video, 0, 0, canvas.width, canvas.height);
      const pixels = context.getImageData(0, 0, canvas.width, canvas.height).data;
      if (new Set(pixels).size < 10) return false;
      const seen = ((window as any).picturesSeen ??= new Set<string>());
      seen.add(pixels.join());
      return seen.size >= 2;
    },
    undefined,
    { timeout, polling: 50 },
  );
}

test('a moving picture appears within 2 seconds of opening the page', async ({ page }) => {
  const opened = Date.now();
  await page.goto('/');
  await seesMovingPicture(page, 2000);
  expect(Date.now() - opened).toBeLessThan(2000);
});

test('the video keeps playing', async ({ page }) => {
  await page.goto('/');
  await seesMovingPicture(page, 5000);
  const time = () => liveVideo(page).evaluate((video: HTMLVideoElement) => video.currentTime);
  const before = await time();
  await page.waitForTimeout(3000); // longer than one loop of the test pattern
  expect((await time()) - before).toBeGreaterThan(2);
});

test('two phones can watch at once', async ({ page, context }) => {
  const second = await context.newPage();
  await Promise.all([page.goto('/'), second.goto('/')]);
  await seesMovingPicture(page, 5000);
  await seesMovingPicture(second, 5000);
});

test('the video fills the screen', async ({ page }) => {
  await page.goto('/');
  await expect(liveVideo(page)).toBeVisible();
  const box = await liveVideo(page).boundingBox();
  expect(box).toEqual({ x: 0, y: 0, ...page.viewportSize()! });
});

test('says so when the video cannot start', async ({ page }) => {
  await page.route('**/api/stream', (route) => route.abort());
  await page.goto('/');
  await expect(page.getByRole('alert')).toHaveText('Video unavailable');
});
