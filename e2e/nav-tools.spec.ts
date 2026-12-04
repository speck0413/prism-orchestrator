import { expect, test, type Page } from '@playwright/test';
import { gotoSection } from './settings-nav';

// Settings › AI tools and models › "Code navigation": the switch for `prism nav`, ripgrep and
// universal-ctags (bundled; downloadable into PRISM's own folder after a confirmation) and the language servers that were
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

test('the card shows where a found tool comes from, the download offer for a missing one, and the language servers', async ({ page }) => {
  await openAi(page);
  await expect(page.getByTestId('settings-section-nav').getByRole('heading', { name: 'Code navigation' })).toBeVisible();
  await expect(page.getByTestId('settings-nav-enabled')).toBeChecked();
  await expect(page.getByTestId('nav-tool-status-rg')).toHaveText('Found');
  await expect(page.getByTestId('nav-tool-source-rg')).toHaveText('Bundled with PRISM');
  await expect(page.getByTestId('nav-tool-source-rg')).toHaveAttribute('data-source', 'bundled');
  await expect(page.getByTestId('nav-tool-status-ctags')).toHaveText('Not found');
  await expect(page.getByTestId('nav-tool-download-ctags')).toHaveText("Download into PRISM's tools folder…");
  await expect(page.getByTestId('nav-tool-download-rg')).toHaveCount(0);
  await expect(page.getByTestId('settings-section-nav')).not.toContainText(/winget|brew|apt|choco|Install…/);
  await expect(page.getByTestId('nav-language-servers')).toContainText('available for exact navigation (later): rust-analyzer, clangd');
  await expect(page.getByTestId('nav-language-servers')).not.toContainText('csharp-ls');
});

test('a download shows what it fetches, does nothing on Cancel and runs only after Download', async ({ page }) => {
  await openAi(page);
  await page.getByTestId('nav-tool-download-ctags').click();
  await expect(page.getByTestId('nav-download-dialog')).toBeVisible();
  await expect(page.getByTestId('nav-download-dialog')).toContainText('no administrator rights');
  await expect(page.getByTestId('nav-download-dialog')).toContainText('GPL-2.0-or-later');
  await expect(page.getByTestId('nav-download-url')).toContainText('https://github.com/');
  await expect(page.getByTestId('nav-download-folder')).toContainText('/prism/tools/');
  await page.getByTestId('nav-download-cancel').click();
  await expect(page.getByTestId('nav-download-dialog')).toHaveCount(0);
  await expect(page.getByTestId('nav-tool-status-ctags')).toHaveText('Not found');
  expect(await page.evaluate(() => (window as unknown as { __PRISM_PREVIEW_NAV_DOWNLOADED?: string[] }).__PRISM_PREVIEW_NAV_DOWNLOADED ?? [])).toEqual([]);

  await page.getByTestId('nav-tool-download-ctags').click();
  await page.getByTestId('nav-download-confirm').click();
  await expect(page.getByTestId('nav-tool-status-ctags')).toHaveText('Found');
  await expect(page.getByTestId('nav-tool-source-ctags')).toHaveText('Downloaded by PRISM');
  await expect(page.getByTestId('nav-tool-download-ctags')).toHaveCount(0);
  expect(await page.evaluate(() => (window as unknown as { __PRISM_PREVIEW_NAV_DOWNLOADED?: string[] }).__PRISM_PREVIEW_NAV_DOWNLOADED ?? [])).toEqual(['ctags']);
});

test('a refused or failed download says so and leaves the tool missing', async ({ page }) => {
  await page.addInitScript(() => {
    (window as unknown as { __PRISM_PREVIEW_NAV_DOWNLOAD_FAILS: string }).__PRISM_PREVIEW_NAV_DOWNLOAD_FAILS =
      'the download does not match the pinned SHA-256 (expected aa, got bb); PRISM discarded it';
  });
  await openAi(page);
  await page.getByTestId('nav-tool-download-ctags').click();
  await page.getByTestId('nav-download-confirm').click();
  await expect(page.getByTestId('nav-tool-download-result-ctags')).toContainText('does not match the pinned SHA-256');
  await expect(page.getByTestId('nav-tool-status-ctags')).toHaveText('Not found');
  await expect(page.getByTestId('nav-tool-download-ctags')).toBeVisible();
});

test('downloaded, configured and PATH sources are named, and with no download for this computer the card says so', async ({ page }) => {
  await page.addInitScript(() => {
    const base = { kind: 'tool', purpose: '', can_download: false, download_version: '', download_url: '', download_license: '', download_folder: '' };
    (window as unknown as { __PRISM_PREVIEW_NAV_TOOLS: unknown[] }).__PRISM_PREVIEW_NAV_TOOLS = [
      { ...base, id: 'rg', name: 'ripgrep', found: true, version: '16.0.0', path: 'C:\\Users\\me\\AppData\\Local\\prism\\tools\\16.0.0\\rg.exe', source: 'downloaded', source_label: 'downloaded by PRISM' },
      { ...base, id: 'ctags', name: 'universal-ctags', found: false, version: null, path: null, source: null, source_label: '', purpose: 'Finds definitions.' },
    ];
  });
  await openAi(page);
  await expect(page.getByTestId('nav-tool-source-rg')).toHaveText('Downloaded by PRISM');
  await expect(page.getByTestId('nav-tool-row-rg')).toContainText('16.0.0');
  await expect(page.getByTestId('nav-tool-status-ctags')).toHaveText('Not found');
  await expect(page.getByTestId('nav-tool-download-ctags')).toHaveCount(0);
  await expect(page.getByTestId('nav-tool-hint-ctags')).toContainText('no download for this kind of computer');
  await expect(page.getByTestId('nav-language-servers')).toContainText('No language servers found');
  await page.getByTestId('nav-tools-check-again').click();
  await expect(page.getByTestId('nav-tools-check-again')).toBeEnabled();
});

test('your own tool paths are part of the page draft', async ({ page }) => {
  await openAi(page);
  await page.getByTestId('settings-nav-rg-path').fill('/opt/mine/rg');
  await page.getByTestId('settings-nav-ctags-path').fill('/opt/mine/ctags');
  await expect(page.getByTestId('settings-unsaved-bar')).toBeVisible();
  await page.getByTestId('settings-save-all-btn').click();
  await expect(page.getByTestId('settings-unsaved-bar')).toHaveCount(0);
  await expect(page.getByTestId('settings-nav-rg-path')).toHaveValue('/opt/mine/rg');
  await expect(page.getByTestId('settings-nav-ctags-path')).toHaveValue('/opt/mine/ctags');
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
