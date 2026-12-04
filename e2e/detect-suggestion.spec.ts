import { expect, test, type Page } from '@playwright/test';
import { openProjects } from './ribbon-nav';

// "What to do next": the flow suggested from what the folder holds. The browser preview stands in
// for the scan (`previewDetection` in prismClient.ts picks the case from the folder name); the real
// detection and the real app are covered by the Rust tests and UAT-U07.
test.describe('Suggested flow for an imported folder', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
  });

  async function scan(page: Page, folder: string) {
    await page.goto('/');
    await openProjects(page);
    await page.getByTestId('home-import-project-btn').click();
    await expect(page.getByTestId('setup-wizard-stepper')).toContainText('What to do next');
    await page.getByTestId('wizard-workspace-root').fill(folder);
    await page.getByTestId('wizard-import-scan-btn').click();
    await expect(page.getByTestId('wizard-import-found')).toBeVisible();
  }

  test('recommended: a clear kind says what it looks like and offers one click to use the flow', async ({ page }) => {
    await scan(page, '/work/notes-app');
    const card = page.getByTestId('wizard-detect');
    await expect(card).toHaveAttribute('data-mode', 'use');
    await expect(card).toHaveAttribute('data-confidence', 'high');
    const line = page.getByTestId('wizard-detect-line');
    await expect(line).toContainText('This looks like a web app project (');
    await expect(line).toContainText('a web framework or bundler (react)');
    await expect(line).toContainText('Suggested flow:');
    await expect(line).toContainText('(prism-e2e)');
    await expect(page.getByTestId('wizard-detect-runner-up')).toHaveCount(0);
    await expect(page.getByTestId('wizard-detect-candidates')).toHaveCount(0);
    await page.getByTestId('wizard-detect-use').click();
    await expect(page.getByTestId('wizard-detect-used')).toContainText('Using');
    await expect(page.getByTestId('wizard-detect-use')).toHaveCount(0);
    // The wizard goes on as before.
    await expect(page.getByTestId('wizard-project-name')).toHaveValue('notes-app');
  });

  test('preselected: a likely kind is shown with its runner-up, and Use switches the flow', async ({ page }) => {
    await scan(page, '/work/detect-medium');
    const card = page.getByTestId('wizard-detect');
    await expect(card).toHaveAttribute('data-confidence', 'medium');
    await expect(page.getByTestId('wizard-detect-line')).toContainText('This looks like a library project (');
    await expect(page.getByTestId('wizard-detect-line')).toContainText('(prism-tdd)');
    await expect(page.getByTestId('wizard-detect-runner-up')).toContainText('could also be a command-line project');
    await page.getByTestId('wizard-detect-use').click();
    await expect(page.getByTestId('wizard-detect-used')).toBeVisible();
    // Change opens the list of flows, with the used one selected.
    await page.getByTestId('wizard-detect-change').click();
    await expect(page.getByTestId('wizard-detect-flow')).toContainText('test');
    await page.getByTestId('wizard-detect-flow').click();
    await page.getByTestId('wizard-detect-flow-prism-e2e').click();
    await expect(page.getByTestId('wizard-detect-used')).toHaveCount(0);
  });

  test('ask: an unclear kind lists the best guesses with reasons and chooses nothing', async ({ page }) => {
    await scan(page, '/work/detect-ask');
    const card = page.getByTestId('wizard-detect');
    await expect(card).toHaveAttribute('data-mode', 'ask');
    await expect(page.getByTestId('wizard-detect-line')).toContainText('cannot tell what kind of project');
    await expect(page.getByTestId('wizard-detect-candidate-web_app')).toContainText('a web framework or bundler (react)');
    await expect(page.getByTestId('wizard-detect-candidate-cli')).toContainText('"bin" entry');
    await expect(page.getByTestId('wizard-detect-use')).toHaveCount(0);
    await expect(page.getByTestId('wizard-detect-flow')).toBeVisible();
  });

  test('pack missing: the flow needs a pack that is not installed, so it says so and continues with the default', async ({
    page,
  }) => {
    await scan(page, '/work/detect-pack');
    const card = page.getByTestId('wizard-detect');
    await expect(card).toHaveAttribute('data-mode', 'blocked');
    await expect(page.getByTestId('wizard-detect-line')).toContainText('This looks like an RTL (SystemVerilog) project (');
    const blocked = page.getByTestId('wizard-detect-blocked');
    await expect(blocked).toContainText('the sv pack is not installed');
    await expect(blocked).toContainText('continue with the default flow');
    await expect(page.getByTestId('wizard-detect-use')).toHaveCount(0);
    // The wizard still goes on, with the default flow.
    await page.getByTestId('wizard-detect-change').click();
    await expect(page.getByTestId('wizard-detect-flow')).toContainText('PRISM end-to-end');
    await expect(page.getByTestId('wizard-project-name')).toHaveValue('detect-pack');
  });

  test('an unknown kind shows no suggestion', async ({ page }) => {
    await scan(page, '/work/detect-unknown');
    await expect(page.getByTestId('wizard-detect')).toHaveCount(0);
  });
});
