import { defineConfig, devices } from '@playwright/test';

const port = 18080;
const { defaultBrowserType: _webkit, ...iPhone } = devices['iPhone 15'];

export default defineConfig({
  testDir: './tests',
  forbidOnly: !!process.env.CI,
  use: { baseURL: `http://127.0.0.1:${port}`, trace: 'off' },
  // iPhone-sized Chromium. Real Safari is covered by the manual checklists.
  projects: [{ name: 'iphone-size', use: { ...iPhone, browserName: 'chromium' } }],
  webServer: {
    command: `../server/target/release/kittycam --addr 127.0.0.1:${port}`,
    url: `http://127.0.0.1:${port}/api/status`,
    timeout: 10_000,
    reuseExistingServer: false,
  },
});
