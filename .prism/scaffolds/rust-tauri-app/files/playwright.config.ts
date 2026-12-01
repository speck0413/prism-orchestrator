import { defineConfig } from '@playwright/test';

// Component harness: one feature's UI alone, in Chromium against the Vite dev server, with a
// stand-in backend. The real app is tested by playwright.app.config.ts (npm run e2e:app).
export default defineConfig({
  testDir: './e2e/component',
  timeout: 30_000,
  expect: { timeout: 5_000 },
  use: { baseURL: 'http://127.0.0.1:4173', headless: true },
  projects: [{ name: 'chromium', use: { browserName: 'chromium' } }],
  webServer: {
    command: 'npm run dev',
    url: 'http://127.0.0.1:4173',
    reuseExistingServer: !process.env.CI,
    timeout: 60_000,
  },
});
