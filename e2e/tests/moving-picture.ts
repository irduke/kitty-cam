import type { Page } from '@playwright/test';

declare global {
  interface HTMLVideoElement {
    picturesSeen?: Set<string>;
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
