import type { Page } from '@playwright/test';

declare global {
  interface HTMLVideoElement {
    picturesSeen?: Set<string>;
    pictureTimes?: { width: number; at: number }[];
  }
}

/** Resolves once two different, non-blank pictures have been shown from now on. */
export async function seesMovingPicture(page: Page, timeout: number) {
  await page.evaluate(() => delete document.querySelector('video')?.picturesSeen);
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
      const seen = (video.picturesSeen ??= new Set());
      seen.add(pixels.join());
      return seen.size >= 2;
    },
    undefined,
    { timeout, polling: 50 },
  );
}

/** Notes every picture that `page` shows, from now until `sinceThen` is called. */
export async function watchClosely(page: Page) {
  const video = page.locator('video');
  await video.evaluate((video: HTMLVideoElement) => {
    const pictures = (video.pictureTimes = [{ width: video.videoWidth, at: performance.now() }]);
    const note: VideoFrameRequestCallback = (at, { width }) => {
      pictures.push({ width, at });
      video.requestVideoFrameCallback(note);
    };
    video.requestVideoFrameCallback(note);
  });
  return {
    sinceThen: () =>
      video.evaluate((video: HTMLVideoElement) => {
        const pictures = video.pictureTimes!;
        const times = [...pictures.map(({ at }) => at), performance.now()];
        return {
          widths: [...new Set(pictures.map(({ width }) => width))],
          longestStill: Math.max(...times.slice(1).map((time, index) => time - times[index]!)),
        };
      }),
  };
}
