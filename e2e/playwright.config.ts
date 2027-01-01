import { defineConfig, devices } from '@playwright/test';

const { defaultBrowserType: _webkit, ...iPhone } = devices['iPhone 15'];

export default defineConfig({
  testDir: './tests',
  forbidOnly: !!process.env.CI,
  // iPhone-sized Chromium. Real Safari is covered by the manual checklists.
  use: {
    ...iPhone,
    browserName: 'chromium',
    trace: 'off',
    // Set by `nix develop`. Without it, Playwright's own.
    launchOptions: { executablePath: process.env.KITTYCAM_TEST_BROWSER },
  },
  projects: [
    { name: 'warm-up', testMatch: 'warm-up.ts' },
    { name: 'iphone-size', dependencies: ['warm-up'] },
  ],
});
