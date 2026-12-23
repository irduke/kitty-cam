import { seesMovingPicture } from './moving-picture';
import { expect, test } from './pi';

test('the video returns by itself after the Pi restarts', async ({ pi, phone: { page } }) => {
  await seesMovingPicture(page, 5000);

  await pi.switchOff();
  await expect(page.getByRole('alert')).toHaveText('Reconnecting…', { timeout: 8000 });
  await expect(page.getByRole('status')).toHaveText('Pi offline');

  await pi.switchOn();
  await expect(page.getByRole('alert')).toBeEmpty({ timeout: 8000 });
  await expect(page.getByRole('status')).toHaveText('Pi online');
  await seesMovingPicture(page, 2000);
});
