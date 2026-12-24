import { seesMovingPicture } from './moving-picture';
import { readsNotice } from './notice';
import { expect, test } from './pi';

test('the video returns by itself after the Pi restarts', async ({ pi, phone: { page } }) => {
  await seesMovingPicture(page, 5000);

  await pi.switchOff();
  await readsNotice(page, 'Reconnecting…', 'Hang tight, no need to refresh.', 8000);
  await expect(page.getByRole('status')).toHaveText('Pi offline');

  await pi.switchOn();
  await expect(page.getByRole('alert')).toBeEmpty({ timeout: 8000 });
  await expect(page.getByRole('status')).toHaveText('Pi online');
  await seesMovingPicture(page, 2000);
});
