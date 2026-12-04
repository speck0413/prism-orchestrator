import { expect, test } from '@playwright/test';
import { gotoSection } from './settings-nav';
import { openSection, passStart } from './wizard-nav';

// Workflow templates: the Settings section (browser preview, minimal stubs) and the wizard picker.
test.describe('Workflow templates', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
  });

  test('Settings lists the templates, previews the steps, applies, saves, imports and exports', async ({
    page,
  }) => {
    await page.getByTestId('activity-settings-btn').click();
    await gotoSection(page, 'flow');
    const list = page.getByTestId('workflow-list');
    await expect(list).toBeVisible();
    await expect(page.getByTestId('workflow-item-prism-e2e')).toContainText('PRISM end-to-end');
    await expect(page.getByTestId('workflow-current-prism-e2e')).toBeVisible();

    // One line, "best for" and the source link of a template.
    const stripe = page.getByTestId('workflow-item-stripe-minions');
    await expect(stripe).toContainText('One agent run per ticket');
    await expect(stripe).toContainText('Best for:');
    await expect(page.getByTestId('workflow-source-stripe-minions')).toHaveAttribute(
      'href',
      /stripe\.dev/,
    );

    // The preview is a vertical list of steps with where a failure goes.
    await stripe.click();
    const diagram = page.getByTestId('workflow-diagram-stripe-minions');
    await expect(diagram.getByTestId('workflow-diagram-step-implement')).toBeVisible();
    await expect(diagram.getByTestId('workflow-diagram-step-ci')).toContainText(
      'after 2 failed round(s): a person decides',
    );
    await expect(diagram.getByTestId('workflow-diagram-step-fix_ci')).toContainText('Repair step');
    await expect(diagram.getByTestId('workflow-diagram-step-review')).toContainText('Rejected');
    await expect(page.getByTestId('workflow-attribution')).toContainText('Adapted for PRISM');

    // Apply.
    await page.getByTestId('workflow-apply-stripe-minions').click();
    await expect(page.getByTestId('workflow-notice')).toContainText('previous flow is saved');
    await expect(page.getByTestId('workflow-current-stripe-minions')).toBeVisible();
    await expect(page.getByTestId('workflow-apply-stripe-minions')).toBeDisabled();
    await expect(page.getByTestId('workflow-apply-prism-e2e')).toBeEnabled();

    // Save the current flow as a template of your own.
    await expect(page.getByTestId('workflow-save')).toBeDisabled();
    await page.getByTestId('workflow-save-name').fill('Our minions');
    await page.getByTestId('workflow-save').click();
    await expect(page.getByTestId('workflow-item-our-minions')).toContainText('Our minions');

    // Import and export.
    await page.getByTestId('workflow-import-path').fill('/tmp/some-template.zip');
    await page.getByTestId('workflow-import').click();
    await expect(page.getByTestId('workflow-item-imported-flow')).toBeVisible();
    await page.getByTestId('workflow-export-path-prism-e2e').fill('/tmp/prism-e2e.zip');
    await page.getByTestId('workflow-export-prism-e2e').click();
    await expect(page.getByTestId('workflow-notice')).toContainText('/tmp/prism-e2e.zip');
  });

  test('Apply is disabled while a run is active', async ({ page }) => {
    await page.getByTestId('run-control-resume').click();
    await expect(page.getByTestId('run-state-word')).toHaveText('Building');
    await page.getByTestId('activity-settings-btn').click();
    await gotoSection(page, 'flow');
    await expect(page.getByTestId('workflow-run-active')).toBeVisible();
    await expect(page.getByTestId('workflow-apply-spec-driven')).toBeDisabled();
    await expect(page.getByTestId('workflow-apply-stripe-minions')).toBeDisabled();
  });

  test('the wizard offers "How the work flows" with PRISM end-to-end as the default', async ({
    page,
  }) => {
    await page.keyboard.press('Control+k');
    await page.getByTestId('command-palette-input').fill('New project');
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('setup-wizard-modal')).toBeVisible();
    await passStart(page);
    await page.getByTestId('wizard-project-name').fill('Recipe Box');
    await page.getByTestId('wizard-next-btn').click();
    await openSection(page, 'wizard-advanced-toggle');

    const select = page.getByTestId('wizard-workflow-select');
    await expect(select).toContainText('PRISM end-to-end');
    await expect(page.getByTestId('wizard-workflow-description')).toContainText(
      'end-to-end tests',
    );
    await expect(page.getByTestId('wizard-test-strategy-e2e_only')).toBeChecked();

    // Another flow shows its one-liner and steps, and the test-first question goes away.
    await select.click();
    await page.getByTestId('wizard-workflow-option-stripe-minions').click();
    await expect(page.getByTestId('wizard-workflow-description')).toContainText(
      'One agent run per ticket',
    );
    await expect(
      page.getByTestId('wizard-workflow-diagram-stripe-minions').getByTestId(
        'wizard-workflow-diagram-step-lint',
      ),
    ).toBeVisible();
    await expect(page.getByTestId('wizard-test-strategy')).toHaveCount(0);

    // The two PRISM flows stay linked with the test-first question.
    await select.click();
    await page.getByTestId('wizard-workflow-option-prism-tdd').click();
    await expect(page.getByTestId('wizard-test-strategy-tdd')).toBeChecked();
    await page.getByTestId('wizard-test-strategy-e2e_only').check();
    await expect(select).toContainText('PRISM end-to-end');
  });
});
