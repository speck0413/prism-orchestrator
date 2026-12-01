import { expect, test } from '@playwright/test';

test.describe('PRISM Facet UI Shell (Slice 3)', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
  });

  test('enforces <= 120px vertical chrome budget and single-source navigation at 1280x800', async ({
    page,
  }) => {
    const titleBar = await page.getByTestId('facet-title-bar').boundingBox();
    const viewTabs = await page.getByTestId('facet-view-tabs').boundingBox();
    const commandBar = await page.getByTestId('facet-command-bar').boundingBox();
    const statusBar = await page.getByTestId('facet-status-bar').boundingBox();

    expect(titleBar).not.toBeNull();
    expect(viewTabs).not.toBeNull();
    expect(commandBar).not.toBeNull();
    expect(statusBar).not.toBeNull();

    expect(titleBar!.height).toBeGreaterThanOrEqual(28);
    expect(titleBar!.height).toBeLessThanOrEqual(32);
    expect(viewTabs!.height).toBeGreaterThanOrEqual(22);
    expect(viewTabs!.height).toBeLessThanOrEqual(24);
    expect(commandBar!.height).toBe(48);
    expect(statusBar!.height).toBe(22);

    const totalVerticalChrome =
      titleBar!.height + viewTabs!.height + commandBar!.height + statusBar!.height;
    expect(totalVerticalChrome).toBeLessThanOrEqual(120);

    // Activity Bar (44px) with Settings pinned at bottom
    const activityBar = await page.getByTestId('facet-activity-bar').boundingBox();
    const settingsBtn = await page.getByTestId('activity-settings-btn').boundingBox();
    expect(activityBar!.width).toBe(44);
    expect(settingsBtn!.y).toBeGreaterThan(activityBar!.y + activityBar!.height - 60);

    // Side panel Explorer + Outline toggled by Ctrl+B
    const sidePanel = page.getByTestId('facet-side-panel');
    await expect(sidePanel).toBeVisible();
    await expect(page.getByTestId('side-panel-explorer')).toContainText(
      'Acrobat Reader Clone',
    );
    await expect(page.getByTestId('side-panel-outline')).toContainText('Wave 0');

    await page.keyboard.press('Control+b');
    await expect(sidePanel).toHaveCount(0);
    await page.keyboard.press('Control+b');
    await expect(sidePanel).toBeVisible();

    // Top tabs are strictly for open files and views
    const tabsText = await page.getByTestId('facet-view-tabs').textContent();
    expect(tabsText).toContain('Kanban');
    expect(tabsText).toContain('Gantt');
    expect(tabsText).toContain('Vertical Slices Matrix');
    expect(tabsText).toContain('PRD');
  });

  test('supports Light and VS Code Dark+ theme parity switching', async ({
    page,
  }) => {
    const shell = page.getByTestId('facet-shell');
    const main = page.getByTestId('facet-main-content');
    const titleBar = page.getByTestId('facet-title-bar');
    const activityBar = page.getByTestId('facet-activity-bar');
    const statusBar = page.getByTestId('facet-status-bar');

    // Verify exact VS Code Dark+ palette
    await expect(shell).toHaveAttribute('data-theme-mode', 'dark+');
    await expect(main).toHaveCSS('background-color', 'rgb(30, 30, 30)'); // #1e1e1e
    await expect(titleBar).toHaveCSS('background-color', 'rgb(37, 37, 38)'); // #252526
    await expect(activityBar).toHaveCSS('background-color', 'rgb(51, 51, 51)'); // #333333
    await expect(statusBar).toHaveCSS('background-color', 'rgb(0, 122, 204)'); // #007acc

    // Switch to Light theme
    await page.getByTestId('theme-toggle-btn').click();
    await expect(shell).toHaveAttribute('data-theme-mode', 'light');
    await expect(main).toHaveCSS('background-color', 'rgb(255, 255, 255)'); // #ffffff
    await expect(titleBar).toHaveCSS('background-color', 'rgb(243, 243, 243)'); // #f3f3f3
    await expect(statusBar).toHaveCSS('background-color', 'rgb(0, 122, 204)'); // #007acc

    // Switch back to Dark+
    await page.getByTestId('theme-toggle-btn').click();
    await expect(shell).toHaveAttribute('data-theme-mode', 'dark+');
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
    await page.getByTestId('command-palette-input').fill('Gantt');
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

    // Select ticket T03 -> Inspector opens within 250-272px width
    await page.getByTestId('kanban-card-T03').click();
    await expect(inspector).toBeVisible();
    const box = await inspector.boundingBox();
    expect(box).not.toBeNull();
    expect(box!.width).toBeGreaterThanOrEqual(250);
    expect(box!.width).toBeLessThanOrEqual(272);

    // Shows rationale and allows manual model override
    await expect(page.getByTestId('inspector-model-rationale')).toContainText(
      'Sonnet handles tile eviction cache',
    );
    await page.getByTestId('inspector-model-override').click();
    await page.getByRole('option', { name: 'claude-opus' }).click();
    await expect(page.getByTestId('model-badge-T03')).toContainText('claude-opus');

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
    // Header Launch: Stable / Experimental control
    await expect(page.getByTestId('launch-mode-stable')).toHaveAttribute(
      'aria-pressed',
      'true',
    );
    await page.getByTestId('launch-mode-experimental').click();
    await expect(page.getByTestId('launch-mode-experimental')).toHaveAttribute(
      'aria-pressed',
      'true',
    );
    await expect(page.getByTestId('facet-status-bar')).toContainText(
      'Experimental (HEAD)',
    );

    // Kanban: hover model badge for rationale & right-click feedback queueing
    await page.getByTestId('model-badge-T01').hover();
    // The Launch button's own tooltip can still be fading out; match the badge's tooltip by text.
    await expect(
      page.getByRole('tooltip').filter({
        hasText: 'Promoted to Sonnet to establish clean project skeleton',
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
    await page.getByTestId('view-tab-gantt').click();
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
    await page.getByTestId('view-tab-matrix').click();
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
    await page.getByTestId('view-tab-prd').click();
    await expect(page.getByTestId('view-prd')).toContainText(
      'PRD — Acrobat Reader Clone',
    );
  });
});
