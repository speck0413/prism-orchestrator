import { gotoSection } from './settings-nav';
import { docEditorFill, docEditorValue } from './doc-field';
import { expect, test } from '@playwright/test';
import { openProjects, assertChromeBudget } from './ribbon-nav';
import { openSection, passStart, toReview } from './wizard-nav';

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
    await openProjects(page);
    await expect(page.getByTestId('home-hub-view')).toBeVisible();
    await expect(
      page.getByTestId('home-workspace-card-acrobat-reader-clone'),
    ).toBeVisible();
    await expect(
      page.getByTestId('home-workspace-phase-acrobat-reader-clone'),
    ).toContainText('Paused');
    await expect(
      page.getByTestId('home-workspace-progress-acrobat-reader-clone'),
    ).toContainText('2 of 7 tickets done');
    await assertChromeBudget(page);

    // Open second workspace (PRISM Telemetry CLI)
    await page.getByTestId('home-open-workspace-prism-telemetry-cli').click();
    await expect(page.getByTestId('home-hub-view')).toHaveCount(0);

    // Both open workspaces live simultaneously in left Explorer
    await page.getByTestId('side-tab-files').click();
    const explorer = page.getByTestId('side-panel-explorer');
    await expect(explorer).toContainText('Acrobat Reader Clone');
    await expect(explorer).toContainText('PRISM Telemetry CLI');

    // Single-source navigation: top tabs contain views only, never workspace names
    // The ribbon's commands are about views and actions, never workspace names (the project
    // switcher in the tab row is the one place the project is named).
    const tabsText = await page.getByTestId('ribbon-command-row').textContent();
    expect(tabsText).not.toContain('Acrobat Reader Clone');
    expect(tabsText).not.toContain('PRISM Telemetry CLI');

    // Verify isolated DAG & config for PRISM Telemetry CLI
    await expect(page.getByTestId('kanban-card-P01')).toBeVisible();
    await expect(page.getByTestId('kanban-card-T01')).toHaveCount(0);
    await expect(page.getByTestId('facet-status-bar')).toContainText('AI tool: OpenCode');

    // Switch back to Acrobat Reader Clone in Explorer
    await page.getByTestId('explorer-workspace-acrobat-reader-clone').click();
    await expect(page.getByTestId('kanban-card-T01')).toBeVisible();
    await expect(page.getByTestId('kanban-card-P01')).toHaveCount(0);
    await expect(page.getByTestId('facet-status-bar')).toContainText('AI tool: Claude Code');
    await assertChromeBudget(page);
  });

  test('completes Unified New Project Setup Wizard Modal with single stepper and loads new workspace', async ({
    page,
  }) => {
    // Open Home Hub via Ctrl+P Command Palette
    await page.keyboard.press('Control+p');
    await expect(page.getByTestId('command-palette-dialog')).toBeVisible();
    await page.getByTestId('command-palette-input').fill('Projects');
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('home-hub-view')).toBeVisible();

    // Launch Setup Wizard Modal
    await page.getByTestId('home-new-project-btn').click();
    await expect(page.getByTestId('setup-wizard-modal')).toBeVisible();
    await expect(page.getByTestId('setup-wizard-stepper')).toBeVisible();

    // Step 1 is the choice, step 2 the description.
    await expect(page.getByTestId('wizard-step-start')).toBeVisible();
    await passStart(page);
    await expect(page.getByTestId('wizard-step-1')).toBeVisible();
    await page.getByTestId('wizard-project-name').fill('Vector Notes');
    await page.getByTestId('wizard-next-btn').click();

    // How it's built: the models and the AI tool, in the collapsed sections.
    await expect(page.getByTestId('wizard-step-2')).toBeVisible();
    await openSection(page, 'wizard-who-toggle');
    await page.getByTestId('wizard-planning-model-select').click();
    await page.getByRole('option', { name: /inkling-2-mini/ }).first().click();
    await openSection(page, 'wizard-advanced-toggle');
    await expect(page.getByTestId('wizard-due-diligence-notice')).toContainText('split into its parts');
    await page.getByTestId('wizard-harness-select').click();
    await page.getByRole('option', { name: /Claude Code/ }).click();
    await page.getByTestId('wizard-next-btn').click();

    // Planning starts at once; Review: the summary block, the specification and the tickets.
    await expect(page.getByTestId('wizard-step-3')).toBeVisible();
    await toReview(page);
    await expect(page.getByTestId('wizard-ai-summary')).toContainText('Vector Notes');
    await expect(page.getByTestId('wizard-ai-summary')).toContainText('inkling-2-mini');
    await expect(page.getByTestId('wizard-prd-preview')).toContainText('PRD — Vector Notes');

    // Create & open workspace
    await page.getByTestId('wizard-create-btn').click();
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);
    await page.getByTestId('side-tab-files').click();
    await expect(page.getByTestId('side-panel-explorer')).toContainText('Vector Notes');
    await expect(page.getByTestId('kanban-card-T01')).toBeVisible();
    await expect(page.getByTestId('facet-status-bar')).toContainText('AI tool: Claude Code');
    await assertChromeBudget(page);
  });

  test('round-trips Full Settings View including Harness, Context Limits, Dual State Machine (Tabular/Diagram), Agent Specs, and Stand-Up Review', async ({
    page,
  }) => {
    await page.getByTestId('activity-settings-btn').click();
    await expect(page.getByTestId('settings-view')).toBeVisible();
    await assertChromeBudget(page);

    // 1. Change the project's AI tool to OpenCode (a tool that was found)
    await page.getByTestId('settings-harness-select').click();
    await page.getByRole('option', { name: 'OpenCode' }).click();

    await gotoSection(page, 'advanced');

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
    await docEditorFill(page, 'settings-agent-spec-editor', '# Implementer\nStrict TDD vertical slice spec updated in E2E.\n');
    // The role file is part of the page's one Save, not a button of its own.
    await expect(page.getByTestId('settings-agent-spec-save-btn')).toHaveCount(0);

    // 5. Preserved Slice 5 [standup_review] opt-in toggle
    await page.getByTestId('settings-standup-enabled-toggle').click();
    await expect(page.getByTestId('settings-standup-enabled-toggle')).toBeChecked();

    // Save full configuration and verify round-trip after closing & reopening Settings
    await page.getByTestId('settings-save-all-btn').click();
    await expect(page.getByTestId('settings-saved-badge')).toBeVisible();

    await page.getByRole('button', { name: 'Close' }).click();
    await expect(page.getByTestId('settings-dialog')).toHaveCount(0);
    await expect(page.getByTestId('facet-status-bar')).toContainText('AI tool: OpenCode');

    await page.getByTestId('activity-settings-btn').click();
    await gotoSection(page, 'advanced');
    await expect(page.getByTestId('settings-limit-claude-opus')).toHaveValue('185000');
    await expect(page.getByTestId('settings-standup-enabled-toggle')).toBeChecked();
    await page.getByTestId('sm-machine-implementation').click();
    await expect(page.getByTestId('sm-policy-select')).toContainText('Next / previous only');
    await page.getByTestId('settings-agent-spec-implementer.md').click();
    await expect
      .poll(() => docEditorValue(page, '.prism/agents/implementer.md'))
      .toMatch(/# Implementer\nStrict TDD vertical slice spec updated in E2E\./);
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

    // Checked versions tab
    await page.getByTestId('drawer-tab-versions').click();
    await expect(page.getByTestId('git-stable-tag-prism-stable-v0.1.0')).toBeVisible();

    // Context use tab
    await page.getByTestId('drawer-tab-context').click();
    await expect(page.getByTestId('audit-token-bar-T01')).toBeVisible();
    await expect(page.getByTestId('audit-token-bar-T03')).toBeVisible();

    // Logs and checks tab
    await page.getByTestId('drawer-tab-audit').click();
    await expect(page.getByTestId('drawer-panel-audit')).toBeVisible();
    await expect(page.getByTestId('audit-logs-panel')).toContainText('cargo clippy');

    // Double-click workspace file in Explorer -> opens in embedded Monaco Editor as a top file tab
    await page.getByTestId('side-tab-files').click();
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
