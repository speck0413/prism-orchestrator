import { expect, test } from '@playwright/test';

// "New work is ready" is read from the plan, so it is right after a restart: some tickets done, the
// newest milestone's tickets all waiting, and no build under way. (`&newwork=1` is that project.)

test('a finished project with a new release waiting says so without any in-session marker', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto('/?preview=finished&newwork=1');
  await expect(page.getByTestId('run-header')).toBeVisible();
  await expect(page.getByTestId('run-state-word')).toHaveText('Not started');
  await expect(page.getByTestId('run-state-sub')).toHaveText('New work is ready');
  await expect(page.getByTestId('run-now')).toContainText('1 new ticket in v0.4.0');
  await expect(page.getByTestId('run-primary')).toHaveText('Start building');
});

test('a finished project with nothing new still says it is finished', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto('/?preview=finished');
  await expect(page.getByTestId('run-state-word')).toHaveText('Finished');
});
