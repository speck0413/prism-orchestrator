import { expect, test } from '@playwright/test';
import { readdirSync } from 'node:fs';
import { mockTauri } from './support';

// Component harness: each capability's UI mounts ALONE (harness.html) against a stand-in backend.
// This isolates one component for component slices; it does not test the app. The real app, with
// the real backend, is driven by e2e/app (npm run e2e:app).
const ids = readdirSync('ui/src/features', { withFileTypes: true })
  .filter((entry) => entry.isDirectory())
  .map((entry) => entry.name)
  .sort();

for (const id of ids) {
  test(`feature ${id} mounts alone in the component harness`, async ({ page }) => {
    await mockTauri(page);
    await page.goto(`/harness.html?feature=${id}`);
    await expect(page.getByTestId(`feature-${id}`)).toBeVisible();
    await expect(page.getByTestId(`status-${id}`)).toHaveText('backend ready');
  });
}
