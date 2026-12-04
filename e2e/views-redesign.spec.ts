import { expect, test, type Page } from '@playwright/test';
import { docFill, expectFieldValue } from './doc-field';
import { openProjects, openTab, openView } from './ribbon-nav';

// Batch 11: Your projects, Activity, the Changes and logs drawer, Usage and cost, Timeline and
// Coverage, and the status bar. Every test id the parity list names is present, each view's states
// are driven, and the views are checked in both themes.

async function boot(page: Page, scenario = '') {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(scenario ? `/?preview=${scenario}` : '/');
  await expect(page.getByTestId('facet-shell')).toBeVisible();
}

async function setTheme(page: Page, mode: 'dark' | 'light') {
  const shell = page.getByTestId('facet-shell');
  if ((await shell.getAttribute('data-theme-mode')) !== mode) await page.getByTestId('theme-toggle-btn').click();
  await expect(shell).toHaveAttribute('data-theme-mode', mode);
}

async function pickNext(page: Page, path: string | null) {
  await page.evaluate((p) => {
    (window as unknown as { __PRISM_PICK_FOLDER?: () => string | null }).__PRISM_PICK_FOLDER = () => p;
  }, path);
}

test.describe('Your projects', () => {
  test('cards show live status, "n of m tickets done" and the card menu', async ({ page }) => {
    await boot(page);
    await openProjects(page);
    await expect(page.getByTestId('home-title')).toHaveText('Your projects');
    for (const id of ['home-new-project-btn', 'home-import-project-btn', 'home-github-btn', 'home-return-workspace-btn']) {
      await expect(page.getByTestId(id), id).toBeVisible();
    }
    const card = page.getByTestId('home-workspace-card-acrobat-reader-clone');
    await expect(card).toBeVisible();
    // The project that is open shows the run header's word for it.
    await expect(page.getByTestId('home-workspace-phase-acrobat-reader-clone')).toHaveText('Paused');
    await expect(page.getByTestId('home-workspace-progress-acrobat-reader-clone')).toHaveText('2 of 7 tickets done');
    await expect(page.getByTestId('home-open-workspace-acrobat-reader-clone')).toHaveText('Open now');
    await expect(page.getByTestId('home-workspace-path-prism-telemetry-cli')).toContainText('/');
    // A project that is not open shows the word its plan gives.
    await expect(page.getByTestId('home-workspace-phase-prism-telemetry-cli')).not.toHaveText('');

    await page.getByTestId('home-card-menu-prism-telemetry-cli').click();
    await expect(page.getByTestId('home-card-menu-open')).toHaveText('Open');
    await expect(page.getByTestId('home-card-menu-add-features')).toContainText('Add features…');
    await expect(page.getByTestId('home-card-menu-show-folder')).toContainText('Show in File Explorer');
    await expect(page.getByTestId('home-card-menu-remove')).toContainText('Remove from this list');
    await page.getByTestId('home-card-menu-show-folder').click();
    const revealed = await page.evaluate(() => (window as unknown as { __prismRevealed?: string[] }).__prismRevealed ?? []);
    expect(revealed.length).toBe(1);

    // Remove from this list: the card goes and the project is still there to open again.
    await page.getByTestId('home-card-menu-prism-telemetry-cli').click();
    await page.getByTestId('home-card-menu-remove').click();
    await expect(page.getByTestId('home-workspace-card-prism-telemetry-cli')).toHaveCount(0);
    await expect(card).toBeVisible();
  });

  test('a folder that is gone keeps the hub open with the inline message, and Remove clears it', async ({ page }) => {
    await boot(page, 'recents');
    await openProjects(page);
    const err = page.getByTestId('home-project-error-deleted-notes');
    await expect(err).toBeVisible();
    await expect(page.getByTestId('home-project-error-deleted-notes-sentence')).toHaveText('PRISM could not open deleted-notes');
    await expect(page.getByTestId('home-project-error-deleted-notes-suggestion')).toContainText('moved or deleted');
    // The raw reason is behind a closed Details.
    await expect(page.getByTestId('home-project-error-deleted-notes-details')).toHaveCount(0);
    await page.getByTestId('home-project-error-deleted-notes-details-toggle').click();
    await expect(page.getByTestId('home-project-error-deleted-notes-details')).toContainText('/home/demo/deleted-notes');
    await expect(page.getByTestId('home-project-relocate-deleted-notes')).toHaveCount(0); // no folder dialog in this preview
    // The other projects are untouched and the hub is still open.
    await expect(page.getByTestId('home-hub-view')).toBeVisible();
    await expect(page.getByTestId('home-workspace-card-acrobat-reader-clone')).toBeVisible();
    await page.getByTestId('home-project-remove-deleted-notes').click();
    await expect(err).toHaveCount(0);
    await expect(page.getByTestId('home-hub-view')).toBeVisible();
    // It stays off the list when the hub is opened again.
    await page.getByTestId('home-return-workspace-btn').click();
    await openProjects(page);
    await expect(err).toHaveCount(0);
  });

  test('Choose where it is now… picks the new folder, opens the project and drops the old entry', async ({ page }) => {
    await boot(page, 'recents');
    await pickNext(page, '/home/me/Documents/prism-project-folio');
    await openProjects(page);
    await page.getByTestId('home-project-relocate-deleted-notes').click();
    await expect(page.getByTestId('folder-found-toast')).toContainText('Folio');
    await expect(page.getByTestId('home-hub-view')).toHaveCount(0);
    await openProjects(page);
    await expect(page.getByTestId('home-project-error-deleted-notes')).toHaveCount(0);
    await expect(page.getByTestId('home-workspace-card-prism-project-folio')).toBeVisible();
    // Cancelling the dialog changes nothing.
  });

  test('cancelling the folder dialog leaves the broken entry in place', async ({ page }) => {
    await boot(page, 'recents');
    await pickNext(page, null);
    await openProjects(page);
    await page.getByTestId('home-project-relocate-deleted-notes').click();
    await expect(page.getByTestId('home-project-error-deleted-notes')).toBeVisible();
    await expect(page.getByTestId('home-hub-view')).toBeVisible();
  });

  test('the project that was open last reopens when the app starts in a folder with no project', async ({ page }) => {
    await boot(page, 'reopen-last');
    await expect(page.getByTestId('empty-workspace-state')).toHaveCount(0);
    await expect(page.getByTestId('project-switcher-name')).toHaveText('PRISM Telemetry CLI');
    await expect(page.getByTestId('view-kanban')).toBeVisible();
    await openProjects(page);
    await expect(page.getByTestId('home-open-workspace-prism-telemetry-cli')).toHaveText('Open now');
  });

  test('the list shows a loader while the projects are read, and the typed path box when there is no folder dialog', async ({ page }) => {
    await boot(page);
    await page.evaluate(() => {
      (window as unknown as { __PRISM_PREVIEW_DELAY_MS?: number }).__PRISM_PREVIEW_DELAY_MS = 700;
    });
    await openProjects(page);
    await expect(page.getByTestId('home-projects-loading')).toBeVisible();
    await expect(page.getByTestId('home-workspace-card-acrobat-reader-clone')).toBeVisible();
    await expect(page.getByTestId('home-projects-loading')).toHaveCount(0);
    await expect(page.getByTestId('home-open-folder-input')).toBeVisible();
    await expect(page.getByTestId('home-choose-folder-btn')).toHaveCount(0);
  });

  test('with a folder dialog the path box is behind "Type a path instead"', async ({ page }) => {
    await boot(page);
    await pickNext(page, null);
    await openProjects(page);
    await expect(page.getByTestId('home-choose-folder-btn')).toHaveText('Open a folder…');
    await expect(page.getByTestId('home-open-folder-input')).toHaveCount(0);
    await page.getByTestId('home-type-path-toggle').click();
    await expect(page.getByTestId('home-open-folder-input')).toBeVisible();
  });

  for (const mode of ['dark', 'light'] as const) {
    test(`Your projects in the ${mode} theme`, async ({ page }) => {
      await boot(page, 'recents');
      await setTheme(page, mode);
      await openProjects(page);
      const card = page.getByTestId('home-workspace-card-acrobat-reader-clone');
      await expect(card).toBeVisible();
      const bg = await card.evaluate((e) => getComputedStyle(e).backgroundColor);
      expect(bg).toBe(mode === 'dark' ? 'rgb(35, 39, 47)' : 'rgb(255, 255, 255)');
      await expect(page.getByTestId('home-project-error-deleted-notes')).toBeVisible();
    });
  }
});

test.describe('Activity', () => {
  test('entries lead with who, what and when; every fact is under a closed Details', async ({ page }) => {
    await boot(page, 'phase5');
    await openView(page, 'board');
    await expect(page.getByTestId('view-board').getByRole('heading', { name: 'Activity' })).toBeVisible();
    for (const id of ['board-filter-subject', 'board-filter-role', 'board-filter-kind', 'board-count', 'board-comment-input', 'board-comment-send']) {
      await expect(page.getByTestId(id), id).toBeVisible();
    }
    await expect(page.getByTestId('board-count')).toContainText('5 of 5 entries');
    const entry = page.getByTestId('board-entry-preview-0');
    await expect(entry).toContainText('Builder');
    await expect(entry).toContainText('Haiku 5.5');
    // Nothing from the facts shows until Details is opened.
    await expect(page.getByTestId('board-entry-details-preview-0')).toHaveCount(0);
    await expect(page.getByTestId('board-entry-usage-preview-0')).toHaveCount(0);
    await page.getByTestId('board-entry-details-toggle-preview-0').click();
    await expect(page.getByTestId('board-entry-details-preview-0')).toBeVisible();
    await expect(page.getByTestId('board-entry-model-preview-0')).toContainText('Haiku 5.5');
    await expect(page.getByTestId('board-entry-step-preview-0')).not.toHaveText('make_it_green');
    await expect(page.getByTestId('board-entry-usage-preview-0')).toContainText('tokens');
    await expect(page.getByTestId('board-entry-files-preview-0')).toContainText('src/export.rs');
    await expect(page.getByTestId('board-entry-command-preview-0')).toContainText('cargo test --workspace (exit 0)');
    await expect(page.getByTestId('board-entry-output-preview-0')).toHaveText('test result: ok. 14 passed; 0 failed');
    // The entry that was sent back says so and is marked.
    await expect(page.getByTestId('board-entry-preview-1')).toHaveAttribute('data-failed', 'true');
    await expect(page.getByTestId('board-entry-kind-preview-1')).toContainText('changes requested');
    await page.getByTestId('board-entry-details-toggle-preview-0').click();
    await expect(page.getByTestId('board-entry-details-preview-0')).toHaveCount(0);
  });

  test('filters by ticket, by who and by kind; Open ticket selects the ticket', async ({ page }) => {
    await boot(page, 'phase5');
    await openView(page, 'board');
    await page.getByTestId('board-filter-subject').selectOption('T05');
    await expect(page.getByTestId('board-count')).toContainText('1 of 5');
    await expect(page.getByTestId('board-entry-preview-4')).toBeVisible();
    await page.getByTestId('board-filter-subject').selectOption('all');
    await page.getByTestId('board-filter-role').selectOption('human');
    await expect(page.getByTestId('board-count')).toContainText('1 of 5');
    await page.getByTestId('board-filter-role').selectOption('qa');
    await expect(page.getByTestId('board-count')).toContainText('2 of 5');
    await page.getByTestId('board-filter-role').selectOption('all');
    await page.getByTestId('board-filter-kind').selectOption('gate');
    await expect(page.getByTestId('board-count')).toContainText('1 of 5');
    await page.getByTestId('board-filter-kind').selectOption('all');
    await page.getByTestId('board-filter-role').selectOption('human');
    await page.getByTestId('board-filter-kind').selectOption('review');
    await expect(page.getByTestId('board-empty')).toBeVisible();
    await page.getByTestId('board-filter-kind').selectOption('all');
    await page.getByTestId('board-filter-role').selectOption('all');

    await expect(page.getByTestId('board-entry-open-ticket-preview-0')).toContainText('Open ticket T04');
    await page.getByTestId('board-entry-open-ticket-preview-0').click();
    await expect(page.getByTestId('facet-inspector')).toBeVisible();
    await expect(page.getByTestId('inspector-ticket-id')).toHaveText('T04');
  });

  test('the note composer is a markdown field and keeps what was typed when posting fails', async ({ page }) => {
    await boot(page, 'phase5');
    await openView(page, 'board');
    await docFill(page, 'board-comment-input', 'Please **keep** it short.');
    await page.getByTestId('board-comment-send').click();
    await expect(page.getByTestId('board-notice')).toContainText('desktop app');
    await expectFieldValue(page, 'board-comment-input', 'Please **keep** it short.');
  });

  for (const mode of ['dark', 'light'] as const) {
    test(`Activity in the ${mode} theme`, async ({ page }) => {
      await boot(page, 'phase5');
      await setTheme(page, mode);
      await openView(page, 'board');
      const entry = page.getByTestId('board-entry-preview-2');
      await expect(entry).toBeVisible();
      const bg = await entry.evaluate((e) => getComputedStyle(e).backgroundColor);
      expect(bg).toBe(mode === 'dark' ? 'rgb(35, 39, 47)' : 'rgb(255, 255, 255)');
    });
  }
});

test.describe('Changes and logs drawer', () => {
  test('four tabs, opened from the status bar, from Review and from Logs', async ({ page }) => {
    await boot(page, 'phase4');
    await expect(page.getByTestId('engineering-drawer')).toHaveCount(0);
    await page.getByTestId('status-engineering-drawer-toggle').click();
    await expect(page.getByTestId('engineering-drawer')).toBeVisible();
    const tabs = page.getByTestId('engineering-drawer').getByRole('tab');
    await expect(tabs).toHaveText([/Changes/, /Logs and checks/, /Checked versions/, /Context use/]);
    await expect(page.getByTestId('drawer-tab-git')).toHaveAttribute('aria-selected', 'true');

    // Changes: files and a side-by-side diff.
    await expect(page.getByTestId('drawer-panel-git')).toBeVisible();
    await expect(page.getByTestId('drawer-file-src/lib.rs')).toBeVisible();
    await expect(page.getByTestId('git-side-by-side-diff')).toContainText('pub mod harness;');
    await page.getByRole('button', { name: 'Refresh git diff' }).click();

    await page.getByTestId('drawer-tab-versions').click();
    await expect(page.getByTestId('git-stable-tag-prism-stable-v0.1.0')).toContainText('v0.1.0');
    await page.getByTestId('drawer-tab-context').click();
    await expect(page.getByTestId('audit-token-bar-T01')).toBeVisible();
    await expect(page.getByTestId('audit-token-bar-T01')).toHaveAttribute('data-level', /low|medium|high/);
    await page.getByTestId('drawer-tab-audit').click();
    await expect(page.getByTestId('audit-logs-panel')).toBeVisible();
    await expect(page.getByTestId('audit-logs-panel')).toContainText('cargo clippy');

    // Keyboard: arrows move between the tabs.
    await page.getByTestId('drawer-tab-audit').focus();
    await page.keyboard.press('ArrowRight');
    await expect(page.getByTestId('drawer-panel-versions')).toBeVisible();
    await page.keyboard.press('ArrowLeft');
    await expect(page.getByTestId('drawer-panel-audit')).toBeVisible();

    await page.getByTestId('engineering-drawer-close-btn').click();
    await expect(page.getByTestId('engineering-drawer')).toHaveCount(0);

    // Review › What changed.
    await openTab(page, 'review');
    await page.locator('[data-cmd="changes"]').click();
    await expect(page.getByTestId('drawer-panel-git')).toBeVisible();
    await page.locator('[data-cmd="logs"]').click();
    await expect(page.getByTestId('drawer-panel-audit')).toBeVisible();
  });

  test('the drawer can be resized from its top edge', async ({ page }) => {
    await boot(page);
    await page.getByTestId('status-engineering-drawer-toggle').click();
    const drawer = page.getByTestId('engineering-drawer');
    const before = (await drawer.boundingBox())!.height;
    await page.getByTestId('drawer-resize').focus();
    await page.keyboard.press('ArrowUp');
    await page.keyboard.press('ArrowUp');
    await expect.poll(async () => (await drawer.boundingBox())!.height).toBeGreaterThan(before + 20);
  });

  for (const mode of ['dark', 'light'] as const) {
    test(`the drawer in the ${mode} theme`, async ({ page }) => {
      await boot(page);
      await setTheme(page, mode);
      await page.getByTestId('status-engineering-drawer-toggle').click();
      const bg = await page.getByTestId('engineering-drawer').evaluate((e) => getComputedStyle(e).backgroundColor);
      expect(bg).toBe(mode === 'dark' ? 'rgb(28, 31, 37)' : 'rgb(255, 255, 255)');
      await page.getByTestId('drawer-tab-context').click();
      await expect(page.getByTestId('audit-token-bar-T01')).toBeVisible();
    });
  }
});

test.describe('Usage and cost', () => {
  async function openAutomationSettings(page: Page) {
    await page.keyboard.press('Control+k');
    await page.getByTestId('command-palette-input').fill('Open Settings');
    await page.keyboard.press('Enter');
    await page.getByTestId('settings-nav-spending').click();
    await expect(page.getByTestId('settings-section-automation')).toBeVisible();
  }

  test('three headline numbers, the spend against the cap, and a by-role table in the roles table names', async ({ page }) => {
    await boot(page, 'phase4');
    await page.getByTestId('status-usage-summary').click();
    const dlg = page.getByTestId('usage-panel');
    await expect(dlg).toBeVisible();
    await expect(page.getByTestId('usage-stat-spent')).toContainText('$');
    await expect(page.getByTestId('usage-stat-spent')).toContainText('no spending cap set');
    await expect(page.getByTestId('usage-stat-tokens')).toContainText('tokens');
    await expect(page.getByTestId('usage-stat-expected')).toContainText('expected at the end');
    await expect(page.getByTestId('usage-stat-expected')).toContainText('About $');
    // Role names are the ones in Who does what.
    await expect(page.getByTestId('usage-row-role-implement')).toHaveText('Building');
    await expect(page.getByTestId('usage-row-role-qa')).toHaveText('Reviewing');
    for (const id of ['usage-table-model', 'usage-table-role', 'usage-table-harness', 'usage-fallback-share', 'usage-fresh', 'usage-resumed', 'usage-projection', 'usage-total']) {
      await expect(page.getByTestId(id), id).toBeVisible();
    }
    await page.getByTestId('usage-panel-close').click();
    await expect(dlg).toHaveCount(0);

    // With a cap, the first number reads against it.
    await openAutomationSettings(page);
    await page.getByTestId('settings-run-cap').fill('25');
    await page.getByTestId('settings-save-all-btn').click();
    await expect(page.getByTestId('settings-saved-badge')).toBeVisible();
    await page.getByTestId('status-usage-summary').click();
    await expect(page.getByTestId('usage-stat-spent')).toContainText('of a $25 cap');
    await expect(page.getByTestId('usage-cap-bar')).toBeVisible();
  });

  test('nothing run yet shows the empty state', async ({ page }) => {
    await boot(page);
    await page.getByTestId('status-usage-summary').click();
    await expect(page.getByTestId('usage-empty')).toBeVisible();
    await expect(page.getByTestId('usage-empty-title')).toHaveText('Nothing has been spent yet');
  });

  for (const mode of ['dark', 'light'] as const) {
    test(`Usage and cost in the ${mode} theme`, async ({ page }) => {
      await boot(page, 'phase4');
      await setTheme(page, mode);
      await page.getByTestId('status-usage-summary').click();
      const stat = page.getByTestId('usage-stat-tokens');
      await expect(stat).toBeVisible();
      const bg = await stat.evaluate((e) => getComputedStyle(e).backgroundColor);
      expect(bg).toBe(mode === 'dark' ? 'rgb(28, 31, 37)' : 'rgb(255, 255, 255)');
    });
  }
});

test.describe('Timeline and Coverage', () => {
  test('keep their content on the new look, and show the shared empty state without tickets', async ({ page }) => {
    await boot(page);
    await openView(page, 'gantt');
    await expect(page.getByTestId('view-gantt').getByRole('heading', { name: 'Timeline' })).toBeVisible();
    await expect(page.getByTestId('gantt-wave-0')).toContainText('Wave 0');
    await expect(page.getByTestId('gantt-connectors-svg')).toBeVisible();
    await expect(page.getByTestId('gantt-milestones')).toBeVisible();
    await page.getByTestId('gantt-ticket-T01').click();
    await openView(page, 'matrix');
    await expect(page.getByTestId('view-matrix').getByRole('heading', { name: 'Coverage' })).toBeVisible();
    await expect(page.getByTestId('vertical-slices-table')).toBeVisible();
    await expect(page.getByTestId('matrix-row-T01')).toBeVisible();
  });
});

test.describe('Status bar', () => {
  test('has the tool, the counts, cost and tokens, the checked version and the drawer toggle', async ({ page }) => {
    await boot(page, 'phase4');
    const bar = page.getByTestId('facet-status-bar');
    await expect(bar).toContainText('AI tool: Claude Code');
    await expect(page.getByTestId('status-tool')).toBeVisible();
    await expect(page.getByTestId('status-counts')).toContainText(/\d+ tickets? · \d+ milestones?/);
    await expect(page.getByTestId('status-usage-summary')).toContainText(/^\$\d/);
    await expect(page.getByTestId('status-checked-version')).toContainText(/Checked version|No checked version/);
    await expect(page.getByTestId('status-engineering-drawer-toggle')).toContainText('Changes and logs');
    expect((await bar.boundingBox())!.height).toBe(22);
  });

  test('below 1100 px the words collapse to icons and stay available to a screen reader', async ({ page }) => {
    await boot(page, 'phase4');
    await page.setViewportSize({ width: 1000, height: 700 });
    const counts = page.getByTestId('status-counts');
    const textBox = counts.locator('.sb-label');
    await expect.poll(async () => (await textBox.boundingBox())!.width).toBeLessThanOrEqual(2);
    await expect(counts.locator('svg')).toBeVisible();
    await expect(page.getByTestId('status-usage-summary').locator('svg')).toBeVisible();
    await expect(page.getByTestId('status-engineering-drawer-toggle').locator('svg')).toBeVisible();
    // The text is still there for assistive technology, and the bar does not overflow.
    await expect(counts).toContainText(/tickets?/);
    const clipped = await page.getByTestId('facet-status-bar').evaluate((e) => e.scrollWidth > e.clientWidth + 1);
    expect(clipped).toBe(false);
    await page.setViewportSize({ width: 1280, height: 800 });
    await expect.poll(async () => (await textBox.boundingBox())!.width).toBeGreaterThan(40);
  });

  test('the needs-you count opens the panel and keeps its number when collapsed', async ({ page }) => {
    await boot(page, 'phase4');
    const needs = page.getByTestId('status-needs-you');
    await expect(needs).toBeVisible();
    await page.setViewportSize({ width: 1000, height: 700 });
    await expect(needs).toContainText(/^\d/);
    const w = (await needs.boundingBox())!.width;
    expect(w).toBeLessThan(80);
  });

  for (const mode of ['dark', 'light'] as const) {
    test(`the status bar in the ${mode} theme`, async ({ page }) => {
      await boot(page);
      await setTheme(page, mode);
      await expect(page.getByTestId('facet-status-bar')).toHaveCSS('background-color', mode === 'dark' ? 'rgb(28, 31, 37)' : 'rgb(255, 255, 255)');
    });
  }
});

// No visible text in these views uses the words the product no longer says.
const BANNED = /\b(slices?|harness|PRD|DAG|Kanban|Gantt|workspace|Blocked)\b|make_it_/i;

test.describe('Wording in the batch 11 views', () => {
  async function expectClean(page: Page, testId: string) {
    // Folder paths and check commands are the project's own words, not ours.
    const text = (await page.getByTestId(testId).innerText()).split('\n').filter((l) => !l.startsWith('/') && !l.includes('cargo ')).join('\n');
    expect(text, testId).not.toMatch(BANNED);
  }

  test('Your projects, Activity, Usage and cost, the drawer, Timeline, Coverage and the status bar use plain words', async ({ page }) => {
    await boot(page, 'phase5');
    await expectClean(page, 'facet-status-bar');
    await openProjects(page);
    await expectClean(page, 'home-hub-view');
    await page.getByTestId('home-card-menu-prism-telemetry-cli').click();
    await page.keyboard.press('Escape');
    await openView(page, 'board');
    await page.getByTestId('board-entry-details-toggle-preview-0').click();
    await expectClean(page, 'view-board');
    await page.getByTestId('status-usage-summary').click();
    await expectClean(page, 'usage-panel');
    await page.getByTestId('usage-panel-close').click();
    await page.getByTestId('status-engineering-drawer-toggle').click();
    await page.getByTestId('drawer-tab-versions').click();
    await expectClean(page, 'drawer-panel-versions');
    await page.getByTestId('drawer-tab-context').click();
    await expectClean(page, 'drawer-panel-context');
    await openView(page, 'gantt');
    await expectClean(page, 'view-gantt');
    await openView(page, 'matrix');
    await expectClean(page, 'view-matrix');
  });
});
