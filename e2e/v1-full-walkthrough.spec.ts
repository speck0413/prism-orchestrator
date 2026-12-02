import { expect, test, type Page } from '@playwright/test';

/**
 * Human-watchable pacing helper so key UI states, tooltips, modals, drawers,
 * and state transitions remain legible on 1280x800 video playback.
 */
async function pause(page: Page, ms = 600) {
  await page.waitForTimeout(ms);
}

async function assertChromeBudget(page: Page) {
  const titleBar = await page.getByTestId('facet-title-bar').boundingBox();
  const viewTabs = await page.getByTestId('facet-view-tabs').boundingBox();
  const commandBar = await page.getByTestId('facet-command-bar').boundingBox();
  const statusBar = await page.getByTestId('facet-status-bar').boundingBox();

  expect(titleBar).not.toBeNull();
  expect(viewTabs).not.toBeNull();
  expect(commandBar).not.toBeNull();
  expect(statusBar).not.toBeNull();

  // Top view/file tabs must stay compact (<= 26px) and total vertical chrome <= 120px at 1280x800.
  expect(viewTabs!.height).toBeLessThanOrEqual(26);
  const totalVerticalChrome =
    titleBar!.height + viewTabs!.height + commandBar!.height + statusBar!.height;
  expect(totalVerticalChrome).toBeLessThanOrEqual(120);
}

test.describe('PRISM v1 Full GUI Walkthrough (Continuous 1280x800 Recording)', () => {
  test('exercises all 8 PRISM v1 GUI flows in continuous 1280x800 video', async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    await assertChromeBudget(page);
    await pause(page, 700);

    // -------------------------------------------------------------------------
    // 1. Project Home Hub & Multi-Project Explorer switching
    // -------------------------------------------------------------------------
    await test.step('demo:V1-01 — Project Home Hub & Multi-Project Explorer switching', async () => {
      await page.getByTestId('activity-home-btn').click();
      await expect(page.getByTestId('home-hub-view')).toBeVisible();
      await expect(
        page.getByTestId('home-workspace-card-acrobat-reader-clone'),
      ).toBeVisible();
      await expect(
        page.getByTestId('home-workspace-card-prism-telemetry-cli'),
      ).toBeVisible();
      await assertChromeBudget(page);
      await pause(page, 750);

      // Open second workspace so multiple projects live side-by-side in left Explorer
      await page
        .getByTestId('home-open-workspace-prism-telemetry-cli')
        .click();
      await expect(page.getByTestId('home-hub-view')).toHaveCount(0);

      const explorer = page.getByTestId('side-panel-explorer');
      await expect(explorer).toContainText('Acrobat Reader Clone');
      await expect(explorer).toContainText('PRISM Telemetry CLI');

      // Top <=26px tabs are strictly for views/files — never workspace names
      const tabsText = await page.getByTestId('facet-view-tabs').textContent();
      expect(tabsText).toContain('Kanban');
      expect(tabsText).toContain('Gantt');
      expect(tabsText).toContain('Vertical Slices Matrix');
      expect(tabsText).not.toContain('Acrobat Reader Clone');
      expect(tabsText).not.toContain('PRISM Telemetry CLI');

      await expect(page.getByTestId('kanban-card-P01')).toBeVisible();
      await expect(page.getByTestId('facet-status-bar')).toContainText(
        'Harness: claude',
      );
      await pause(page, 700);

      // Switch back to Acrobat Reader Clone via left Explorer
      await page
        .getByTestId('explorer-workspace-acrobat-reader-clone')
        .click();
      await expect(page.getByTestId('kanban-card-T01')).toBeVisible();
      await expect(page.getByTestId('facet-status-bar')).toContainText(
        'Harness: opencode',
      );
      await assertChromeBudget(page);
      await pause(page, 600);
    });

    // -------------------------------------------------------------------------
    // 2. Unified 3-step Setup Wizard modal
    // -------------------------------------------------------------------------
    await test.step('demo:V1-02 — Unified 3-step Setup Wizard modal', async () => {
      await page.getByTestId('activity-home-btn').click();
      await expect(page.getByTestId('home-hub-view')).toBeVisible();
      await pause(page, 450);

      await page.getByTestId('home-new-project-btn').click();
      await expect(page.getByTestId('setup-wizard-modal')).toBeVisible();
      await expect(page.getByTestId('setup-wizard-stepper')).toBeVisible();
      await expect(page.getByTestId('wizard-step-1')).toBeVisible();
      await expect(page.getByTestId('wizard-due-diligence-notice')).toContainText(
        'Generic Prompt Due Diligence',
      );
      await pause(page, 600);

      // Step 1: Discovery Q&A + Ask Planning Agent
      await page.getByTestId('wizard-project-name').fill('Pulse Audio Studio');
      await pause(page, 450);
      await page.getByTestId('wizard-dispatch-planning-btn').click();
      await expect(page.getByTestId('wizard-planning-response')).toBeVisible();
      await expect(page.getByTestId('wizard-planning-response')).toContainText(
        'claude-agent/claude-sonnet-5',
      );
      await pause(page, 750);
      await page.getByTestId('wizard-next-btn').click();

      // Step 2: Harness / Skills / MCP quick check
      await expect(page.getByTestId('wizard-step-2')).toBeVisible();
      await page.getByTestId('wizard-harness-select').click();
      await pause(page, 400);
      await page.getByRole('option', { name: 'claude' }).click();
      await pause(page, 650);
      await page.getByTestId('wizard-next-btn').click();

      // Step 3: WYSIWYG PRD preview + slice confirmation
      await expect(page.getByTestId('wizard-step-3')).toBeVisible();
      await expect(page.getByTestId('wizard-ai-summary')).toContainText(
        'Pulse Audio Studio',
      );
      await expect(page.getByTestId('wizard-prd-preview')).toContainText(
        'PRD — Pulse Audio Studio',
      );
      await pause(page, 750);

      await page.getByTestId('wizard-create-btn').click();
      await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);
      await expect(page.getByTestId('side-panel-explorer')).toContainText(
        'Pulse Audio Studio',
      );
      await expect(page.getByTestId('kanban-card-S01')).toBeVisible();
      await pause(page, 650);

      // Return to Acrobat Reader Clone to showcase the full 7-ticket / 3-milestone DAG
      await page
        .getByTestId('explorer-workspace-acrobat-reader-clone')
        .click();
      await expect(page.getByTestId('kanban-card-T01')).toBeVisible();
      await assertChromeBudget(page);
      await pause(page, 550);
    });

    // -------------------------------------------------------------------------
    // 3. Planning perspectives: Kanban, Gantt, and Vertical Slices Matrix
    // -------------------------------------------------------------------------
    await test.step('demo:V1-03 — Kanban, Gantt orthogonal elbows, and Vertical Slices Matrix', async () => {
      // Kanban: model badge hover rationale
      await page.getByTestId('model-badge-T01').hover();
      await expect(
        page.getByRole('tooltip').filter({
          hasText: 'Promoted to Sonnet to establish clean project skeleton',
        }),
      ).toBeVisible();
      await pause(page, 750);

      // Kanban: right-click ticket card to queue feedback
      await page.getByTestId('kanban-card-T05').click({ button: 'right' });
      await pause(page, 450);
      await page.getByTestId('kanban-context-queue-feedback').click();
      await page
        .getByTestId('kanban-feedback-input')
        .fill('Highlight search hit count in the title bar.');
      await pause(page, 450);
      await page.getByTestId('kanban-feedback-submit').click();
      await expect(page.getByTestId('facet-inspector')).toBeVisible();
      await expect(page.getByTestId('inspector-planning-chat')).toContainText(
        'Highlight search hit count in the title bar.',
      );
      await pause(page, 650);
      await page.getByTestId('inspector-close-btn').click();
      await expect(page.getByTestId('facet-inspector')).toHaveCount(0);
      await pause(page, 400);

      // Gantt: parallel waves, strictly 90-degree orthogonal SVG elbows, and milestone badges
      await page.getByTestId('view-tab-gantt').click();
      await expect(page.getByTestId('view-gantt')).toBeVisible();
      await expect(page.getByTestId('gantt-wave-0')).toContainText('Wave 0');
      await expect(page.getByTestId('gantt-wave-4')).toContainText('Wave 4');
      await expect(
        page.getByTestId('gantt-milestone-m1-core-viewer'),
      ).toContainText('v0.1.0');

      const pathCount = await page.getByTestId('gantt-connector-path').count();
      expect(pathCount).toBeGreaterThanOrEqual(6);
      for (let i = 0; i < pathCount; i++) {
        const d = await page
          .getByTestId('gantt-connector-path')
          .nth(i)
          .getAttribute('d');
        expect(d).not.toBeNull();
        expect(d!).toMatch(/^M\s[\d.\sHV-]+$/);
        expect(d!).not.toMatch(/[LCQA]/i);
      }
      await pause(page, 750);

      // Milestone Stand-Up Review badge preview from Gantt
      await page.getByTestId('gantt-watch-review-m1-core-viewer').click();
      await expect(page.getByTestId('standup-review-dialog')).toBeVisible();
      await pause(page, 650);
      await page.getByRole('button', { name: 'Close' }).click();
      await expect(page.getByTestId('standup-review-dialog')).toHaveCount(0);

      // Vertical Slices Matrix
      await page.getByTestId('view-tab-matrix').click();
      await expect(page.getByTestId('view-matrix')).toBeVisible();
      await expect(
        page.getByTestId('matrix-layer-header-PDF Parser'),
      ).toBeVisible();
      await expect(
        page.getByTestId('matrix-layer-header-UI / Viewport'),
      ).toContainText('Output layer');
      await expect(
        page.getByTestId('matrix-cell-T01-UI / Viewport'),
      ).toHaveAttribute('data-impacted', 'true');
      await expect(
        page.getByTestId('matrix-cell-T01-PDF Parser'),
      ).toHaveAttribute('data-impacted', 'false');
      await assertChromeBudget(page);
      await pause(page, 750);

      // Return to Kanban for Inspector & Execution flows
      await page.getByTestId('view-tab-kanban').click();
      await expect(page.getByTestId('view-kanban')).toBeVisible();
      await pause(page, 450);
    });

    // -------------------------------------------------------------------------
    // 4. On-demand Inspector (models policy, escalation banner, Send All Feedback)
    // -------------------------------------------------------------------------
    await test.step('demo:V1-04 — On-demand Inspector: models policy, escalation banner, Send All Feedback', async () => {
      await page.getByTestId('kanban-card-T05').click();
      const inspector = page.getByTestId('facet-inspector');
      await expect(inspector).toBeVisible();
      const box = await inspector.boundingBox();
      expect(box).not.toBeNull();
      expect(box!.width).toBeGreaterThanOrEqual(250);
      expect(box!.width).toBeLessThanOrEqual(272);
      await pause(page, 500);

      // Refresh discovered models & select from [models] policy-filtered dropdown
      await page.getByTestId('inspector-refresh-models-btn').click();
      await expect(page.getByTestId('inspector-models-status')).toContainText(
        'verified',
      );
      await page.getByTestId('inspector-model-override').click();
      await expect(
        page.getByRole('option', { name: /inkling-2-mini/ }),
      ).toBeVisible();
      await pause(page, 550);
      await page.getByRole('option', { name: /inkling-2-mini/ }).click();
      await expect(page.getByTestId('model-badge-T05')).toContainText(
        'inkling-2-mini',
      );
      await pause(page, 550);

      // Planning Chat "Send All Feedback" dispatch from Inspector
      await page.getByTestId('inspector-send-all-feedback-btn').click();
      await expect(page.getByTestId('inspector-planning-response')).toBeVisible();
      await pause(page, 700);

      // Open blocked ticket T07 -> Escalation Resolution Banner
      await page.getByTestId('kanban-card-T07').click();
      await expect(page.getByTestId('inspector-escalation-banner')).toBeVisible();
      await expect(
        page.getByTestId('inspector-escalation-banner'),
      ).toContainText('Escalated to planning');
      await pause(page, 650);

      await page
        .getByTestId('inspector-escalation-note')
        .fill('Approved: invalidate digital signatures on flattened export.');
      await pause(page, 450);
      await page.getByTestId('inspector-resolve-escalation-btn').click();
      await expect(page.getByTestId('inspector-escalation-banner')).toHaveCount(0);
      await expect(page.getByTestId('kanban-column-queued')).toContainText('T07');
      await pause(page, 650);

      // Also dispatch remaining queued Kanban feedback if present
      const kanbanSendAll = page.getByTestId('kanban-send-all-feedback-btn');
      if ((await kanbanSendAll.count()) > 0) {
        await kanbanSendAll.click();
        await expect(
          page.getByTestId('kanban-feedback-dispatch-banner'),
        ).toBeVisible();
        await pause(page, 600);
      }

      await page.getByTestId('inspector-close-btn').click();
      await expect(inspector).toHaveCount(0);
      await assertChromeBudget(page);
      await pause(page, 400);
    });

    // -------------------------------------------------------------------------
    // 5. Full Settings view
    // -------------------------------------------------------------------------
    await test.step('demo:V1-05 — Full Settings: Harness, Models policy, Context limits, State Machines, Agent Specs, Stand-Up', async () => {
      await page.getByTestId('activity-settings-btn').click();
      await expect(page.getByTestId('settings-view')).toBeVisible();
      await assertChromeBudget(page);
      await pause(page, 550);

      // Harness selector switching/checking opencode -> claude -> antigravity
      await expect(page.getByTestId('settings-harness-select')).toContainText(
        'opencode',
      );
      await page.getByTestId('settings-harness-select').click();
      await pause(page, 400);
      await page.getByRole('option', { name: 'claude' }).click();
      await expect(page.getByTestId('settings-harness-select')).toContainText(
        'claude',
      );
      await pause(page, 450);

      await page.getByTestId('settings-harness-select').click();
      await pause(page, 400);
      await page.getByRole('option', { name: 'antigravity' }).click();
      await expect(page.getByTestId('settings-harness-select')).toContainText(
        'antigravity',
      );
      await pause(page, 550);

      // [models] policy & tier aliases + Refresh models + inkling-2-mini endpoint check
      const modelsSection = page.getByTestId('settings-section-models');
      await modelsSection.scrollIntoViewIfNeeded();
      await expect(
        page.getByTestId('settings-endpoint-row-inkling-2-mini'),
      ).toContainText('https://local-llm.example:18753/v1');
      await pause(page, 500);

      await page.getByTestId('settings-check-endpoint-inkling-2-mini').click();
      await expect(
        page.getByTestId('settings-endpoint-check-result'),
      ).toContainText('/v1/models OK');
      await pause(page, 650);

      await page.getByTestId('settings-refresh-models-btn').click();
      await expect(
        page.getByTestId('settings-models-verification-badge'),
      ).toContainText('Verified');
      await pause(page, 500);

      await page
        .getByTestId('settings-models-allowed')
        .fill('claude-sonnet-5-5, inkling-2-mini, claude-haiku-5-5');
      await page.getByTestId('settings-models-denied').fill('claude-haiku-5-5');
      await page.getByTestId('settings-alias-balanced').fill('claude-sonnet-5-5');
      await expect(
        page.getByTestId('settings-effective-models-pool'),
      ).toContainText('Effective selectable pool (2)');
      await pause(page, 700);

      // [context_limits]
      const limitsSection = page.getByTestId('settings-section-context-limits');
      await limitsSection.scrollIntoViewIfNeeded();
      await page.getByTestId('settings-limit-claude-opus').fill('185000');
      await pause(page, 600);

      // Dual State Machine Tabular + Diagram toggle
      const smSection = page.getByTestId('settings-section-state-machines');
      await smSection.scrollIntoViewIfNeeded();
      await page.getByTestId('sm-machine-implementation').click();
      await expect(page.getByTestId('sm-tabular-editor')).toBeVisible();
      await pause(page, 550);

      await page.getByTestId('sm-policy-select').click();
      await pause(page, 350);
      await page.getByRole('option', { name: /Next \/ previous only/i }).click();
      await pause(page, 450);

      await page.getByTestId('sm-mode-diagram').click();
      await expect(page.getByTestId('sm-diagram-view')).toBeVisible();
      await page.getByTestId('sm-diagram-node-perform_qa').click();
      await expect(page.getByTestId('sm-diagram-view')).toContainText(
        'perform_qa',
      );
      await pause(page, 750);

      // .prism/agents/*.md editor
      const agentSection = page.getByTestId('settings-section-agent-specs');
      await agentSection.scrollIntoViewIfNeeded();
      await page.getByTestId('settings-agent-spec-implementer.md').click();
      await page
        .getByTestId('settings-agent-spec-editor')
        .fill('# Implementer\nStrict vertical-slice TDD implementation agent spec.\n');
      await page.getByTestId('settings-agent-spec-save-btn').click();
      await expect(
        page.getByTestId('settings-agent-spec-saved-badge'),
      ).toBeVisible();
      await pause(page, 650);

      // [standup_review] settings
      const standupSection = page.getByTestId('settings-section-standup-review');
      await standupSection.scrollIntoViewIfNeeded();
      const standupToggle = page.getByTestId('settings-standup-enabled-toggle');
      await standupToggle.click();
      await expect(standupToggle).toBeChecked();
      await expect(
        page.getByTestId('settings-standup-tts-engine'),
      ).toHaveValue('kokoro');
      await pause(page, 650);

      // Save all & close Settings
      await page.getByTestId('settings-save-all-btn').click();
      await expect(page.getByTestId('settings-saved-badge')).toBeVisible();
      await pause(page, 500);
      await page.getByRole('button', { name: 'Close' }).click();
      await expect(page.getByTestId('settings-dialog')).toHaveCount(0);
      await expect(page.getByTestId('facet-status-bar')).toContainText(
        'Harness: antigravity',
      );
      await pause(page, 500);

      // Confirm Inspector model dropdown immediately reflects narrowed [models] policy pool
      await page.getByTestId('kanban-card-T03').click();
      await page.getByTestId('inspector-model-override').click();
      await expect(
        page.getByRole('option', { name: /claude-sonnet-5-5/ }),
      ).toBeVisible();
      await expect(
        page.getByRole('option', { name: /inkling-2-mini/ }),
      ).toBeVisible();
      await expect(
        page.getByRole('option', { name: 'claude-haiku-5-5', exact: true }),
      ).toHaveCount(0);
      await pause(page, 600);
      await page.keyboard.press('Escape');
      await page.getByTestId('inspector-close-btn').click();
      await assertChromeBudget(page);
    });

    // -------------------------------------------------------------------------
    // 6. Discoverable Engineering Drawer + embedded Monaco Editor tab
    // -------------------------------------------------------------------------
    await test.step('demo:V1-06 — Discoverable Engineering Drawer, Monaco Editor tab, Git Diff & Audit', async () => {
      await expect(page.getByTestId('engineering-drawer')).toHaveCount(0);

      // Double-click workspace file in Explorer -> opens embedded Monaco Editor top tab
      await page.getByTestId('explorer-file-src/lib.rs').dblclick();
      await expect(page.getByTestId('file-tab-src/lib.rs')).toBeVisible();
      await expect(page.getByTestId('monaco-code-editor-view')).toBeVisible();
      await expect(page.getByTestId('monaco-editor-filepath')).toContainText(
        'src/lib.rs',
      );
      await assertChromeBudget(page);
      await pause(page, 750);

      // Open Engineering Drawer -> Side-by-side Git & Release Diff
      await page.getByTestId('status-engineering-drawer-toggle').click();
      await expect(page.getByTestId('engineering-drawer')).toBeVisible();
      await expect(page.getByTestId('drawer-panel-git')).toBeVisible();
      await expect(page.getByTestId('git-side-by-side-diff')).toContainText(
        'src/lib.rs',
      );
      await expect(
        page.getByTestId('git-stable-tag-prism-stable-v0.1.0'),
      ).toBeVisible();
      await assertChromeBudget(page);
      await pause(page, 750);

      // Switch to Audit & Observability -> token bars + execution logs
      await page.getByTestId('drawer-tab-audit').click();
      await expect(page.getByTestId('drawer-panel-audit')).toBeVisible();
      await expect(page.getByTestId('audit-token-bar-T01')).toBeVisible();
      await expect(page.getByTestId('audit-token-bar-T03')).toBeVisible();
      await expect(page.getByTestId('audit-logs-panel')).toContainText(
        'cargo clippy',
      );
      await assertChromeBudget(page);
      await pause(page, 700);
    });

    // -------------------------------------------------------------------------
    // 7. Live execution controls (Run / Pause / Resume) + Launch Stable/Experimental
    // -------------------------------------------------------------------------
    await test.step('demo:V1-07 — Live execution Run/Pause/Resume & Launch Stable/Experimental', async () => {
      // Return to Kanban with Audit drawer visible so live progression shows in both
      await page.getByTestId('view-tab-kanban').click();
      await expect(page.getByTestId('view-kanban')).toBeVisible();
      await pause(page, 450);

      const runBtn = page.getByTestId('exec-run-btn');
      const pauseBtn = page.getByTestId('exec-pause-btn');
      const resumeBtn = page.getByTestId('exec-resume-btn');

      // Run
      await expect(runBtn).toBeEnabled();
      await runBtn.click();
      await expect(pauseBtn).toBeEnabled();
      await expect(
        page.getByTestId('kanban-column-in_progress'),
      ).toContainText('T05');
      await expect(page.getByTestId('audit-logs-panel')).toContainText(
        'make_it_red -> make_it_green',
      );
      await expect(page.getByTestId('audit-logs-panel')).toContainText(
        'required_command `cargo test` passed (exit 0)',
      );
      await pause(page, 750);

      // Pause
      await pauseBtn.click();
      await expect(resumeBtn).toBeEnabled();
      await pause(page, 600);

      // Resume
      await resumeBtn.click();
      await expect(pauseBtn).toBeEnabled();
      await pause(page, 700);

      // Clean pause
      await pauseBtn.click();
      await expect(resumeBtn).toBeEnabled();
      await pause(page, 450);

      // Header Launch: Stable execution + output banner
      await page.getByTestId('launch-mode-stable').click();
      await page.getByTestId('launch-app-btn').click();
      await expect(page.getByTestId('launch-output-banner')).toContainText(
        'STABLE',
      );
      await expect(page.getByTestId('launch-output-banner')).toContainText(
        'prism-stable-v0.1.0',
      );
      await pause(page, 750);

      // Header Launch: Experimental execution + output banner
      await page.getByTestId('launch-mode-experimental').click();
      await page.getByTestId('launch-app-btn').click();
      await expect(page.getByTestId('launch-output-banner')).toContainText(
        'EXPERIMENTAL',
      );
      await expect(page.getByTestId('launch-output-banner')).toContainText(
        'HEAD',
      );
      await expect(page.getByTestId('audit-logs-panel')).toContainText(
        'launch:experimental',
      );
      await pause(page, 750);

      // Close Engineering Drawer
      await page.getByTestId('engineering-drawer-close-btn').click();
      await expect(page.getByTestId('engineering-drawer')).toHaveCount(0);
      await assertChromeBudget(page);
      await pause(page, 450);
    });

    // -------------------------------------------------------------------------
    // 8. Light <-> VS Code Dark+ theme toggle & strict <= 120px chrome assertion
    // -------------------------------------------------------------------------
    await test.step('demo:V1-08 — Light <-> VS Code Dark+ theme parity & <= 120px vertical chrome', async () => {
      const shell = page.getByTestId('facet-shell');
      const main = page.getByTestId('facet-main-content');
      const titleBar = page.getByTestId('facet-title-bar');
      const statusBar = page.getByTestId('facet-status-bar');

      await expect(shell).toHaveAttribute('data-theme-mode', 'dark+');
      await expect(main).toHaveCSS('background-color', 'rgb(30, 30, 30)');
      await expect(statusBar).toHaveCSS('background-color', 'rgb(0, 122, 204)');
      await assertChromeBudget(page);
      await pause(page, 600);

      // Toggle to Light theme
      await page.getByTestId('theme-toggle-btn').click();
      await expect(shell).toHaveAttribute('data-theme-mode', 'light');
      await expect(main).toHaveCSS('background-color', 'rgb(255, 255, 255)');
      await expect(titleBar).toHaveCSS('background-color', 'rgb(243, 243, 243)');
      await assertChromeBudget(page);
      await pause(page, 800);

      // Preview Gantt in Light theme as well
      await page.getByTestId('view-tab-gantt').click();
      await expect(page.getByTestId('view-gantt')).toBeVisible();
      await assertChromeBudget(page);
      await pause(page, 650);

      // Toggle back to VS Code Dark+ and finalize on Kanban
      await page.getByTestId('theme-toggle-btn').click();
      await expect(shell).toHaveAttribute('data-theme-mode', 'dark+');
      await expect(main).toHaveCSS('background-color', 'rgb(30, 30, 30)');
      await page.getByTestId('view-tab-kanban').click();
      await expect(page.getByTestId('view-kanban')).toBeVisible();
      await assertChromeBudget(page);
      await pause(page, 800);
    });
  });
});
