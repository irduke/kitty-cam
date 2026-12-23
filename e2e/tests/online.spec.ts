import { expect, test } from '@playwright/test';

test('the page loads and shows that the Pi is online', async ({ page }) => {
  await page.goto('/');
  await expect(page.getByRole('status')).toHaveText('Pi online');
});

test('the page says so when the Pi stops responding', async ({ page }) => {
  await page.route('**/api/status', (route) => route.abort());
  await page.goto('/');
  await expect(page.getByRole('status')).toHaveText('Pi offline');
});
