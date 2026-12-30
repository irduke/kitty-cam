import { expect, test } from './server';

test('the page loads and shows that the server is online', async ({ page }) => {
  await page.goto('/');
  await expect(page.getByRole('status')).toHaveText('Online');
});

test('the page says so when the server stops responding', async ({ page }) => {
  await page.route('**/api/status', (route) => route.abort());
  await page.goto('/');
  await expect(page.getByRole('status')).toHaveText('Offline');
});
