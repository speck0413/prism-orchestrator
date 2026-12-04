import { expect, test, type Page } from '@playwright/test';
import { gotoSection } from './settings-nav';

// Settings › AI tools and models › "Code navigation": the switch for `prism nav`, ripgrep and
// universal-ctags (optional, installable after a confirmation) and the language servers that were
// found ("available for exact navigation (later)").

async function openAi(page: Page) {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto('/');
  await expect(page.getByTestId('facet-shell')).toBeVisible();
  await page.getByTestId('activity-settings-btn').click();
  await expect(page.getByTestId('settings-view')).toBeVisible();
  await gotoSection(page, 'ai');
  await expect(page.getByTestId('settings-section-nav')).toBeVisible();
}

test('the card shows what was found, the install hint of what was not, and the language servers', async ({ page }) => {
  await openAi(page);
  await expect(page.getByTestId('settings-section-nav').getByRole('heading', { name: 'Code navigation' })).toBeVisible();
  await expect(page.getByTestId('settings-nav-enabled')).toBeChecked();
  await expect(page.getByTestId('nav-tool-status-rg')).toHaveText('Found');
  await expect(page.getByTestId('nav-tool-status-ctags')).toHaveText('Not found');
  await expect(page.getByTestId('nav-tool-hint-ctags')).toContainText('install universal-ctags');
  await expect(page.getByTestId('nav-tool-install-rg')).toHaveCount(0);
  await expect(page.getByTestId('nav-language-servers')).toContainText('available for exact navigation (later): rust-analyzer, clangd');
  await expect(page.getByTestId('nav-language-servers')).not.toContainText('csharp-ls');
});

test('an install shows its command, does nothing on Cancel and runs only after Install', async ({ page }) => {
  await openAi(page);
  await page.getByTestId('nav-tool-install-ctags').click();
  await expect(page.getByTestId('nav-install-dialog')).toBeVisible();
  await expect(page.getByTestId('nav-install-command')).toContainText('brew install universal-ctags');
  await page.getByTestId('nav-install-cancel').click();
  await expect(page.getByTestId('nav-install-dialog')).toHaveCount(0);
  await expect(page.getByTestId('nav-tool-status-ctags')).toHaveText('Not found');
  expect(await page.evaluate(() => (window as unknown as { __PRISM_PREVIEW_NAV_INSTALLED?: string[] }).__PRISM_PREVIEW_NAV_INSTALLED ?? [])).toEqual([]);

  await page.getByTestId('nav-tool-install-ctags').click();
  await page.getByTestId('nav-install-confirm').click();
  await expect(page.getByTestId('nav-tool-status-ctags')).toHaveText('Found');
  await expect(page.getByTestId('nav-tool-install-ctags')).toHaveCount(0);
  expect(await page.evaluate(() => (window as unknown as { __PRISM_PREVIEW_NAV_INSTALLED?: string[] }).__PRISM_PREVIEW_NAV_INSTALLED ?? [])).toEqual(['ctags']);
});

test('Check again looks again, and with no language servers the card says they are not needed', async ({ page }) => {
  await page.addInitScript(() => {
    (window as unknown as { __PRISM_PREVIEW_NAV_TOOLS: unknown[] }).__PRISM_PREVIEW_NAV_TOOLS = [
      { id: 'rg', name: 'ripgrep', kind: 'tool', found: false, version: null, path: null, purpose: 'Fast search.', install_hint: 'winget install BurntSushi.ripgrep.MSVC', can_install: false, install_command: '' },
      { id: 'ctags', name: 'universal-ctags', kind: 'tool', found: true, version: 'Universal Ctags 6.1.0', path: 'C:\\tools\\ctags.exe', purpose: '', install_hint: '', can_install: false, install_command: '' },
    ];
  });
  await openAi(page);
  await expect(page.getByTestId('nav-tool-status-rg')).toHaveText('Not found');
  await expect(page.getByTestId('nav-tool-install-rg')).toHaveCount(0);
  await expect(page.getByTestId('nav-tool-hint-rg')).toContainText('winget install');
  await expect(page.getByTestId('nav-tool-row-ctags')).toContainText('Universal Ctags 6.1.0');
  await expect(page.getByTestId('nav-language-servers')).toContainText('No language servers found');
  await page.getByTestId('nav-tools-check-again').click();
  await expect(page.getByTestId('nav-tools-check-again')).toBeEnabled();
});

test('the switch and the provider are part of the page draft and one Save writes them', async ({ page }) => {
  await openAi(page);
  await page.getByTestId('settings-nav-enabled').uncheck();
  await page.getByTestId('settings-nav-provider').fill('my-nav --stdio');
  await expect(page.getByTestId('settings-unsaved-bar')).toBeVisible();
  await page.getByTestId('settings-save-all-btn').click();
  await expect(page.getByTestId('settings-unsaved-bar')).toHaveCount(0);
  await expect(page.getByTestId('settings-nav-enabled')).not.toBeChecked();
  await expect(page.getByTestId('settings-nav-provider')).toHaveValue('my-nav --stdio');
});
