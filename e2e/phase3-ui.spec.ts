import { expect, test } from '@playwright/test';
import { openTab, openView, openProjects } from './ribbon-nav';
import { gotoSection } from './settings-nav';
import { openSection, passStart, toReview } from './wizard-nav';

// Phase 3 UI in the browser preview. The preview has no workspace behind it, so the board is
// empty and write actions report that they need the desktop app; the real flows are exercised
// against the compiled desktop binary (scripts/uat/phase3_smoke.py).
test.describe('PRISM Phase 3 — Agent Chat, run status, usage, plain-language wizard, settings', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
  });

  test('Agent Chat tab, run status banner, usage panel and an honest Engineering Drawer', async ({
    page,
  }) => {
    // Agent Chat is a first-class tab next to Kanban.
    // The view is named "Activity" in the ribbon; its page still says Agent Chat until batch 11.
    await openTab(page, 'view');
    await expect(page.getByTestId('view-tab-board')).toContainText('Activity');
    await openView(page, 'board');
    await expect(page.getByTestId('view-board')).toBeVisible();
    await expect(page.getByTestId('view-board')).toContainText('Agent Chat');
    await expect(page.getByTestId('board-empty')).toContainText('Nothing in Agent Chat yet');
    await expect(page.getByTestId('board-empty')).toBeVisible();
    for (const id of ['board-filter-subject', 'board-filter-role', 'board-filter-kind']) {
      await expect(page.getByTestId(id)).toBeVisible();
    }
    await expect(page.getByTestId('board-filter-role')).toContainText('Planner');
    await expect(page.getByTestId('board-filter-kind')).toContainText('Plan change');
    await page.getByTestId('board-comment-input').fill('Keep the first slice tiny.');
    await page.getByTestId('board-comment-send').click();
    await expect(page.getByTestId('board-notice')).toContainText('desktop app');

    // T07 is blocked on a kind the planner resolves: it is not presented as "needs you".
    await expect(page.getByTestId('run-state-word')).not.toHaveText('Waiting for you');
    await page.getByTestId('ribbon-bell').click();
    await expect(page.getByTestId('needs-planner-toggle')).toContainText('The planner is dealing with 1 thing');
    await page.getByTestId('needs-planner-toggle').click();
    await expect(page.getByTestId('run-status-planner-T07')).toBeVisible();
    await expect(page.locator('[data-testid^="run-status-needs-"]')).toHaveCount(0);

    // Kanban has a separate column for slices a person builds.
    await openView(page, 'kanban');
    await expect(page.getByTestId('kanban-column-awaiting_human')).toContainText(
      'Waiting for you',
    );
    // A stuck ticket waits in the same column, marked "Stuck" ("Blocked" is no longer a column).
    await expect(page.getByTestId('kanban-column-awaiting_human')).toContainText('T07');
    await expect(page.getByTestId('kanban-card-T07')).toHaveAttribute('data-state', 'failed');
    await expect(page.getByTestId('card-step-T07')).toContainText('Stuck');

    // Usage: status bar summary opens the detail panel.
    await page.getByTestId('status-usage-summary').click();
    await expect(page.getByTestId('usage-panel')).toBeVisible();
    await expect(page.getByTestId('usage-empty')).toBeVisible();
    await page.getByTestId('usage-panel-close').click();

    // The drawer shows run events only: no invented "validated" / "0 warnings" / audit PASS rows.
    await page.getByTestId('status-engineering-drawer-toggle').click();
    await page.getByTestId('drawer-tab-audit').click();
    const logs = page.getByTestId('audit-logs-panel');
    await expect(logs).toContainText('required_command `cargo clippy -- -D warnings` passed');
    await expect(logs).not.toContainText('Validated ticket DAG');
    await expect(logs).not.toContainText('0 warnings');
    await expect(logs).not.toContainText('git-audit');
    await expect(logs).not.toContainText('Active pluggable harness');
  });

  test('Inspector shows criteria, owned paths, effort and thread sections', async ({ page }) => {
    await page.getByTestId('kanban-card-T03').click();
    await expect(page.getByTestId('facet-inspector')).toBeVisible();
    // Owned paths and what it builds on sit under the closed "Details".
    await expect(page.getByTestId('inspector-owned-paths')).toBeHidden();
    await page.getByTestId('inspector-details-toggle').click();
    for (const id of [
      'inspector-acceptance-criteria',
      'inspector-owned-paths',
      'inspector-usage',
      'inspector-thread',
      'inspector-parent-handoffs',
    ]) {
      await expect(page.getByTestId(id)).toBeVisible();
    }
    await expect(page.getByTestId('inspector-assignee')).not.toBeEmpty();
  });

  test('Setup wizard speaks plain language and makes the permission choice explicit', async ({
    page,
  }) => {
    await openProjects(page);
    await page.getByTestId('home-new-project-btn').click();
    const wizard = page.getByTestId('setup-wizard-modal');
    await expect(wizard).toBeVisible();
    await expect(wizard).not.toContainText('Grill me');
    await expect(page.getByTestId('setup-wizard-stepper')).toContainText('Describe it');
    await passStart(page);
    await expect(wizard).toContainText('What should people be able to do with it?');

    await page.getByTestId('wizard-project-name').fill('Recipe Box');
    await page.getByTestId('wizard-q2-workflows').fill('Save a recipe, search recipes');
    await page.getByTestId('wizard-next-btn').click();

    // Who builds what, in plain words; real-app checks are the default.
    const step2 = page.getByTestId('wizard-step-2');
    await expect(step2).toContainText('plans and reviews');
    await expect(step2).toContainText('writes the code');
    await openSection(page, 'wizard-advanced-toggle');
    await expect(page.getByTestId('wizard-test-strategy-e2e_only')).toBeChecked();
    await expect(page.getByTestId('wizard-test-strategy-tdd')).not.toBeChecked();

    // Permission: the project's own commands by default, with what each position means.
    const project = page.getByTestId('wizard-permission-project');
    const everything = page.getByTestId('wizard-permission-everything');
    await expect(project).toBeChecked();
    await expect(everything).not.toBeChecked();
    await expect(step2).toContainText('May the agents run commands without asking you?');
    await expect(page.getByTestId('wizard-permission-card')).toContainText('run its tests, build, format and lint');
    await expect(page.getByTestId('wizard-permission-explanation')).toContainText('Never waits for you');
    await everything.check();
    await expect(page.getByTestId('wizard-permission-explanation')).toContainText(
      'may run any command and change any file',
    );
    await page.getByTestId('wizard-next-btn').click();

    // Planning, then review: build the plan, see counts, open a slice.
    await expect(page.getByTestId('wizard-plan-pending')).toBeVisible();
    await page.getByTestId('wizard-generate-spec-btn').click();
    await expect(page.getByTestId('wizard-plan-stats')).toContainText('1 milestone');
    await toReview(page);
    await expect(page.getByTestId('wizard-plan-stats')).toContainText('2 slices');
    await expect(page.getByTestId('wizard-plan-stats')).toContainText('0 warnings');
    await page.getByTestId('wizard-slice-toggle-T01').click();
    await expect(page.getByTestId('wizard-slice-criteria-T01')).toContainText('Done when');
    await expect(page.getByTestId('wizard-create-btn')).toBeEnabled();
    await page.getByRole('button', { name: 'Cancel' }).click();
  });

  test('Settings expose the runner, agent permission and testing options', async ({ page }) => {
    await page.keyboard.press('Control+k');
    await page.getByTestId('command-palette-input').fill('Open Settings');
    await page.keyboard.press('Enter');
    // The cap per agent run is under Spending, the tools the agents get under What agents may run,
    // and the rest under How work flows.
    await gotoSection(page, 'spending');
    await expect(page.getByTestId('settings-runner-budget')).toBeVisible();
    await gotoSection(page, 'permissions');
    await expect(page.getByTestId('settings-harness-tools')).toBeVisible();
    await gotoSection(page, 'flow');
    for (const id of [
      'settings-runner-session-reuse',
      'settings-runner-resume-idle',
      'settings-runner-resume-context',
      'settings-runner-max-qa-rounds',
      'settings-runner-max-replans',
      'settings-runner-thread-budget',
      'settings-harness-lean',
      'settings-planning-test-strategy',
      'settings-planning-spec-path',
    ]) {
      await expect(page.getByTestId(id)).toBeVisible();
    }
    await expect(page.getByTestId('settings-runner-max-qa-rounds')).toHaveValue('3');
    await page.getByTestId('settings-runner-max-qa-rounds').fill('5');
    await page.getByTestId('settings-save-all-btn').click();
    await expect(page.getByTestId('settings-saved-badge')).toBeVisible();
  });
});
