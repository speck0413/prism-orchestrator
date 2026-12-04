import { expect, test } from '@playwright/test';
import { gotoSection } from './settings-nav';
import { next, openSection, passStart, toPlanning, toReview } from './wizard-nav';

// The wizard must never swap the intended model for another one, and must say which models will
// plan/review and which will build before the project is created.
test.describe('Wizard model pickers keep the intended model', () => {
  test('faster-model picker shows claude-haiku-5-5 even when discovery lacks it; review step summarises models', async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();

    // Discovery (the allowed list) does not contain the starter faster model.
    await page.getByTestId('activity-settings-btn').click();
    await gotoSection(page, 'advanced');
    await page.getByTestId('settings-models-allowed').fill('claude-sonnet-5-5, inkling-2-mini');
    await page.getByTestId('settings-alias-fast').fill('claude-haiku-5-5');
    await page.getByTestId('settings-save-all-btn').click();
    await expect(page.getByTestId('settings-saved-badge')).toBeVisible();
    await page.getByRole('button', { name: 'Close' }).click();

    await page.keyboard.press('Control+k');
    await page.getByTestId('command-palette-input').fill('New project');
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('setup-wizard-modal')).toBeVisible();
    await passStart(page);
    await page.getByTestId('wizard-project-name').fill('Recipe Box');
    await next(page);
    await openSection(page, 'wizard-who-toggle');

    const faster = page.getByTestId('wizard-execution-model-select');
    await expect(faster).toHaveAttribute('data-model', 'claude-haiku-5-5');
    await expect(faster).toContainText('Haiku 5.5');
    await faster.click();
    await expect(page.getByTestId('model-picker-option-claude-haiku-5-5')).toContainText('Not found on this computer');
    await page.keyboard.press('Escape');
    await expect(faster).toHaveAttribute('data-model', 'claude-haiku-5-5');

    // Walk to the review step.
    await toPlanning(page);
    await toReview(page);
    const summary = page.getByTestId('wizard-model-summary');
    await expect(summary).toContainText('Planned and reviewed by');
    await expect(summary).toContainText('Built by claude-haiku-5-5');
  });
});
