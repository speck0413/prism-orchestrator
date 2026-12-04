import { expect, test } from '@playwright/test';
import { openView, openTab, assertChromeBudget } from './ribbon-nav';

test.describe('PRISM Facet UI Shell (Slice 3)', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
  });

  test('keeps the fixed chrome to the ribbon plus the status bar, and toggles the side panel with Ctrl+B', async ({
    page,
  }) => {
    const ribbon = await page.getByTestId('facet-ribbon').boundingBox();
    const tabRow = await page.getByTestId('ribbon-tab-row').boundingBox();
    const commandRow = await page.getByTestId('ribbon-command-row').boundingBox();
    const statusBar = await page.getByTestId('facet-status-bar').boundingBox();
    expect(ribbon).not.toBeNull();
    expect(statusBar).not.toBeNull();

    expect(tabRow!.height).toBe(40);
    expect(commandRow!.height).toBe(60);
    expect(statusBar!.height).toBe(22);
    await assertChromeBudget(page);

    // The old rows are gone: no title bar, command bar, view tab strip or activity bar.
    for (const id of ['facet-title-bar', 'facet-command-bar', 'facet-view-tabs', 'facet-activity-bar']) {
      await expect(page.getByTestId(id)).toHaveCount(0);
    }

    // Side panel Explorer + Outline toggled by Ctrl+B
    const sidePanel = page.getByTestId('facet-side-panel');
    await expect(sidePanel).toBeVisible();
    // The Plan tab is shown first: tickets under their milestone.
    await expect(page.getByTestId('side-panel-outline')).toContainText('v0.1.0');
    await expect(page.getByTestId('outline-ticket-T01')).toBeVisible();
    await page.getByTestId('side-tab-files').click();
    await expect(page.getByTestId('side-panel-explorer')).toContainText(
      'Acrobat Reader Clone',
    );
    await page.getByTestId('side-tab-plan').click();

    await page.keyboard.press('Control+b');
    await expect(sidePanel).toHaveCount(0);
    await page.keyboard.press('Control+b');
    await expect(sidePanel).toBeVisible();

    // Views live under Home and View (Timeline and Coverage under "More views" on Home).
    // Low-priority commands drop their visible label at narrower widths, so read the
    // accessible names (always present) rather than the visible text.
    const homeCommands = (
      await page
        .getByTestId('ribbon-command-row')
        .locator('[aria-label]')
        .evaluateAll((els) => els.map((e) => e.getAttribute('aria-label')))
    ).join(' | ');
    expect(homeCommands).toContain('Board');
    expect(homeCommands).toContain('Activity');
    expect(homeCommands).toContain('Specification');
    expect(homeCommands).toContain('More views');
    await openTab(page, 'view');
    const viewCommands = await page.getByTestId('ribbon-command-row').textContent();
    expect(viewCommands).toContain('Timeline');
    expect(viewCommands).toContain('Coverage');
  });

  test('supports Light and Dark theme parity switching', async ({
    page,
  }) => {
    const shell = page.getByTestId('facet-shell');
    const main = page.getByTestId('facet-main-content');
    const tabRow = page.getByTestId('ribbon-tab-row');
    const commandRow = page.getByTestId('ribbon-command-row');
    const statusBar = page.getByTestId('facet-status-bar');

    // Verify the dark token palette
    await expect(shell).toHaveAttribute('data-theme-mode', 'dark');
    await expect(main).toHaveCSS('background-color', 'rgb(20, 22, 26)'); // #14161A
    await expect(tabRow).toHaveCSS('background-color', 'rgb(28, 31, 37)'); // #1C1F25
    await expect(commandRow).toHaveCSS('background-color', 'rgb(20, 22, 26)'); // #14161A
    await expect(statusBar).toHaveCSS('background-color', 'rgb(28, 31, 37)'); // #1C1F25, the neutral surface

    // Switch to Light theme
    await page.getByTestId('theme-toggle-btn').click();
    await expect(shell).toHaveAttribute('data-theme-mode', 'light');
    await expect(main).toHaveCSS('background-color', 'rgb(243, 244, 247)'); // #F3F4F7
    await expect(tabRow).toHaveCSS('background-color', 'rgb(255, 255, 255)'); // #FFFFFF
    await expect(commandRow).toHaveCSS('background-color', 'rgb(243, 244, 247)'); // #F3F4F7
    await expect(statusBar).toHaveCSS('background-color', 'rgb(255, 255, 255)'); // #FFFFFF

    // Switch back to Dark
    await page.getByTestId('theme-toggle-btn').click();
    await expect(shell).toHaveAttribute('data-theme-mode', 'dark');
  });

  test('opens Command Palette via Ctrl+P (primary) and Ctrl+K (mirrored backup)', async ({
    page,
  }) => {
    const dialog = page.getByTestId('command-palette-dialog');
    await expect(dialog).toHaveCount(0);

    // Ctrl+P primary
    await page.keyboard.press('Control+p');
    await expect(dialog).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);

    // Ctrl+K mirrored backup
    await page.keyboard.press('Control+k');
    await expect(dialog).toBeVisible();
    await page.getByTestId('command-palette-input').fill('Timeline');
    await page.keyboard.press('Enter');
    await expect(dialog).toHaveCount(0);
    await expect(page.getByTestId('view-gantt')).toBeVisible();
  });

  test('toggles on-demand right Inspector, overrides model, and queues Planning Chat', async ({
    page,
  }) => {
    const inspector = page.getByTestId('facet-inspector');
    // Hidden when nothing is selected
    await expect(inspector).toHaveCount(0);

    // Select ticket T03 -> Details opens at its fixed width
    await page.getByTestId('kanban-card-T03').click();
    await expect(inspector).toBeVisible();
    const box = await inspector.boundingBox();
    expect(box).not.toBeNull();
    expect(box!.width).toBeGreaterThanOrEqual(300);
    expect(box!.width).toBeLessThanOrEqual(340);

    // Shows rationale and allows manual model override
    await expect(page.getByTestId('inspector-model-rationale')).toContainText(
      'Sonnet handles tile eviction cache',
    );
    await page.getByTestId('inspector-model-override').click();
    await page.getByRole('option', { name: 'claude-opus' }).click();
    await expect(page.getByTestId('model-badge-T03')).toContainText('Opus');

    // Queue a planning chat note
    await page
      .getByTestId('inspector-chat-input')
      .fill('Ensure zoom slider snaps cleanly at 100%.');
    await page.getByTestId('inspector-chat-submit').click();
    await expect(page.getByTestId('inspector-planning-chat')).toContainText(
      'Ensure zoom slider snaps cleanly at 100%.',
    );

    // Close Inspector -> hidden again
    await page.getByTestId('inspector-close-btn').click();
    await expect(inspector).toHaveCount(0);
  });

  test('renders Kanban (hover rationale & right-click feedback), Gantt (waves, milestones & orthogonal connectors), Matrix, and Launch mode', async ({
    page,
  }) => {
    // Home › Try it › Open the app: one menu, choosing an entry launches it.
    await openTab(page, 'home');
    await page.getByTestId('launch-app-btn').click();
    await expect(page.getByTestId('launch-mode-stable')).toContainText('Checked version');
    await expect(page.getByTestId('launch-mode-experimental')).toContainText('Latest work in progress');
    await page.getByTestId('launch-mode-experimental').click();
    await expect(page.getByTestId('launch-output-banner')).toBeVisible();
    await expect(page.getByTestId('facet-status-bar')).toContainText(
      'Experimental (HEAD)',
    );

    // Kanban: hover model badge for rationale & right-click feedback queueing
    await page.getByTestId('model-badge-T03').hover();
    // The Launch button's own tooltip can still be fading out; match the badge's tooltip by text.
    await expect(
      page.getByRole('tooltip').filter({
        hasText: 'Sonnet handles tile eviction cache',
      }),
    ).toBeVisible();

    await page.getByTestId('kanban-card-T05').click({ button: 'right' });
    await page.getByTestId('kanban-context-queue-feedback').click();
    await page
      .getByTestId('kanban-feedback-input')
      .fill('Highlight search hit count in the title bar.');
    await page.getByTestId('kanban-feedback-submit').click();
    await expect(page.getByTestId('facet-inspector')).toBeVisible();
    await expect(page.getByTestId('inspector-planning-chat')).toContainText(
      'Highlight search hit count in the title bar.',
    );

    // Gantt view: waves, milestones, and strictly 90-degree orthogonal SVG connectors
    await openView(page, 'gantt');
    await expect(page.getByTestId('view-gantt')).toBeVisible();
    await expect(page.getByTestId('gantt-wave-0')).toContainText('Wave 0');
    await expect(page.getByTestId('gantt-wave-4')).toContainText('Wave 4');
    await expect(page.getByTestId('gantt-milestone-m1-core-viewer')).toContainText(
      'v0.1.0',
    );

    const pathCount = await page.getByTestId('gantt-connector-path').count();
    expect(pathCount).toBeGreaterThanOrEqual(6);
    for (let i = 0; i < pathCount; i++) {
      const d = await page
        .getByTestId('gantt-connector-path')
        .nth(i)
        .getAttribute('d');
      expect(d).not.toBeNull();
      // Strictly orthogonal: only M, H, V commands (no L, C, Q, A diagonals/curves)
      expect(d!).toMatch(/^M\s[\d.\sHV-]+$/);
      expect(d!).not.toMatch(/[LCQA]/i);
    }

    // Vertical Slices Matrix: layers across top, only impacted cells highlighted
    await openView(page, 'matrix');
    await expect(page.getByTestId('view-matrix')).toBeVisible();
    await expect(
      page.getByTestId('matrix-layer-header-PDF Parser'),
    ).toBeVisible();
    await expect(
      page.getByTestId('matrix-layer-header-UI / Viewport'),
    ).toContainText('Output layer');

    // T01 impacts File System & Cache + UI / Viewport, NOT PDF Parser
    await expect(
      page.getByTestId('matrix-cell-T01-File System & Cache'),
    ).toHaveAttribute('data-impacted', 'true');
    await expect(
      page.getByTestId('matrix-cell-T01-UI / Viewport'),
    ).toHaveAttribute('data-impacted', 'true');
    await expect(
      page.getByTestId('matrix-cell-T01-PDF Parser'),
    ).toHaveAttribute('data-impacted', 'false');

    // PRD view
    await openView(page, 'prd');
    await expect(page.getByTestId('view-prd')).toContainText(
      'PRD — Acrobat Reader Clone',
    );
    await expect(page.getByTestId('spec-rail')).toBeVisible();
  });
});
