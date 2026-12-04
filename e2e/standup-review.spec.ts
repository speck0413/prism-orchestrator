import { gotoSection } from './settings-nav';
import { expect, test } from '@playwright/test';
import { openView, assertChromeBudget } from './ribbon-nav';

test.describe('PRISM Automated Stand-Up Review Reels (Slice 5)', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
  });

  test('toggles opt-in Stand-Up Review settings, surfaces milestone review badges in Gantt & Matrix, and preserves <= 122 px chrome budget', async ({
    page,
  }) => {

    // 1. Open Settings dialog and configure opt-in Stand-Up Review Reels
    await page.getByTestId('activity-settings-btn').click();
    await expect(page.getByTestId('settings-dialog')).toBeVisible();
    await gotoSection(page, 'advanced');

    const enabledToggle = page.getByTestId('settings-standup-enabled-toggle');
    await expect(enabledToggle).not.toBeChecked();

    const engineInput = page.getByTestId('settings-standup-tts-engine');
    const voiceInput = page.getByTestId('settings-standup-tts-voice');
    const outputDirInput = page.getByTestId('settings-standup-output-dir');
    await expect(engineInput).toHaveValue('kokoro');
    await expect(voiceInput).toHaveValue('af_heart');
    await expect(outputDirInput).toHaveValue('.prism/reviews');

    // Toggle opt-in on and customize TTS voice + output dir
    await enabledToggle.click();
    await expect(enabledToggle).toBeChecked();
    await voiceInput.fill('af_bella');
    await outputDirInput.fill('.prism/reviews-custom');
    // No button of its own: the page's one Save writes it.
    await expect(page.getByTestId('settings-standup-save-btn')).toHaveCount(0);
    await page.getByTestId('settings-save-all-btn').click();
    await expect(page.getByTestId('settings-saved-badge')).toBeVisible();

    // Close and reopen Settings to confirm state persisted
    await page.getByRole('button', { name: 'Close' }).click();
    await expect(page.getByTestId('settings-dialog')).toHaveCount(0);

    await page.getByTestId('activity-settings-btn').click();
    await gotoSection(page, 'advanced');
    await expect(page.getByTestId('settings-standup-enabled-toggle')).toBeChecked();
    await expect(page.getByTestId('settings-standup-tts-voice')).toHaveValue('af_bella');
    await expect(page.getByTestId('settings-standup-output-dir')).toHaveValue(
      '.prism/reviews-custom',
    );
    await page.getByRole('button', { name: 'Close' }).click();

    // 2. Gantt view: completed milestone shows "Watch stand-up review", incomplete does not
    await openView(page, 'gantt');
    await expect(page.getByTestId('view-gantt')).toBeVisible();
    await assertChromeBudget(page);

    const ganttWatchBtn = page.getByTestId('gantt-watch-review-m1-core-viewer');
    await expect(ganttWatchBtn).toBeVisible();
    await expect(ganttWatchBtn).toContainText('Watch stand-up review');
    await expect(
      page.getByTestId('gantt-watch-review-m2-navigation-search'),
    ).toHaveCount(0);

    await ganttWatchBtn.click();
    const reviewDialog = page.getByTestId('standup-review-dialog');
    await expect(reviewDialog).toBeVisible();
    await expect(reviewDialog).toContainText('v0.1.0 Core PDF Viewer');
    await expect(reviewDialog).toContainText(
      '.prism/reviews/m1-core-viewer/standup-review.webm',
    );
    await expect(reviewDialog).toContainText('T01');
    await expect(reviewDialog).toContainText('T02');
    await expect(reviewDialog).toContainText('T03');
    await page.getByRole('button', { name: 'Close' }).click();
    await expect(reviewDialog).toHaveCount(0);

    // 3. Vertical Slices Matrix view: completed milestone shows "Watch stand-up review"
    await openView(page, 'matrix');
    await expect(page.getByTestId('view-matrix')).toBeVisible();
    await assertChromeBudget(page);

    const matrixWatchBtn = page.getByTestId('matrix-watch-review-m1-core-viewer');
    await expect(matrixWatchBtn).toBeVisible();
    await expect(matrixWatchBtn).toContainText('Watch stand-up review');
    await expect(
      page.getByTestId('matrix-watch-review-m2-navigation-search'),
    ).toHaveCount(0);

    await matrixWatchBtn.click();
    await expect(reviewDialog).toBeVisible();
    await expect(reviewDialog).toContainText('prism review generate m1-core-viewer');
    await page.getByRole('button', { name: 'Close' }).click();
    await assertChromeBudget(page);
  });
});
