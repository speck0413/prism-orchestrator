import { expect, test, type Page } from '@playwright/test';
import { openTab } from './ribbon-nav';

// "Start from a GitHub repository": the wizard's GitHub path with the backend mocked
// (`window.__PRISM_PREVIEW_GITHUB`). No network is used.

type Mock = {
  gh?: { installed: boolean; signed_in: boolean };
  repos?: object[];
  reposError?: string;
  clone?: { path?: string; error?: { kind: string; message: string }; hold?: boolean };
};

async function mock(page: Page, m: Mock) {
  await page.evaluate((v) => {
    (window as unknown as { __PRISM_PREVIEW_GITHUB: unknown }).__PRISM_PREVIEW_GITHUB = v;
  }, m);
}

async function openGithub(page: Page) {
  await openTab(page, 'home');
  await page.locator('[data-cmd="start-from-github"]').click();
  await expect(page.getByTestId('github-start-panel')).toBeVisible();
}

const REPOS = [
  { name: 'folio', nameWithOwner: 'me/folio', description: 'A PDF app', isPrivate: true, updatedAt: '2026-01-02T00:00:00Z', url: 'https://github.com/me/folio' },
  { name: 'notes', nameWithOwner: 'me/notes', description: 'Plain notes', isPrivate: false, updatedAt: '2026-01-01T00:00:00Z', url: 'https://github.com/me/notes' },
];

test.describe('Start from a GitHub repository', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    await page.evaluate(() => {
      (window as unknown as { __PRISM_PICK_FOLDER: unknown }).__PRISM_PICK_FOLDER = () => null;
    });
    await mock(page, { gh: { installed: false, signed_in: false } });
  });

  test('the first step offers three choices, and the stepper follows the choice', async ({ page }) => {
    await openTab(page, 'home');
    await page.locator('[data-cmd="new-project"]').click();
    await expect(page.getByTestId('wizard-start-new')).toHaveAttribute('aria-checked', 'true');
    await expect(page.getByTestId('wizard-start-import')).toContainText('Bring in a folder on this computer');
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 1 of 5');
    await page.getByTestId('wizard-start-github').click();
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 1 of 6');
    await expect(page.getByTestId('setup-wizard-stepper')).toContainText('Get the repository');
    await page.getByTestId('wizard-start-new').click();
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 1 of 5');
    await page.getByTestId('wizard-start-import').click();
    await expect(page.getByTestId('setup-wizard-stepper')).toContainText('What to do next');
    await page.getByTestId('wizard-start-github').click();
    await page.getByTestId('wizard-next-btn').click();
    await expect(page.getByTestId('github-start-panel')).toBeVisible();
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 2 of 6');
  });

  test('the ribbon and the palette have the command', async ({ page }) => {
    await openGithub(page);
    await page.keyboard.press('Escape');
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);
    await page.keyboard.press('Control+k');
    await page.getByTestId('command-palette-input').fill('GitHub');
    await expect(page.getByTestId('palette-item-start-from-github')).toBeVisible();
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('github-start-panel')).toBeVisible();
  });

  test('the address is checked as it is typed and the repository name shown', async ({ page }) => {
    await openGithub(page);
    const url = page.getByTestId('github-url');
    await url.fill('https://github.com/speck0413/prism-orchestrator.git');
    await expect(page.getByTestId('github-repo-name')).toContainText('speck0413/prism-orchestrator');
    await expect(page.getByTestId('github-folder-name')).toHaveValue('prism-orchestrator');
    await expect(page.getByTestId('github-clone-btn')).toBeEnabled();
    for (const bad of ['-uhttp://x.y/o/r', 'ext::sh -c touch', 'https://github.com/o/r with space', 'just words']) {
      await url.fill(bad);
      await expect(page.getByTestId('github-url-problem')).toBeVisible();
      await expect(page.getByTestId('github-repo-name')).toHaveCount(0);
      await expect(page.getByTestId('github-clone-btn')).toBeDisabled();
    }
    await url.fill('git@github.com:o/r.git');
    await expect(page.getByTestId('github-repo-name')).toContainText('o/r');
  });

  test('without gh a hint explains how to enable the list; installed but signed out says to sign in', async ({ page }) => {
    await openGithub(page);
    await expect(page.getByTestId('github-gh-hint')).toContainText('install the GitHub tool');
    await expect(page.getByTestId('github-pick-btn')).toHaveCount(0);
    await page.keyboard.press('Escape');
    await mock(page, { gh: { installed: true, signed_in: false } });
    await openGithub(page);
    await expect(page.getByTestId('github-gh-hint')).toContainText('gh auth login');
  });

  test('signed in: pick from a searchable list of repositories', async ({ page }) => {
    await mock(page, { gh: { installed: true, signed_in: true }, repos: REPOS });
    await openGithub(page);
    await expect(page.getByTestId('github-gh-hint')).toHaveCount(0);
    await page.getByTestId('github-pick-btn').click();
    await expect(page.getByTestId('github-repo-row')).toHaveCount(2);
    await expect(page.getByTestId('github-repo-list')).toContainText('me/folio · private');
    await page.getByTestId('github-repo-search').fill('pdf');
    await expect(page.getByTestId('github-repo-row')).toHaveCount(1);
    await page.getByTestId('github-repo-search').fill('zzz');
    await expect(page.getByTestId('github-repo-empty')).toBeVisible();
    await page.getByTestId('github-repo-search').fill('');
    await page.getByTestId('github-repo-row').first().click();
    await expect(page.getByTestId('github-url')).toHaveValue('https://github.com/me/folio');
    await expect(page.getByTestId('github-repo-name')).toContainText('me/folio');
    await expect(page.getByTestId('github-folder-name')).toHaveValue('folio');
  });

  test('a failing list shows a plain message', async ({ page }) => {
    await mock(page, { gh: { installed: true, signed_in: true }, reposError: 'Could not list your repositories. Run `gh auth login`, then try again.' });
    await openGithub(page);
    await page.getByTestId('github-pick-btn').click();
    await expect(page.getByTestId('github-repo-error')).toContainText('Could not list your repositories');
  });

  test('the parent folder comes from the folder picker and the name can be changed', async ({ page }) => {
    await page.evaluate(() => {
      (window as unknown as { __PRISM_PICK_FOLDER: unknown }).__PRISM_PICK_FOLDER = () => '/home/me/Code';
    });
    await openGithub(page);
    await page.getByTestId('github-url').fill('https://github.com/o/widgets');
    await page.getByTestId('github-choose-parent').click();
    await expect(page.getByTestId('github-parent')).toHaveValue('/home/me/Code');
    await page.getByTestId('github-folder-name').fill('widgets-2');
    await expect(page.getByText('It will be copied to /home/me/Code/widgets-2')).toBeVisible();
  });

  test('copying a PRISM project opens it with everything loaded', async ({ page }) => {
    await mock(page, { gh: { installed: false, signed_in: false }, clone: { path: '/home/me/Documents/prism-project-folio' } });
    await openGithub(page);
    await page.getByTestId('github-url').fill('https://github.com/me/folio');
    await page.getByTestId('github-clone-btn').click();
    await expect(page.getByTestId('folder-found-toast')).toContainText('Found an existing PRISM project: Folio, 2 of 4 tickets done');
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);
    await expect(page.getByTestId('view-kanban')).toBeVisible();
  });

  test('copying a plain repository continues to the import flow with the folder filled in', async ({ page }) => {
    await mock(page, { clone: { path: '/home/me/Documents/git-repo-notes' } });
    await openGithub(page);
    await page.getByTestId('github-url').fill('https://github.com/me/notes');
    await page.getByTestId('github-clone-btn').click();
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 3 of 6');
    await expect(page.getByTestId('setup-wizard-stepper')).toContainText('What to do next');
    await expect(page.getByTestId('wizard-workspace-root')).toHaveValue('/home/me/Documents/git-repo-notes');
    // The scan starts by itself: no "Look at the project" press.
    await expect(page.getByTestId('wizard-import-found')).toBeVisible();
  });

  test('copying a project made by a newer PRISM is refused with the update message', async ({ page }) => {
    await mock(page, { clone: { path: '/home/me/Documents/newer-format-folio' } });
    await openGithub(page);
    await page.getByTestId('github-url').fill('https://github.com/me/folio');
    await page.getByTestId('github-clone-btn').click();
    await expect(page.getByTestId('github-error')).toContainText(
      'This project was made by a newer PRISM (format 99). Update PRISM to open it.',
    );
    await expect(page.getByTestId('folder-found-toast')).toHaveCount(0);
  });

  test('progress shows, and Cancel stops the copy', async ({ page }) => {
    await mock(page, { clone: { hold: true } });
    await openGithub(page);
    await page.getByTestId('github-url').fill('https://github.com/me/notes');
    await page.getByTestId('github-clone-btn').click();
    await expect(page.getByTestId('github-progress')).toBeVisible();
    await expect(page.getByTestId('github-progress-text')).toContainText('Receiving objects 40%');
    await page.getByTestId('github-cancel-btn').click();
    await expect(page.getByTestId('github-error')).toHaveAttribute('data-kind', 'cancelled');
    await expect(page.getByTestId('github-progress')).toHaveCount(0);
    await expect(page.getByTestId('github-clone-btn')).toBeEnabled();
  });

  const ERRORS: [string, string][] = [
    ['auth_failed', 'Sign in to GitHub first: run `gh auth login`, or set up git credentials.'],
    ['not_found', 'That repository was not found.'],
    ['network', 'Could not reach GitHub.'],
    ['destination_not_empty', 'already has files in it'],
    ['other', 'The copy did not finish: fatal: disk full'],
  ];
  for (const [kind, text] of ERRORS) {
    test(`error state: ${kind}`, async ({ page }) => {
      await mock(page, { clone: { error: { kind, message: 'The copy did not finish: fatal: disk full' } } });
      await openGithub(page);
      await page.getByTestId('github-url').fill('https://github.com/me/notes');
      await page.getByTestId('github-clone-btn').click();
      const box = page.getByTestId('github-error');
      await expect(box).toHaveAttribute('data-kind', kind);
      await expect(box).toContainText(text);
      await expect(page.getByTestId('setup-wizard-modal')).toBeVisible();
      await expect(page.getByTestId('github-clone-btn')).toBeEnabled();
    });
  }
});
