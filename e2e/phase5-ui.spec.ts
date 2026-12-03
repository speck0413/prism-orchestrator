import { expect, test, type Page } from '@playwright/test';
import { chooseModel, openPicker, optionIds } from './model-picker';
import { openView, openProjects } from './ribbon-nav';

// Phase 5 UI in the browser preview: prompt files, the Window group, the step editor, model
// pickers, the wizard's stack change and prerequisites, and layout at large window sizes.
test.describe('PRISM Phase 5 — prompts on disk, environment, window', () => {
  const openSettings = async (page: Page) => {
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    await page.getByTestId('activity-settings-btn').click();
    await expect(page.getByTestId('settings-view')).toBeVisible();
  };

  test('Settings: prompt and role files with status, editor, diff and restore', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await openSettings(page);
    const section = page.getByTestId('settings-section-prompts');
    await section.scrollIntoViewIfNeeded();
    // Grouped by purpose, each with a status chip.
    await expect(page.getByTestId('prompt-group-agents')).toContainText('Role instructions');
    await expect(page.getByTestId('prompt-group-slice')).toContainText('Agent prompts');
    await expect(page.getByTestId('prompt-status-slice/frame.md')).toHaveText('default');
    await expect(page.getByTestId('prompt-editor-empty')).toBeVisible();

    await page.getByTestId('prompt-file-slice/frame.md').click();
    await expect(page.getByTestId('prompt-editor-path')).toHaveText('.prism/prompts/slice/frame.md');
    const editor = page.getByTestId('prompt-editor');
    await expect(editor).toHaveValue(/# PRISM task/);
    await expect(page.getByTestId('prompt-save')).toBeDisabled();
    await editor.fill('# Our task\n- Ticket: {{ticket.id}}\n');
    await page.getByTestId('prompt-save').click();
    await expect(page.getByTestId('prompt-notice')).toContainText('next agent');
    await expect(page.getByTestId('prompt-status-slice/frame.md')).toHaveText('changed by you');

    await page.getByTestId('prompt-diff-toggle').click();
    await expect(page.getByTestId('prompt-diff')).toContainText('+ # Our task');
    await expect(page.getByTestId('prompt-diff')).toContainText('- # PRISM task');

    // Another file is untouched by that edit; restoring is per file...
    await expect(page.getByTestId('prompt-status-shared/rules.md')).toHaveText('default');
    await page.getByTestId('prompt-restore').click();
    await expect(page.getByTestId('prompt-status-slice/frame.md')).toHaveText('default');
    await expect(editor).toHaveValue(/# PRISM task/);

    // ...or for everything at once.
    await page.getByTestId('prompt-file-shared/rules.md').click();
    await editor.fill('## My rules\n');
    await page.getByTestId('prompt-save').click();
    await expect(page.getByTestId('prompt-status-shared/rules.md')).toHaveText('changed by you');
    await page.getByTestId('prompt-restore-all').click();
    await expect(page.getByTestId('prompt-notice')).toContainText('1 file(s) restored');
    await expect(page.getByTestId('prompt-status-shared/rules.md')).toHaveText('default');
    await expect(editor).toHaveValue(/## Rules/);
  });

  test('Settings: Window group and model pickers', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await openSettings(page);
    await page.getByTestId('settings-section-window').scrollIntoViewIfNeeded();
    await expect(page.getByTestId('window-default-width')).toHaveValue('1920');
    await expect(page.getByTestId('window-default-height')).toHaveValue('1080');
    await expect(page.getByTestId('window-remember-geometry')).toBeChecked();
    await expect(page.getByTestId('window-reopen-maximized')).not.toBeChecked();
    await page.getByTestId('window-reopen-maximized').click();
    await expect(page.getByTestId('window-reopen-maximized')).toBeChecked();
    await page.getByTestId('window-default-width').fill('1600');
    await expect(page.getByTestId('window-default-width')).toHaveValue('1600');

    // Model fields are pickers over the project's model list, and still take any id.
    const model = page.getByTestId('settings-role-model-implement');
    await expect(model).toHaveAttribute('aria-haspopup', 'listbox');
    await openPicker(page, 'settings-role-model-implement');
    expect((await optionIds(page)).length).toBeGreaterThan(2);
    await page.keyboard.press('Escape');
    await chooseModel(page, 'settings-role-model-implement', 'a-model-nobody-listed');
    await expect(model).toHaveAttribute('data-model', 'a-model-nobody-listed');
  });

  test('Settings: the step editor exposes the new keys and saving preserves them', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await openSettings(page);
    await page.getByTestId('settings-section-state-machines').scrollIntoViewIfNeeded();
    await page.getByTestId('sm-machine-implementation').click();
    await expect(page.getByTestId('sm-step-options-perform_qa')).toBeVisible();

    await page.getByTestId('sm-step-kind-perform_qa').selectOption('commands');
    await page.getByTestId('sm-step-role-perform_qa').fill('evaluator');
    await page.getByTestId('sm-step-on-fail-perform_qa').selectOption('make_it_green');
    await page.getByTestId('sm-step-max-rounds-perform_qa').fill('2');
    await page.getByTestId('sm-step-on-exhausted-perform_qa').selectOption('human');
    await page.getByTestId('sm-step-scope-vision_e2e').selectOption('milestone');
    await page.getByTestId('sm-step-rework-target-make_it_green').selectOption('true');
    await page.getByTestId('sm-step-merge-gate-perform_qa').selectOption('true');
    await page.getByTestId('sm-step-resumable-perform_qa').selectOption('false');
    await page.getByTestId('sm-step-description-perform_qa').fill('Check the totals.');
    await page.getByTestId('settings-save-all-btn').click();
    await expect(page.getByTestId('settings-saved-badge')).toBeVisible();

    // Leave and come back: everything is still there.
    await page.getByTestId('activity-settings-btn').click();
    await page.getByTestId('activity-settings-btn').click();
    await page.getByTestId('settings-section-state-machines').scrollIntoViewIfNeeded();
    await page.getByTestId('sm-machine-implementation').click();
    await expect(page.getByTestId('sm-step-kind-perform_qa')).toHaveValue('commands');
    await expect(page.getByTestId('sm-step-role-perform_qa')).toHaveValue('evaluator');
    await expect(page.getByTestId('sm-step-on-fail-perform_qa')).toHaveValue('make_it_green');
    await expect(page.getByTestId('sm-step-max-rounds-perform_qa')).toHaveValue('2');
    await expect(page.getByTestId('sm-step-on-exhausted-perform_qa')).toHaveValue('human');
    await expect(page.getByTestId('sm-step-scope-vision_e2e')).toHaveValue('milestone');
    await expect(page.getByTestId('sm-step-rework-target-make_it_green')).toHaveValue('true');
    await expect(page.getByTestId('sm-step-merge-gate-perform_qa')).toHaveValue('true');
    await expect(page.getByTestId('sm-step-resumable-perform_qa')).toHaveValue('false');
    await expect(page.getByTestId('sm-step-description-perform_qa')).toHaveValue('Check the totals.');
    // An untouched step still says "automatic" everywhere.
    await expect(page.getByTestId('sm-step-kind-make_it_red')).toHaveValue('');
    await expect(page.getByTestId('sm-step-on-fail-make_it_red')).toHaveValue('');
  });

  test('Wizard: change the stack with an instruction and see what is missing on this computer', async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await openProjects(page);
    await page.getByTestId('home-new-project-btn').click();
    await page.getByTestId('wizard-project-name').fill('Ledger');
    await page.getByTestId('wizard-q1-user').fill('Bookkeepers');
    await page.getByTestId('wizard-q2-workflows').fill('Enter invoices, Print a report');
    await page.getByTestId('wizard-q3-constraints').fill('Works offline');
    await page.getByTestId('wizard-next-btn').click();
    await page.getByTestId('wizard-next-btn').click();
    await expect(page.getByTestId('wizard-step-3')).toBeVisible();
    await page.getByTestId('wizard-generate-spec-btn').click();
    await expect(page.getByTestId('wizard-plan-stats')).toContainText('built with Rust with Tauri');

    // Prerequisites and what is missing, before "Create project".
    const prerequisites = page.getByTestId('wizard-prerequisites');
    await expect(prerequisites).toContainText('Rust toolchain is installed.');
    await expect(page.getByTestId('wizard-prerequisite-missing')).toContainText(
      'WebView libraries is not installed. Install the WebKitGTK development package',
    );
    await expect(page.getByTestId('wizard-prerequisites-missing-note')).toContainText('wait for you');
    await expect(page.getByTestId('wizard-create-btn')).toBeVisible();

    // "Change" next to the stack takes a short instruction and builds the plan again.
    await page.getByTestId('wizard-stack-change-btn').click();
    await expect(page.getByTestId('wizard-stack-change-apply')).toBeDisabled();
    await page.getByTestId('wizard-stack-change-input').fill('use Electron instead');
    await page.getByTestId('wizard-stack-change-apply').click();
    await expect(page.getByTestId('wizard-plan-stats')).toContainText('built with Electron');
    await expect(page.getByTestId('wizard-stack-change')).toHaveCount(0);
  });

  test('Usage-wait banner also shows a waiting milestone check', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/?preview=phase5');
    await page.getByTestId('ribbon-bell').click();
    await expect(page.getByTestId('needs-usage-toggle')).toContainText('Waiting for usage (');
    await page.getByTestId('needs-usage-toggle').click();
    await expect(page.getByTestId('run-status-usage-claude')).toContainText(
      'the check of milestone m2-search',
    );
  });

  for (const size of [
    { width: 1920, height: 1080 },
    { width: 3840, height: 2160 },
  ]) {
    test(`Layout at ${size.width}x${size.height}: Kanban, Agent Chat and Gantt fit, Agent Chat lines stay readable`, async ({
      page,
    }) => {
      await page.setViewportSize(size);
      await page.goto('/?preview=phase5');
      await expect(page.getByTestId('facet-shell')).toBeVisible();
      const noHorizontalOverflow = async (testId: string) => {
        const view = page.getByTestId(testId);
        await expect(view).toBeVisible();
        const overflow = await page.evaluate(() => ({
          page: document.documentElement.scrollWidth - window.innerWidth,
          body: document.body.scrollWidth - window.innerWidth,
        }));
        expect(overflow.page, `${testId}: page overflows horizontally`).toBeLessThanOrEqual(0);
        expect(overflow.body, `${testId}: body overflows horizontally`).toBeLessThanOrEqual(0);
        const box = await view.boundingBox();
        expect(box!.x + box!.width).toBeLessThanOrEqual(size.width + 1);
      };

      await noHorizontalOverflow('view-kanban');
      // Every column is visible without scrolling sideways.
      for (const column of ['queued', 'in_progress', 'in_qa', 'awaiting_human', 'verified']) {
        const box = await page.getByTestId(`kanban-column-${column}`).boundingBox();
        expect(box, `column ${column}`).not.toBeNull();
        expect(box!.x).toBeGreaterThanOrEqual(0);
        expect(box!.x + box!.width).toBeLessThanOrEqual(size.width + 1);
      }

      await openView(page, 'board');
      await noHorizontalOverflow('view-board');
      const entry = page.getByTestId('board-entry-preview-0');
      await expect(entry).toBeVisible();
      const entryBox = await entry.boundingBox();
      // About 110 characters per line at most, however wide the window is.
      expect(entryBox!.width).toBeLessThanOrEqual(1000);
      expect(entryBox!.width).toBeGreaterThan(500);

      await openView(page, 'gantt');
      await noHorizontalOverflow('view-gantt');
    });
  }
});
