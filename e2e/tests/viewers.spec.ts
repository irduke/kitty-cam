import type { Page } from '@playwright/test';
import { seesMovingPicture } from './moving-picture';
import { expect, Phone, test } from './server';
import { openSettings } from './settings';

/** The label on the video that says how many are watching. */
const watching = (page: Page, count: number) => page.getByRole('img', { name: `${count} watching` });

test('each phone sees how many are watching, itself included', async ({ server, phone: { page }, browser }) => {
  await expect(watching(page, 1)).toHaveText('1');

  const other = await Phone.another(browser);
  await other.pair(server, 'Other iPhone');
  await expect(watching(other.page, 2)).toHaveText('2');
  await expect(watching(page, 2)).toHaveText('2');

  await other.page.goto('about:blank'); // Which ends its call.
  await expect(watching(page, 1)).toHaveText('1');

  await server.switchOff();
  await expect(page.locator('#viewers'), 'it goes with the video').toBeHidden({ timeout: 8000 });
});

test('a phone that changes quality does not count itself twice', async ({ phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  await expect(watching(page, 1)).toBeVisible();
  const counts = await page.evaluateHandle(() => {
    const pill = document.querySelector('#viewers')!;
    const counts = new Set([pill.textContent!.trim()]);
    new MutationObserver(() => counts.add(pill.textContent!.trim()))
      .observe(pill, { childList: true, characterData: true, subtree: true });
    return counts;
  });

  await openSettings(page);
  await page.getByRole('switch', { name: 'Data saver' }).click();
  await expect(page.getByLabel('Live camera')).toHaveJSProperty('videoWidth', 640, { timeout: 8000 });
  await page.waitForTimeout(1000); // Time enough for the old call to end and be told of.

  expect(await counts.evaluate((counts) => [...counts])).toEqual(['1']);
  await expect(watching(page, 1)).toHaveText('1');
});
