import { expect, test } from '@playwright/test';
import { openProjects } from './ribbon-nav';
import { gotoSection } from './settings-nav';
import { passStart, toReview } from './wizard-nav';

// The run's spending cap in the browser preview: Settings field and Unlimited switch, the
// planner's proposal on the wizard's review step (approve, edit, unlimited) and the one-click raise
// on the pause card (`?preview=spendcap`). The real commands are covered by the Rust tests.
test.describe('PRISM spending cap', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
  });

  /** The page's one Save, from the floating bar. */
  async function saveSettings(page: import('@playwright/test').Page) {
    await page.getByTestId('settings-save-all-btn').click();
    await expect(page.getByTestId('settings-saved-badge')).toBeVisible();
  }

  async function openAutomationSettings(page: import('@playwright/test').Page) {
    await page.keyboard.press('Control+k');
    await page.getByTestId('command-palette-input').fill('Open Settings');
    await page.keyboard.press('Enter');
    await gotoSection(page, 'spending');
    await expect(page.getByTestId('settings-section-automation')).toBeVisible();
  }

  test('Settings: the cap starts as "not set", saves an amount, then Unlimited, and shows spend', async ({
    page,
  }) => {
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    await openAutomationSettings(page);
    await expect(page.getByTestId('settings-run-cap-state')).toContainText('Not set');
    await expect(page.getByTestId('settings-run-cap')).toHaveValue('');
    await expect(page.getByTestId('settings-run-cap-spent')).toContainText('Spent so far: $');

    // An invalid amount says so next to the field and changes nothing.
    await page.getByTestId('settings-run-cap').fill('0');
    await expect(page.getByTestId('settings-run-cap-field-error')).toBeVisible();
    await expect(page.getByTestId('settings-unsaved-bar')).toHaveCount(0);
    // A valid one is a draft until Save: the line "Now" still shows what is saved.
    await page.getByTestId('settings-run-cap').fill('25');
    await expect(page.getByTestId('settings-run-cap-field-error')).toHaveCount(0);
    await expect(page.getByTestId('settings-unsaved-bar')).toBeVisible();
    await expect(page.getByTestId('settings-run-cap-state')).toContainText('Not set');
    await saveSettings(page);
    await expect(page.getByTestId('settings-run-cap-state')).toContainText('$25 for the whole run');

    // No limit writes -1 (shown as "Unlimited") and disables the amount.
    await page.getByTestId('settings-run-cap-unlimited').check();
    await expect(page.getByTestId('settings-run-cap')).toBeDisabled();
    await saveSettings(page);
    await expect(page.getByTestId('settings-run-cap-state')).toContainText('Unlimited');

    // Back to an amount.
    await page.getByTestId('settings-run-cap-unlimited').uncheck();
    await page.getByTestId('settings-run-cap').fill('12.5');
    await saveSettings(page);
    await expect(page.getByTestId('settings-run-cap-state')).toContainText('$12.50');

    // The saved value is still there after leaving Settings and coming back.
    await page.keyboard.press('Control+k');
    await page.getByTestId('command-palette-input').fill('Open Settings');
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('settings-run-cap')).toHaveValue('12.5');
  });

  async function reachReview(page: import('@playwright/test').Page) {
    await page.goto('/');
    await openProjects(page);
    await page.getByTestId('home-new-project-btn').click();
    await passStart(page);
    await page.getByTestId('wizard-project-name').fill('Recipe Box');
    await page.getByTestId('wizard-q2-workflows').fill('Save a recipe, search recipes');
    await page.getByTestId('wizard-next-btn').click();
    await page.getByTestId('wizard-next-btn').click();
    await toReview(page);
    await expect(page.getByTestId('plan-budget-proposal')).toBeVisible();
  }

  test('Wizard review: the suggested limit is preselected with its reason; another amount or no limit can be chosen', async ({
    page,
  }) => {
    await reachReview(page);
    await expect(page.getByTestId('plan-cap-suggested')).toBeChecked();
    await expect(page.getByTestId('plan-budget-proposal')).toContainText('Stop and ask me at $40');
    await expect(page.getByTestId('plan-budget-proposal')).toContainText('(suggested)');
    await expect(page.getByTestId('plan-budget-rationale')).toContainText('OCR runtime');
    await expect(page.getByTestId('wizard-stat-cost')).toHaveText('$28 to $64');
    await expect(page.getByTestId('plan-budget-approved')).toContainText('stops and asks you at $40');
    await expect(page.getByTestId('plan-budget-amount')).toHaveCount(0);

    // A different amount; an unreadable one keeps the primary button off.
    await page.getByTestId('plan-cap-other').check();
    await expect(page.getByTestId('plan-budget-amount')).toHaveValue('40');
    await page.getByTestId('plan-budget-amount').fill('55');
    await expect(page.getByTestId('plan-budget-approved')).toContainText('$55');
    await page.getByTestId('plan-budget-amount').fill('abc');
    await expect(page.getByTestId('plan-budget-approved')).toContainText('Type an amount');
    await expect(page.getByTestId('wizard-create-btn')).toBeDisabled();
    await page.getByTestId('plan-budget-amount').fill('55');
    await expect(page.getByTestId('wizard-create-btn')).toBeEnabled();

    // No limit is an option too.
    await page.getByTestId('plan-cap-none').check();
    await expect(page.getByTestId('plan-budget-amount')).toHaveCount(0);
    await expect(page.getByTestId('plan-budget-approved')).toContainText('No spending limit');
  });

  test("The limit chosen on the review becomes the new project's limit in Settings", async ({ page }) => {
    // The suggestion stands when nothing is changed.
    await reachReview(page);
    await page.getByTestId('wizard-create-btn').click();
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);
    await openAutomationSettings(page);
    await expect(page.getByTestId('settings-run-cap')).toHaveValue('40');
    // The planner's proposal stays available in Settings.
    await expect(page.getByTestId('settings-budget-proposal')).toContainText('Proposed spending cap: $40');

    // Another amount.
    await reachReview(page);
    await page.getByTestId('plan-cap-other').check();
    await page.getByTestId('plan-budget-amount').fill('33');
    await page.getByTestId('wizard-create-btn').click();
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);
    await openAutomationSettings(page);
    await expect(page.getByTestId('settings-run-cap')).toHaveValue('33');
  });

  test('Pause card: "Raise cap" is one click; requests wait for Approve, Edit or Decline', async ({
    page,
  }) => {
    await page.goto('/?preview=spendcap');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    await expect(page.getByTestId('run-state-word')).toHaveText('Waiting for you');
    await expect(page.getByTestId('run-now')).toContainText('The spending cap was reached');
    await page.getByTestId('run-primary').getByRole('button').click();
    await expect(page.getByTestId('run-spend-cap-text')).toContainText('Spent $10.40 of $10');
    // The proposal's high end ($64) is larger than spent x 1.25 ($13).
    await expect(page.getByTestId('run-spend-cap-raise')).toHaveText('Raise cap to $64');
    await page.getByTestId('run-spend-cap-raise').click();
    await expect(page.getByTestId('run-spend-cap-raised')).toContainText('Cap raised to $64');

    await openAutomationSettings(page);
    await expect(page.getByTestId('settings-run-cap')).toHaveValue('64');

    // An agent's request: nothing changed until approved; Edit changes the amount first.
    await expect(page.getByTestId('budget-request-BR-1')).toContainText('implement asks for a cap of $30');
    await expect(page.getByTestId('budget-request-BR-1')).toContainText('Nothing changes until you approve');
    await expect(page.getByTestId('settings-run-cap')).toHaveValue('64');
    await page.getByTestId('budget-request-amount-BR-1').fill('80');
    await page.getByTestId('budget-request-approve-BR-1').click();
    await expect(page.getByTestId('settings-run-cap')).toHaveValue('80');
    await expect(page.getByTestId('budget-request-BR-1')).toHaveCount(0);
  });

  test('A declined request leaves the cap alone', async ({ page }) => {
    await page.goto('/?preview=spendcap');
    await openAutomationSettings(page);
    await expect(page.getByTestId('settings-run-cap')).toHaveValue('10');
    await page.getByTestId('budget-request-decline-BR-1').click();
    await expect(page.getByTestId('budget-request-BR-1')).toHaveCount(0);
    await expect(page.getByTestId('settings-run-cap')).toHaveValue('10');
  });

  // --- model prices and the cost tracking switch ---------------------------------------------

  test('Settings: the price source picker, last refresh time and the roles price table', async ({
    page,
  }) => {
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    await openAutomationSettings(page);
    await expect(page.getByTestId('settings-pricing-source')).toHaveValue('models.dev');
    // The cached table is shown at once and refreshed when due: fetched now, with prices.
    await expect(page.getByTestId('settings-pricing-fetched')).toContainText('Fetched just now');
    await expect(page.getByTestId('pricing-input-planner')).toHaveText('$4');
    await expect(page.getByTestId('pricing-output-planner')).toHaveText('$20');
    await expect(page.getByTestId('pricing-row-implement')).toContainText('claude-haiku');
    // The kinds of work are named as in "Who does what".
    await expect(page.getByTestId('pricing-row-planner')).toContainText('Planning');
    await expect(page.getByTestId('pricing-row-implement')).toContainText('Building');

    // A custom URL source needs a URL.
    await page.getByTestId('settings-pricing-source').selectOption('url');
    // Without an address the page says so next to the field and Save refuses.
    await expect(page.getByTestId('settings-pricing-field-error')).toContainText('needs a URL');
    await page.getByTestId('settings-save-all-btn').click();
    await expect(page.getByTestId('settings-bar-error')).toContainText('needs a URL');
    await page.getByTestId('settings-pricing-url').fill('https://example.test/prices.json');
    await expect(page.getByTestId('settings-pricing-field-error')).toHaveCount(0);
    await saveSettings(page);
    await expect(page.getByTestId('settings-pricing-source')).toHaveValue('url');

    // AWS without the CLI says so and falls back.
    await page.getByTestId('settings-pricing-source').selectOption('aws');
    await saveSettings(page);
    await expect(page.getByTestId('settings-pricing-note')).toContainText("Couldn't read AWS prices; using estimates");

    // `none` and `file`: no online source, no refresh, no prices (the built-in averages stand in).
    await page.getByTestId('settings-pricing-source').selectOption('none');
    await saveSettings(page);
    await expect(page.getByTestId('settings-pricing-fetched')).toContainText('No online source');
    await expect(page.getByTestId('settings-pricing-refresh')).toBeDisabled();
    await expect(page.getByTestId('pricing-none-planner')).toContainText('no price');
    await page.getByTestId('settings-pricing-source').selectOption('file');
    await saveSettings(page);
    await expect(page.getByTestId('settings-pricing-refresh')).toBeDisabled();

    // Back to models.dev and a manual refresh (an action: it needs no Save).
    await page.getByTestId('settings-pricing-source').selectOption('models.dev');
    await saveSettings(page);
    await expect(page.getByTestId('settings-pricing-refresh')).toBeEnabled();
    await page.getByTestId('settings-pricing-refresh').click();
    await expect(page.getByTestId('settings-pricing-fetched')).toContainText('Fetched just now');
    await expect(page.getByTestId('pricing-output-planner')).toHaveText('$20');
  });

  test('Settings: one switch turns cost tracking and limits off and back on, keeping the cap', async ({
    page,
  }) => {
    await page.goto('/?preview=phase4');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    // On: cost is shown in the status bar and the usage panel, with a projection.
    await expect(page.getByTestId('status-usage-summary')).toContainText(/^\$\d/);
    await page.getByTestId('status-usage-summary').click();
    await expect(page.getByTestId('usage-total')).toContainText('Cost so far: $');
    await expect(page.getByTestId('usage-projection')).toContainText('Still to come');
    await page.keyboard.press('Escape');

    await openAutomationSettings(page);
    await page.getByTestId('settings-run-cap').fill('25');
    await saveSettings(page);
    await expect(page.getByTestId('settings-run-cap-state')).toContainText('$25');
    await expect(page.getByTestId('settings-cost-tracking')).toBeChecked();
    await expect(page.getByTestId('settings-pricing')).toBeVisible();

    await page.getByTestId('settings-cost-tracking').uncheck();
    await expect(page.getByTestId('settings-cost-tracking-help')).toContainText('Off:');
    for (const gone of ['settings-run-cap', 'settings-pricing', 'settings-budget-proposal']) {
      await expect(page.getByTestId(gone)).toHaveCount(0);
    }
    // Nothing changes until Save: the status bar still shows money.
    await expect(page.getByTestId('status-usage-summary')).toContainText(/^\$\d/);
    await saveSettings(page);

    // Off: no money anywhere, tokens still counted.
    await expect(page.getByTestId('status-usage-summary')).not.toContainText('$');
    await expect(page.getByTestId('status-usage-summary')).toContainText('tokens');
    await page.getByTestId('status-usage-summary').click();
    await expect(page.getByTestId('usage-total')).not.toContainText('Cost so far');
    await expect(page.getByTestId('usage-projection')).toHaveCount(0);
    await expect(page.locator('[data-testid^="usage-cost-"]')).toHaveCount(0);
    await page.keyboard.press('Escape');

    // On again: the history and the cap are back.
    await openAutomationSettings(page);
    await page.getByTestId('settings-cost-tracking').check();
    await saveSettings(page);
    await expect(page.getByTestId('settings-run-cap')).toHaveValue('25');
    await expect(page.getByTestId('settings-pricing')).toBeVisible();
    await expect(page.getByTestId('status-usage-summary')).toContainText(/^\$\d/);
  });

  test('With cost tracking off a reached cap is not shown, and the wizard has no budget card', async ({
    page,
  }) => {
    await page.goto('/?preview=spendcap');
    await page.getByTestId('ribbon-bell').click();
    await expect(page.getByTestId('run-spend-cap-text')).toBeVisible();
    await openAutomationSettings(page);
    await expect(page.getByTestId('budget-request-BR-1')).toBeVisible();
    await page.getByTestId('settings-cost-tracking').uncheck();
    await expect(page.getByTestId('budget-request-BR-1')).toHaveCount(0);
    await saveSettings(page);
    // Leave Settings for the board: no cap card.
    await openProjects(page);
    await expect(page.getByTestId('run-spend-cap')).toHaveCount(0);

    // The wizard's review step has no proposal to approve.
    await page.getByTestId('home-new-project-btn').click();
    await passStart(page);
    await page.getByTestId('wizard-project-name').fill('Recipe Box');
    await page.getByTestId('wizard-q2-workflows').fill('Save a recipe, search recipes');
    await page.getByTestId('wizard-next-btn').click();
    await page.getByTestId('wizard-next-btn').click();
    await toReview(page);
    await expect(page.getByTestId('wizard-create-btn')).toBeVisible();
    await expect(page.getByTestId('plan-budget-proposal')).toHaveCount(0);
  });
});
