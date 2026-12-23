import type { Page } from '@playwright/test';
import { readFile } from 'node:fs/promises';
import { seesMovingPicture } from './moving-picture';
import { expect, Phone, test } from './pi';

const videoWidth = (page: Page) =>
  page.getByLabel('Live camera').evaluate((video: HTMLVideoElement) => video.videoWidth);

test('a snapshot saves the current picture at full size', async ({ phone: { page } }) => {
  await seesMovingPicture(page, 5000);
  const width = await videoWidth(page);
  const download = page.waitForEvent('download');
  await page.getByRole('button', { name: 'Take a snapshot' }).click();
  const file = await download;
  expect(file.suggestedFilename()).toMatch(/^kitty-cam \d{4}-\d\d-\d\d at \d\d\.\d\d\.\d\d\.jpg$/);

  const jpeg = (await readFile(await file.path())).toString('base64');
  const saved = await page.evaluate(async (data) => {
    const image = new Image();
    image.src = `data:image/jpeg;base64,${data}`;
    await image.decode();
    return image.naturalWidth;
  }, jpeg);
  expect(saved).toBe(width);
});

test('the quality can be lowered for everyone and raised again', async ({ pi, phone, browser }) => {
  const other = await Phone.another(browser);
  await other.pair(pi, 'Other iPhone');
  await seesMovingPicture(phone.page, 5000);
  await seesMovingPicture(other.page, 5000);
  expect(await videoWidth(phone.page)).toBe(1280);

  const saver = phone.page.getByRole('switch', { name: 'Data saver' });
  await expect(saver).not.toBeChecked();
  await saver.click();
  await expect(saver).toBeChecked();
  for (const { page } of [phone, other]) {
    await expect.poll(() => videoWidth(page), { timeout: 8000 }).toBe(640);
    await seesMovingPicture(page, 5000);
  }

  await phone.page.reload();
  await expect(saver).toBeChecked();
  await saver.click();
  await expect.poll(() => videoWidth(phone.page), { timeout: 8000 }).toBe(1280);
});

test('controls appear only with the video', async ({ newPhone: { page } }) => {
  await page.goto('/');
  await expect(page.getByRole('button', { name: 'Open with Face ID' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Take a snapshot' })).toBeHidden();
  await expect(page.getByRole('switch', { name: 'Data saver' })).toBeHidden();
});

test('it can be added to the Home Screen as an app', async ({ pi, page, request }) => {
  await page.goto('/');
  const icon = await page.locator('link[rel="apple-touch-icon"]').getAttribute('href');
  const image = await request.get(new URL(icon!, pi.origin).href);
  expect(image.headers()['content-type']).toBe('image/png');

  const link = await page.locator('link[rel="manifest"]').getAttribute('href');
  const manifest = await (await request.get(new URL(link!, pi.origin).href)).json();
  expect(manifest).toMatchObject({ name: 'kitty-cam', display: 'standalone', start_url: '/' });
  for (const { src } of manifest.icons) {
    expect((await request.get(new URL(src, pi.origin).href)).ok()).toBe(true);
  }
});

test('nothing breaks the security policy', async ({ pi, newPhone }) => {
  const problems: string[] = [];
  newPhone.page.on('console', (message) => {
    if (/Content Security Policy/i.test(message.text())) problems.push(message.text());
  });
  await newPhone.pair(pi, 'My iPhone');
  await seesMovingPicture(newPhone.page, 5000);
  expect(problems).toEqual([]);
});
