import { seesMovingPicture } from './moving-picture';
import { expect, Phone, test } from './server';

test('scanning the pairing code sets up the phone and shows the video', async ({ server, newPhone }) => {
  await newPhone.pair(server, 'Kitchen iPhone');
  await seesMovingPicture(newPhone.page, 5000);
  expect(await server.command('phones')).toContain('Kitchen iPhone');
});

test('the pairing code does not stay in the address bar', async ({ server, newPhone }) => {
  await newPhone.page.goto(await server.pairingLink());
  await expect(newPhone.page.getByLabel('Phone name')).toBeVisible();
  expect(newPhone.page.url()).toBe(`${server.origin}/`);
});

test('a pairing code works only once', async ({ server, newPhone, browser }) => {
  const link = await server.pairingLink();
  await newPhone.page.goto(link);
  await newPhone.page.getByRole('button', { name: 'Pair this phone' }).click();
  await seesMovingPicture(newPhone.page, 5000);

  const stranger = await Phone.another(browser);
  await stranger.page.goto(link);
  await stranger.page.getByRole('button', { name: 'Pair this phone' }).click();
  await expect(stranger.page.getByRole('alert')).toHaveText(
    'This pairing code has expired or was already used.',
  );
  expect((await server.command('phones')).trim().split('\n')).toHaveLength(1);
});

test('a cancelled Face ID can be tried again', async ({ server, newPhone }) => {
  await newPhone.recognisesFace(false);
  await newPhone.page.goto(await server.pairingLink());
  await newPhone.page.getByRole('button', { name: 'Pair this phone' }).click();
  await expect(newPhone.page.getByRole('alert')).toHaveText('Face ID did not finish. Try again.');

  await newPhone.recognisesFace(true);
  await newPhone.page.getByRole('button', { name: 'Pair this phone' }).click();
  await seesMovingPicture(newPhone.page, 5000);
});

test('two phones cannot have the same name', async ({ server, phone, browser }) => {
  const second = await Phone.another(browser);
  await second.page.goto(await server.pairingLink());
  await second.page.getByLabel('Phone name').fill('My iPhone');
  await second.page.getByRole('button', { name: 'Pair this phone' }).click();
  await expect(second.page.getByRole('alert')).toHaveText(
    'This name is taken. If this phone is already paired, reload to log in.',
  );

  await second.page.getByLabel('Phone name').fill('Other iPhone');
  await second.page.getByRole('button', { name: 'Pair this phone' }).click();
  await seesMovingPicture(second.page, 5000);
  await seesMovingPicture(phone.page, 5000);
});

test('a pairing link opened in the same tab asks to pair', async ({ server, newPhone: { page } }) => {
  await page.goto('/');
  await expect(page.getByRole('button', { name: 'Open with Face ID' })).toBeVisible();
  const link = await server.pairingLink();
  await page.evaluate((url) => location.assign(url), link);
  await expect(page.getByLabel('Phone name')).toBeVisible();
});
