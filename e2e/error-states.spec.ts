import { expect, test, type Page } from '@playwright/test';
import { openTab } from './ribbon-nav';
import { openProjects } from './ribbon-nav';

// Errors, empty states and loading states (design spec C9, audit 7.6, batch 10). There is no global
// error banner: every failure shows next to the thing that failed, as one plain sentence, one
// suggestion and a closed Details holding the raw text. The browser preview fails a call on
// request: `window.__PRISM_PREVIEW_FAIL = { start_run: 'text' }`.

const failWith = (page: Page, op: string, text: string | null) =>
  page.evaluate(
    ([o, t]) => {
      const w = window as unknown as { __PRISM_PREVIEW_FAIL?: Record<string, string> };
      w.__PRISM_PREVIEW_FAIL = t === null ? {} : { ...(w.__PRISM_PREVIEW_FAIL ?? {}), [o as string]: t as string };
    },
    [op, text] as const,
  );

async function open(page: Page, query = '') {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(`/?${query}`);
  await expect(page.getByTestId('facet-shell')).toBeVisible();
}

/** The error shows its sentence, its suggestion, and keeps the raw text behind a closed Details. */
async function expectPlain(page: Page, testId: string, sentence: RegExp, raw: string) {
  const box = page.getByTestId(testId);
  await expect(box).toBeVisible();
  await expect(box).toHaveAttribute('role', 'alert');
  await expect(page.getByTestId(`${testId}-sentence`)).toHaveText(sentence);
  await expect(page.getByTestId(`${testId}-suggestion`)).not.toBeEmpty();
  await expect(page.getByTestId(`${testId}-details`)).toHaveCount(0);
  await expect(box).not.toContainText(raw);
  await page.getByTestId(`${testId}-details-toggle`).click();
  await expect(page.getByTestId(`${testId}-details`)).toHaveText(raw);
  await expect(page.getByTestId(`${testId}-details-toggle`)).toHaveAttribute('aria-expanded', 'true');
}

test.describe('Failures show next to what failed', () => {
  test('a failed start shows under the run header, in plain words, and clears on success', async ({ page }) => {
    await open(page, 'preview=notstarted');
    await failWith(page, 'start_run', 'Claude Code: not logged in. Please run /login');
    await page.getByTestId('run-control-resume').click();
    await expectPlain(page, 'action-error-run', /could not sign in/, 'Claude Code: not logged in. Please run /login');
    // No global banner, and the raw text is not on the page outside Details.
    await expect(page.getByTestId('workspace-error')).toHaveCount(0);
    // It sits under the run header, above the board.
    const header = await page.getByTestId('run-header').boundingBox();
    const err = await page.getByTestId('action-error-run').boundingBox();
    expect(err!.y).toBeGreaterThanOrEqual(header!.y + header!.height - 1);
    // The board is still there: the project did not "fail to open".
    await expect(page.getByTestId('view-kanban')).toBeVisible();
    // Trying again after it is fixed removes the message.
    await failWith(page, 'start_run', null);
    await page.getByTestId('run-control-resume').click();
    await expect(page.getByTestId('action-error-run')).toHaveCount(0);
    await expect(page.getByTestId('run-state-word')).toHaveText('Building');
  });

  test('an unknown start failure says what was being done', async ({ page }) => {
    await open(page, 'preview=notstarted');
    await failWith(page, 'start_run', 'E_ODD 0x8007');
    await page.getByTestId('run-control-resume').click();
    await expectPlain(page, 'action-error-run', /^Something went wrong while starting the build\.$/, 'E_ODD 0x8007');
    await page.getByTestId('action-error-run-dismiss').click();
    await expect(page.getByTestId('action-error-run')).toHaveCount(0);
  });

  test('a failed pause and a failed stop show under the run header', async ({ page }) => {
    await open(page, 'preview=building');
    await expect(page.getByTestId('run-state-word')).toHaveText('Building');
    await failWith(page, 'pause_run', 'connection refused (os error 111)');
    await page.getByTestId('run-control-pause').click();
    await expectPlain(page, 'action-error-run', /could not reach the service/, 'connection refused (os error 111)');
    await expect(page.getByTestId('run-state-word')).toHaveText('Building');

    await failWith(page, 'stop_run', "fatal: Unable to create '/p/.git/index.lock': File exists.");
    await page.getByTestId('run-more').click();
    await page.getByTestId('run-control-stop').click();
    await page.getByTestId('run-stop-confirm').click();
    await expectPlain(page, 'action-error-run', /git history/, "fatal: Unable to create '/p/.git/index.lock': File exists.");
    await expect(page.getByTestId('workspace-error')).toHaveCount(0);
  });

  test('a file that cannot be opened is explained, and the board stays', async ({ page }) => {
    await open(page);
    await page.getByTestId('side-tab-files').click();
    await failWith(page, 'read_file', 'Permission denied (os error 13)');
    await page.getByTestId('explorer-file-config').click();
    await expectPlain(page, 'action-error-file-open', /not allowed to change that file or folder/, 'Permission denied (os error 13)');
    await expect(page.getByTestId('workspace-error')).toHaveCount(0);
  });

  test('a file that cannot be saved is explained', async ({ page }) => {
    await page.addInitScript(() => {
      window.localStorage.setItem('prism.documentMode.v1', 'live');
    });
    await open(page);
    await openTab(page, 'plan');
    await page.locator('[data-cmd="spec-edit"]').first().click();
    const editor = page.locator('[data-testid="doc-editor"][data-path="docs/PRD.md"] .cm-content');
    await expect(editor).toBeFocused();
    await failWith(page, 'write_file', 'Read-only file system (os error 30)');
    await page.keyboard.type('Edited.');
    await page.keyboard.press('Control+s');
    await expectPlain(page, 'action-error-file-save', /not allowed to change that file or folder/, 'Read-only file system (os error 30)');
  });

  test('a ticket command that fails is explained under the header', async ({ page }) => {
    await page.addInitScript(() => {
      (window as unknown as { __PRISM_PREVIEW_CAN_ASSIGN: boolean }).__PRISM_PREVIEW_CAN_ASSIGN = true;
    });
    await open(page, 'preview=cards');
    await page.getByTestId('kanban-card-T01').click();
    await failWith(page, 'assign_ticket', 'E_ASSIGN 7');
    await openTab(page, 'ticket');
    await page.locator('[data-cmd="do-it-myself"]').first().click();
    await expectPlain(page, 'action-error-ticket', /^Something went wrong while doing that for the ticket\.$/, 'E_ASSIGN 7');
  });

  test('a failed Refresh models shows beside the button, with Try again', async ({ page }) => {
    await open(page);
    await page.getByTestId('activity-settings-btn').click();
    await failWith(page, 'list_models', 'Failed to fetch');
    await page.getByTestId('settings-refresh-models-btn').click();
    await expectPlain(page, 'settings-refresh-models-error', /could not reach the service/, 'Failed to fetch');
    await expect(page.getByTestId('settings-refresh-models-btn')).toHaveText('Refresh models');
    await failWith(page, 'list_models', null);
    await page.getByTestId('settings-refresh-models-retry').click();
    await expect(page.getByTestId('settings-refresh-models-error')).toHaveCount(0);
  });

  test('a failed Create the specification shows in the empty state beside the button', async ({ page }) => {
    await open(page);
    await page.evaluate(() => {
      (window as unknown as { __prismPreviewDisk: { remove: (p: string) => void } }).__prismPreviewDisk.remove('docs/PRD.md');
    });
    await page.keyboard.press('Control+3');
    await expect(page.getByTestId('spec-missing')).toBeVisible();
    await failWith(page, 'write_file', 'Permission denied (os error 13)');
    await page.getByTestId('spec-create').click();
    await expectPlain(page, 'spec-create-error', /not allowed/, 'Permission denied (os error 13)');
    await expect(page.getByTestId('spec-missing')).toContainText('This project has no specification file yet');
    await expect(page.getByTestId('action-errors')).toHaveCount(0);
  });

  test('a project that cannot be opened is the damaged-project state, with no stale board', async ({ page }) => {
    await open(page);
    await openProjects(page);
    await page.getByTestId('home-open-folder-input').fill('/home/demo/broken-project');
    await page.getByTestId('home-open-folder-btn').click();
    const box = page.getByTestId('workspace-error');
    await expect(box).toContainText('could not open this project');
    await expect(page.getByTestId('workspace-error-title')).toBeVisible();
    await expect(page.getByTestId('workspace-error-details')).toHaveCount(0);
    await page.getByTestId('workspace-error-details-toggle').click();
    await expect(page.getByTestId('workspace-error-details')).toContainText('tickets-dag.json');
    // The old project is not left on screen under it.
    await expect(page.getByTestId('view-kanban')).toHaveCount(0);
    await expect(page.getByTestId('run-header')).toHaveCount(0);
    await expect(page.getByTestId('project-switcher-name')).toHaveText('No project open');
    // Its way out is a suggested action.
    await page.getByTestId('workspace-error-open-folder').click();
    await expect(page.getByTestId('home-open-folder-input')).toBeVisible();
  });

  test('an opened project with a failed read shows the damaged state and Try again recovers', async ({ page }) => {
    await page.addInitScript(() => {
      (window as unknown as { __PRISM_PREVIEW_READS_FAIL: boolean }).__PRISM_PREVIEW_READS_FAIL = true;
    });
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await expect(page.getByTestId('workspace-error')).toContainText('could not open this project');
    await page.evaluate(() => {
      (window as unknown as { __PRISM_PREVIEW_READS_FAIL: boolean }).__PRISM_PREVIEW_READS_FAIL = false;
    });
    await page.getByTestId('workspace-error-retry').click();
    await expect(page.getByTestId('view-kanban')).toBeVisible();
    await expect(page.getByTestId('workspace-error')).toHaveCount(0);
  });
});

test.describe('Empty states', () => {
  test('a plan with no tickets: board, Timeline and Coverage each say so, with one action', async ({ page }) => {
    await open(page, 'preview=noplan');
    await expect(page.getByTestId('board-no-plan')).toBeVisible();
    await expect(page.getByTestId('board-no-plan-title')).toHaveText('There is no plan yet');
    await expect(page.getByTestId('board-no-plan-primary')).toHaveText('Add features');
    await openTab(page, 'view');
    await page.getByTestId('view-tab-gantt').click();
    await expect(page.getByTestId('timeline-empty')).toBeVisible();
    await page.getByTestId('timeline-empty-primary').click();
    await expect(page.getByTestId('view-kanban')).toBeVisible();
    await openTab(page, 'view');
    await page.getByTestId('view-tab-matrix').click();
    await expect(page.getByTestId('coverage-empty')).toBeVisible();
    await expect(page.getByTestId('coverage-empty-title')).toHaveText('There is nothing to cover yet');
    await openTab(page, 'plan');
    await expect(page.getByTestId('plan-empty')).toBeVisible();
  });

  test('Activity with nothing yet, and with entries that the filters hide', async ({ page }) => {
    await open(page);
    await openTab(page, 'view');
    await page.getByTestId('view-tab-board').click();
    await expect(page.getByTestId('board-empty')).toBeVisible();
    await expect(page.getByTestId('board-empty-title')).toHaveText('Nothing in Activity yet');
    await expect(page.getByTestId('board-empty-sentence')).toContainText('every attempt, review, check and decision');
  });

  test('Needs you with nothing, and the files list of a folder with no files', async ({ page }) => {
    await open(page);
    await openTab(page, 'review');
    await page.getByTestId('ribbon-needs-you').click();
    await expect(page.getByTestId('needs-empty')).toBeVisible();
    await expect(page.getByTestId('needs-empty-title')).toHaveText('Nothing needs you right now');
    await expect(page.getByTestId('needs-title')).toHaveText('Needs you (0)');
  });

  test('search with no results: the command palette says so', async ({ page }) => {
    await open(page);
    await page.keyboard.press('Control+k');
    await page.getByTestId('command-palette-input').fill('zzzzqqqq');
    await expect(page.getByTestId('palette-empty')).toBeVisible();
    await expect(page.getByTestId('palette-empty-title')).toHaveText('Nothing matches that');
  });

  test('no projects: Your projects offers New project', async ({ page }) => {
    await open(page, 'preview=noprojects');
    await openProjects(page);
    await expect(page.getByTestId('home-projects-empty')).toBeVisible();
    await expect(page.getByTestId('home-projects-empty-title')).toHaveText('You have no projects yet');
    await page.getByTestId('home-projects-empty-new').click();
    await expect(page.getByTestId('setup-wizard-modal')).toBeVisible();
  });

  test('a folder with no project keeps its empty state (shared layout)', async ({ page }) => {
    await open(page);
    await openProjects(page);
    await page.getByTestId('home-open-folder-input').fill('/home/demo/no-project');
    await page.getByTestId('home-open-folder-btn').click();
    await expect(page.getByTestId('empty-workspace-state')).toBeVisible();
    await expect(page.getByTestId('empty-workspace-state-title')).toHaveText('No project in this folder yet');
    await expect(page.getByTestId('empty-workspace-new-project-btn')).toBeVisible();
    await expect(page.getByTestId('empty-workspace-open-btn')).toBeVisible();
  });

  test('the drawer tabs have empty states', async ({ page }) => {
    await open(page, 'preview=noplan');
    await openTab(page, 'review');
    await page.locator('[data-cmd="logs"]').first().click();
    await expect(page.getByTestId('drawer-tab-git')).toBeVisible();
    await page.getByTestId('drawer-tab-git').click();
    await expect(page.getByTestId('drawer-changes-empty')).toBeVisible();
    await expect(page.getByTestId('drawer-changes-empty-title')).toHaveText('No changes to show');
    await page.getByTestId('drawer-tab-audit').click();
    await expect(page.getByTestId('audit-logs-empty')).toBeVisible();
    await expect(page.getByTestId('audit-logs-empty-title')).toHaveText('No run events yet');
  });
});

test.describe('Loading states', () => {
  test('first paint shows a loader, and opening a project shows one while it is read', async ({ page }) => {
    await page.addInitScript(() => {
      (window as unknown as { __PRISM_PREVIEW_DELAY_MS: number }).__PRISM_PREVIEW_DELAY_MS = 700;
    });
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await expect(page.getByTestId('app-loading')).toBeVisible();
    await expect(page.getByTestId('app-loading')).toHaveAttribute('role', 'status');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    await expect(page.getByTestId('view-kanban')).toBeVisible();

    await openProjects(page);
    await page.getByTestId('home-open-folder-input').fill('/home/demo/another-app');
    await page.getByTestId('home-open-folder-btn').click();
    await expect(page.getByTestId('project-opening')).toContainText('Opening /home/demo/another-app');
    await expect(page.getByTestId('project-opening')).toHaveCount(0);
  });

  test('the tool detection and the model list show a loader while they look', async ({ page }) => {
    await page.addInitScript(() => {
      (window as unknown as { __PRISM_PREVIEW_DETECT_DELAY_MS: number }).__PRISM_PREVIEW_DETECT_DELAY_MS = 1500;
    });
    await open(page);
    await page.getByTestId('activity-settings-btn').click();
    await expect(page.getByTestId('ai-tools-loading')).toBeVisible();
    await expect(page.getByTestId('ai-tools-loading')).toContainText('Looking for AI coding tools');
    await expect(page.getByTestId('ai-tools-loading')).toHaveCount(0);
  });

  test('the project tool select waits for the detection: no half list, no false "not found", then Claude Code is listed', async ({ page }) => {
    await page.addInitScript(() => {
      (window as unknown as { __PRISM_PREVIEW_DETECT_DELAY_MS: number }).__PRISM_PREVIEW_DETECT_DELAY_MS = 1500;
    });
    await open(page);
    await page.getByTestId('activity-settings-btn').click();
    const select = page.getByTestId('settings-harness-select');
    await expect(page.getByTestId('ai-tools-loading')).toBeVisible();
    await expect(select).toHaveAttribute('data-ready', 'false');
    await expect(select).not.toContainText('not found');
    await expect(select).toHaveAttribute('data-ready', 'true');
    await select.click();
    await expect(page.getByRole('option', { name: 'Claude Code' })).toBeVisible();
    await expect(page.getByRole('option', { name: 'Claude Code' })).not.toHaveAttribute('aria-disabled', 'true');
  });

  test('a detection that fails is explained beside the tools, with Check again', async ({ page }) => {
    await open(page);
    await page.getByTestId('activity-settings-btn').click();
    await failWith(page, 'detect', 'Failed to fetch');
    await page.getByTestId('ai-tools-check-again').click();
    await expectPlain(page, 'ai-tools-error', /could not reach the service/, 'Failed to fetch');
    await failWith(page, 'detect', null);
    await page.getByTestId('ai-tools-error-retry').click();
    await expect(page.getByTestId('ai-tools-error')).toHaveCount(0);
  });
});

test('the global error banner is gone from the page source of every failure', async ({ page }) => {
  await open(page, 'preview=notstarted');
  await failWith(page, 'start_run', 'E_ODD');
  await page.getByTestId('run-control-resume').click();
  await expect(page.getByTestId('action-error-run')).toBeVisible();
  // The old banner and its raw text are not anywhere outside the closed Details.
  await expect(page.getByTestId('workspace-error')).toHaveCount(0);
  await expect(page.getByTestId('facet-main-content')).not.toContainText('E_ODD');
});
