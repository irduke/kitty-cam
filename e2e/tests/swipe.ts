import type { Page } from '@playwright/test';

/**
 * Moves one finger by `x` and `y`, from the middle of the screen or from `from`, as Chromium gets it from a
 * touchscreen. It `rests` before it lifts, if it is to be no flick. Returns what lifts it, if `lifts` is off.
 */
export async function swipes(page: Page, { from = middle(page), x = 0, y = 0, steps = 10, rests = false, lifts = true }) {
  const finger = await page.context().newCDPSession(page);
  const touch = (type: 'touchStart' | 'touchMove' | 'touchEnd', share = 0) =>
    finger.send('Input.dispatchTouchEvent', {
      type,
      touchPoints: type === 'touchEnd' ? [] : [{ x: from.x + x * share, y: from.y + y * share }],
    });
  await touch('touchStart');
  for (let step = 1; step <= steps; step++) await touch('touchMove', step / steps);
  if (rests) await page.waitForTimeout(150);
  if (lifts) await touch('touchEnd');
  return () => touch('touchEnd');
}

function middle(page: Page) {
  const { width, height } = page.viewportSize()!;
  return { x: width / 2, y: height / 2 };
}
