import { seesMovingPicture } from './moving-picture';
import { expect, Phone, test } from './pi';

test('revoking a lost phone cuts its video and nobody else’s', async ({ pi, phone, browser }) => {
  const lost = await Phone.another(browser);
  await lost.pair(pi, 'Lost iPhone');
  await seesMovingPicture(lost.page, 5000);

  await pi.command('revoke', 'Lost iPhone');

  const open = lost.page.getByRole('button', { name: 'Open with Face ID' });
  await expect(open).toBeVisible({ timeout: 8000 });
  await open.click();
  await expect(lost.page.getByRole('alert')).toHaveText(
    'This phone is not paired. Scan a new pairing code on the Pi.',
  );
  await expect(lost.page.locator('#hint')).toBeHidden(); // It is no use while this phone cannot log in.
  expect(await pi.command('phones')).not.toContain('Lost iPhone');
  await seesMovingPicture(phone.page, 5000);
});

test('revoking an unknown phone fails and says so', async ({ pi }) => {
  await expect(pi.command('revoke', 'Nobody')).rejects.toThrow(/No phone is called "Nobody"/);
});
