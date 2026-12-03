import { expect, test, type Page } from '@playwright/test';
import { openProjects } from './ribbon-nav';
import { openSection, toSetup } from './wizard-nav';

// First-run experience in the browser preview: a folder with no project, a damaged project, and the
// size of the setup wizard on a big screen and at the smallest window.
async function openFolder(page: Page, path: string) {
  await page.goto('/');
  await expect(page.getByTestId('facet-shell')).toBeVisible();
  await openProjects(page);
  await page.getByTestId('home-open-folder-input').fill(path);
  await page.getByTestId('home-open-folder-btn').click();
}

test.describe('First run: empty folder, damaged project, wizard size', () => {
  test('a folder with no project shows a friendly empty state, not a raw error', async ({ page }) => {
    await page.setViewportSize({ width: 1920, height: 1080 });
    await openFolder(page, '/home/demo/no-project');
    await expect(page.getByTestId('empty-workspace-state')).toBeVisible();
    await expect(page.getByTestId('empty-workspace-state')).toContainText('no project yet');
    // The ribbon never says "Loading workspace" for a folder that simply has no project.
    await expect(page.getByTestId('project-switcher-name')).toHaveText('No project open');
    await expect(page.getByTestId('facet-ribbon')).not.toContainText('Loading workspace');
    await expect(page.locator('body')).not.toContainText('Failed to load ticket DAG');
    await expect(page.locator('body')).not.toContainText('os error 2');
    await expect(page.getByTestId('facet-status-bar')).toContainText('AI tool: Claude Code');

    // Start here: the wizard opens with this folder and the Claude-first defaults.
    await page.getByTestId('empty-workspace-new-project-btn').click();
    await expect(page.getByTestId('setup-wizard-modal')).toBeVisible();
    await expect(page.getByTestId('wizard-workspace-root')).toHaveValue('/home/demo/no-project');
    await page.getByTestId('wizard-project-name').fill('Recipe Box');
    await expect(page.getByTestId('wizard-workspace-root')).toHaveValue('/home/demo/no-project');

    const box = await page.getByTestId('setup-wizard-modal').boundingBox();
    // 860 px wide (4.1), as tall as the window allows.
    expect(box!.width).toBeGreaterThanOrEqual(840);
    expect(box!.width).toBeLessThanOrEqual(860);
    expect(box!.height).toBeGreaterThanOrEqual(700);
  });

  test('wizard defaults are Claude with the stronger and faster Claude models', async ({ page }) => {
    await page.setViewportSize({ width: 1920, height: 1080 });
    await openFolder(page, '/home/demo/no-project');
    await page.getByTestId('empty-workspace-new-project-btn').click();
    await page.getByTestId('wizard-project-name').fill('Recipe Box');
    await toSetup(page);
    await expect(page.getByTestId('wizard-setup-sentence')).toContainText('Sonnet 5.5 plans and reviews, Haiku 5.5 writes the code, using Claude Code');
    await openSection(page, 'wizard-who-toggle');
    await expect(page.getByTestId('wizard-planning-model-select')).toHaveAttribute('data-model', 'claude-sonnet-5-5');
    await expect(page.getByTestId('wizard-planning-model-select')).toContainText('Sonnet 5.5 · via Claude Code');
    await expect(page.getByTestId('wizard-execution-model-select')).toHaveAttribute('data-model', 'claude-haiku-5-5');
    await openSection(page, 'wizard-advanced-toggle');
    await expect(page.getByTestId('wizard-harness-select')).toContainText('Claude Code');
  });

  test('"Open another folder" leads to the folder picker', async ({ page }) => {
    await openFolder(page, '/home/demo/no-project');
    await page.getByTestId('empty-workspace-open-btn').click();
    await expect(page.getByTestId('home-open-folder-input')).toBeVisible();
  });

  test('a damaged project is reported in plain words with details tucked away', async ({ page }) => {
    await openFolder(page, '/home/demo/broken-project');
    await expect(page.getByTestId('empty-workspace-state')).toHaveCount(0);
    await expect(page.getByTestId('workspace-error')).toContainText('could not open this project');
    await expect(page.getByTestId('workspace-error-details')).toHaveCount(0);
    await page.getByTestId('workspace-error-details-toggle').click();
    await expect(page.getByTestId('workspace-error-details')).toContainText('tickets-dag.json');
    await expect(page.getByTestId('workspace-error-details')).toContainText('expected value');
  });

  test('the wizard fits at the 1024x640 minimum window', async ({ page }) => {
    await page.setViewportSize({ width: 1024, height: 640 });
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    await page.keyboard.press('Control+k');
    await page.getByTestId('command-palette-input').fill('New project');
    await page.keyboard.press('Enter');
    const modal = page.getByTestId('setup-wizard-modal');
    await expect(modal).toBeVisible();
    const box = await modal.boundingBox();
    expect(box!.x).toBeGreaterThanOrEqual(0);
    expect(box!.y).toBeGreaterThanOrEqual(0);
    expect(box!.x + box!.width).toBeLessThanOrEqual(1024);
    expect(box!.y + box!.height).toBeLessThanOrEqual(640);
    await expect(page.getByTestId('wizard-next-btn')).toBeInViewport();
  });
});
