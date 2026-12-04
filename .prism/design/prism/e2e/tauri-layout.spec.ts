// Layout of the shell and of every feature alone (the component harness with a stand-in backend, so this is a
// layout check, not a proof of the real app; e2e/app resizes the real window), at three sizes and in light and dark (PRISM UI guide):
// no sideways scroll (UI-29), phone chrome (UI-30, UI-31), touch targets (UI-33), text size (UI-11, UI-37),
// accessible names (UI-70). Generated from the PRISM design kit; do not weaken it. Fix the page instead.
import { expect, test } from '@playwright/test';
import { readdirSync } from 'node:fs';
import { layoutProblems } from '../support/ui-checks';
import { NARROW, PHONE, WIDE } from '../support/viewports';
import { mockTauri } from './support';

const ids = readdirSync('ui/src/features', { withFileTypes: true })
  .filter((entry) => entry.isDirectory())
  .map((entry) => entry.name)
  .sort();

const SIZES = [
  { name: 'wide 1280 x 800', use: WIDE },
  { name: 'phone 390 x 844', use: PHONE },
  { name: 'narrow 320 x 568', use: NARROW },
] as const;

for (const size of SIZES) {
  for (const scheme of ['light', 'dark'] as const) {
    test.describe(`${size.name}, ${scheme}`, () => {
      test.use({ ...size.use, colorScheme: scheme });

      test('the shell fits the window', async ({ page }) => {
        await mockTauri(page);
        await page.goto('/');
        await expect(page.locator('.p-app')).toBeVisible();
        expect(await layoutProblems(page)).toEqual([]);
      });

      for (const id of ids) {
        test(`feature ${id} alone fits the window`, async ({ page }) => {
          await mockTauri(page);
          await page.goto(`/harness.html?feature=${id}`);
          await expect(page.getByTestId(`feature-${id}`)).toBeVisible();
          expect(await layoutProblems(page)).toEqual([]);
        });
      }
    });
  }
}

test.describe('phone 390 x 844', () => {
  test.use(PHONE);

  test('every feature is reachable from the bottom bar or the More sheet', async ({ page }) => {
    await mockTauri(page);
    await page.goto('/');
    for (const id of ids) {
      const item = page.getByTestId(`bar-${id}`);
      if (await item.isVisible()) {
        await item.click();
      } else {
        await page.getByTestId('bar-more').click();
        await page.locator(`.p-sheet [data-cmd="view.${id}"]`).click();
      }
      await expect(page.getByTestId(`feature-${id}`)).toBeVisible();
    }
  });
});
