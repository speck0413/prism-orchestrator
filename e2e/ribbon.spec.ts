import { expect, test, type Page } from '@playwright/test';
import { expectNoClip, openTab, visibleCommandIds } from './ribbon-nav';
import { gotoSection } from './settings-nav';

// Batch 1b: the ribbon shell. One command registry feeds the ribbon, its overflow menu, the
// command palette and the shortcuts (ui/src/components/shell/commands.ts).

const TABS = ['home', 'plan', 'review', 'view', 'settings'] as const;

const GROUPS: Record<(typeof TABS)[number], string[]> = {
  home: ['Project', 'Views', 'Needs you', 'Try it'],
  plan: ['Specification', 'Plan', 'Tell the planner', 'Milestone review'],
  review: ['Requests', 'What changed', 'Cost', 'Talk to the agents'],
  view: ['Views', 'Panels', 'Board', 'Appearance'],
  settings: ['Changes', 'Go to', 'Check'],
};

async function groupNames(page: Page): Promise<string[]> {
  return page
    .getByTestId('ribbon-command-row')
    .locator('[role="group"]')
    .evaluateAll((els) => els.map((e) => e.getAttribute('aria-label') ?? ''));
}

test.describe('Ribbon shell (batch 1b)', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    await expect(page.getByTestId('kanban-card-T03')).toBeVisible();
  });

  test('tabs switch the command row, and Settings swaps the main area', async ({ page }) => {
    await expect(page.getByRole('tablist', { name: 'Ribbon' })).toBeVisible();
    for (const tab of TABS) {
      await openTab(page, tab);
      await expect(page.locator(`[data-tab="${tab}"]`)).toHaveAttribute('aria-selected', 'true');
      expect(await groupNames(page)).toEqual(GROUPS[tab]);
      await expect(page.getByTestId('ribbon-command-row')).toHaveAttribute('role', 'toolbar');
    }
    // Settings is still selected: the Settings page shows; any other tab returns to the board.
    await expect(page.getByTestId('settings-view')).toBeVisible();
    await openTab(page, 'home');
    await expect(page.getByTestId('settings-view')).toHaveCount(0);
    await expect(page.getByTestId('view-kanban')).toBeVisible();

    // Start / Pause / Resume / Stop are not ribbon commands (run header and palette only).
    for (const tab of TABS) {
      await openTab(page, tab);
      const ids = await visibleCommandIds(page);
      for (const id of ids) expect(id).not.toMatch(/^run-/);
    }
  });

  test('Settings tab commands: Save and Discard drive the page, Go to scrolls to a section', async ({ page }) => {
    await openTab(page, 'settings');
    const save = page.locator('[data-cmd="settings-save"]');
    const discard = page.locator('[data-cmd="settings-discard"]');
    await expect(save).not.toHaveAttribute('data-primary', 'true');
    await expect(discard).toHaveAttribute('aria-disabled', 'true');

    await gotoSection(page, 'advanced');
    await page.getByTestId('settings-models-allowed').fill('claude-sonnet-5.5');
    await expect(save).toHaveAttribute('data-primary', 'true');
    await expect(discard).not.toHaveAttribute('aria-disabled', 'true');
    await discard.click();
    await expect(page.getByTestId('settings-models-allowed')).toHaveValue('');
    await expect(save).not.toHaveAttribute('data-primary', 'true');

    await page.getByTestId('settings-models-allowed').fill('claude-sonnet-5.5');
    await save.click();
    await expect(page.getByTestId('settings-saved-badge')).toBeVisible();

    // Go to opens the section in the left list.
    await page.locator('[data-cmd="settings-permissions"]').click();
    await expect(page.getByTestId('settings-page-permissions')).toBeVisible();
    await expect(page.getByTestId('settings-nav-permissions')).toHaveAttribute('aria-current', 'page');
    await page.locator('[data-cmd="settings-ai"]').click();
    await expect(page.getByTestId('settings-section-roles')).toBeVisible();
    await page.locator('[data-cmd="settings-spending"]').click();
    await expect(page.getByTestId('settings-section-automation')).toBeVisible();
  });

  test('the Ticket tab appears with a selection, never steals focus, and enables Approve only at a gate', async ({
    page,
  }) => {
    await expect(page.getByTestId('ribbon-tab-ticket')).toHaveCount(0);

    await page.getByTestId('kanban-card-T03').click();
    const ticketTab = page.getByTestId('ribbon-tab-ticket');
    await expect(ticketTab).toBeVisible();
    await expect(ticketTab).toHaveAttribute('aria-label', 'Ticket T03 tab, contextual');
    // The tab we were on stays selected.
    await expect(page.locator('[data-tab="home"]')).toHaveAttribute('aria-selected', 'true');

    await ticketTab.click();
    expect(await groupNames(page)).toEqual(['Ticket', 'Decide', 'Who builds it', 'Tell the planner']);
    // T03 is in QA, not waiting for approval.
    await expect(page.locator('[data-cmd="approve"]')).toHaveAttribute('aria-disabled', 'true');
    await expect(page.locator('[data-cmd="send-back"]')).toHaveAttribute('aria-disabled', 'true');

    // Details toggles the panel without losing the tab.
    const details = page.locator('[data-cmd="details"]');
    await expect(page.getByTestId('facet-inspector')).toBeVisible();
    await details.click();
    await expect(page.getByTestId('facet-inspector')).toHaveCount(0);
    await expect(ticketTab).toBeVisible();
    await details.click();
    await expect(page.getByTestId('facet-inspector')).toBeVisible();

    // Clear selection (Esc) removes the tab and the panel.
    await page.keyboard.press('Escape');
    await expect(ticketTab).toHaveCount(0);
    await expect(page.getByTestId('facet-inspector')).toHaveCount(0);
    await expect(page.locator('[data-tab="home"]')).toHaveAttribute('aria-selected', 'true');
  });

  test('every command is reachable from the ribbon or its overflow, and from the palette', async ({ page }) => {
    // Collect ids from every tab (the ticket tab needs a selection).
    await page.getByTestId('kanban-card-T03').click();
    const ids = new Set<string>();
    const menuContainers = new Set<string>();
    for (const tab of [...TABS, 'ticket'] as const) {
      await openTab(page, tab);
      for (const id of await visibleCommandIds(page)) ids.add(id);
      const menus = await page
        .locator('[data-testid="ribbon-command-row"] [data-cmd-kind="menu"]:not([data-palette-self])')
        .evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.cmd as string));
      for (const id of menus) menuContainers.add(id);
      // Menu commands: their entries are commands too.
      const kids = await page
        .locator('[data-testid="ribbon-command-row"] [data-cmd-children]')
        .evaluateAll((els) => els.flatMap((e) => (e.getAttribute('data-cmd-children') ?? '').split(' ').filter(Boolean)));
      for (const k of kids) ids.add(k);
      // The "…" overflow menu.
      const overflow = page.getByTestId('ribbon-overflow');
      if (await overflow.count()) {
        await overflow.click();
        const inMenu = await page.getByRole('menu').locator('[data-cmd]').evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.cmd as string));
        for (const id of inMenu) ids.add(id);
        await page.keyboard.press('Escape');
      }
    }
    // The B4 commands that matter most are there.
    for (const id of [
      'new-project', 'open-folder', 'projects', 'import-project', 'view-kanban', 'view-board', 'view-prd',
      'view-gantt', 'view-matrix', 'needs-you', 'open-app', 'launch-stable', 'launch-experimental',
      'reload-plan', 'refresh-models', 'spec-edit', 'milestones', 'add-note', 'send-notes', 'standup-review',
      'edit-plan-file', 'changes', 'logs', 'usage', 'spending-cap', 'post-note', 'toggle-sidebar', 'details',
      'toggle-engineering-drawer', 'toggle-replaced',
      'toggle-ribbon', 'open-palette', 'settings-save', 'settings-discard', 'settings-ai', 'settings-advanced',
      'check-ai-tools', 'restore-prompts', 'open-settings-file', 'show-in-activity', 'approve', 'send-back',
      'unblock', 'change-model', 'do-it-myself', 'submit-checks', 'copy-worktree', 'owned-files', 'clear-selection',
    ]) {
      expect(ids, `${id} is on a ribbon tab or in its overflow`).toContain(id);
    }

    await openTab(page, 'home');
    await page.keyboard.press('Control+k');
    await expect(page.getByTestId('command-palette-dialog')).toBeVisible();
    // A menu is a container: its entries are the commands (unless the menu itself also acts).
    for (const id of ids) {
      if (menuContainers.has(id)) continue;
      await expect(page.getByTestId(`palette-item-${id}`), `palette lists ${id}`).toHaveCount(1);
    }
    // The run commands live in the palette only.
    for (const id of ['run-start', 'run-pause', 'run-stop']) {
      await expect(page.getByTestId(`palette-item-${id}`)).toHaveCount(1);
    }
  });

  test('the palette runs commands and keeps disabled ones inert', async ({ page }) => {
    await page.keyboard.press('Control+k');
    await page.getByTestId('command-palette-input').fill('Coverage');
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('command-palette-dialog')).toHaveCount(0);
    await expect(page.getByTestId('view-matrix')).toBeVisible();

    await page.getByTestId('command-palette-trigger').click();
    await page.getByTestId('command-palette-input').fill('Send back');
    const item = page.getByTestId('palette-item-send-back');
    await expect(item).toHaveAttribute('aria-disabled', 'true');
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('command-palette-dialog')).toBeVisible();
  });

  test('Ctrl+1 to Ctrl+5 switch views and Ctrl+F1 collapses the ribbon', async ({ page }) => {
    await page.keyboard.press('Control+2');
    await expect(page.getByTestId('view-board')).toBeVisible();
    await page.keyboard.press('Control+4');
    await expect(page.getByTestId('view-gantt')).toBeVisible();
    await page.keyboard.press('Control+5');
    await expect(page.getByTestId('view-matrix')).toBeVisible();
    await page.keyboard.press('Control+3');
    await expect(page.getByTestId('view-prd')).toBeVisible();
    await page.keyboard.press('Control+1');
    await expect(page.getByTestId('view-kanban')).toBeVisible();

    await page.keyboard.press('Control+F1');
    await expect(page.getByTestId('facet-ribbon')).toHaveAttribute('data-collapsed', 'true');
    await page.keyboard.press('Control+F1');
    await expect(page.getByTestId('facet-ribbon')).toHaveAttribute('data-collapsed', 'false');
  });

  test('collapse: the row hides, a tab shows it as an overlay until a command is chosen', async ({ page }) => {
    const ribbon = page.getByTestId('facet-ribbon');
    const row = page.getByTestId('ribbon-command-row');
    const open = (await ribbon.boundingBox())!;
    expect(open.height).toBe(100);

    await page.getByTestId('ribbon-collapse').click();
    await expect(ribbon).toHaveAttribute('data-collapsed', 'true');
    await expect(row).toHaveCount(0);
    expect((await ribbon.boundingBox())!.height).toBe(40);
    // The main area did not move when the overlay opens.
    const mainTop = (await page.getByTestId('facet-main-content').boundingBox())!.y;

    await openTab(page, 'plan');
    await expect(row).toBeVisible();
    expect((await page.getByTestId('facet-main-content').boundingBox())!.y).toBe(mainTop);
    await page.locator('[data-cmd="view-gantt"]').click();
    await expect(page.getByTestId('view-gantt')).toBeVisible();
    await expect(row).toHaveCount(0);

    // Escape also dismisses the overlay; a double-click on a tab expands again.
    await openTab(page, 'review');
    await expect(row).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(row).toHaveCount(0);
    await page.locator('[data-tab="home"]').dblclick();
    await expect(ribbon).toHaveAttribute('data-collapsed', 'false');
    await expect(row).toBeVisible();
  });

  for (const width of [1100, 1000, 900, 800, 700]) {
    test(`at ${width}px no command is clipped on any tab`, async ({ page }) => {
      await page.setViewportSize({ width, height: 700 });
      await page.getByTestId('kanban-card-T03').click();
      for (const tab of [...TABS, 'ticket'] as const) {
        await openTab(page, tab);
        await expectNoClip(page);
        const clipped = await page.getByTestId('ribbon-tab-row').evaluate((e) => e.scrollWidth > e.clientWidth + 1);
        expect(clipped, `${tab} tab row fits at ${width}`).toBe(false);
      }
      await openTab(page, 'home');
      const level = Number(await page.getByTestId('ribbon-command-row').getAttribute('data-level'));
      if (width >= 1100) expect(level).toBeLessThanOrEqual(1);
      if (width <= 700) {
        // Group labels go, and what still does not fit moves into the overflow menu.
        expect(level).toBe(3);
        await expect(page.getByTestId('ribbon-group-label')).toHaveCount(0);
        await expect(page.getByTestId('ribbon-overflow')).toBeVisible();
      }
    });
  }

  test('at 900px the key command of a tab keeps its label while the others are icons', async ({ page }) => {
    await page.setViewportSize({ width: 900, height: 700 });
    await openTab(page, 'home');
    await expect(page.locator('[data-cmd="new-project"]')).toContainText('New project');
    await expect(page.locator('[data-cmd="needs-you"]')).toContainText('Requests');
    await expect(page.locator('[data-cmd="projects"]')).not.toContainText('Projects');
    await expect(page.locator('[data-cmd="projects"]')).toHaveAttribute('aria-label', 'Projects');
    await openTab(page, 'plan');
    await expect(page.locator('[data-cmd="add-note"]')).toContainText('Add a note');
  });

  test('overflow menu holds the overflow commands and runs them', async ({ page }) => {
    await openTab(page, 'home');
    await page.getByTestId('ribbon-overflow').click();
    const menu = page.getByRole('menu');
    await expect(menu.locator('[data-cmd="reload-plan"]')).toContainText('Reload the plan from disk');
    await expect(menu.locator('[data-cmd="refresh-models"]')).toContainText('Refresh the model list');
    await menu.locator('[data-cmd="reload-plan"]').click();
    await expect(page.getByTestId('view-kanban')).toBeVisible();
  });

  test('menus: More views; the theme has one place in the title bar and one in Settings', async ({ page }) => {
    await openTab(page, 'home');
    await page.locator('[data-cmd="more-views"]').click();
    await page.getByRole('menuitem', { name: /Timeline/ }).click();
    await expect(page.getByTestId('view-gantt')).toBeVisible();

    // The title-bar toggle is the quick one; the View tab has no second theme menu.
    await openTab(page, 'view');
    await expect(page.locator('[data-cmd="theme"]')).toHaveCount(0);
    await expect(page.getByTestId('facet-shell')).toHaveAttribute('data-theme-mode', 'dark');
    await page.getByTestId('theme-toggle-btn').click();
    await expect(page.getByTestId('facet-shell')).toHaveAttribute('data-theme-mode', 'light');
    await page.getByTestId('theme-toggle-btn').click();
    await expect(page.getByTestId('facet-shell')).toHaveAttribute('data-theme-mode', 'dark');
  });

  test('the Open the app menu reads Checked version and Latest work in progress', async ({ page }) => {
    await openTab(page, 'home');
    await page.getByTestId('launch-app-btn').click();
    await expect(page.getByTestId('launch-mode-stable')).toContainText(/Checked version \(/);
    await expect(page.getByTestId('launch-mode-experimental')).toContainText('Latest work in progress');
  });

  test('the project switcher lists projects and the search box opens the palette', async ({ page }) => {
    await expect(page.getByTestId('project-switcher-name')).toHaveText('Acrobat Reader Clone');
    await page.getByTestId('project-switcher').click();
    await expect(page.getByTestId('project-switch-all')).toBeVisible();
    await expect(page.getByTestId('project-switch-new')).toBeVisible();
    await page.keyboard.press('Escape');
    await page.getByTestId('command-palette-trigger').click();
    await expect(page.getByTestId('command-palette-dialog')).toBeVisible();
  });

  test('Add a note opens a dialog that queues a note for the planner', async ({ page }) => {
    await openTab(page, 'plan');
    await page.locator('[data-cmd="add-note"]').click();
    await page.getByTestId('ribbon-note-input').fill('Please split the export ticket in two.');
    await page.getByTestId('ribbon-note-submit').click();
    await expect(page.getByTestId('ribbon-note-dialog')).toHaveCount(0);
    await expect(page.locator('[data-cmd="send-notes"]')).toContainText(/Send notes \(\d+\)/);
  });

  test('keyboard: arrows move between tabs and between commands, Enter opens a tab', async ({ page }) => {
    await page.locator('[data-tab="home"]').focus();
    await page.keyboard.press('ArrowRight');
    await expect(page.locator('[data-tab="plan"]')).toBeFocused();
    await page.keyboard.press('End');
    await expect(page.locator('[data-tab="settings"]')).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('settings-view')).toBeVisible();

    await openTab(page, 'home');
    const first = page.locator('[data-roving][tabindex="0"]');
    await expect(first).toHaveCount(1);
    await first.focus();
    await expect(page.locator('[data-cmd="new-project"]')).toBeFocused();
    await page.keyboard.press('ArrowRight');
    await expect(page.locator('[data-cmd="open-folder"]')).toBeFocused();
    await page.keyboard.press('ArrowLeft');
    await expect(page.locator('[data-cmd="new-project"]')).toBeFocused();
    await page.keyboard.press('End');
    await expect(page.getByTestId('ribbon-overflow')).toBeFocused();
    // Only one command in the row is a tab stop.
    await expect(page.locator('[data-roving][tabindex="0"]')).toHaveCount(1);
    // A command runs from the keyboard.
    await page.locator('[data-cmd="view-board"]').focus();
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('view-board')).toBeVisible();
  });

  test('a disabled command stays focusable and says why', async ({ page }) => {
    await page.getByTestId('kanban-card-T03').click();
    await openTab(page, 'ticket');
    const approve = page.locator('[data-cmd="approve"]');
    await approve.focus();
    await expect(approve).toBeFocused();
    await approve.hover();
    await expect(page.getByRole('tooltip')).toContainText('waiting for your approval');
  });
});
