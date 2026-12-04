// Theme of the page (PRISM UI guide): the two token files are one palette (UI-14), every text pair is
// readable (UI-73), and the theme button cycles light, dark and system and remembers the choice (UI-94).
// Generated from the PRISM design kit.
import { expect, test } from '@playwright/test';
import { themeParityProblems, tokenContrastProblems } from '../support/ui-checks';
import { mockTauri } from './support';

test('every text and accent pair of the tokens has contrast of at least 4.5 to 1', () => {
  expect(tokenContrastProblems()).toEqual([]);
});

for (const scheme of ['light', 'dark'] as const) {
  test.describe(`system theme: ${scheme}`, () => {
    test.use({ colorScheme: scheme });

    test('the page colours equal the colours of tokens.ts', async ({ page }) => {
      await mockTauri(page);
      await page.goto('/');
      expect(await themeParityProblems(page, scheme)).toEqual([]);
    });
  });
}

test('the theme button cycles light, dark and system, and the choice survives a reload', async ({ page }) => {
  await mockTauri(page);
  await page.emulateMedia({ colorScheme: 'light' });
  await page.goto('/');
  const button = page.getByTestId('theme-toggle');
  const root = page.locator('html');
  await expect(root).not.toHaveAttribute('data-theme', /.+/);

  await button.click();
  await expect(root).toHaveAttribute('data-theme', 'light');
  await button.click();
  await expect(root).toHaveAttribute('data-theme', 'dark');
  expect(await themeParityProblems(page, 'dark')).toEqual([]);

  await page.reload();
  await expect(root).toHaveAttribute('data-theme', 'dark');
  await expect(button).toHaveAttribute('aria-label', /dark/i);

  await button.click();
  await expect(root).not.toHaveAttribute('data-theme', /.+/);
  expect(await themeParityProblems(page, 'light')).toEqual([]);
});
