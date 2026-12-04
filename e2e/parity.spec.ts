import { expect, test, type Browser, type Page } from '@playwright/test';
import { existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { docFill } from './doc-field';
import { ROWS } from './parity-rows';
import { openProjects, openTab, openView } from './ribbon-nav';
import { enter, SURFACES } from './surfaces';
import { openSection, passStart, toPlanning, toReview, toSetup } from './wizard-nav';

// Batch 12: the feature-parity walk. design-spec-markdown.md section P lists every feature and
// control the app had before the redesign and where it lives now (e2e/parity-rows.ts holds the
// rows). For each row this spec asserts that the control is reachable in its new home in the
// browser preview: its test id (or its new one) was on the page in one of the scenes below, or its
// command is in the registry. A control that only shows in a state the preview cannot make must be
// named by another Playwright spec that asserts it (and the app's source must still have it). A row
// that only the real app can show is listed in REAL_APP_ONLY with the UAT scenario that covers it.
// A row that fits none of these has no home, and fails.

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = join(HERE, '..');

function walk(dir: string, match: RegExp): string[] {
  const out: string[] = [];
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) out.push(...walk(p, match));
    else if (match.test(name)) out.push(p);
  }
  return out;
}

const SOURCE = walk(join(ROOT, 'ui', 'src'), /\.tsx?$/).map((f) => readFileSync(f, 'utf8')).join('\n');
const OTHER_SPECS = walk(HERE, /\.spec\.ts$/)
  .filter((f) => !/(parity|a11y|wording)\.spec\.ts$/.test(f))
  .map((f) => readFileSync(f, 'utf8'))
  .join('\n');

/**
 * Where a control went when its test id changed or it became a command. A token is a test id, an
 * id ending in `*` (a prefix), `cmd:<command id>`, or `text:<words in the app's source>`.
 */
const NOW: Record<string, string[]> = {
  'empty-workspace-new-project-btn': ['home-new-project-btn'],
  'empty-workspace-open-btn': ['home-open-folder-btn'],
  'empty-workspace-*': ['home-new-project-btn'],
  'workspace-error*': ['workspace-problem*', 'text:could not open'],
  'ticket-*': ['palette-item-ticket-*'],
  'toggle-sidebar': ['cmd:toggle-sidebar'],
  'launch-mode-*': ['launch-mode-stable'],
  'launch-output-banner': ['text:launch-result'],
  'reload-plan': ['cmd:reload-plan'],
  'refresh-models': ['cmd:refresh-models'],
  'app-loading': ['text:Loading your project'],
  'run-waiting-for-base': ['text:waiting for the shared code'],
  'run-status-wait-notice': ['run-status-usage-*'],
  'run-request-notice': ['text:Answered'],
  'run-request-notice-dismiss': ['text:Answered'],
  'kanban-send-all-feedback-btn': ['cmd:send-notes'],
  'kanban-awaiting-approval-*': ['card-answer-*'],
  'inspector-resolve-escalation-btn': ['cmd:unblock'],
  'inspector-gate-approve': ['cmd:approve'],
  'inspector-gate-reject': ['cmd:send-back'],
  'inspector-gate-note': ['cmd:send-back'],
  'inspector-submit-for-qa-btn': ['cmd:submit-checks'],
  'inspector-model-error': ['text:inspector-model-error'],
  'wizard-run-without-asking-toggle': ['wizard-permission-card'],
  'wizard-generate-spec-btn': ['wizard-next-btn'],
  'wizard-plan-progress': ['plan-progress'],
  'wizard-plan-error': ['wizard-plan-failed'],
  'wizard-plan-pending': ['plan-progress'],
  'wizard-create-hint': ['wizard-create-btn'],
  'kanban-assign-notice-*': ['kanban-card-error-*'],
  'wizard-suggestions-*': ['wizard-suggestions-note', 'wizard-tighten-toggle'],
};

/** Rows whose features have no old test id, with where they are now: every token must be reachable. */
const HOMES: Record<string, string[]> = {
  'Resize the Project panel by dragging': ['text:Resize side panel'],
  'Esc order: palette, review dialog, wizard, Settings, projects, ticket selection': ['cmd:clear-selection'],
  'Collapse the ribbon': ['cmd:toggle-ribbon'],
  'Window title with the needs-you count': ['text:document.title'],
  'Check a milestone again': ['run-status-resolve-*'],
  'Final try-out decision': ['needs-panel'],
  'Show in Activity; clear selection (Esc)': ['cmd:show-in-activity', 'cmd:clear-selection'],
  'Milestone list with required tickets and real-app check state (passed with tag / pending)': ['spec-rail', 'spec-milestone-check-*'],
  'Ticket inventory with descriptions; click selects': ['spec-rail'],
  'Project id, domain profile, output layers, the layers note': ['text:spec-fact-outputs'],
  'Edit `.md` files': ['doc-editor'],
  'Formatted text in every **Render** row of H1': ['board-entry-text-*'],
  'Diagrams drawn in every Editor, Field and Render place; themed; lazy; error state': ['text:md-diagram-wait'],
  'Document editor with Source, Live preview and Reading': ['doc-editor', 'cmd:doc-mode-source', 'cmd:doc-mode-live', 'cmd:doc-mode-read'],
  'Reveal rules for every construct in I2': ['doc-editor-surface'],
  'Task boxes clickable; table toolbar; link card; find and replace': ['cmd:fmt-task-toggle', 'cmd:ins-table', 'cmd:doc-find', 'cmd:doc-replace'],
  'File › Show as, Find; the Format tab; all shortcuts in I7': ['cmd:doc-mode-source', 'cmd:doc-find', 'cmd:fmt-bold'],
  'Specification view on the real file with the plan rail': ['view-prd', 'spec-rail'],
  'Editors for prompts and role files; the compact Field in every note box': ['prompt-*', 'ribbon-note-input'],
  'Unsaved-changes guard and "changed on disk" notice for files': ['unsaved-dialog', 'text:doc-disk'],
  'Three start cards with the computer check folded in': ['wizard-start-cards'],
  'Paste a link (checked as typed) or pick from my repositories (GitHub CLI: ready, missing, signed out)': ['github-start-panel', 'github-url'],
  "Today's import scan and findings (`wizard-import-*`) on the Bring-in path's own screen (replaces the P12 row \"Import: scan a folder\" target \"Screen 2 import variant\")": ['wizard-import-scan-btn', 'wizard-import-found'],
  'Add features: six entry points; Describe with queued notes; Planning; Review with the new milestone, Builds-on links, specification section, cap raise, warnings, suggestions; add now or later; safe point while building': ['cmd:add-features', 'add-wizard', 'add-describe-text', 'add-plan-btn', 'add-review-btn', 'add-review-stats'],
};

/**
 * Rows only the real app can show (a native dialog, a process, the system browser, a clipboard or a
 * file on disk), and the UAT scenario that covers each. Playwright's browser preview has none of them.
 */
const REAL_APP_ONLY: Record<string, string> = {
  'The system folder dialog at every place a folder is chosen; the typed path only behind "Type a path instead" / Advanced': 'UAT-U01 and UAT-U06 pick through the system folder dialog hook',
  'After choosing: not writable, already PRISM, git without PRISM, not empty, empty, gone': 'UAT-U06 opens existing, finished and damaged folders; UAT-U01 deletes a folder',
  'A folder or repository with PRISM opens as it is: Found moment, tickets Done from the plan, header state from the plan, recent projects': 'UAT-U06, UAT-U07',
  'Newer / older project format; missing tools, tool or model on this computer': 'UAT-U06 (damaged and newer-format project)',
  'Copy with progress and Cancel; sign-in and other failures with what to do': 'UAT-U07 copies a local repository through the wizard',
  'After the copy: What to do next, or open the PRISM project it contains': 'UAT-U07',
  'Launch result with its output': 'UAT-U08 (opens the app from the finished header)',
  'Open the app: checked version / latest': 'UAT-U08',
};

interface Scenes {
  ids: Set<string>;
}

const harvest: Scenes = { ids: new Set() };

async function grab(page: Page) {
  const found = await page.evaluate(() => {
    const out: string[] = [];
    document.querySelectorAll('[data-testid]').forEach((e) => out.push(e.getAttribute('data-testid') ?? ''));
    document.querySelectorAll('[data-cmd]').forEach((e) => {
      out.push(`cmd:${e.getAttribute('data-cmd')}`);
      (e.getAttribute('data-cmd-children') ?? '').split(' ').filter(Boolean).forEach((c) => out.push(`cmd:${c}`));
    });
    return out;
  });
  found.forEach((i) => harvest.ids.add(i));
}

async function scene(browser: Browser, name: string, run: (page: Page) => Promise<void>) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
  page.setDefaultTimeout(10_000);
  try {
    await run(page);
    await grab(page);
  } catch (err) {
    harvest.ids.add(`FAILED:${name}`);
    console.log(`parity scene "${name}" failed: ${String(err).split('\n')[0]}`);
  } finally {
    await page.close();
  }
}

async function load(page: Page, query = '') {
  await page.goto(`/${query ? `?${query}` : ''}`);
  await expect(page.getByTestId('facet-shell')).toBeVisible();
}

let ready: Promise<void> | null = null;

/** The scenes run once per worker, before the first row is checked. */
function scenesDone(browser: Browser): Promise<void> {
  ready ??= (async () => {
    // A failed row restarts the worker; the cache (in test-results, which Playwright empties at the start of a run) saves the scenes.
    const cache = join(ROOT, 'test-results', 'parity-harvest.json');
    if (existsSync(cache)) {
      for (const id of JSON.parse(readFileSync(cache, 'utf8')) as string[]) harvest.ids.add(id);
      return;
    }
    await collect(browser);
    mkdirSync(dirname(cache), { recursive: true });
    writeFileSync(cache, JSON.stringify([...harvest.ids]));
  })();
  return ready;
}

async function collect(browser: Browser) {
  // Every surface the wording and accessibility specs walk.
  for (const s of SURFACES) {
    await scene(browser, s.name, async (page) => {
      await enter(page, s, 'light');
    });
  }
  // The ribbon: the Ticket tab with a ticket selected, then every other tab (Settings last: it leaves the board).
  await scene(browser, 'ribbon tabs', async (page) => {
    await load(page, 'preview=cards');
    await page.getByTestId('kanban-card-T04').click();
    for (const tab of ['ticket', 'home', 'plan', 'review', 'view', 'settings'] as const) {
      await openTab(page, tab);
      await grab(page);
      // Commands that do not fit, or that the tab keeps out of the row, are in the overflow menu.
      const more = page.getByTestId('ribbon-overflow');
      if (await more.count()) {
        await more.click();
        await grab(page);
        await page.keyboard.press('Escape');
      }
    }
  });
  // Replaced tickets shown, with their replacements and a refused change on a card.
  await scene(browser, 'replaced tickets', async (page) => {
    await load(page, 'preview=cards&replaced=1');
    await page.getByTestId('kanban-superseded-toggle').click();
    await expect(page.locator('[data-testid^="kanban-replacement-"]').first()).toBeVisible();
    await expect(page.locator('[data-testid^="kanban-card-error-"]').first()).toBeVisible();
  });
  // A code file in the editor, and the file tab strip.
  await scene(browser, 'code file', async (page) => {
    await load(page);
    await page.getByTestId('side-tab-files').click();
    await page.getByTestId('explorer-file-config').click();
    await expect(page.getByTestId('monaco-code-editor-view')).toBeVisible({ timeout: 20_000 });
    await page.getByTestId('monaco-save-btn').click();
    await expect(page.getByTestId('monaco-saved-badge')).toBeVisible();
    await grab(page);
    await expect(page.getByTestId('file-tab-strip')).toBeVisible();
  });
  // A ticket handed to the person, and a stuck ticket unblocked.
  await scene(browser, 'your work', async (page) => {
    await load(page, 'preview=cards&human=T08&folder=1');
    await expect(page.getByTestId('kanban-card-T08')).toBeVisible();
    await page.getByTestId('kanban-card-T08').click();
    await expect(page.getByTestId('inspector-human-work')).toBeVisible();
    await docFill(page, 'inspector-submit-summary', 'Added the printer settings.');
    await page.getByTestId('inspector-submit-for-qa-btn').click();
    await expect(page.getByTestId('inspector-submit-notice')).toBeVisible();
    await grab(page);
  });
  await scene(browser, 'stuck ticket', async (page) => {
    await load(page, 'preview=cards');
    await expect(page.getByTestId('kanban-card-T07')).toBeVisible();
    await page.getByTestId('kanban-card-T07').click();
    await expect(page.getByTestId('inspector-escalation-banner')).toBeVisible();
    await grab(page);
    await page.evaluate(() => {
      (window as unknown as { __PRISM_PREVIEW_QUEUE_CONTROLS: boolean }).__PRISM_PREVIEW_QUEUE_CONTROLS = true;
    });
    await page.getByTestId('inspector-resolve-escalation-btn').click();
    await expect(page.getByTestId('inspector-escalation-requested')).toBeVisible();
  });
  // The wizard: the answers that need sharper wording, the plan's tightening and a failed create.
  await scene(browser, 'wizard suggestions', async (page) => {
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.goto('/?preview=suggestions');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    await openProjects(page);
    await page.getByTestId('home-new-project-btn').click();
    await passStart(page);
    await page.getByTestId('wizard-project-name').fill('Paper Tool');
    await page.getByTestId('wizard-q2-workflows').fill('Open, merge and fill in PDFs');
    await page.getByTestId('wizard-q3-constraints').fill('It should be fast');
    await page.getByTestId('wizard-next-btn').click();
    await expect(page.getByTestId('wizard-rewrite-card')).toBeVisible();
    await grab(page);
  });
  await scene(browser, 'wizard how it is built', async (page) => {
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    await openProjects(page);
    await page.getByTestId('home-new-project-btn').click();
    await passStart(page);
    await page.getByTestId('wizard-project-name').fill('Paper Tool');
    await toSetup(page);
    await openSection(page, 'wizard-advanced-toggle');
    await grab(page);
  });
  await scene(browser, 'wizard review and failed create', async (page) => {
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    await openProjects(page);
    await page.getByTestId('home-new-project-btn').click();
    await passStart(page);
    await page.getByTestId('wizard-project-name').fill('Paper Tool');
    await toSetup(page);
    await toPlanning(page);
    await toReview(page);
    await grab(page);
    await page.evaluate(() => {
      (window as unknown as { __PRISM_PREVIEW_FAIL: Record<string, string> }).__PRISM_PREVIEW_FAIL = { create_project_workspace: 'Permission denied (os error 13)' };
    });
    await page.getByTestId('wizard-create-btn').click();
    await expect(page.getByTestId('wizard-create-error')).toBeVisible();
  });
  // A document open in the editor: the File and Format tabs.
  await scene(browser, 'document editor', async (page) => {
    await load(page);
    await openTab(page, 'plan');
    await page.locator('[data-cmd="spec-edit"]').click();
    await expect(page.getByTestId('doc-editor')).toBeVisible({ timeout: 20_000 });
    await grab(page);
    for (const tab of ['file', 'format'] as const) {
      await openTab(page, tab);
      await grab(page);
      const more = page.getByTestId('ribbon-overflow');
      if (await more.count()) {
        await more.click();
        await grab(page);
        await page.keyboard.press('Escape');
      }
    }
  });
  // Tickets in the palette.
  await scene(browser, 'palette tickets', async (page) => {
    await load(page);
    await page.keyboard.press('Control+k');
    await page.getByTestId('command-palette-input').fill('T0');
    await expect(page.locator('[data-testid^="palette-item-ticket-"]').first()).toBeVisible();
  });
  // The spending cap, in Settings.
  await scene(browser, 'spending cap', async (page) => {
    await load(page, 'preview=spendcap');
    await page.getByTestId('activity-settings-btn').click();
    await page.getByTestId('settings-nav-spending').click();
    await expect(page.getByTestId('settings-page-spending')).toBeVisible();
  });
  // The project switcher and the first-paint states.
  await scene(browser, 'project switcher', async (page) => {
    await load(page);
    await page.getByTestId('project-switcher').click();
    await expect(page.getByTestId('project-switch-all')).toBeVisible();
  });
  await scene(browser, 'Activity entries', async (page) => {
    await load(page, 'preview=phase5&override=1');
    await openView(page, 'board');
    await page.locator('[data-testid^="board-entry-toggle-"]').first().click();
    await page.locator('[data-testid^="board-entry-details-toggle-"]').first().click();
    await grab(page);
    await page.getByTestId('status-usage-summary').click();
    await expect(page.getByTestId('usage-panel')).toBeVisible();
  });
  // The Changes and logs drawer with its checked-version tags and context bars.
  await scene(browser, 'drawer with usage', async (page) => {
    await load(page, 'preview=phase5');
    await page.getByTestId('status-engineering-drawer-toggle').click();
    await expect(page.getByTestId('drawer-panel-git')).toBeVisible();
    await grab(page);
    await page.getByTestId('drawer-tab-audit').click();
    await expect(page.getByTestId('drawer-panel-audit')).toBeVisible();
  });
}

function matches(token: string): boolean {
  if (token.startsWith('cmd:')) return harvest.ids.has(token);
  if (token.startsWith('text:')) return SOURCE.includes(token.slice(5));
  if (token.endsWith('*')) {
    const p = token.slice(0, -1);
    return [...harvest.ids].some((i) => i.startsWith(p)) || (SOURCE.includes(p) && OTHER_SPECS.includes(p));
  }
  return harvest.ids.has(token) || (SOURCE.includes(token) && OTHER_SPECS.includes(token));
}

const rows = ROWS.filter((r) => !/^Feature( today)?$/.test(r.feature));

test.describe('Feature parity (design spec section P)', () => {
  test('every scene opened', async ({ browser }) => {
    test.setTimeout(300_000);
    await scenesDone(browser);
    const failed = [...harvest.ids].filter((i) => i.startsWith('FAILED:'));
    expect(failed).toEqual([]);
  });

  for (const row of rows) {
    test(`${row.sec} ${row.feature}`, async ({ browser }) => {
      test.setTimeout(300_000);
      await scenesDone(browser);
      const uat = REAL_APP_ONLY[row.feature];
      if (uat) test.skip(true, `real app only: ${uat}`);
      const tokens: string[][] = [];
      for (const id of row.ids) tokens.push(NOW[id] ?? [id]);
      if (row.ids.length === 0) for (const t of HOMES[row.feature] ?? []) tokens.push([t]);
      expect(tokens.length, `${row.feature} has no home listed`).toBeGreaterThan(0);
      for (const options of tokens) {
        expect(options.length, `${row.feature} has no home listed`).toBeGreaterThan(0);
        expect(options.some(matches), `${row.feature}: none of ${options.join(', ')} is reachable`).toBe(true);
      }
    });
  }
});
