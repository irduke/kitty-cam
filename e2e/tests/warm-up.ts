import { seesMovingPicture } from './moving-picture';
import { test } from './server';

// Chromium loads its video decoder from disk the first time, which can take longer than the
// tests allow kitty-cam to take.
test('the browser can play video', async ({ phone: { page } }) => {
  await seesMovingPicture(page, 25_000);
});
