import type { Page } from '@playwright/test';
import { seesMovingPicture } from './moving-picture';
import { expect, test } from './server';

const clock = (page: Page) => page.locator('#live');

for (const { locale, timezoneId, example } of [
  { locale: 'en-GB', timezoneId: 'Asia/Kolkata', example: /^Live \d\d:\d\d:\d\d$/ },
  { locale: 'en-US', timezoneId: 'America/St_Johns', example: /^Live \d{1,2}:\d\d:\d\d\s[AP]M$/ },
]) {
  test.describe(`on a phone set to ${locale} and ${timezoneId}`, () => {
    test.use({ locale, timezoneId });

    test('the clock shows the time of the picture, also when the phone’s own clock is wrong', async ({ phone: { page } }) => {
      await page.addInitScript(() => {
        const RealDate = Date;
        const anHourAhead = () => RealDate.now() + 3_600_000;
        globalThis.Date = class extends RealDate {
          constructor(...parts: [] | [number]) { super(...(parts.length ? parts : [anHourAhead()])); }
          static override now = anHourAhead;
        } as DateConstructor;
      });
      await page.goto('/');

      await expect(clock(page)).toBeVisible();
      await expect(clock(page)).toHaveText(example);
      const shown = await clock(page).textContent();
      // The picture is a moment old, and reading it takes time on a busy machine.
      const recently = Array.from({ length: 12 }, (_, seconds) =>
        new Date(Date.now() + 1000 - seconds * 1000).toLocaleTimeString(locale, { timeZone: timezoneId }));
      expect(recently.map(plainSpaces)).toContain(plainSpaces(shown!.replace('Live ', '')));

      await expect(clock(page)).not.toHaveText(shown!);
      await expect(clock(page)).toHaveText(example);
    });
  });
}

/** Browsers differ in which space they put before AM and PM. */
const plainSpaces = (time: string) => time.replace(/\s/g, ' ');

test('the clock stops with the picture, while the page goes on', async ({ server, phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  await expect(clock(page)).toHaveText(/^Live \d/);
  const samples = await readOften(page);

  server.freeze();
  await expect(page.getByRole('alert')).toHaveText('Reconnecting…', { timeout: 12_000 });
  await expect(clock(page)).toBeHidden();

  const seen = await samples();
  const texts = seen.map(({ text }) => text).filter((text, index, all) => text !== all[index - 1]);
  const [live, frozen, lost] = texts.slice(-3);
  expect(live).toMatch(/^Live \d/);
  expect(frozen).toBe(live!.replace('Live', 'Frozen'));
  expect(lost).toBe('Reconnecting…');
  const dot = (shown?: string) => seen.findLast(({ text }) => text === shown)!.dot;
  expect(dot(frozen), 'the colour of the dot').not.toBe(dot(live));

  const still = seen.filter(({ text }) => text === live || text === frozen).map(({ at }) => at);
  expect(still.at(-1)! - still[0]!, 'milliseconds that the page went on for').toBeGreaterThan(2000);
});

/** Notes what `page` says many times a second and at each change, until the returned function is called. */
async function readOften(page: Page) {
  const samples = await page.evaluateHandle(() => {
    const [clock, alert] = ['#live', '[role=alert]'].map((name) => document.querySelector<HTMLElement>(name)!);
    const samples: { at: number; text: string; dot: string }[] = [];
    const note = () => {
      samples.push({
        at: performance.now(),
        text: (clock!.hidden ? alert! : clock!).textContent!,
        dot: getComputedStyle(clock!, '::before').backgroundColor,
      });
    };
    setInterval(note, 50);
    const changes = new MutationObserver(note);
    for (const element of [clock!, alert!]) {
      changes.observe(element, { attributes: true, childList: true, characterData: true, subtree: true });
    }
    return samples;
  });
  return () => samples.jsonValue();
}

test('the clock stays readable when the controls fade, and screen readers only hear Online', async ({ phone: { page } }) => {
  const status = page.getByRole('status');
  await expect(status).toHaveText('Online');
  await expect(clock(page)).toHaveText(/^Live \d/);
  const said = await status.evaluateHandle((status) => {
    const said = new Set([status.textContent]);
    new MutationObserver(() => said.add(status.textContent)).observe(status, { childList: true, characterData: true, subtree: true });
    return said;
  });

  await expect(page.locator('#controls')).toHaveCSS('opacity', '0.25', { timeout: 10_000 });
  await expect(clock(page)).toHaveCSS('opacity', '0.7');
  await expect(status, 'the clock takes its place').toHaveCSS('opacity', '0');
  await expect(clock(page)).toHaveAttribute('aria-hidden', 'true');
  expect(await said.evaluate((said) => [...said])).toEqual(['Online']);
});

test('the dot beats, but keeps still for people who want less motion', async ({ phone: { page } }) => {
  await expect(clock(page)).toHaveText(/^Live \d/);
  const beats = () => clock(page).evaluate((clock) => clock.getAnimations({ subtree: true }).length > 0);
  await expect.poll(beats, { intervals: [50] }).toBe(true);

  await page.emulateMedia({ reducedMotion: 'reduce' });
  await expect.poll(beats, { intervals: [50] }).toBe(false);
  const beatsAgain = await clock(page).evaluate(async (clock) => {
    const until = performance.now() + 2500;
    while (performance.now() < until) {
      if (clock.getAnimations({ subtree: true }).length) return true;
      await new Promise(requestAnimationFrame);
    }
    return false;
  });
  expect(beatsAgain).toBe(false);
});
