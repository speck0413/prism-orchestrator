import { defineConfig } from '@playwright/test';

export default defineConfig({
  testDir: './e2e',
  timeout: 30_000,
  expect: {
    timeout: 5_000,
  },
  use: {
    baseURL: 'http://127.0.0.1:1420',
    viewport: { width: 1280, height: 800 },
    headless: true,
  },
  projects: [
    {
      name: 'facet-e2e',
      testIgnore: /v1-full-walkthrough\.spec\.ts/,
      use: {
        viewport: { width: 1280, height: 800 },
      },
    },
    {
      name: 'walkthrough',
      testMatch: /v1-full-walkthrough\.spec\.ts/,
      timeout: 180_000,
      use: {
        viewport: { width: 1280, height: 800 },
        video: {
          mode: 'on',
          size: { width: 1280, height: 800 },
        },
      },
    },
  ],
  webServer: {
    command: 'npm run preview',
    url: 'http://127.0.0.1:1420',
    reuseExistingServer: !process.env.CI,
    timeout: 30_000,
  },
});
