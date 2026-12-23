import { defineConfig, devices } from '@playwright/test';

const { defaultBrowserType: _webkit, ...iPhone } = devices['iPhone 15'];

export default defineConfig({
  testDir: './tests',
  forbidOnly: !!process.env.CI,
  use: { trace: 'off' },
  // iPhone-sized Chromium. Real Safari is covered by the manual checklists.
  projects: [{ name: 'iphone-size', use: { ...iPhone, browserName: 'chromium' } }],
});
