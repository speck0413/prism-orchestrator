import { expect, test } from '@playwright/test';
import { openProjects, launchApp, assertChromeBudget, openTab } from './ribbon-nav';
import { passStart } from './wizard-nav';

test.describe('PRISM Slice 7 — Live Parallel Execution, Escalation Resolution, Planning Chat & launch.json', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
  });

  test('drives Run/Pause/Resume controls, resolves Inspector escalation, dispatches live Planning Chat, streams Audit logs, launches Stable/Experimental, and stays <= 122 px chrome', async ({
    page,
  }) => {
    await assertChromeBudget(page);

    // 1. Run / Pause / Resume controls in the existing 48px Command Bar
    const runBtn = page.getByTestId('exec-run-btn');
    const pauseBtn = page.getByTestId('exec-pause-btn');
    const resumeBtn = page.getByTestId('exec-resume-btn');

    await expect(runBtn).toBeEnabled();
    await runBtn.click();
    await expect(pauseBtn).toBeEnabled();

    // T05 was ready in Queued -> advanced to In progress
    await expect(
      page.getByTestId('kanban-column-in_progress'),
    ).toContainText('T05');

    // Pause cleanly -> Resume becomes enabled
    await pauseBtn.click();
    await expect(resumeBtn).toBeEnabled();
    await assertChromeBudget(page);

    // 2. Open blocked ticket T07 in Inspector -> Escalation Resolution Banner
    await page.getByTestId('kanban-card-T07').click();
    await expect(page.getByTestId('facet-inspector')).toBeVisible();
    await expect(page.getByTestId('inspector-escalation-banner')).toBeVisible();
    await expect(page.getByTestId('inspector-escalation-banner')).toContainText(
      'Escalated to planning',
    );

    await page
      .getByTestId('inspector-escalation-note')
      .fill('Approved: invalidate digital signatures on flattened export.');
    await page.getByTestId('inspector-resolve-escalation-btn').click();

    // Banner disappears and T07 moves out of Blocked into Queued
    await expect(page.getByTestId('inspector-escalation-banner')).toHaveCount(0);
    await expect(page.getByTestId('kanban-column-queued')).toContainText('T07');
    await page.getByTestId('inspector-close-btn').click();
    await assertChromeBudget(page);

    // 3. Live Planning Chat "Send All Feedback" dispatch from Kanban
    // Sending notes lives on the ribbon (Plan) and in the card menu, not on the board header.
    await expect(page.getByTestId('kanban-send-all-feedback-btn')).toHaveCount(0);
    await openTab(page, 'plan');
    await expect(page.locator('[data-cmd="send-notes"]')).toBeEnabled();
    await page.locator('[data-cmd="send-notes"]').click();
    await expect(
      page.getByTestId('kanban-feedback-dispatch-banner'),
    ).toContainText('claude-agent/claude-sonnet-5');
    // Queue is now dispatched, so the Send notes command is off
    await expect(page.locator('[data-cmd="send-notes"]')).toBeDisabled();

    // Also verify Setup Wizard live Planning Agent dispatch
    await openProjects(page);
    await page.getByTestId('home-new-project-btn').click();
    await expect(page.getByTestId('setup-wizard-modal')).toBeVisible();
    await passStart(page);
    await page.getByTestId('wizard-dispatch-planning-btn').click();
    await expect(page.getByTestId('wizard-planning-response')).toContainText(
      'claude-agent/claude-sonnet-5',
    );
    await page.getByRole('button', { name: 'Cancel' }).click();
    await openProjects(page);

    // 4. Launch: Stable / Experimental execution via header control
    await launchApp(page, 'stable');
    await expect(page.getByTestId('launch-output-banner')).toContainText(
      'STABLE',
    );
    await expect(page.getByTestId('launch-output-banner')).toContainText(
      'prism-stable-v0.1.0',
    );

    await launchApp(page, 'experimental');
    await expect(page.getByTestId('launch-output-banner')).toContainText(
      'EXPERIMENTAL',
    );
    await expect(page.getByTestId('launch-output-banner')).toContainText(
      'HEAD',
    );
    await assertChromeBudget(page);

    // 5. Engineering Drawer -> Audit & Observability streams live transitions, tokens & command exit logs
    await page.getByTestId('status-engineering-drawer-toggle').click();
    await expect(page.getByTestId('engineering-drawer')).toBeVisible();
    await page.getByTestId('drawer-tab-audit').click();
    await expect(page.getByTestId('drawer-panel-audit')).toBeVisible();

    const logs = page.getByTestId('audit-logs-panel');
    await expect(logs).toContainText('make_it_red -> make_it_green');
    await expect(logs).toContainText('required_command `cargo test` passed (exit 0)');
    await expect(logs).toContainText('Escalation resolved for T07');
    await expect(logs).toContainText('launch:experimental');

    // Token counter bar reflects live state + updated tokens for T05
    await page.getByTestId('drawer-tab-context').click();
    await expect(page.getByTestId('audit-token-bar-T05')).toContainText(
      'writing code',
    );

    // Final strict <= 122 px vertical chrome assertion at 1280x800
    await assertChromeBudget(page);
  });
});
