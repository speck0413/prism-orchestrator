import { defineConfig } from '@playwright/test';

// The real app, driven through tauri-driver (WebDriver). No browser and no dev server: the
// binary is started by `scripts/e2e-app.mjs` (npm run e2e:app), which also provides APP_BINARY.
export default defineConfig({
  testDir: './e2e/app',
  timeout: 60_000,
  workers: 1,
  expect: { timeout: 15_000 },
});
