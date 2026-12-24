import { expect, type Page } from '@playwright/test';

/** Waits until a person can read `heading` and, below it, `hint`, without scrolling. */
export async function readsNotice(page: Page, heading: string, hint: string, timeout = 5000) {
  const alert = page.getByRole('alert');
  await expect(alert).toHaveText(heading, { timeout });
  for (const line of [alert, page.getByText(hint, { exact: true })]) {
    await expect(line).toBeInViewport({ ratio: 1 });
    await line.click({ trial: true }); // Fails if something covers it.
  }
  await expect(page.getByRole('main')).toHaveCSS('opacity', '1');
  const fits = await page
    .getByRole('main')
    .evaluate((main) => main.scrollWidth <= main.clientWidth && main.scrollHeight <= main.clientHeight);
  expect(fits, 'nothing is cut off').toBe(true);
}
