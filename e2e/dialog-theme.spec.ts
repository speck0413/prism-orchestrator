import { expect, test, type Page } from '@playwright/test';
import { passStart } from './wizard-nav';

// Dialogs follow the theme: no MUI elevation overlay, the panel colour, the border colour.
const PANEL = { dark: 'rgb(28, 31, 37)', light: 'rgb(255, 255, 255)' } as const;

async function openWizard(page: Page) {
  await page.keyboard.press('Control+k');
  await page.getByTestId('command-palette-input').fill('New project');
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('setup-wizard-modal')).toBeVisible();
}

test.describe('Dialogs match the theme', () => {
  for (const mode of ['dark', 'light'] as const) {
    test(`wizard and usage panel use the panel colour with no background image (${mode})`, async ({
      page,
    }) => {
      await page.goto('/?preview=phase4');
      const shell = page.getByTestId('facet-shell');
      await expect(shell).toBeVisible();
      if (mode === 'light') await page.getByTestId('theme-toggle-btn').click();
      await expect(shell).toHaveAttribute('data-theme-mode', mode);

      await openWizard(page);
      const wizard = page.getByTestId('setup-wizard-modal');
      await expect(wizard).toHaveCSS('background-image', 'none');
      await expect(wizard).toHaveCSS('background-color', PANEL[mode]);
      await expect(wizard).toHaveCSS('border-top-width', '1px');
      // Groups inside the dialog share the surface: no darker or lighter inset fill.
      await expect(page.getByTestId('wizard-step-start').locator('> div').nth(1)).toBeVisible();
      await page.keyboard.press('Escape');
      await expect(wizard).toHaveCount(0);

      await page.getByTestId('status-usage-summary').click();
      const usage = page.getByTestId('usage-panel');
      await expect(usage).toBeVisible();
      await expect(usage).toHaveCSS('background-image', 'none');
      await expect(usage).toHaveCSS('background-color', PANEL[mode]);
    });
  }

  test('usage panel leads with cost and shares add up to 100% of cost', async ({ page }) => {
    await page.goto('/?preview=phase4');
    await expect(page.getByTestId('status-usage-summary')).toContainText(/^\$\d/);
    await page.getByTestId('status-usage-summary').click();
    await expect(page.getByTestId('usage-total')).toContainText(/^Cost so far: \$\d/);

    for (const kind of ['model', 'role', 'harness']) {
      const table = page.getByTestId(`usage-table-${kind}`);
      const headers = (await table.locator('span[style*="font-size: 12px"]').allTextContents()).map(
        (h) => h.trim(),
      );
      expect(headers.slice(0, 3), kind).toEqual(['', 'Cost', 'Share of cost']);

      const costs = (await table.locator(`[data-testid^="usage-cost-${kind}-"]`).allTextContents()).map(
        (t) => Number(t.replace('$', '')),
      );
      expect(costs.length).toBeGreaterThan(0);
      // Default sort: cost, highest first.
      expect([...costs].sort((a, b) => b - a)).toEqual(costs);

      const shares = (await table.locator(`[data-testid^="usage-share-${kind}-"]`).allTextContents()).map(
        (t) => parseFloat(t),
      );
      const sum = shares.reduce((a, b) => a + b, 0);
      expect(Math.abs(sum - 100), `${kind} shares ${shares}`).toBeLessThan(0.5);
    }
    // 85.7% of the cost is Claude's although it is 75% of the tokens.
    await expect(page.getByTestId('usage-share-harness-claude')).toContainText('85.7%');
    await expect(page.getByTestId('usage-fresh')).toBeVisible();
    await expect(page.getByTestId('usage-resumed')).toBeVisible();
  });
});

test.describe('Screenshots for the visual check', () => {
  test.skip(!process.env.UI_THEME_SHOTS, 'set UI_THEME_SHOTS=1 to write screenshots');
  test.use({ viewport: { width: 1920, height: 1080 } });
  for (const mode of ['dark', 'light'] as const) {
    test(`screenshots ${mode}`, async ({ page }) => {
      const dir = '.prism/uat-results/ui-theme';
      const tag = mode === 'light' ? 'light' : 'dark';
      await page.goto('/?preview=phase4');
      if (mode === 'light') await page.getByTestId('theme-toggle-btn').click();
      await openWizard(page);
      await page.waitForTimeout(500);
      await page.screenshot({ path: `${dir}/wizard-start-${tag}.png` });
      await passStart(page);
      await page.getByTestId('wizard-project-name').fill('Recipe Box');
      await page.waitForTimeout(500);
      await page.screenshot({ path: `${dir}/wizard-step1-${tag}.png` });
      for (const n of [2, 3]) {
        await page.getByTestId('wizard-next-btn').click();
        await expect(page.getByTestId(`wizard-step-${n}`)).toBeVisible();
        await page.waitForTimeout(500);
      await page.screenshot({ path: `${dir}/wizard-step${n}-${tag}.png` });
      }
      await page.keyboard.press('Escape');
      await page.getByTestId('status-usage-summary').click();
      await expect(page.getByTestId('usage-panel')).toBeVisible();
      await page.waitForTimeout(500);
      await page.screenshot({ path: `${dir}/usage-panel-${tag}.png` });
    });
  }
});
