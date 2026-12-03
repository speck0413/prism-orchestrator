import { chooseModel } from './model-picker';
import { expect, test } from '@playwright/test';

// Phase 4 UI in the browser preview. `?preview=phase4` puts the sample workspace into the states
// phase 4 adds (a slice waiting for usage, a slice parked at a human gate, usage that ran on a
// fallback); the real commands are exercised by the Rust tests against fake agents.
test.describe('PRISM Phase 4 — agents, fallbacks, usage waits and human gates', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
  });

  test('Settings: agents per kind of work and the fallback table, with "wait" at both levels', async ({
    page,
  }) => {
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    await page.getByTestId('activity-settings-btn').click();
    const section = page.getByTestId('settings-section-agents');
    await section.scrollIntoViewIfNeeded();
    await expect(section).toContainText('Agents and fallbacks');

    // One row per kind of work in the flow, plus planning.
    for (const role of ['planner', 'implement', 'qa', 'test_author', 'milestone_e2e', 'high_stakes_review']) {
      await expect(page.getByTestId(`settings-role-${role}`)).toBeVisible();
    }
    // Nothing configured yet: every role uses the default tool and the table.
    await expect(page.getByTestId('settings-role-harness-implement')).toHaveValue('');
    await expect(page.getByTestId('settings-role-fallback-implement')).toHaveValue('table');
    await expect(page.getByTestId('settings-fallbacks-empty')).toBeVisible();

    // A role gets a tool, a model and its own fallback pair.
    await page.getByTestId('settings-role-harness-implement').selectOption('claude');
    await chooseModel(page, 'settings-role-model-implement', 'claude-haiku-5-5');
    await page.getByTestId('settings-role-fallback-implement').selectOption('pair');
    await page.getByTestId('settings-role-fallback-pair-implement-harness').selectOption('opencode');
    await chooseModel(page, 'settings-role-fallback-pair-implement-model', 'claude-agent/claude-haiku-5-5');
    // "Wait" at the role level.
    await page.getByTestId('settings-role-fallback-qa').selectOption('wait');
    await expect(page.getByTestId('settings-role-fallback-pair-qa-harness')).toHaveCount(0);

    // The by-model table: add a row, then set it to wait.
    await page.getByTestId('settings-fallback-add').click();
    await expect(page.getByTestId('settings-fallback-row-0')).toBeVisible();
    await page.getByTestId('settings-fallback-from-0-harness').selectOption('claude');
    await chooseModel(page, 'settings-fallback-from-0-model', 'claude-sonnet-5');
    await chooseModel(page, 'settings-fallback-to-0-model', 'local-qwen');
    await page.getByTestId('settings-fallback-add').click();
    await chooseModel(page, 'settings-fallback-from-1-model', 'claude-opus');
    await page.getByTestId('settings-fallback-mode-1').selectOption('wait');
    await expect(page.getByTestId('settings-fallback-to-1-model')).toHaveCount(0);
    await page.getByTestId('settings-fallback-remove-0').click();
    await expect(page.getByTestId('settings-fallback-row-1')).toHaveCount(0);
    await expect(page.getByTestId('settings-fallback-from-0-model')).toHaveAttribute('data-model', 'claude-opus');
  });

  test('Usage wait is shown apart from blocked and from "waiting on you"', async ({ page }) => {
    await page.goto('/?preview=phase4');
    await expect(page.getByTestId('facet-shell')).toBeVisible();

    // Banner: its own chip and its own detail line.
    await page.getByTestId('ribbon-bell').click();
    await expect(page.getByTestId('needs-panel')).toBeVisible();
    await expect(page.getByTestId('needs-usage-toggle')).toContainText('Waiting for usage (1)');
    await expect(page.getByTestId('run-status-waiting-T06')).toBeVisible();
    await page.getByTestId('needs-usage-toggle').click();
    const usageLine = page.getByTestId('run-status-usage-claude');
    await expect(usageLine).toContainText('Waiting for usage — resumes at');
    await expect(usageLine).toContainText('claude / claude-haiku-5-5');
    await expect(usageLine).toContainText('T05');
    await expect(usageLine).toContainText('5-hour limit');
    // T07 is blocked: still listed where blocked work goes, not as a usage wait.
    await page.getByTestId('needs-planner-toggle').click();
    await expect(page.getByTestId('run-status-planner-T07')).toBeVisible();

    // Kanban: the waiting slice keeps its column and carries the usage badge; the blocked one
    // and the one waiting on a person do not.
    await expect(page.getByTestId('kanban-usage-wait-T05')).toContainText('resumes');
    await expect(page.getByTestId('card-step-T05')).toHaveText('Waiting for usage');
    await expect(page.getByTestId('kanban-card-T05')).toHaveAttribute('data-state', 'usage');
    await expect(page.getByTestId('kanban-column-queued')).toContainText('T05');
    await expect(page.getByTestId('kanban-usage-wait-T07')).toHaveCount(0);
    await expect(page.getByTestId('kanban-usage-wait-T06')).toHaveCount(0);
    await expect(page.getByTestId('card-step-T06')).toContainText('wants your approval');
    await expect(page.getByTestId('kanban-column-awaiting_human')).toContainText('T06');

    // Inspector of the waiting slice says so and offers no approval buttons.
    await page.getByTestId('kanban-card-T05').click();
    await expect(page.getByTestId('inspector-usage-wait')).toContainText('not blocked');
    await expect(page.getByTestId('inspector-gate')).toHaveCount(0);
  });

  test('Human gate: reject needs a note, approve moves the slice on', async ({ page }) => {
    await page.goto('/?preview=phase4');
    await page.getByTestId('kanban-card-T06').click();
    const gate = page.getByTestId('inspector-gate');
    await expect(gate).toContainText('Your approval');
    await expect(page.getByTestId('inspector-gate-step')).toContainText('review');

    await page.getByTestId('inspector-gate-reject').click();
    await expect(page.getByTestId('inspector-gate-notice')).toContainText('what should change');
    await expect(page.getByTestId('inspector-gate-approve')).toBeVisible();

    await page.getByTestId('inspector-gate-note').fill('Looks right.');
    await page.getByTestId('inspector-gate-approve').click();
    await expect(page.getByTestId('inspector-gate-notice')).toContainText('T06 is approved');
    await expect(page.getByTestId('inspector-gate-approve')).toHaveCount(0);
    await expect(page.getByTestId('card-step-T06')).not.toContainText('wants your approval');
    await expect(page.getByTestId('kanban-column-in_progress')).toContainText('T06');
  });

  test('Usage panel: per-tool rows and the share that ran on a fallback', async ({ page }) => {
    await page.goto('/?preview=phase4');
    await page.getByTestId('status-usage-summary').click();
    await expect(page.getByTestId('usage-panel')).toBeVisible();
    await expect(page.getByTestId('usage-table-harness')).toBeVisible();
    await expect(page.getByTestId('usage-row-harness-claude')).toBeVisible();
    await expect(page.getByTestId('usage-row-harness-opencode')).toBeVisible();
    await expect(page.getByTestId('usage-share-harness-claude')).toContainText('85.7%');
    await expect(page.getByTestId('usage-fallback-share')).toContainText('2 of 8 runs');
    await expect(page.getByTestId('usage-fallback-share')).toContainText('25.0%');
  });
});
