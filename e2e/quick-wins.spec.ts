import { expect, test, type Page } from '@playwright/test';
import { openProjects } from './ribbon-nav';
import { gotoSection } from './settings-nav';
import { passStart, toReview } from './wizard-nav';

// Create starts the build by default, the checkbox skips it, long actions show a busy button, the
// first paint shows a loader, and the preview's model list is Claude only.
async function reachReview(page: Page) {
  await page.goto('/');
  await expect(page.getByTestId('facet-shell')).toBeVisible();
  await openProjects(page);
  await page.getByTestId('home-new-project-btn').click();
  await passStart(page);
  await page.getByTestId('wizard-project-name').fill('Recipe Box');
  await page.getByTestId('wizard-q2-workflows').fill('Save a recipe, search recipes');
  await page.getByTestId('wizard-next-btn').click();
  await page.getByTestId('wizard-next-btn').click();
  await page.getByTestId('wizard-generate-spec-btn').click();
  await toReview(page);
  await expect(page.getByTestId('wizard-create-btn')).toBeEnabled();
}

test.describe('Quick wins', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
  });

  test('Create starts the build by default', async ({ page }) => {
    await reachReview(page);
    await expect(page.getByTestId('wizard-create-btn')).toHaveText('Create and start building');
    await expect(page.getByTestId('wizard-just-create-checkbox')).not.toBeChecked();
    await page.getByTestId('wizard-create-btn').click();
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);
    await expect(page.getByTestId('run-state-word')).not.toHaveAttribute(
      'data-state',
      'notstarted',
    );
  });

  test('"Just create it" leaves the project not started', async ({ page }) => {
    await reachReview(page);
    await page.getByTestId('wizard-just-create-checkbox').check();
    await expect(page.getByTestId('wizard-create-btn')).toHaveText('Create project');
    await page.getByTestId('wizard-create-btn').click();
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);
    await expect(page.getByTestId('run-state-word')).toHaveAttribute('data-state', 'notstarted');
    await expect(page.getByTestId('run-control-resume')).toHaveText('Start building');
  });

  test('Buttons show a spinner, are disabled and change their label while busy', async ({
    page,
  }) => {
    await page.addInitScript(() => {
      (window as unknown as { __PRISM_PREVIEW_DELAY_MS: number }).__PRISM_PREVIEW_DELAY_MS = 1200;
    });
    // First paint: a loader while the first snapshot loads.
    await page.goto('/');
    await expect(page.getByTestId('app-loading')).toBeVisible();
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    await expect(page.getByTestId('app-loading')).toHaveCount(0);

    // Save configuration and Refresh models in Settings.
    await page.getByTestId('activity-settings-btn').click();
    const refresh = page.getByTestId('settings-refresh-models-btn');
    await refresh.click();
    await expect(refresh).toBeDisabled();
    await expect(refresh).toContainText('Refreshing…');
    await expect(refresh.getByTestId('busy-spinner')).toBeVisible();
    await expect(refresh).toContainText('Refresh models');
    // Save is on the floating bar, which shows once something changed.
    await gotoSection(page, 'spending');
    await page.getByTestId('settings-run-cap').fill('20');
    const save = page.getByTestId('settings-save-all-btn');
    await save.click();
    await expect(save).toBeDisabled();
    await expect(save).toContainText('Saving…');
    await expect(save.getByTestId('busy-spinner')).toBeVisible();
    await expect(page.getByTestId('settings-saved-badge')).toBeVisible();
    await expect(save).toHaveCount(0);
    await page.getByRole('button', { name: 'Close' }).click();

    // Plan generation and Create.
    await openProjects(page);
    await page.getByTestId('home-new-project-btn').click();
    await passStart(page);
    await page.getByTestId('wizard-project-name').fill('Recipe Box');
    await page.getByTestId('wizard-q2-workflows').fill('Save a recipe, search recipes');
    await page.getByTestId('wizard-next-btn').click();
    await page.getByTestId('wizard-next-btn').click();
    await page.getByTestId('wizard-generate-spec-btn').click();
    await toReview(page);
    const create = page.getByTestId('wizard-create-btn');
    await expect(create).toBeEnabled();
    await create.click();
    await expect(create).toBeDisabled();
    await expect(create).toContainText('Creating and starting…');
    await expect(create.getByTestId('busy-spinner')).toBeVisible();
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);

    // Pause shows its busy state while the pause request is in flight.
    const pause = page.getByTestId('run-control-pause');
    await expect(pause).toBeEnabled();
    await pause.click();
    await expect(pause).toContainText('Pausing…');
    await expect(pause.getByTestId('busy-spinner')).toBeVisible();
  });

  test('The preview model list is Claude only', async ({ page }) => {
    await page.goto('/');
    await page.getByTestId('activity-settings-btn').click();
    await page.getByTestId('settings-refresh-models-btn').click();
    await gotoSection(page, 'advanced');
    const section = page.getByTestId('settings-section-models');
    await expect(section).toBeVisible();
    await expect(section).toContainText('claude-haiku-5-5');
    await expect(section).toContainText('claude-opus-5-5');
    await expect(section).not.toContainText('gemini');
    // (the demo project's own Tailnet endpoint is a configured choice, so it may be listed)
    await expect(section).not.toContainText('qwen');
  });
});
