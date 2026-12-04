import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { gotoSection } from './settings-nav';
import { setTheme } from './surfaces';

// Settings › Spending › Prices: a person types a price per model (saved to .prism/pricing.toml by
// the real command; the file round trip is a Rust test). The browser preview stands in for it.

async function openPrices(page: Page) {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto('/');
  await expect(page.getByTestId('facet-shell')).toBeVisible();
  await page.keyboard.press('Control+k');
  await page.getByTestId('command-palette-input').fill('Open Settings');
  await page.keyboard.press('Enter');
  await gotoSection(page, 'spending');
  await expect(page.getByTestId('pricing-input-planner')).toBeVisible();
}

test('Edit types a price for a model; Clear gives the source price back', async ({ page }) => {
  await openPrices(page);
  await expect(page.getByTestId('pricing-input-planner')).toHaveText('$4');
  await page.getByTestId('pricing-edit-role-planner').click();
  await page.getByTestId('pricing-edit-input').fill('3.5');
  await page.getByTestId('pricing-edit-output').fill('17');
  await page.getByTestId('pricing-edit-cache-read').fill('0.35');
  await page.getByTestId('pricing-edit-save').click();
  await expect(page.getByTestId('pricing-editor')).toHaveCount(0);
  await expect(page.getByTestId('pricing-input-planner')).toHaveText('$3.5');
  await expect(page.getByTestId('pricing-output-planner')).toHaveText('$17');
  await expect(page.getByTestId('pricing-row-planner')).toContainText('your override');

  await page.getByTestId('pricing-edit-role-planner').click();
  await expect(page.getByTestId('pricing-edit-input')).toHaveValue('3.5');
  await page.getByTestId('pricing-edit-clear').click();
  await expect(page.getByTestId('pricing-input-planner')).toHaveText('$4');
  await expect(page.getByTestId('pricing-row-planner')).not.toContainText('your override');
});

test('bad numbers are refused in plain words and Cancel changes nothing', async ({ page }) => {
  await openPrices(page);
  await page.getByTestId('pricing-edit-role-planner').click();
  await page.getByTestId('pricing-edit-input').fill('-1');
  await page.getByTestId('pricing-edit-save').click();
  await expect(page.getByTestId('pricing-edit-error')).toHaveText('Input price must be a number, zero or more.');
  await page.getByTestId('pricing-edit-input').fill('abc');
  await page.getByTestId('pricing-edit-save').click();
  await expect(page.getByTestId('pricing-edit-error')).toContainText('must be a number');
  await page.getByTestId('pricing-edit-input').fill('');
  await page.getByTestId('pricing-edit-save').click();
  await expect(page.getByTestId('pricing-edit-error')).toHaveText('Input price is needed.');
  await page.getByTestId('pricing-edit-input').fill('1');
  await page.getByTestId('pricing-edit-output').fill('2');
  await page.getByTestId('pricing-edit-cache-write').fill('x');
  await page.getByTestId('pricing-edit-save').click();
  await expect(page.getByTestId('pricing-edit-error')).toContainText('Cache write price');
  await page.getByTestId('pricing-edit-cancel').click();
  await expect(page.getByTestId('pricing-editor')).toHaveCount(0);
  await expect(page.getByTestId('pricing-input-planner')).toHaveText('$4');
});

test('a price can be added for a model that is not in the table, then edited and cleared', async ({ page }) => {
  await openPrices(page);
  await page.getByTestId('pricing-add').click();
  await page.getByTestId('pricing-edit-save').click();
  await expect(page.getByTestId('pricing-edit-error')).toHaveText('Enter a model id.');
  await page.getByTestId('pricing-edit-model').fill('inkling-2-mini');
  await page.getByTestId('pricing-edit-input').fill('0.05');
  await page.getByTestId('pricing-edit-output').fill('0.1');
  await page.getByTestId('pricing-edit-save').click();
  const row = page.getByTestId('pricing-row-other-inkling-2-mini');
  await expect(row).toContainText('inkling-2-mini');
  await expect(row).toContainText('$0.05');
  await expect(row).toContainText('your override');
  await row.getByRole('button', { name: 'Edit price for inkling-2-mini' }).click();
  await page.getByTestId('pricing-edit-output').fill('0.2');
  await page.getByTestId('pricing-edit-save').click();
  await expect(row).toContainText('$0.2');
  await row.getByRole('button', { name: 'Edit price for inkling-2-mini' }).click();
  await page.getByTestId('pricing-edit-clear').click();
  await expect(row).toHaveCount(0);
});

for (const theme of ['light', 'dark'] as const) {
  test(`the price table and its editor have no serious findings (${theme})`, async ({ page }) => {
    await openPrices(page);
    await setTheme(page, theme);
    const check = async (what: string) => {
      await page.waitForTimeout(300);
      const result = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa']).analyze();
      const bad = result.violations.filter((v) => v.impact === 'serious' || v.impact === 'critical');
      const report = bad.map((v) => `${v.impact} ${v.id}: ${v.help}\n${v.nodes.slice(0, 3).map((n) => `    ${n.target.join(' ')}`).join('\n')}`);
      expect(bad.length, `${what}\n${report.join('\n')}`).toBe(0);
    };
    await page.mouse.move(640, 5);
    await check('table');
    await page.getByTestId('pricing-edit-role-planner').click();
    await page.getByTestId('pricing-edit-input').fill('-1');
    await page.getByTestId('pricing-edit-save').click();
    await expect(page.getByTestId('pricing-edit-error')).toBeVisible();
    await check('editor with an error');
    await page.getByTestId('pricing-edit-cancel').click();
    await page.getByTestId('pricing-add').click();
    await check('add a price');
  });
}
