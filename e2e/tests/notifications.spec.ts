import type { Page } from '@playwright/test';
import { seesMovingPicture, watchClosely } from './moving-picture';
import { expect, Phone, test as base } from './server';
import { canReceivePush, changesSettings, type PushService, startPushService } from './push';

const test = base.extend<{ pushService: PushService }>({
  pushService: async ({}, use) => {
    const service = await startPushService();
    await use(service);
    service.stop();
  },
});

const bell = (page: Page) => page.getByRole('switch', { name: 'Notifications' });
/** Whether a tap on the place of the bell's message would land on it, and not on what is below. */
const messageTakesTaps = (page: Page) => page.locator('#bell-notice').evaluate((message) => {
  const { x, y, width, height } = message.getBoundingClientRect();
  return document.elementFromPoint(x + width / 2, y + height / 2) === message;
});
const notify = ['notify', '--title', 'Cat spotted', '--body', 'In the kitchen'];

test('a notification reaches exactly the phones with the bell on', async ({ server, newPhone, browser, pushService }) => {
  const mine = newPhone.page;
  await canReceivePush(mine, pushService.addressOf('mine'));
  await newPhone.pair(server, 'My iPhone');
  await expect(bell(mine)).not.toBeChecked();
  await bell(mine).click();
  await expect(bell(mine)).toBeChecked();
  await server.command(...notify);
  expect(pushService.takeReceived()).toEqual(['mine']);

  const other = await Phone.another(browser);
  await canReceivePush(other.page, pushService.addressOf('other'));
  await other.pair(server, 'Other iPhone');
  await bell(other.page).click();
  await expect(bell(other.page)).toBeChecked();

  await mine.context().clearCookies(); // As after a day, when the login has ended.
  await mine.reload();
  await mine.getByRole('button', { name: 'Open with Face ID' }).click();
  await expect(bell(mine)).toBeChecked();
  await server.command(...notify);
  expect(pushService.takeReceived()).toEqual(['mine', 'other']);

  await bell(mine).click();
  await expect(bell(mine)).not.toBeChecked();
  await server.command(...notify);
  expect(pushService.takeReceived()).toEqual(['other']);
});

test('a revoked phone gets no more notifications', async ({ server, newPhone, browser, pushService }) => {
  const lost = await Phone.another(browser);
  for (const [phone, name] of [[newPhone, 'mine'], [lost, 'lost']] as const) {
    await canReceivePush(phone.page, pushService.addressOf(name));
    await phone.pair(server, name);
    await bell(phone.page).click();
    await expect(bell(phone.page)).toBeChecked();
  }
  await server.command('revoke', 'lost');
  await server.command(...notify);
  expect(pushService.takeReceived()).toEqual(['mine']);
});

test('the bell follows the settings of the phone, also on a small one, while the video goes on', async ({ server, newPhone, pushService }) => {
  const { page } = newPhone;
  await canReceivePush(page, pushService.addressOf('mine'));
  await newPhone.pair(server, 'My iPhone');
  await seesMovingPicture(page, 5000);
  const video = await watchClosely(page);

  await changesSettings(page, 'denied');
  const words = page.getByText('Notifications are blocked. Allow them in Settings > Notifications > kitty-cam.');
  for (const [width, height] of [[320, 568], [568, 320]] as const) {
    await page.setViewportSize({ width, height });
    await bell(page).click();
    await expect(words).toHaveCSS('opacity', '1');
    for (const element of [words, bell(page), page.getByRole('button', { name: 'Take a snapshot' })]) {
      await expect(element).toBeInViewport({ ratio: 1 });
      await element.click({ trial: true }); // Fails if something covers it.
    }
    const { width: across, height: high } = (await bell(page).boundingBox())!;
    expect(Math.min(across, high), 'pixels for a finger').toBeGreaterThanOrEqual(44);
    await expect(bell(page)).not.toBeChecked();
  }
  expect(await messageTakesTaps(page)).toBe(true);
  const controls = page.locator('#controls');
  await controls.evaluate((row) => { row.hidden = true; }); // As when the login form takes their place.
  expect(await messageTakesTaps(page), 'without the controls').toBe(false);
  await controls.evaluate((row) => { row.hidden = false; });

  await changesSettings(page, 'granted');
  await bell(page).click();
  await expect(bell(page)).toBeChecked();
  await expect(words).toBeHidden();
  expect(await messageTakesTaps(page), 'without words').toBe(false);
  await changesSettings(page, 'denied');
  await expect(bell(page)).not.toBeChecked();

  const { widths, longestStill } = await video.sinceThen();
  expect(widths).toEqual([1280]);
  expect(longestStill, 'milliseconds without a new picture').toBeLessThan(1000);
});

test.describe('when the server looks for cats', () => {
  test.use({ catDetection: 'while-watched' });

  test('a cat that comes sends one notification, if cats are looked for all day', async ({ server, newPhone, pushService }) => {
    const { page } = newPhone;
    await canReceivePush(page, pushService.addressOf('mine'));
    await newPhone.pair(server, 'My iPhone');
    await bell(page).click();
    await expect(bell(page)).toBeChecked();
    const restart = async (catDetection: typeof server.catDetection) => {
      await server.switchOff();
      server.catDetection = catDetection;
      await server.switchOn();
    };

    await restart('while-watched');
    await page.waitForTimeout(3000); // Time enough for a visit to start.
    expect(pushService.takeReceived()).toEqual([]);

    await restart('all-day');
    const received: string[] = [];
    await expect.poll(() => {
      received.push(...pushService.takeReceived());
      return received;
    }).toEqual(['mine']);
    await page.waitForTimeout(3000); // The cat stays.
    expect(pushService.takeReceived()).toEqual([]);
  });
});

for (const place of ['a browser without notifications', 'a tab of an iPhone, which gets none']) {
  test(`there is no bell in ${place}`, async ({ server, newPhone }) => {
    const { page } = newPhone;
    if (place.includes('tab')) await canReceivePush(page, 'http://localhost:9/phone', false);
    await newPhone.pair(server, 'My iPhone');
    await expect(page.getByRole('switch', { name: 'Data saver' })).toBeVisible();
    await expect(page.locator('#notifications')).toBeAttached();
    await expect(page.locator('#notifications')).toBeHidden();
  });
}
