import { expect, test } from '@playwright/test';

// The run controls live in the run header (see run-header.spec.ts for every state). This file
// keeps the end-to-end flow through the labelled controls and the old test ids.
test.describe('Run controls in the run header', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/?preview=notstarted');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
  });

  test('Start building, Pause, Resume, and a confirmation before Stop now', async ({ page }) => {
    const word = page.getByTestId('run-state-word');
    const primary = page.getByTestId('run-primary');

    // The old command-bar icons are gone; the one primary button is labelled.
    await expect(page.getByTestId('facet-ribbon').getByLabel('Pause execution run')).toHaveCount(0);
    await expect(word).toHaveText('Not started');
    await expect(page.getByTestId('run-control-resume')).toHaveText('Start building');

    await page.getByTestId('run-control-resume').click();
    await expect(word).toHaveText('Building');
    await expect(page.getByTestId('run-state-sub')).toHaveText(/\d+ agents? working/);
    await expect(primary).toHaveText('Pause');

    // Stop now asks first and explains what happens to the steps in progress.
    await page.getByTestId('run-more').click();
    await page.getByTestId('run-control-stop').click();
    await expect(page.getByTestId('run-stop-dialog')).toContainText('redone when you resume');
    await page.getByTestId('run-stop-cancel').click();
    await expect(word).toHaveText('Building');

    await page.getByTestId('run-more').click();
    await page.getByTestId('run-control-stop').click();
    await page.getByTestId('run-stop-confirm').click();
    await expect(word).toHaveText('Paused');
    await expect(page.getByTestId('run-state-sub')).toHaveText('Stopped by you');
    await expect(primary).toHaveText('Resume');

    await page.getByTestId('run-control-resume').click();
    await expect(word).toHaveText('Building');
    await page.getByTestId('run-control-pause').click();
    await expect(word).toHaveText('Paused');
  });
});

test.describe('Release acceptance line', () => {
  test('shows the round, the works-for-user percent and the serious problems in plain words', async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/?preview=acceptance');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    const line = page.getByTestId('run-acceptance');
    await expect(line).toBeVisible();
    await expect(line).toHaveText('Final try-out, round 2 · 70% works · 3 serious problems');
  });

  test('is absent before any acceptance round', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await expect(page.getByTestId('run-state-word')).toBeVisible();
    await expect(page.getByTestId('run-acceptance')).toHaveCount(0);
  });
});
