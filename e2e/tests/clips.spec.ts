import { mkdtemp, readdir, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { Page } from '@playwright/test';
import { seesMovingPicture } from './moving-picture';
import { expect, Server, test as base } from './server';

const test = base.extend<{}, { recorded: Buffer }>({
  // A clip as the server records them, made once for the tests that only need one to play.
  recorded: [async ({}, use, workerInfo) => {
    const dataDir = await mkdtemp(join(tmpdir(), 'kittycam-clip-'));
    const server = new Server(dataDir, 18180 + workerInfo.parallelIndex, 'all-day', true);
    await server.switchOn();
    let name: string | undefined;
    await expect.poll(async () => {
      const names = await readdir(join(dataDir, 'clips')).catch(() => []);
      return (name = names.find((name) => name.endsWith('.mp4')));
    }, { timeout: 20_000 }).toBeDefined();
    const clip = await readFile(join(dataDir, 'clips', name!));
    await server.switchOff();
    await rm(dataDir, { recursive: true });
    await use(clip);
  }, { scope: 'worker' }],
});

const sheet = (page: Page) => page.getByRole('dialog', { name: 'Cat visits' });
const player = (page: Page) => page.getByRole('dialog', { name: 'Clips' });
const heading = (page: Page) => player(page).getByRole('heading');
const button = (page: Page) => page.getByRole('button', { name: 'Visits' });
const logIn = (page: Page) => page.getByRole('button', { name: 'Open with Face ID' });
const rows = (page: Page) => sheet(page).getByRole('button', { name: /^Play clip/ });
const watchClips = (page: Page) => sheet(page).getByRole('button', { name: 'Watch clips' });
const next = (page: Page) => player(page).getByRole('button', { name: 'Next clip' });
const previous = (page: Page) => player(page).getByRole('button', { name: 'Previous clip' });
const close = (page: Page) => player(page).getByRole('button', { name: 'Close' });
const CLIP = '#clips video';

/** From now on, notes what the security policy stops. */
async function watchPolicy(page: Page) {
  const violations: string[] = [];
  page.on('console', (message) => {
    if (/Content Security Policy/i.test(message.text())) violations.push(message.text());
  });
  return violations;
}

/** How full each bar above the clip is. */
const bars = (page: Page) =>
  player(page).locator('.bars > span > span').evaluateAll((bars) => bars.map((bar) => parseFloat(bar.style.scale)));

/** Lets the clip that plays come to its last moment. */
async function skipsToTheEnd(page: Page) {
  await page.locator(CLIP).evaluate(async (video: HTMLVideoElement) => {
    if (!video.duration) await new Promise((resolve) => video.addEventListener('loadedmetadata', resolve, { once: true }));
    video.currentTime = video.duration - 0.2;
  });
}

/**
 * A finger goes down in the middle of the screen, moves by this much in so many steps, rests if `rests`,
 * and is lifted if `lifts`.
 */
async function swipes(page: Page, { x = 0, y = 0, steps = 10, rests = false, lifts = true }) {
  const { width, height } = page.viewportSize()!;
  const finger = await page.context().newCDPSession(page);
  const touch = (type: 'touchStart' | 'touchMove' | 'touchEnd', share = 0) =>
    finger.send('Input.dispatchTouchEvent', {
      type,
      touchPoints: type === 'touchEnd' ? [] : [{ x: width / 2 + x * share, y: height / 2 + y * share }],
    });
  await touch('touchStart');
  for (let step = 1; step <= steps; step++) await touch('touchMove', step / steps);
  if (rests) await page.waitForTimeout(150);
  if (lifts) await touch('touchEnd');
  return () => touch('touchEnd');
}

/** Three visits on one day, with clips, and one without. The phone's clock is at 1 PM. */
const NOON = new Date(2027, 0, 1, 12).getTime() / 1000;
const VISITS = [
  { start: NOON, end: NOON + 60, isOngoing: false, hasClip: true },
  { start: NOON - 3600, end: NOON - 3000, isOngoing: false, hasClip: false },
  { start: NOON - 7200, end: NOON - 7100, isOngoing: false, hasClip: true },
  { start: NOON - 10800, end: NOON - 10700, isOngoing: false, hasClip: true },
];
const [EARLY, MIDDLE, LATE] = [NOON - 10800, NOON - 7200, NOON];

/**
 * The server's list and clips are these from now on, before the phone is paired, which is when the app first asks.
 * Returns the clips that the app asks for.
 */
async function pretendsVisits(page: Page, clip: Buffer) {
  const asked: number[] = [];
  await page.clock.setFixedTime(new Date((NOON + 3600) * 1000));
  await page.route('**/api/visits', (route) => route.fulfill({ json: { visits: VISITS } }));
  await page.route('**/api/visits/*/clip', async (route) => {
    asked.push(Number(route.request().url().split('/').at(-2)));
    await route.fulfill({ body: clip, contentType: 'video/mp4' });
  });
  return asked;
}

test.describe('when the server keeps clips', () => {
  test.use({ catDetection: 'all-day', keepClips: true });

  test('a visit gets a clip, which plays from the sheet and from the link of a wrap-up', async ({ phone: { page } }) => {
    const violations = await watchPolicy(page);
    let start = 0;
    await expect.poll(async () => {
      const { visits } = await (await page.request.get('/api/visits')).json();
      start = visits[0]?.start;
      return visits[0]?.hasClip;
    }, { timeout: 20_000 }).toBe(true);

    await button(page).click();
    await expect(rows(page)).toHaveCount(1);
    await expect(rows(page)).toHaveAccessibleName(/^Play clip, Today, \d{1,2}:\d\d\s[AP]M, here now$/);
    await rows(page).click();
    await expect(heading(page)).toHaveText(/^Today, \d{1,2}:\d\d\s[AP]M$/);
    await seesMovingPicture(page, 5000, CLIP);
    await expect.poll(async () => (await bars(page))[0]).toBeGreaterThan(0.05);
    await close(page).click();
    await expect(player(page)).toBeHidden();
    await expect(sheet(page)).toBeVisible();
    await expect(page.locator('video'), 'only the live one is left').toHaveCount(1);

    // The link of a notification, with the app closed and the login ended.
    await page.context().clearCookies();
    await page.goto('about:blank');
    await page.goto(`/#clips=${start}`);
    await expect(logIn(page)).toBeVisible();
    await expect(player(page)).toBeHidden();
    await logIn(page).click();
    await expect(player(page)).toBeVisible();
    await seesMovingPicture(page, 5000, CLIP);
    await expect.poll(() => new URL(page.url()).hash).toBe('');
    // Escape leaves the sheet, though neither dialog was opened by a tap.
    await page.keyboard.press('Escape');
    await expect(player(page)).toBeHidden();
    await expect(sheet(page)).toBeVisible();

    // With the app open, no new page is loaded, and the same link counts as new each time.
    await page.evaluate(() => { Object.assign(window, { wasHere: true }); });
    for (const time of [1, 2]) {
      await page.evaluate((start) => { location.hash = `clips=${start}`; }, start);
      await expect(player(page), `time ${time}`).toBeVisible();
      await seesMovingPicture(page, 5000, CLIP);
      await next(page).click();
      await expect(player(page), 'closes after the last').toBeHidden();
      await expect(sheet(page)).toBeVisible();
    }
    expect(await page.evaluate(() => 'wasHere' in window)).toBe(true);

    // Nothing to play, or nothing that makes sense, leaves just the sheet.
    for (const hash of [`clips=${start + 1}`, 'clips=soon']) {
      await page.evaluate(() => document.querySelector<HTMLDialogElement>('#visits')!.close());
      await page.evaluate((hash) => { location.hash = hash; }, hash);
      await expect(rows(page)).toHaveCount(1);
      await expect(player(page)).toBeHidden();
    }
    expect(await page.evaluate(() => 'wasHere' in window)).toBe(true);
    expect(violations).toEqual([]);
  });
});

test('a tap on the right goes on, one on the left goes back, and each clip gives way to the next', async ({ newPhone, server, recorded }) => {
  const { page } = newPhone;
  const violations = await watchPolicy(page);
  const asked = await pretendsVisits(page, recorded);
  await newPhone.pair(server, 'My iPhone');
  await button(page).click();
  await expect(rows(page)).toHaveCount(3);
  await watchClips(page).click();
  await expect(heading(page)).toHaveText(/9:00\sAM/);
  await seesMovingPicture(page, 5000, CLIP);
  await expect.poll(() => asked, 'the next one ahead, and no more').toEqual([EARLY, MIDDLE]);
  expect(await bars(page)).toHaveLength(3);

  const { width, height } = page.viewportSize()!;
  await page.mouse.click(width * 0.4, height / 2);
  await expect(heading(page)).toHaveText(/10:00\sAM/);
  expect((await bars(page))[0]).toBe(1);
  await page.mouse.click(width * 0.3, height / 2);
  await expect(heading(page)).toHaveText(/9:00\sAM/);
  await previous(page).click();
  await expect(heading(page), 'the first starts again').toHaveText(/9:00\sAM/);
  await page.keyboard.press('ArrowRight');
  await expect(heading(page)).toHaveText(/10:00\sAM/);
  await page.keyboard.press('ArrowLeft');
  await expect(heading(page)).toHaveText(/9:00\sAM/);

  for (const time of [/10:00\sAM/, /12:00\sPM/]) {
    await skipsToTheEnd(page);
    await expect(heading(page)).toHaveText(time);
    await seesMovingPicture(page, 5000, CLIP);
  }
  await skipsToTheEnd(page);
  await expect(player(page)).toBeHidden();
  await expect(sheet(page)).toBeVisible();

  // A row plays from its clip on, once the sheet listens to taps again.
  await page.waitForTimeout(500);
  await rows(page).nth(1).click();
  await expect(heading(page)).toHaveText(/10:00\sAM/);
  expect(await bars(page)).toHaveLength(2);
  expect(violations).toEqual([]);
});

test('a swipe down closes the clips, and any other leaves them', async ({ newPhone, server, recorded }) => {
  const { page } = newPhone;
  await pretendsVisits(page, recorded);
  await newPhone.pair(server, 'My iPhone');
  await button(page).click();
  await watchClips(page).click();
  await seesMovingPicture(page, 5000, CLIP);
  const top = async () => (await player(page).boundingBox())!.y;

  for (const [way, by] of Object.entries({ 'barely down': { y: 12, rests: true }, 'a little down': { y: 60, rests: true }, up: { y: -200 }, sideways: { x: 150, y: 110 } })) {
    await swipes(page, by);
    await expect.poll(top, way).toBe(0);
    await expect(player(page), way).toBeVisible();
    await expect(heading(page), `${way} is no tap`).toHaveText(/9:00\sAM/);
  }

  // A flick is enough, however short.
  await swipes(page, { y: 60, steps: 3 });
  await expect(player(page)).toBeHidden();
  await watchClips(page).click();
  await expect.poll(top).toBe(0);

  // At rest before it lifts, as Chromium ignores a tap that comes soon after a fast swipe.
  const lift = await swipes(page, { y: 200, rests: true, lifts: false });
  expect(await top(), 'the clip follows the finger').toBeGreaterThan(150);
  await lift();
  await expect(player(page)).toBeHidden();
  await expect(sheet(page)).toBeVisible();

  // The next time it is back in its place, and still listens to taps.
  await watchClips(page).click();
  await expect.poll(top).toBe(0);
  await page.touchscreen.tap(page.viewportSize()!.width * 0.7, page.viewportSize()!.height / 2);
  await expect(heading(page)).toHaveText(/10:00\sAM/);
});

test('a clip that slides back can be pulled again', async ({ newPhone, server, recorded }) => {
  const { page } = newPhone;
  await pretendsVisits(page, recorded);
  await newPhone.pair(server, 'My iPhone');
  await button(page).click();
  await watchClips(page).click();
  await seesMovingPicture(page, 5000, CLIP);
  const top = async () => (await player(page).boundingBox())!.y;
  const x = page.viewportSize()!.width / 2;
  const finger = await page.context().newCDPSession(page);
  const touch = (type: 'touchStart' | 'touchMove' | 'touchEnd', y?: number) =>
    finger.send('Input.dispatchTouchEvent', { type, touchPoints: y ? [{ x, y }] : [] });
  /** Stops the clip halfway on its way back. */
  const halfway = () => player(page).evaluate((dialog) => {
    for (const slide of dialog.getAnimations()) {
      slide.pause();
      slide.currentTime = 60;
    }
  });

  await swipes(page, { y: 70, rests: true });
  await halfway();
  const before = await top();
  expect(before).toBeGreaterThan(0);
  await touch('touchStart', 300);
  await touch('touchMove', 312);
  expect(Math.abs((await top()) - before), 'pixels that it jumps').toBeLessThan(15);
  await touch('touchEnd');
  await expect.poll(top).toBe(0);

  // The finger is down before the clip is back, and moves only after.
  await swipes(page, { y: 70, rests: true });
  await halfway();
  await touch('touchStart', 300);
  await player(page).evaluate((dialog) => { for (const slide of dialog.getAnimations()) slide.finish(); });
  await expect.poll(top).toBe(0);
  for (const y of [350, 400, 450, 500]) await touch('touchMove', y);
  await touch('touchEnd');
  await expect(player(page)).toBeHidden();
});

test('a clip that is gone is said to be, and the next one plays', async ({ newPhone, server, recorded }) => {
  const { page } = newPhone;
  await pretendsVisits(page, recorded);
  await page.route(`**/api/visits/${EARLY}/clip`, (route) => route.fulfill({ status: 404 }));
  await newPhone.pair(server, 'My iPhone');
  await button(page).click();
  await watchClips(page).click();
  await expect(player(page)).toContainText('Couldn’t load this clip.');
  await next(page).click();
  await seesMovingPicture(page, 5000, CLIP);
  await expect(player(page)).not.toContainText('Couldn’t');
});

test('in Low Power Mode a tap plays the clip', async ({ newPhone, server, recorded }) => {
  const { page } = newPhone;
  await pretendsVisits(page, recorded);
  await page.addInitScript(() => {
    const play = HTMLMediaElement.prototype.play;
    let refused = false;
    HTMLMediaElement.prototype.play = function () {
      if (refused || !this.closest('#clips')) return play.call(this);
      refused = true;
      return Promise.reject(new DOMException('Low Power Mode', 'NotAllowedError'));
    };
  });
  await newPhone.pair(server, 'My iPhone');
  await button(page).click();
  await watchClips(page).click();
  const tap = player(page).getByRole('button', { name: 'Tap to play' });
  await tap.click();
  await expect(tap).toBeHidden();
  await seesMovingPicture(page, 5000, CLIP);
});

test('a login that has ended is asked for again, and then the same clips play', async ({ newPhone, server, recorded }) => {
  const { page } = newPhone;
  await pretendsVisits(page, recorded);
  let isFirst = true;
  await page.route('**/api/visits/*/clip', async (route) => {
    // The server itself says that the phone is not logged in.
    if (isFirst) await route.continue();
    else await route.fallback();
    isFirst = false;
  });
  await newPhone.pair(server, 'My iPhone');
  await button(page).click();
  await expect(rows(page)).toHaveCount(3);
  await page.context().clearCookies();
  await rows(page).nth(1).click();
  await expect(logIn(page)).toBeVisible();
  await expect(player(page)).toBeHidden();
  await expect(sheet(page)).toBeHidden();
  await logIn(page).click();
  await expect(heading(page)).toHaveText(/10:00\sAM/);
  expect(await bars(page)).toHaveLength(2);
  await seesMovingPicture(page, 5000, CLIP);
});

test('the clips close with the sheet when the app goes to the background', async ({ newPhone, server, recorded }) => {
  const { page } = newPhone;
  await pretendsVisits(page, recorded);
  await newPhone.pair(server, 'My iPhone');
  await button(page).click();
  await watchClips(page).click();
  await expect(player(page)).toBeVisible();
  await page.evaluate(() => {
    Object.defineProperty(document, 'hidden', { value: true, configurable: true });
    document.dispatchEvent(new Event('visibilitychange'));
  });
  await expect(player(page)).toBeHidden();
  await expect(sheet(page)).toBeHidden();
});

test('the clips fit small screens with large text', async ({ newPhone, server, recorded }) => {
  const { page } = newPhone;
  await pretendsVisits(page, recorded);
  await newPhone.pair(server, 'My iPhone');
  await expect(button(page)).toBeVisible();
  for (const [width, height] of [[320, 568], [568, 320]] as const) {
    await page.setViewportSize({ width, height });
    // The largest text that iOS offers.
    await page.evaluate(() => { document.documentElement.style.fontSize = '53px'; });
    await button(page).click();
    for (const target of [watchClips(page), rows(page).first()]) {
      await target.scrollIntoViewIfNeeded();
      const size = (await target.boundingBox())!;
      expect(Math.min(size.width, size.height), 'pixels for a finger').toBeGreaterThanOrEqual(44);
    }
    const overflow = await sheet(page).locator('.days').evaluate((days) => days.scrollWidth - days.clientWidth);
    expect(overflow, 'pixels cut off').toBe(0);

    await watchClips(page).click();
    await seesMovingPicture(page, 5000, CLIP);
    for (const target of [close(page), previous(page), next(page)]) {
      await expect(target).toBeInViewport({ ratio: 1 });
      const size = (await target.boundingBox())!;
      expect(Math.min(size.width, size.height), 'pixels for a finger').toBeGreaterThanOrEqual(44);
    }
    await expect(heading(page)).toBeInViewport({ ratio: 1 });
    await close(page).click();
    await sheet(page).getByRole('button', { name: 'Close' }).click();
  }
});

test('taps that come too late for the last clip do not land on the sheet', async ({ newPhone, server, recorded }) => {
  const { page } = newPhone;
  await pretendsVisits(page, recorded);
  await newPhone.pair(server, 'My iPhone');
  await button(page).click();
  const row = (await rows(page).last().boundingBox())!;
  const { width, height } = page.viewportSize()!;
  await rows(page).first().click();
  await expect(heading(page)).toHaveText(/12:00\sPM/);
  // On through the last clip, then onto a row and outside the sheet, as fast as a thumb that does not stop.
  await page.mouse.click(width * 0.7, height / 2);
  await page.mouse.click(row.x + row.width / 2, row.y + row.height / 2);
  await page.mouse.click(2, 2);
  await expect(player(page)).toBeHidden();
  await expect(sheet(page)).toBeVisible();

  // Soon the sheet listens again.
  await page.waitForTimeout(500);
  await rows(page).first().click();
  await expect(player(page)).toBeVisible();
  // And at once after closing on purpose.
  await close(page).click();
  await page.mouse.click(2, 2);
  await expect(sheet(page)).toBeHidden();
});

test('an older answer that comes late does not take the place of a newer link', async ({ newPhone, server, recorded }) => {
  const { page } = newPhone;
  await pretendsVisits(page, recorded);
  await newPhone.pair(server, 'My iPhone');
  await expect(button(page)).toBeVisible();
  let asked = 0;
  let answer = async () => {};
  await page.route('**/api/visits', async (route) => {
    // The second is the list of the first link. The one before only asks whether there are visits.
    if (++asked === 2) answer = () => route.fallback();
    else await route.fallback();
  });
  await page.evaluate((start) => { location.hash = `clips=${start}`; }, LATE);
  await expect.poll(() => asked).toBe(2);
  await page.evaluate((start) => { location.hash = `clips=${start}-${start}`; }, EARLY);
  await expect(heading(page)).toHaveText(/9:00\sAM/);

  const answered = page.waitForResponse('**/api/visits');
  await answer();
  await (await answered).finished();
  await page.waitForTimeout(200);
  await expect(heading(page)).toHaveText(/9:00\sAM/);
  expect(await bars(page)).toHaveLength(1);
});

test('a clip that the phone pauses goes on with a tap', async ({ newPhone, server, recorded }) => {
  const { page } = newPhone;
  await pretendsVisits(page, recorded);
  await newPhone.pair(server, 'My iPhone');
  await button(page).click();
  await watchClips(page).click();
  await seesMovingPicture(page, 5000, CLIP);
  const tap = player(page).getByRole('button', { name: 'Tap to play' });
  await expect(tap).toBeHidden();
  // As for a call.
  await page.locator(CLIP).evaluate((video: HTMLVideoElement) => video.pause());
  await tap.click();
  await expect(tap).toBeHidden();
  await seesMovingPicture(page, 5000, CLIP);

  // The phone may also go on by itself.
  await page.locator(CLIP).evaluate((video: HTMLVideoElement) => video.pause());
  await expect(tap).toBeVisible();
  await page.locator(CLIP).evaluate((video: HTMLVideoElement) => video.play());
  await expect(tap).toBeHidden();
});

test('no outline is drawn around the sheet when the clips close', async ({ newPhone, server, recorded }) => {
  const { page } = newPhone;
  await pretendsVisits(page, recorded);
  await newPhone.pair(server, 'My iPhone');
  await button(page).click();
  // As on an iPhone, where a tap does not focus a button, so that the sheet gets the focus back.
  await page.keyboard.press('Shift');
  await sheet(page).evaluate((sheet) => sheet.focus());
  await watchClips(page).evaluate((button: HTMLElement) => button.click());
  await seesMovingPicture(page, 5000, CLIP);
  await close(page).evaluate((button: HTMLElement) => button.click());
  await expect(player(page)).toBeHidden();
  await expect(sheet(page)).toBeFocused();
  await expect(sheet(page)).toHaveCSS('outline-style', 'none');
});

test('a refusal to play that comes late says nothing about the next clip', async ({ newPhone, server, recorded }) => {
  const { page } = newPhone;
  await pretendsVisits(page, recorded);
  await page.addInitScript(() => {
    const play = HTMLMediaElement.prototype.play;
    let isFirst = true;
    HTMLMediaElement.prototype.play = function () {
      if (!isFirst || !this.closest('#clips')) return play.call(this);
      isFirst = false;
      return new Promise((_resolve, reject) => {
        Object.assign(window, { refuse: () => reject(new DOMException('late', 'NotAllowedError')) });
      });
    };
  });
  await newPhone.pair(server, 'My iPhone');
  await button(page).click();
  await watchClips(page).click();
  await page.waitForFunction(() => 'refuse' in window);
  await next(page).click();
  await seesMovingPicture(page, 5000, CLIP);
  await page.evaluate(() => (window as unknown as { refuse(): void }).refuse());
  await expect(player(page).getByRole('button', { name: 'Tap to play' })).toBeHidden();
});
