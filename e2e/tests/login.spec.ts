import { seesMovingPicture } from './moving-picture';
import { expect, test } from './server';

const open = { name: 'Open with Face ID' };

test('there is no video without a login', async ({ server, newPhone, request }) => {
  await newPhone.page.goto('/');
  await expect(newPhone.page.getByRole('button', open)).toBeVisible();
  const response = await request.post(`${server.origin}/api/stream`, {
    headers: { 'Content-Type': 'application/sdp' },
    data: 'v=0',
  });
  expect(response.status()).toBe(401);
});

test('a paired phone logs in with Face ID', async ({ phone }) => {
  await phone.page.context().clearCookies();
  await phone.page.reload();
  await phone.page.getByRole('button', open).click();
  await seesMovingPicture(phone.page, 5000);
});

test('an unrecognised face sees nothing', async ({ phone }) => {
  await phone.page.context().clearCookies();
  await phone.recognisesFace(false);
  await phone.page.reload();
  await phone.page.getByRole('button', open).click();
  await expect(phone.page.getByRole('alert')).toHaveText('Face ID did not finish. Try again.');
  await expect(phone.page.getByRole('button', open)).toBeVisible();
});

test('a phone that was never paired cannot log in', async ({ newPhone }) => {
  await newPhone.page.goto('/');
  await newPhone.page.getByRole('button', open).click();
  await expect(newPhone.page.getByRole('alert')).not.toBeEmpty();
  await expect(newPhone.page.getByRole('button', open)).toBeVisible();
  await expect(newPhone.page.getByText('To pair, scan a pairing code.')).toBeVisible();
});

test('the login survives a restart of the server', async ({ server, phone }) => {
  await seesMovingPicture(phone.page, 5000);
  await server.switchOff();
  await server.switchOn();
  await phone.page.reload();
  await seesMovingPicture(phone.page, 5000);
});

test('scripts cannot read the session cookie', async ({ phone }) => {
  const [cookie, ...others] = await phone.page.context().cookies();
  expect(others).toEqual([]);
  expect(cookie).toMatchObject({ httpOnly: true, secure: true, sameSite: 'Strict' });
});
