import { spawn, type ChildProcess } from 'node:child_process';
import { once } from 'node:events';
import { expect, test } from '@playwright/test';
import { seesMovingPicture } from './moving-picture';

// This Pi can be switched off without affecting the other tests.
const address = '127.0.0.1:18082';
let pi: ChildProcess;

async function switchOn() {
  pi = spawn('../server/target/release/kittycam', ['--addr', address]);
  await expect(async () => {
    expect((await fetch(`http://${address}/api/status`)).ok).toBe(true);
  }).toPass({ timeout: 5000, intervals: [50] });
}

async function switchOff() {
  const exited = once(pi, 'exit');
  pi.kill('SIGKILL');
  await exited;
}

test.beforeEach(switchOn);
test.afterEach(switchOff);

test('the video returns by itself after the Pi restarts', async ({ page }) => {
  await page.goto(`http://${address}/`);
  await seesMovingPicture(page, 5000);

  await switchOff();
  await expect(page.getByRole('alert')).toHaveText('Reconnecting…', { timeout: 8000 });
  await expect(page.getByRole('status')).toHaveText('Pi offline');

  await switchOn();
  await expect(page.getByRole('alert')).toBeEmpty({ timeout: 8000 });
  await expect(page.getByRole('status')).toHaveText('Pi online');
  await seesMovingPicture(page, 2000);
});
