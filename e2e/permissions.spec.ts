import { expect, test, type Page } from '@playwright/test';
import { openProjects } from './ribbon-nav';
import { gotoSection } from './settings-nav';
import { passStart, toReview } from './wizard-nav';

// What agents may run (browser preview: the effective list and the commands behind the buttons
// are stood in for; the real allowlist, the argv each mode gives Claude Code, the one-card stop
// for a refused command and `prism permissions` are covered by the Rust tests).
test.describe('What agents may run', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
  });

  async function openSettings(page: Page) {
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    await page.getByTestId('activity-settings-btn').click();
    await gotoSection(page, 'permissions');
    await expect(page.getByTestId('settings-section-permissions')).toBeVisible();
  }

  test('Settings show the three modes with a sentence each, the project commands and the user rows', async ({
    page,
  }) => {
    await openSettings(page);
    const section = page.getByTestId('settings-section-permissions');
    await expect(section).toContainText('What agents may run');

    // Default: the project's commands, with a one-sentence description for every mode.
    await expect(page.getByTestId('settings-permission-mode-project_commands')).toBeChecked();
    await expect(
      page.getByTestId('settings-permission-mode-project_commands-description'),
    ).toContainText('run this project’s own commands');
    await expect(
      page.getByTestId('settings-permission-mode-approved_list-description'),
    ).toContainText('ones you approved by name');
    await expect(
      page.getByTestId('settings-permission-mode-allow_everything-description'),
    ).toContainText('Only for a sandbox, container or VM');

    // The effective list: read-only project rows with where each came from.
    const projectRows = page.getByTestId('settings-permission-project-row');
    await expect(projectRows.first()).toBeVisible();
    await expect(projectRows.filter({ hasText: 'cargo test' }).first()).toContainText(
      'required command of state perform_qa',
    );
    await expect(projectRows.filter({ hasText: 'git status' })).toContainText('git (read-only)');
    await expect(page.getByTestId('settings-permission-user-row')).toHaveCount(0);
    // Project rows have no remove button.
    await expect(projectRows.first().getByRole('button')).toHaveCount(0);

    // Editable user rows: add and remove.
    await page.getByTestId('settings-permission-add-input').fill('make lint');
    await page.getByTestId('settings-permission-add-btn').click();
    const userRows = page.getByTestId('settings-permission-user-row');
    await expect(userRows).toHaveCount(1);
    await expect(userRows.first()).toContainText('make lint');
    await expect(userRows.first()).toContainText('added by you');
    await page.getByTestId('settings-permission-remove-0').click();
    await expect(userRows).toHaveCount(0);
    await page.getByTestId('settings-permission-add-input').fill('docker compose up');
    await page.keyboard.press('Enter');
    await expect(userRows).toHaveCount(1);
  });

  test('Allow everything shows its warning and hides the list; saving keeps the choice', async ({
    page,
  }) => {
    await openSettings(page);
    await expect(page.getByTestId('settings-permission-warning')).toHaveCount(0);
    await page.getByTestId('settings-permission-mode-allow_everything').check();
    await expect(page.getByTestId('settings-permission-warning')).toContainText(
      'ANY command and touch ANY file',
    );
    await expect(page.getByTestId('settings-permission-list')).toHaveCount(0);
    await page.getByTestId('settings-save-all-btn').click();
    await expect(page.getByTestId('settings-saved-badge')).toBeVisible();
    await page.getByTestId('settings-permission-mode-approved_list').check();
    await expect(page.getByTestId('settings-permission-warning')).toHaveCount(0);
    await expect(page.getByTestId('settings-permission-list')).toBeVisible();
  });

  test('Reviewers choice: allow everything by default with its warning, same as agents hides it; saving keeps it', async ({
    page,
  }) => {
    await openSettings(page);
    await expect(page.getByTestId('settings-reviewers-allow_everything')).toBeChecked();
    await expect(
      page.getByTestId('settings-reviewers-allow_everything-description'),
    ).toContainText('own throwaway copy of the project');
    await expect(
      page.getByTestId('settings-reviewers-same_as_agents-description'),
    ).toContainText('same permissions as the other agents');
    await expect(page.getByTestId('settings-reviewers-warning')).toContainText(
      'ANY command and touch ANY file',
    );
    await page.getByTestId('settings-reviewers-same_as_agents').check();
    await expect(page.getByTestId('settings-reviewers-warning')).toHaveCount(0);
    await page.getByTestId('settings-save-all-btn').click();
    await expect(page.getByTestId('settings-saved-badge')).toBeVisible();
    await expect(page.getByTestId('settings-reviewers-same_as_agents')).toBeChecked();
  });

  test('the review step of the wizard says how many project commands agents may run', async ({
    page,
  }) => {
    await page.goto('/');
    await openProjects(page);
    await page.getByTestId('home-new-project-btn').click();
    await passStart(page);
    await page.getByTestId('wizard-project-name').fill('Recipe Box');
    await page.getByTestId('wizard-q2-workflows').fill('Save a recipe, search recipes');
    await page.getByTestId('wizard-next-btn').click();
    await page.getByTestId('wizard-next-btn').click();
    await page.getByTestId('wizard-generate-spec-btn').click();
    await toReview(page);
    const line = page.getByTestId('wizard-agents-may-run');
    await expect(line).toBeVisible();
    await expect(line).toHaveText(/^Agents may run: \d+ project commands \(change in Settings\)$/);
    await page.getByRole('button', { name: 'Cancel' }).click();
  });

  test('the import review step shows the same line', async ({ page }) => {
    await page.goto('/');
    await openProjects(page);
    await page.getByTestId('home-import-project-btn').click();
    await page.getByTestId('wizard-workspace-root').fill('/work/notes-app');
    await page.getByTestId('wizard-import-scan-btn').click();
    await expect(page.getByTestId('wizard-import-found')).toBeVisible();
    await page.getByTestId('wizard-q2-workflows').fill('Tag notes');
    await page.getByTestId('wizard-q3-constraints').fill('Keep notes opening fast');
    await page.getByTestId('wizard-next-btn').click();
    await page.getByTestId('wizard-next-btn').click();
    await page.getByTestId('wizard-generate-spec-btn').click();
    await toReview(page);
    await expect(page.getByTestId('wizard-agents-may-run')).toContainText(
      'project commands (change in Settings)',
    );
  });

  test('a refused command is one card with a one-click Allow and an Allow everything choice', async ({
    page,
  }) => {
    await page.goto('/?preview=permission');
    await page.getByTestId('run-primary').getByRole('button').click();
    const card = page.getByTestId('run-status-needs-T05');
    await expect(card).toContainText('Permission');
    await expect(card).toContainText('cargo test --quiet');
    await expect(page.getByTestId('run-status-allow-T05')).toContainText(
      'Allow cargo test --quiet',
    );
    await expect(page.getByTestId('run-status-allow-everything-T05')).toBeVisible();
    await page.getByTestId('run-status-allow-T05').click();
    await expect(page.getByTestId('run-status-needs-T05')).toHaveCount(0, { timeout: 10_000 });
  });
});
