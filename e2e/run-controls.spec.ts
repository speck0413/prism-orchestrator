import { expect, test } from '@playwright/test';

test.describe('Run controls and status line', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
  });

  test('labelled Pause / Stop now / Resume with a status line, and a confirmation before stopping', async ({
    page,
  }) => {
    const status = page.getByTestId('run-control-status');
    const pause = page.getByTestId('run-control-pause');
    const stop = page.getByTestId('run-control-stop');
    const resume = page.getByTestId('run-control-resume');

    // The three unlabelled icons are gone from the command bar; the controls are labelled.
    await expect(page.getByTestId('facet-command-bar').getByLabel('Pause execution run')).toHaveCount(0);
    await expect(pause).toHaveText(/Pause/);
    await expect(stop).toHaveText('Stop now');
    await expect(status).toHaveText(/Not started|Blocked|Paused/);
    await expect(pause).toBeDisabled();
    await expect(stop).toBeDisabled();

    await resume.click();
    await expect(status).toContainText(/Running · \d+ agents? working/);
    await expect(pause).toBeEnabled();
    await expect(stop).toBeEnabled();
    await expect(resume).toBeDisabled();

    // Stop now asks first and explains what happens to the steps in progress.
    await stop.click();
    await expect(page.getByTestId('run-stop-dialog')).toContainText('redone when you resume');
    await page.getByTestId('run-stop-cancel').click();
    await expect(status).toContainText('Running');

    await stop.click();
    await page.getByTestId('run-stop-confirm').click();
    await expect(status).toHaveText('Stopped');
    await expect(resume).toBeEnabled();
    await expect(stop).toBeDisabled();

    await resume.click();
    await expect(status).toContainText('Running');
    await pause.click();
    await expect(status).toHaveText(/Paused|Pausing/);
  });
});

test.describe('Release acceptance line', () => {
  test('shows the round, the works-for-user percent and the issue counts next to the run status', async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/?preview=acceptance');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    const line = page.getByTestId('run-acceptance');
    await expect(line).toBeVisible();
    await expect(line).toHaveText(
      'Acceptance round 2 · 70% works for a user · 1 critical / 2 major / 1 minor',
    );
    await expect(line).toHaveAttribute('data-phase', 'fixing');
  });

  test('is absent before any acceptance round', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await expect(page.getByTestId('run-control-status')).toBeVisible();
    await expect(page.getByTestId('run-acceptance')).toHaveCount(0);
  });
});

