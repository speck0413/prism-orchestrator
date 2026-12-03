import { expect, test, type Page } from '@playwright/test';
import { openProjects, openTab } from './ribbon-nav';
import { passStart } from './wizard-nav';

// The native folder dialog is stood in for by `window.__PRISM_PICK_FOLDER`; what the app does with
// the folder chosen (`inspect_folder` in the desktop app, path-word rules in the preview) is
// covered here for every outcome: open a PRISM project, import, new project, unusable folder.

async function pickNext(page: Page, path: string | null) {
  await page.evaluate((p) => {
    (window as unknown as { __PRISM_PICK_FOLDER: () => string | null }).__PRISM_PICK_FOLDER = () => p;
  }, path);
}

async function openAnotherFolder(page: Page) {
  await openTab(page, 'home');
  await page.locator('[data-cmd="open-folder"]').click();
  await page.locator('[data-cmd="open-other-folder"]').click();
}

async function openWizard(page: Page, importMode: boolean) {
  await openTab(page, 'home');
  await page.locator(`[data-cmd="${importMode ? 'import-project' : 'new-project'}"]`).click();
  await expect(page.getByTestId('setup-wizard-modal')).toBeVisible();
  if (!importMode) await passStart(page);
}

test.describe('Folder picker', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    await pickNext(page, null);
  });

  test('Open folder > Another folder opens an existing PRISM project with no wizard', async ({ page }) => {
    await pickNext(page, '/home/me/Documents/prism-project-folio');
    await openAnotherFolder(page);
    await expect(page.getByTestId('folder-found-toast')).toContainText(
      'Found an existing PRISM project: Folio, 2 of 4 tickets done',
    );
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);
    await expect(page.getByTestId('folder-offer-dialog')).toHaveCount(0);
    await expect(page.getByTestId('view-kanban')).toBeVisible();
  });

  test('a git repo without PRISM offers Import, and Import opens the import wizard on that folder', async ({ page }) => {
    await pickNext(page, '/home/me/Documents/git-repo-notes');
    await openAnotherFolder(page);
    await expect(page.getByTestId('folder-offer-message')).toContainText('not a PRISM project yet');
    await page.getByTestId('folder-offer-accept').click();
    await expect(page.getByTestId('setup-wizard-stepper')).toContainText('What to do next');
    await expect(page.getByTestId('wizard-workspace-root')).toHaveValue('/home/me/Documents/git-repo-notes');
  });

  test('a folder with code and no git also offers Import', async ({ page }) => {
    await pickNext(page, '/home/me/Documents/non-empty-code');
    await openAnotherFolder(page);
    await expect(page.getByTestId('folder-offer-accept')).toHaveText('Import it');
  });

  test('an empty folder offers a new project there', async ({ page }) => {
    await pickNext(page, '/home/me/Documents/blank');
    await openAnotherFolder(page);
    await expect(page.getByTestId('folder-offer-accept')).toHaveText('Start a new project here');
    await page.getByTestId('folder-offer-accept').click();
    await expect(page.getByTestId('wizard-workspace-root')).toHaveValue('/home/me/Documents/blank');
  });

  test('a folder that cannot be written gets a plain message and no way forward', async ({ page }) => {
    await pickNext(page, '/home/me/readonly-folder');
    await openAnotherFolder(page);
    await expect(page.getByTestId('folder-offer-message')).toContainText('cannot write');
    await expect(page.getByTestId('folder-offer-accept')).toHaveCount(0);
  });

  test('cancelling the dialog changes nothing', async ({ page }) => {
    await pickNext(page, null);
    await openAnotherFolder(page);
    await expect(page.getByTestId('folder-offer-dialog')).toHaveCount(0);
    await expect(page.getByTestId('folder-found-toast')).toHaveCount(0);
    await expect(page.getByTestId('home-hub-view')).toHaveCount(0);
  });

  test('without a dialog (browser preview) Another folder goes to the path box', async ({ page }) => {
    await page.evaluate(() => {
      delete (window as unknown as { __PRISM_PICK_FOLDER?: unknown }).__PRISM_PICK_FOLDER;
    });
    await openAnotherFolder(page);
    await expect(page.getByTestId('home-open-folder-input')).toBeVisible();
    await expect(page.getByTestId('home-choose-folder-btn')).toHaveCount(0);
  });

  test('the Projects page has a Choose folder button', async ({ page }) => {
    await openProjects(page);
    await pickNext(page, '/home/me/Documents/prism-project-folio');
    await page.getByTestId('home-choose-folder-btn').click();
    await expect(page.getByTestId('folder-found-toast')).toContainText('Folio');
    await expect(page.getByTestId('home-hub-view')).toHaveCount(0);
  });

  test('new project: Change... fills the path, and warns about a folder that has files', async ({ page }) => {
    await openWizard(page, false);
    await pickNext(page, '/home/me/Documents/blank');
    await page.getByTestId('wizard-choose-folder-btn').click();
    await expect(page.getByTestId('wizard-workspace-root')).toHaveValue('/home/me/Documents/blank');
    // The path stays editable.
    await page.getByTestId('wizard-workspace-root').fill('/home/me/Documents/typed');
    await expect(page.getByTestId('wizard-workspace-root')).toHaveValue('/home/me/Documents/typed');

    await pickNext(page, '/home/me/Documents/non-empty-stuff');
    await page.getByTestId('wizard-choose-folder-btn').click();
    await expect(page.getByTestId('wizard-folder-note')).toContainText('already has files');
    await page.getByTestId('wizard-folder-subfolder').click();
    await expect(page.getByTestId('wizard-workspace-root')).toHaveValue(
      '/home/me/Documents/non-empty-stuff/new-project',
    );

    await pickNext(page, '/home/me/Documents/non-empty-stuff');
    await page.getByTestId('wizard-choose-folder-btn').click();
    await page.getByTestId('wizard-folder-import-instead').click();
    await expect(page.getByTestId('setup-wizard-stepper')).toContainText('What to do next');
    await expect(page.getByTestId('wizard-workspace-root')).toHaveValue(
      '/home/me/Documents/non-empty-stuff',
    );
  });

  test('new project: a PRISM project is opened, an unwritable folder is explained', async ({ page }) => {
    await openWizard(page, false);
    await pickNext(page, '/home/me/readonly-folder');
    await page.getByTestId('wizard-choose-folder-btn').click();
    await expect(page.getByTestId('wizard-folder-note')).toContainText('cannot write');

    await pickNext(page, '/home/me/Documents/prism-project-folio');
    await page.getByTestId('wizard-choose-folder-btn').click();
    await expect(page.getByTestId('wizard-folder-note')).toContainText(
      'Found an existing PRISM project: Folio, 2 of 4 tickets done',
    );
    await page.getByTestId('wizard-folder-open-existing').click();
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);
    await expect(page.getByTestId('folder-found-toast')).toBeVisible();
  });

  test('import: Choose folder reads the folder at once', async ({ page }) => {
    await openWizard(page, true);
    await pickNext(page, '/home/me/Documents/git-repo-notes');
    await page.getByTestId('wizard-choose-folder-btn').click();
    await expect(page.getByTestId('wizard-import-found')).toBeVisible();
    await expect(page.getByTestId('wizard-workspace-root')).toHaveValue('/home/me/Documents/git-repo-notes');
  });

  test('a project made by a newer PRISM is refused and not opened', async ({ page }) => {
    await pickNext(page, '/home/me/Documents/newer-format-folio');
    await openAnotherFolder(page);
    await expect(page.getByTestId('folder-offer-message')).toContainText(
      'This project was made by a newer PRISM (format 99). Update PRISM to open it.',
    );
    await expect(page.getByTestId('folder-offer-accept')).toHaveCount(0);
    await expect(page.getByTestId('folder-found-toast')).toHaveCount(0);
  });

  test('new project: a newer-format PRISM project is refused in the wizard note', async ({ page }) => {
    await openWizard(page, false);
    await pickNext(page, '/home/me/Documents/newer-format-folio');
    await page.getByTestId('wizard-choose-folder-btn').click();
    await expect(page.getByTestId('wizard-folder-note')).toContainText('newer PRISM (format 99)');
    await expect(page.getByTestId('wizard-folder-open-existing')).toHaveCount(0);
  });

  test('opening a project lists the tools this computer lacks as a notice, without blocking', async ({ page }) => {
    await pickNext(page, '/home/me/Documents/prism-project-lacking-tools');
    await openAnotherFolder(page);
    await expect(page.getByTestId('folder-found-toast')).toBeVisible();
    await expect(page.getByTestId('missing-tools-notice')).toContainText('ffmpeg');
    await expect(page.getByTestId('view-kanban')).toBeVisible();
  });

  test('a project with every tool shows no notice', async ({ page }) => {
    await pickNext(page, '/home/me/Documents/prism-project-folio');
    await openAnotherFolder(page);
    await expect(page.getByTestId('folder-found-toast')).toBeVisible();
    await expect(page.getByTestId('missing-tools-notice')).toHaveCount(0);
  });
});
