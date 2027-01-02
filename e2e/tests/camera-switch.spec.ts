import type { Browser, Locator, Page } from '@playwright/test';
import { seesMovingPicture } from './moving-picture';
import { expect, Phone, type Server, test } from './server';
import { openSettings, settingsSheet } from './settings';

const cameraSwitch = (page: Page) => page.getByRole('switch', { name: 'Camera' });
const turnOn = (page: Page) => page.getByRole('button', { name: 'Turn on' });
const alert = (page: Page) => page.getByRole('alert');
const snapshot = (page: Page) => page.getByRole('button', { name: 'Take a snapshot' });
const video = (page: Page) => page.getByLabel('Live camera');
const FAILED = 'That did not work. Try again.';

async function turnOffInSettings(page: Page) {
  await openSettings(page);
  await cameraSwitch(page).click();
}

async function secondPhone(server: Server, browser: Browser) {
  const other = await Phone.another(browser);
  await other.pair(server, 'Other iPhone');
  return other.page;
}

async function isOff(page: Page, timeout = 5000) {
  await expect(alert(page)).toHaveText('Camera is off', { timeout });
  await expect(page.getByText('No video and no cat alerts.')).toBeVisible();
  await expect(turnOn(page)).toBeVisible();
  await expect(page.getByRole('main')).toHaveCSS('opacity', '1');
  await expect(video(page)).toHaveJSProperty('srcObject', null);
  await expect(page.getByRole('button', { name: 'Settings' })).toBeVisible();
  await expect(snapshot(page)).toBeHidden();
  await expect(page.locator('#live')).toBeHidden();
  await expect(page.locator('#viewers')).toBeHidden();
}

/** The picture is back, at its full size, and nothing of the way there is left. */
async function isOn(page: Page, timeout = 10_000) {
  await seesMovingPicture(page, timeout);
  await expect(alert(page)).toBeEmpty();
  await expect(page.getByRole('main')).toHaveCSS('opacity', '0');
  await expect(turnOn(page)).toBeHidden();
  await expect(snapshot(page)).toBeVisible();
  await expect.poll(() => video(page).evaluate((video) => video.getAnimations().length)).toBe(0);
  await expect(page.locator('#still')).toBeHidden();
  await expect(video(page)).toHaveCSS('transform', 'none');
  await expect(video(page)).toHaveCSS('clip-path', 'none');
}

/** Notes, at every frame from now on, each of the words that can be read on the screen. */
async function notesWords(page: Page) {
  const words = await page.evaluateHandle(() => {
    const read = new Set<string>();
    const look = () => {
      for (const element of document.querySelectorAll<HTMLElement>('[role=alert], #hint, [role=status]')) {
        const isSeen = element.checkVisibility({ visibilityProperty: true })
          && Number(getComputedStyle(element).opacity) > 0.05
          && Number(getComputedStyle(element.closest('main') ?? element).opacity) > 0.05;
        if (isSeen && element.textContent) read.add(element.textContent);
      }
      requestAnimationFrame(look);
    };
    look();
    return read;
  });
  return () => words.evaluate((read) => [...read]);
}

/**
 * From now on, the hang-up reaches the page this long after the answer to the request, as it may over
 * a real network, where they come by different ways. Before the app is loaded.
 */
const hangUpAfterAnswer = (page: Page, late: number) =>
  page.addInitScript((late) => {
    const state = { isAnswered: false };
    const send = window.fetch.bind(window);
    window.fetch = async (input, init) => {
      const response = await send(input, init);
      if (init?.method === 'PUT') state.isAnswered = true;
      return response;
    };
    const Peer = window.RTCPeerConnection;
    window.RTCPeerConnection = class extends Peer {
      override createDataChannel(label: string, options?: RTCDataChannelInit) {
        const channel = super.createDataChannel(label, options);
        const listen = channel.addEventListener.bind(channel);
        channel.addEventListener = (type: string, heard: EventListener) => {
          listen(type, (event: Event) => {
            if (type !== 'close') return heard(event);
            const wait = () => (state.isAnswered ? setTimeout(heard, late, event) : setTimeout(wait, 2));
            wait();
          });
        };
        return channel;
      }
    };
  }, late);

/** Notes, at every frame, what flies into the eye, and every state of the screen once it says off. */
async function watchesTheFlight(page: Page) {
  const seen = await page.evaluateHandle(() => {
    const context = Object.assign(document.createElement('canvas'), { width: 16, height: 9 })
      .getContext('2d', { willReadFrequently: true })!;
    const seen = { brightest: [] as number[], statesFromOff: new Set<string>() };
    const look = () => {
      const picture = document.querySelector<HTMLVideoElement | HTMLCanvasElement>('.flying');
      if (picture) {
        context.clearRect(0, 0, 16, 9);
        context.drawImage(picture, 0, 0, 16, 9);
        const pixels = context.getImageData(0, 0, 16, 9).data;
        seen.brightest.push(Math.max(...pixels.filter((_, index) => index % 4 !== 3)));
      }
      const { state } = document.querySelector('main')!.dataset;
      if (state === 'off' || seen.statesFromOff.size) seen.statesFromOff.add(state!);
      requestAnimationFrame(look);
    };
    look();
    return seen;
  });
  return () => seen.evaluate(({ brightest, statesFromOff }) => ({ brightest, states: [...statesFromOff] }));
}

// Without a delay, the hang-up comes first.
for (const late of [undefined, 15, 100, 250]) {
  const when = late === undefined ? 'before' : `${late} ms after`;
  test(`the last picture flies into the eye when the hang-up comes ${when} the answer`, async ({ server, newPhone }) => {
    const { page } = newPhone;
    if (late !== undefined) await hangUpAfterAnswer(page, late);
    await newPhone.pair(server, 'My iPhone');
    await seesMovingPicture(page, 5000);
    const flight = await watchesTheFlight(page);
    await turnOffInSettings(page);
    await isOff(page);
    await page.waitForTimeout(700); // The later of the two has come by now.
    const { brightest, states } = await flight();
    expect(brightest.length, 'frames of the flight').toBeGreaterThan(10);
    expect(Math.min(...brightest), 'the picture is not black').toBeGreaterThan(100);
    expect(states).toEqual(['off']);
    await expect(page.locator('#still'), 'nothing of the picture is left').toBeHidden();
    await expect(page.locator('#still')).toHaveJSProperty('width', 0);
  });
}

test('one phone turns the camera off for all, and on again', async ({ server, phone: { page }, browser }) => {
  const other = await secondPhone(server, browser);
  await seesMovingPicture(page, 5000);
  await seesMovingPicture(other, 5000);
  const wordsOnOther = await notesWords(other);

  await openSettings(page);
  await expect(cameraSwitch(page)).toBeChecked();
  await expect(cameraSwitch(page)).toHaveAccessibleDescription('On or off for every phone');
  await cameraSwitch(page).click();

  // The other phone hears of it at once, long before it could notice that no video comes.
  await expect(alert(other)).toHaveText('Camera is off', { timeout: 2500 });
  await isOff(page);
  await expect(settingsSheet(page)).toBeHidden();
  await isOff(other);
  expect(await wordsOnOther()).not.toContain('Reconnecting…');
  expect(await wordsOnOther()).not.toContain('Online'); // Nor does that pill flash up.

  await openSettings(other);
  await expect(cameraSwitch(other)).not.toBeChecked();
  await settingsSheet(other).getByRole('button', { name: 'Close' }).click();

  await turnOn(page).click();
  await expect(alert(page)).toHaveText(/^(Waking up…)?$/);
  await isOn(page);
  await isOn(other);
  await openSettings(page);
  await expect(cameraSwitch(page)).toBeChecked();
});

test('the switch turns it on too, and the sheet then closes', async ({ phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  await turnOffInSettings(page);
  await isOff(page);
  await openSettings(page);
  await expect(cameraSwitch(page)).not.toBeChecked();
  await cameraSwitch(page).click();
  await expect(settingsSheet(page)).toBeHidden();
  await isOn(page);
});

test('turning it on and off in quick succession ends well', async ({ phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  for (let round = 0; round < 2; round++) {
    await turnOffInSettings(page);
    await turnOn(page).click();
    await isOn(page);
  }
  // Off again before the video is back.
  await turnOffInSettings(page);
  await turnOn(page).click();
  await turnOffInSettings(page);
  await isOff(page);
  await page.waitForTimeout(1000); // Time for anything late to spoil it.
  await isOff(page);
});

test('it stays off when the server restarts, and the app says so when opened', async ({ server, phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  await turnOffInSettings(page);
  await isOff(page);
  await server.switchOff();
  await server.switchOn();

  await page.addInitScript(() => {
    const read: string[] = [];
    Object.assign(window, { read });
    new MutationObserver(() => {
      const words = document.querySelector('[role=alert]')?.textContent;
      if (words) read.push(words);
    }).observe(document, { childList: true, characterData: true, subtree: true });
  });
  await page.reload();
  await isOff(page);
  const read = await page.evaluate(() => (window as unknown as { read: string[] }).read);
  expect(read).not.toContain('Can’t reach the camera');
  expect(read).not.toContain('Reconnecting…');
  await openSettings(page);
  await expect(cameraSwitch(page)).not.toBeChecked();
  await page.mouse.click(2, 2);

  await openSettings(page);
  await page.getByRole('switch', { name: 'Data saver' }).click();
  await page.mouse.click(2, 2);
  await page.waitForTimeout(500); // It asks for the small video, and is refused.
  await isOff(page);
  await turnOn(page).click();
  await isOn(page);
  await expect(video(page)).toHaveJSProperty('videoWidth', 640);
});

test.describe('when the server looks for cats all day', () => {
  test.use({ catDetection: 'all-day' });

  test('the visits open while the camera is off, also from their link', async ({ phone: { page } }) => {
    await seesMovingPicture(page, 5000);
    await turnOffInSettings(page);
    await isOff(page);
    await page.goto('about:blank');
    await page.goto('/#visits');
    const visits = page.getByRole('dialog', { name: 'Cat visits' });
    await expect(visits.getByRole('heading', { name: 'Today' })).toBeVisible();
    await visits.getByRole('button', { name: 'Close' }).click();
    await isOff(page);
    await page.getByRole('button', { name: 'Visits' }).click();
    await expect(visits).toBeVisible();
  });
});

for (const [name, trouble] of [['is out of reach', 'abort'], ['fails', 500]] as const) {
  test(`the knob goes back, and the video goes on, when the server ${name}`, async ({ phone: { page } }) => {
    await seesMovingPicture(page, 5000);
    await page.route('**/api/camera', (route) =>
      trouble === 'abort' ? route.abort() : route.fulfill({ status: trouble }));
    await turnOffInSettings(page);
    await expect(settingsSheet(page).getByText(FAILED)).toBeVisible();
    await expect(cameraSwitch(page)).toBeChecked();
    await expect(settingsSheet(page), 'stays open, to say so').toBeVisible();
    await page.mouse.click(2, 2);
    await isOn(page);
  });
}

test('a phone that cannot draw the last picture still says that the camera is off', async ({ phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  await page.evaluate(() => { HTMLCanvasElement.prototype.getContext = () => null; });
  await turnOffInSettings(page);
  await isOff(page);
});

test('a camera that went off is off, also when the answer gets lost', async ({ phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  await page.route('**/api/camera', async (route) => {
    await route.fetch();
    await route.abort();
  });
  await turnOffInSettings(page);
  await isOff(page);
  await expect(cameraSwitch(page)).not.toBeChecked();
});

test('the cat goes back to sleep and says so when it cannot be woken', async ({ phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  await turnOffInSettings(page);
  await isOff(page);
  await page.route('**/api/camera', (route) => route.fulfill({ status: 500 }));
  await turnOn(page).click();
  await expect(alert(page)).toHaveText(FAILED);
  await expect(turnOn(page)).toBeVisible();
  await expect(turnOn(page)).toBeFocused();
  await page.unroute('**/api/camera');
  await turnOn(page).click();
  await isOn(page);
});

test('a login that has ended is asked for, and then the camera is turned off', async ({ phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  await page.context().clearCookies();
  await turnOffInSettings(page);
  const logIn = page.getByRole('button', { name: 'Open with Face ID' });
  await expect(logIn).toBeVisible();
  await expect(settingsSheet(page)).toBeHidden();
  await logIn.click();
  await isOff(page);
});

/** Checks that all of the screen can be scrolled to, clear of the buttons that it ends above. */
async function fitsEveryScreen(page: Page, last: Locator) {
  for (const [width, height] of [[320, 568], [568, 320], [844, 390]] as const) {
    await page.setViewportSize({ width, height });
    // The largest text that iOS offers, after the usual one.
    for (const fontSize of ['', '53px']) {
      await page.evaluate((fontSize) => { document.documentElement.style.fontSize = fontSize; }, fontSize);
      const main = page.getByRole('main');
      await main.evaluate((main) => { main.scrollTop = main.scrollHeight; });
      await expect(last).toBeInViewport();
      const end = (await last.boundingBox())!;
      const dock = (await page.locator('#controls').boundingBox())!;
      expect(end.y + end.height, 'ends above the buttons').toBeLessThanOrEqual(dock.y);
      expect(await main.evaluate((main) => main.scrollWidth - main.clientWidth), 'pixels cut off').toBe(0);
      await main.evaluate((main) => { main.scrollTop = 0; });
      await expect(page.locator('#cat'), 'can be scrolled back to').toBeInViewport();
    }
  }
  await page.evaluate(() => { document.documentElement.style.fontSize = ''; });
}

test('the screen of the camera that is off fits small screens and large text', async ({ phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  await turnOffInSettings(page);
  await isOff(page);
  await fitsEveryScreen(page, turnOn(page));
});

test('a phone that gets no video can still turn the camera off', async ({ server, phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  // No video comes through, but the server's other answers do.
  await page.route('**/api/stream*', async (route) => {
    const response = await route.fetch();
    if (response.status() === 201) await route.abort();
    else await route.fulfill({ response });
  });
  await page.reload();
  await expect(alert(page)).toHaveText('Can’t reach the camera');
  await expect(page.getByRole('button', { name: 'Settings' })).toBeVisible();
  await expect(snapshot(page)).toBeHidden();
  await expect(page.locator('#viewers')).toBeHidden();
  await fitsEveryScreen(page, page.getByText('Still trying. No need to refresh.'));
  await turnOffInSettings(page);
  await isOff(page);
});

test('the buttons stay put while the video is lost and comes back', async ({ server, phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  const wasHidden = await page.evaluateHandle(() => {
    const dock = document.querySelector<HTMLElement>('#controls')!;
    const times: string[] = [];
    const look = () => {
      if (dock.hidden) times.push(document.querySelector('main')!.dataset.state!);
      requestAnimationFrame(look);
    };
    look();
    return times;
  });
  await server.switchOff();
  await expect(alert(page)).toHaveText('Reconnecting…', { timeout: 8000 });
  await server.switchOn();
  await isOn(page);
  expect(await wasHidden.evaluate((times) => times)).toEqual([]);
});

test('with reduced motion nothing moves', async ({ phone: { page } }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await seesMovingPicture(page, 5000);
  await turnOffInSettings(page);
  await isOff(page, 3000);
  expect(await page.evaluate(() => document.getAnimations().length)).toBe(0);
  await turnOn(page).click();
  await isOn(page);
  expect(await page.evaluate(() => document.getAnimations().length)).toBe(0);
});
