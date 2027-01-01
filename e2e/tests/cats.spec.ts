import type { Locator, Page } from '@playwright/test';
import { seesMovingPicture } from './moving-picture';
import { expect, test } from './server';
import { openSettings } from './settings';

interface Cat { x: number; y: number; width: number; height: number }

/** Where the test pattern's pretend cat is, as `test_pattern.rs` says. */
const PRETEND_CAT: Cat = { x: 0.5, y: 0.25, width: 0.375, height: 0.5 };
const PORTRAIT = { width: 393, height: 659 };
const LANDSCAPE = { width: 734, height: 343 };

const boxes = (page: Page) => page.locator('#cats rect');
const labels = (page: Page) => page.locator('#cats text');

/** Waits until the only boxes are around `cats`, each with a label that a person can read. */
async function seesBoxesAround(page: Page, cats: Cat[]) {
  await expect(async () => {
    const [drawn, words] = [await placesOf(boxes(page)), await placesOf(labels(page))];
    const { width, height } = page.viewportSize()!;
    const scale = Math.min(width / 1280, height / 720);
    const [left, top] = [(width - 1280 * scale) / 2, (height - 720 * scale) / 2];
    const expected = cats.map((cat) => ({
      left: left + cat.x * 1280 * scale,
      top: top + cat.y * 720 * scale,
      right: left + (cat.x + cat.width) * 1280 * scale,
      bottom: top + (cat.y + cat.height) * 720 * scale,
    }));
    expect(drawn).toHaveLength(cats.length);
    expect(words).toHaveLength(cats.length);
    for (const [index, box] of expected.entries()) {
      for (const side of ['left', 'top', 'right', 'bottom'] as const) {
        // The outline has some width.
        expect(Math.abs(drawn[index]![side] - box[side]), `${side} of box ${index}`).toBeLessThan(4);
      }
      const word = words[index]!;
      expect(word.text).toBe('cat');
      const overhang = Math.max(-word.left, -word.top, word.right - width, word.bottom - height);
      expect(overhang, `pixels of label ${index} off the screen`).toBeLessThan(1);
      const isNear = word.left < box.right + 8 && word.right > box.left - 8
        && word.top < box.bottom + 8 && word.bottom > box.top - 8;
      expect(isNear, `label ${index} is at its box`).toBe(true);
      // The status has letters of 13 pixels, and a line is somewhat higher than its letters.
      expect(word.bottom - word.top, 'height of the label').toBeGreaterThan(12);
      expect(word.bottom - word.top, 'height of the label').toBeLessThan(21);
    }
  }).toPass({ timeout: 8000, intervals: [100] });
}

const placesOf = (elements: Locator) =>
  elements.evaluateAll((elements) => elements.map((element) => {
    const { left, top, right, bottom } = element.getBoundingClientRect();
    return { left, top, right, bottom, text: element.textContent };
  }));

test.describe('when the server looks for cats', () => {
  test.use({ catDetection: 'while-watched' });

  test('the cat has a box at its place in the picture, however the phone is held', async ({ phone: { page } }) => {
    for (const size of [PORTRAIT, LANDSCAPE, PORTRAIT]) {
      await page.setViewportSize(size);
      await seesBoxesAround(page, [PRETEND_CAT]);
    }
    await expect(page.locator('#cats')).toHaveAttribute('aria-hidden', 'true');
    await expect(page.locator('#cats')).toHaveCSS('pointer-events', 'none');
    const order = await page.locator('video, #cats, main').evaluateAll((all) => all.map(({ localName }) => localName));
    expect(order, 'from back to front').toEqual(['video', 'svg', 'main']);
  });

  test('the box goes soon after the server freezes, before the video counts as lost', async ({ server, phone: { page } }) => {
    await seesBoxesAround(page, [PRETEND_CAT]);
    server.freeze();
    const notice = await page.waitForFunction(() => {
      const isGone = !document.querySelector('#cats rect');
      return isGone && { text: document.querySelector('[role=alert]')!.textContent };
    }, undefined, { polling: 50, timeout: 10_000 });
    expect(await notice.jsonValue()).toEqual({ text: '' });
  });

  test('the box is back with the other video of data saver, and gone from the login form', async ({ phone: { page } }) => {
    const saver = page.getByRole('switch', { name: 'Data saver' });
    await seesBoxesAround(page, [PRETEND_CAT]);
    await openSettings(page);
    await saver.click();
    await expect(page.getByLabel('Live camera')).toHaveJSProperty('videoWidth', 640, { timeout: 8000 });
    await seesBoxesAround(page, [PRETEND_CAT]);

    await page.context().clearCookies();
    await saver.click();
    await expect(page.getByRole('button', { name: 'Open with Face ID' })).toBeVisible();
    await expect(boxes(page)).toHaveCount(0);
    await page.waitForTimeout(500); // The server may still say where the cat is.
    await expect(boxes(page)).toHaveCount(0);
  });
});

test('there is no box while the server does not look for cats', async ({ phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  await page.waitForTimeout(1000); // Time enough for five reports.
  await expect(boxes(page)).toHaveCount(0);
  await seesMovingPicture(page, 5000);
});

test('labels stay readable at the edges of the picture', async ({ phone: { page } }) => {
  const cats = [
    { x: 0, y: 0, width: 1, height: 1 },
    { x: 0, y: 0, width: 0.02, height: 0.04 },
    { x: 0.98, y: 0, width: 0.02, height: 0.04 },
    { x: 0, y: 0.96, width: 0.02, height: 0.04 },
    { x: 0.98, y: 0.96, width: 0.02, height: 0.04 },
  ];
  await pretendsToSee(page, cats);
  await page.goto('/');
  for (const size of [PORTRAIT, LANDSCAPE]) {
    await page.setViewportSize(size);
    await seesBoxesAround(page, cats);
  }
});

/** From the next page on, plays the part of a server that sees `cats`. */
async function pretendsToSee(page: Page, cats: Cat[]) {
  await page.addInitScript((message) => {
    const create = RTCPeerConnection.prototype.createDataChannel;
    RTCPeerConnection.prototype.createDataChannel = function (...options) {
      const channel = create.apply(this, options);
      setInterval(() => channel.dispatchEvent(new MessageEvent('message', { data: message })), 100);
      return channel;
    };
  }, JSON.stringify(cats));
}
