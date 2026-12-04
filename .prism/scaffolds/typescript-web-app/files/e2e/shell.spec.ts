import { expect, test, type Page } from '@playwright/test';
import { readdirSync } from 'node:fs';

// One folder per capability under ui/src/features; each must show up in the shell and mount alone.
const ids = readdirSync('ui/src/features', { withFileTypes: true })
  .filter((entry) => entry.isDirectory())
  .map((entry) => entry.name)
  .sort();

// A workspace shell keeps its section commands under the "View" tab of the command row.
async function openSection(page: Page, id: string): Promise<void> {
  const nav = page.getByTestId(`nav-${id}`);
  if (!(await nav.isVisible())) await page.getByTestId('tab-view').click();
  await nav.click();
}

test('the shell lists every feature and shows the first one', async ({ page }) => {
  await page.goto('/');
  for (const id of ids) {
    if (!(await page.getByTestId(`nav-${id}`).isVisible())) await page.getByTestId('tab-view').click();
    await expect(page.getByTestId(`nav-${id}`)).toBeVisible();
  }
  await expect(page.getByTestId(`feature-${ids[0]}`)).toBeVisible();
});

for (const id of ids) {
  test(`feature ${id} opens from the shell`, async ({ page }) => {
    await page.goto('/');
    await openSection(page, id);
    await expect(page.getByTestId(`feature-${id}`)).toBeVisible();
  });

  test(`feature ${id} mounts alone in the component harness`, async ({ page }) => {
    await page.goto(`/harness.html?feature=${id}`);
    await expect(page.getByTestId(`feature-${id}`)).toBeVisible();
  });
}
