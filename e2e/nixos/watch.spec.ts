import { test } from '@playwright/test';
import { seesMovingPicture } from '../tests/moving-picture';
import { Phone } from '../tests/pi';

// nix/tests/service.nix runs this against the NixOS service on another machine.
test('a phone pairs and sees the camera', async ({ page }) => {
  const phone = await Phone.create(page);
  await phone.pair({ pairingLink: async () => process.env.PAIRING_LINK! }, 'My iPhone');
  await seesMovingPicture(page, 25_000);
});
