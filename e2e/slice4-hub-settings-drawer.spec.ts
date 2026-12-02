import { expect, test, type Page } from '@playwright/test';

async function assertChromeBudget(page: Page) {
  const titleBar = await page.getByTestId('facet-title-bar').boundingBox();
  const viewTabs = await page.getByTestId('facet-view-tabs').boundingBox();
  const commandBar = await page.getByTestId('facet-command-bar').boundingBox();
  const statusBar = await page.getByTestId('facet-status-bar').boundingBox();

  expect(titleBar).not.toBeNull();
  expect(viewTabs).not.toBeNull();
  expect(commandBar).not.toBeNull();
  expect(statusBar).not.toBeNull();

  const totalVerticalChrome =
    titleBar!.height + viewTabs!.height + commandBar!.height + statusBar!.height;
  expect(totalVerticalChrome).toBeLessThanOrEqual(120);
}

test.describe('PRISM Slice 4 — Home Hub, Setup Wizard, Full Settings & Engineering Drawer', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
  });

  test('navigates Home Hub, isolates multiple open workspaces in Explorer, and preserves single-source navigation', async ({
    page,
  }) => {
    await assertChromeBudget(page);

    // Open Home Hub via Activity Bar Home icon
    await page.getByTestId('activity-home-btn').click();
    await expect(page.getByTestId('home-hub-view')).toBeVisible();
    await expect(
      page.getByTestId('home-workspace-card-acrobat-reader-clone'),
    ).toBeVisible();
    await expect(
      page.getByTestId('home-workspace-phase-acrobat-reader-clone'),
    ).toContainText('QA & Verification');
    await expect(
      page.getByTestId('home-workspace-progress-acrobat-reader-clone'),
    ).toContainText('2 / 7 verified');
    await assertChromeBudget(page);

    // Open second workspace (PRISM Telemetry CLI)
    await page.getByTestId('home-open-workspace-prism-telemetry-cli').click();
    await expect(page.getByTestId('home-hub-view')).toHaveCount(0);

    // Both open workspaces live simultaneously in left Explorer
    const explorer = page.getByTestId('side-panel-explorer');
    await expect(explorer).toContainText('Acrobat Reader Clone');
    await expect(explorer).toContainText('PRISM Telemetry CLI');

    // Single-source navigation: top tabs contain views only, never workspace names
    const tabsText = await page.getByTestId('facet-view-tabs').textContent();
    expect(tabsText).not.toContain('Acrobat Reader Clone');
    expect(tabsText).not.toContain('PRISM Telemetry CLI');

    // Verify isolated DAG & config for PRISM Telemetry CLI
    await expect(page.getByTestId('kanban-card-P01')).toBeVisible();
    await expect(page.getByTestId('kanban-card-T01')).toHaveCount(0);
    await expect(page.getByTestId('facet-status-bar')).toContainText('Harness: claude');

    // Switch back to Acrobat Reader Clone in Explorer
    await page.getByTestId('explorer-workspace-acrobat-reader-clone').click();
    await expect(page.getByTestId('kanban-card-T01')).toBeVisible();
    await expect(page.getByTestId('kanban-card-P01')).toHaveCount(0);
    await expect(page.getByTestId('facet-status-bar')).toContainText('Harness: opencode');
    await assertChromeBudget(page);
  });

  test('completes Unified New Project Setup Wizard Modal with single stepper and loads new workspace', async ({
    page,
  }) => {
    // Open Home Hub via Ctrl+P Command Palette
    await page.keyboard.press('Control+p');
    await expect(page.getByTestId('command-palette-dialog')).toBeVisible();
    await page.getByTestId('command-palette-input').fill('Home Hub');
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('home-hub-view')).toBeVisible();

    // Launch Setup Wizard Modal
    await page.getByTestId('home-new-project-btn').click();
    await expect(page.getByTestId('setup-wizard-modal')).toBeVisible();
    await expect(page.getByTestId('setup-wizard-stepper')).toBeVisible();

    // Step 1: Discovery ("Grill me") + Generic Prompt Due Diligence notice + Planning model
    await expect(page.getByTestId('wizard-step-1')).toBeVisible();
    await expect(page.getByTestId('wizard-due-diligence-notice')).toContainText(
      'Generic Prompt Due Diligence',
    );
    await page.getByTestId('wizard-project-name').fill('Vector Notes');
    await page.getByTestId('wizard-planning-model-select').click();
    await page.getByRole('option', { name: 'inkling-2-mini' }).click();
    await page.getByTestId('wizard-next-btn').click();

    // Step 2: Harness / Skills / MCP quick check
    await expect(page.getByTestId('wizard-step-2')).toBeVisible();
    await page.getByTestId('wizard-harness-select').click();
    await page.getByRole('option', { name: 'claude' }).click();
    await page.getByTestId('wizard-next-btn').click();

    // Step 3: Spec & PRD preview (with top AI summary block) + Slice confirmation
    await expect(page.getByTestId('wizard-step-3')).toBeVisible();
    await expect(page.getByTestId('wizard-ai-summary')).toContainText('Vector Notes');
    await expect(page.getByTestId('wizard-ai-summary')).toContainText('inkling-2-mini');
    await expect(page.getByTestId('wizard-prd-preview')).toContainText('PRD — Vector Notes');

    // Create & open workspace
    await page.getByTestId('wizard-create-btn').click();
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);
    await expect(page.getByTestId('side-panel-explorer')).toContainText('Vector Notes');
    await expect(page.getByTestId('kanban-card-S01')).toBeVisible();
    await expect(page.getByTestId('facet-status-bar')).toContainText('Harness: claude');
    await assertChromeBudget(page);
  });

  test('round-trips Full Settings View including Harness, Context Limits, Dual State Machine (Tabular/Diagram), Agent Specs, and Stand-Up Review', async ({
    page,
  }) => {
    await page.getByTestId('activity-settings-btn').click();
    await expect(page.getByTestId('settings-view')).toBeVisible();
    await assertChromeBudget(page);

    // 1. Change pluggable harness to codex
    await page.getByTestId('settings-harness-select').click();
    await page.getByRole('option', { name: 'codex' }).click();

    // 2. Adjust model-aware [context_limits]
    await page.getByTestId('settings-limit-claude-opus').fill('185000');

    // 3. Dual State Machine: switch to Implementation, change policy, toggle Tabular -> Diagram
    await page.getByTestId('sm-machine-implementation').click();
    await page.getByTestId('sm-policy-select').click();
    await page.getByRole('option', { name: /Next \/ previous only/i }).click();

    await expect(page.getByTestId('sm-tabular-editor')).toBeVisible();
    await page.getByTestId('sm-mode-diagram').click();
    await expect(page.getByTestId('sm-diagram-view')).toBeVisible();
    await page.getByTestId('sm-diagram-node-perform_qa').click();
    await expect(page.getByTestId('sm-diagram-view')).toContainText('perform_qa');
    await expect(page.getByTestId('sm-diagram-view')).toContainText('next_previous_only');

    // 4. Inline .prism/agents/*.md editor
    await page.getByTestId('settings-agent-spec-implementer.md').click();
    await page
      .getByTestId('settings-agent-spec-editor')
      .fill('# Implementer\nStrict TDD vertical slice spec updated in E2E.\n');
    await page.getByTestId('settings-agent-spec-save-btn').click();
    await expect(page.getByTestId('settings-agent-spec-saved-badge')).toBeVisible();

    // 5. Preserved Slice 5 [standup_review] opt-in toggle
    await page.getByTestId('settings-standup-enabled-toggle').click();
    await expect(page.getByTestId('settings-standup-enabled-toggle')).toBeChecked();

    // Save full configuration and verify round-trip after closing & reopening Settings
    await page.getByTestId('settings-save-all-btn').click();
    await expect(page.getByTestId('settings-saved-badge')).toBeVisible();

    await page.getByRole('button', { name: 'Close' }).click();
    await expect(page.getByTestId('settings-dialog')).toHaveCount(0);
    await expect(page.getByTestId('facet-status-bar')).toContainText('Harness: codex');

    await page.getByTestId('activity-settings-btn').click();
    await expect(page.getByTestId('settings-limit-claude-opus')).toHaveValue('185000');
    await expect(page.getByTestId('settings-standup-enabled-toggle')).toBeChecked();
    await page.getByTestId('sm-machine-implementation').click();
    await expect(page.getByTestId('sm-policy-select')).toContainText('Next / previous only');
    await page.getByTestId('settings-agent-spec-implementer.md').click();
    await expect(page.getByTestId('settings-agent-spec-editor')).toHaveValue(
      /# Implementer\nStrict TDD vertical slice spec updated in E2E\./,
    );
    await assertChromeBudget(page);
  });

  test('toggles Discoverable Engineering Drawer (Git Diff + Audit Bars) and opens workspace file in Monaco Editor tab', async ({
    page,
  }) => {
    // Hidden by default
    await expect(page.getByTestId('engineering-drawer')).toHaveCount(0);

    // Toggle open from Status Bar
    await page.getByTestId('status-engineering-drawer-toggle').click();
    await expect(page.getByTestId('engineering-drawer')).toBeVisible();
    await assertChromeBudget(page);

    // Git & Release Diff tab
    await expect(page.getByTestId('drawer-panel-git')).toBeVisible();
    await expect(page.getByTestId('git-side-by-side-diff')).toContainText('src/lib.rs');
    await expect(page.getByTestId('git-stable-tag-prism-stable-v0.1.0')).toBeVisible();

    // Audit & Observability tab
    await page.getByTestId('drawer-tab-audit').click();
    await expect(page.getByTestId('drawer-panel-audit')).toBeVisible();
    await expect(page.getByTestId('audit-token-bar-T01')).toBeVisible();
    await expect(page.getByTestId('audit-token-bar-T03')).toBeVisible();
    await expect(page.getByTestId('audit-logs-panel')).toContainText('cargo clippy');

    // Double-click workspace file in Explorer -> opens in embedded Monaco Editor as a top file tab
    await page.getByTestId('explorer-file-src/lib.rs').dblclick();
    await expect(page.getByTestId('file-tab-src/lib.rs')).toBeVisible();
    await expect(page.getByTestId('monaco-code-editor-view')).toBeVisible();
    await expect(page.getByTestId('monaco-editor-filepath')).toContainText('src/lib.rs');

    // Strictly enforce <= 120px vertical chrome budget with drawer + Monaco tab open
    await assertChromeBudget(page);

    // Close Engineering Drawer -> hidden again
    await page.getByTestId('engineering-drawer-close-btn').click();
    await expect(page.getByTestId('engineering-drawer')).toHaveCount(0);
  });
});
