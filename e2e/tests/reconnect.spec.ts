import { seesMovingPicture } from './moving-picture';
import { readsNotice } from './notice';
import { expect, test } from './server';

test('the video returns by itself after the server restarts', async ({ server, phone: { page } }) => {
  await seesMovingPicture(page, 5000);

  await server.switchOff();
  await readsNotice(page, 'Reconnecting…', 'Hang tight, no need to refresh.', 8000);
  await expect(page.getByRole('status')).toHaveText('Offline');

  await server.switchOn();
  await expect(page.getByRole('alert')).toBeEmpty({ timeout: 8000 });
  await expect(page.getByRole('status')).toHaveText('Online');
  await seesMovingPicture(page, 2000);
});
