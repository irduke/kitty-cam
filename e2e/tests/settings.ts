import type { Page } from '@playwright/test';

export const settingsSheet = (page: Page) => page.getByRole('dialog', { name: 'Settings' });

/** Opens the sheet that holds the switches. */
export async function openSettings(page: Page) {
  await page.getByRole('button', { name: 'Settings' }).click();
}
