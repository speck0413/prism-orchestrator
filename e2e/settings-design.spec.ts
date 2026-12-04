import { expect, test, type Page } from '@playwright/test';
import { gotoSection } from './settings-nav';

// Settings › How work flows › "How apps look": the guide agents follow for an app with a screen
// (`[design]`), the phone pass, and the guide opened in the editor. One draft, one Save.

async function openFlow(page: Page) {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.addInitScript(() => {
    (window as unknown as { __PRISM_PREVIEW_SEED_FILES: Record<string, string> }).__PRISM_PREVIEW_SEED_FILES = {
      'docs/design-system.md': '# Our design system\n\nRound corners everywhere.\n',
      'docs/notes.md': '# Notes\n',
    };
  });
  await page.goto('/');
  await expect(page.getByTestId('facet-shell')).toBeVisible();
  await page.getByTestId('activity-settings-btn').click();
  await expect(page.getByTestId('settings-view')).toBeVisible();
  await gotoSection(page, 'flow');
  await expect(page.getByTestId('settings-section-design')).toBeVisible();
}

const bar = (page: Page) => page.getByTestId('settings-unsaved-bar');

test('the card offers PRISM, None and your own guide; PRISM and the phone pass are the defaults', async ({ page }) => {
  await openFlow(page);
  const card = page.getByTestId('settings-section-design');
  await expect(card.getByRole('heading', { name: 'How apps look' })).toBeVisible();
  await expect(page.getByTestId('settings-design-prism')).toBeChecked();
  await expect(page.getByTestId('settings-design-none')).not.toBeChecked();
  await expect(page.getByTestId('settings-design-custom')).not.toBeChecked();
  await expect(page.getByTestId('settings-design-phone')).toBeChecked();
  await expect(page.getByTestId('settings-design-path')).toHaveCount(0);
  await expect(bar(page)).toHaveCount(0);
});

test('a path is checked as it is typed: relative, inside the project, ending in .md; Save waits for a good one', async ({ page }) => {
  await openFlow(page);
  await page.getByTestId('settings-design-custom').check();
  const path = page.getByTestId('settings-design-path');
  const help = page.getByTestId('settings-design-path-help');
  await expect(path).toBeVisible();
  await expect(help).toContainText('Pick a markdown file');

  const bad: [string, RegExp][] = [
    ['../outside.md', /stay inside the project/],
    ['docs/../../x.md', /stay inside the project/],
    ['/etc/guide.md', /inside the project/],
    ['C:\\guides\\ui.md', /inside the project/],
    ['docs/design.txt', /\.md/],
  ];
  for (const [value, message] of bad) {
    await path.fill(value);
    await expect(help).toContainText(message);
    await expect(page.getByTestId('settings-design-open')).toBeDisabled();
  }

  // The bar is up (the draft changed) but Save refuses a bad path and says why.
  await expect(bar(page)).toBeVisible();
  await page.getByTestId('settings-save-all-btn').click();
  await expect(page.getByTestId('settings-section-error')).toContainText('.md');
  await expect(page.getByTestId('settings-saved-badge')).toHaveCount(0);

  await path.fill('docs/design-system.md');
  await expect(help).not.toContainText('inside the project, so');
  await expect(page.getByTestId('settings-design-open')).toBeEnabled();
});

test('None, the phone pass off and a save are written to prism.config.toml and come back', async ({ page }) => {
  await openFlow(page);
  await page.getByTestId('settings-design-none').check();
  await page.getByTestId('settings-design-phone').uncheck();
  await expect(bar(page)).toBeVisible();
  await expect(page.getByTestId('settings-nav-dot-flow')).toBeVisible();
  await expect(page.getByTestId('settings-design-open')).toBeDisabled();

  // Discard puts both back.
  await page.getByTestId('settings-discard-btn').click();
  await expect(bar(page)).toHaveCount(0);
  await expect(page.getByTestId('settings-design-prism')).toBeChecked();
  await expect(page.getByTestId('settings-design-phone')).toBeChecked();

  await page.getByTestId('settings-design-none').check();
  await page.getByTestId('settings-design-phone').uncheck();
  await page.getByTestId('settings-save-all-btn').click();
  await expect(page.getByTestId('settings-saved-badge')).toBeVisible();
  await expect(bar(page)).toHaveCount(0);

  // Reopen Settings: the saved choice is there.
  await page.getByRole('button', { name: 'Close' }).click();
  await page.getByTestId('activity-settings-btn').click();
  await gotoSection(page, 'flow');
  await expect(page.getByTestId('settings-design-none')).toBeChecked();
  await expect(page.getByTestId('settings-design-phone')).not.toBeChecked();

  // The file in the project holds the section (the preview's project file mirrors the real one).
  const toml = await page.evaluate(() =>
    (window as unknown as { __prismPreviewDisk: { read(path: string): string | null } }).__prismPreviewDisk.read(
      'prism.config.toml',
    ),
  );
  expect(toml).toContain('[design]\nsystem = "none"\nphone = false');
});

test('your own guide is saved as its path and Open the guide opens it in the editor', async ({ page }) => {
  await openFlow(page);
  await page.getByTestId('settings-design-custom').check();
  await page.getByTestId('settings-design-path').fill('docs/design-system.md');
  await page.getByTestId('settings-save-all-btn').click();
  await expect(page.getByTestId('settings-saved-badge')).toBeVisible();

  await page.getByRole('button', { name: 'Close' }).click();
  await page.getByTestId('activity-settings-btn').click();
  await gotoSection(page, 'flow');
  await expect(page.getByTestId('settings-design-custom')).toBeChecked();
  await expect(page.getByTestId('settings-design-path')).toHaveValue('docs/design-system.md');

  await page.getByTestId('settings-design-open').click();
  await expect(page.getByTestId('file-tab-docs/design-system.md')).toBeVisible();
});

test("Open the guide opens PRISM's own guide while PRISM's guide is chosen", async ({ page }) => {
  await openFlow(page);
  await page.getByTestId('settings-design-open').click();
  await expect(page.getByTestId('file-tab-.prism/design/prism/ui-guide.md')).toBeVisible();
});
