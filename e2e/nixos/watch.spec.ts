import { existsSync, writeFileSync } from 'node:fs';
import { test } from '@playwright/test';
import { seesMovingPicture } from '../tests/moving-picture';
import { Phone } from '../tests/server';

// nix/tests/service.nix runs this against the NixOS service on another machine.
test('a phone pairs and sees the camera, also after a break', async ({ page }) => {
  const phone = await Phone.create(page);
  await phone.pair({ pairingLink: async () => process.env.PAIRING_LINK! }, 'My iPhone');
  await seesMovingPicture(page, 25_000);

  await handOver('watching');
  await seesMovingPicture(page, 25_000);

  const app = new URL('/', page.url()).href;
  await page.goto('about:blank');
  await handOver('gone');
  await page.goto(app);
  await seesMovingPicture(page, 25_000);
});

/** Lets the script in service.nix do its part, until it says to go on. */
async function handOver(stage: string) {
  writeFileSync(`/tmp/${stage}`, '');
  while (!existsSync(`/tmp/after-${stage}`)) await new Promise((wake) => setTimeout(wake, 100));
}
