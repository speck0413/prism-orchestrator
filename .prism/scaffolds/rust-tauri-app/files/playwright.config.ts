import { defineConfig } from '@playwright/test';

// The dev server's port; set E2E_PORT when 4173 is taken (another checkout's server may hold it).
const port = Number(process.env.E2E_PORT ?? 4173);
const origin = `http://127.0.0.1:${port}`;

// Component harness: one feature's UI alone, in Chromium against the Vite dev server, with a
// stand-in backend. The real app is tested by playwright.app.config.ts (npm run e2e:app).
export default defineConfig({
  testDir: './e2e/component',
  timeout: 30_000,
  expect: { timeout: 5_000 },
  use: { baseURL: origin, headless: true },
  projects: [{ name: 'chromium', use: { browserName: 'chromium' } }],
  webServer: {
    command: `npm run dev -- --port ${port}`,
    url: origin,
    reuseExistingServer: !process.env.CI,
    timeout: 60_000,
  },
});
