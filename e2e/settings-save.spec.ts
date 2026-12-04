import { docEditorFill, docEditorValue } from './doc-field';
import { expect, test, type Page } from '@playwright/test';
import { PRISM_TOKENS, type ResolvedThemeMode } from '../ui/src/theme/tokens';
import { openTab } from './ribbon-nav';
import { gotoSection, openAllDisclosures } from './settings-nav';

// One save for the whole Settings page: every field edits a draft, a floating bar and the ribbon
// offer Save and Discard, sections with changes carry a dot, and leaving asks Save / Discard / Stay.

async function openSettings(page: Page, query = '') {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(`/${query}`);
  await expect(page.getByTestId('facet-shell')).toBeVisible();
  await page.getByTestId('activity-settings-btn').click();
  await expect(page.getByTestId('settings-view')).toBeVisible();
}

const bar = (page: Page) => page.getByTestId('settings-unsaved-bar');

/** A change in the Spending section: the cap for the whole build. */
async function changeCap(page: Page, value = '15') {
  await gotoSection(page, 'spending');
  await page.getByTestId('settings-run-cap').fill(value);
  await expect(bar(page)).toBeVisible();
}

async function save(page: Page) {
  await page.getByTestId('settings-save-all-btn').click();
  await expect(page.getByTestId('settings-saved-badge')).toBeVisible();
  await expect(bar(page)).toHaveCount(0);
}

test.describe('Settings: one save', () => {
  test('the bar shows while the draft differs; Discard and Save both end it', async ({ page }) => {
    await openSettings(page);
    await expect(bar(page)).toHaveCount(0);
    await gotoSection(page, 'spending');
    await expect(page.getByTestId('settings-run-cap')).toHaveValue('');

    await page.getByTestId('settings-run-cap').fill('15');
    await expect(bar(page)).toBeVisible();
    await expect(bar(page)).toContainText('You have unsaved changes');
    // Nothing is written yet: the saved state still says "not set".
    await expect(page.getByTestId('settings-run-cap-state')).toContainText('Not set');
    await page.getByTestId('settings-discard-btn').click();
    await expect(bar(page)).toHaveCount(0);
    await expect(page.getByTestId('settings-run-cap')).toHaveValue('');

    // Changing a field back to what is saved is not a change.
    await page.getByTestId('settings-run-cap').fill('15');
    await expect(bar(page)).toBeVisible();
    await page.getByTestId('settings-run-cap').fill('');
    await expect(bar(page)).toHaveCount(0);

    await page.getByTestId('settings-run-cap').fill('15');
    await save(page);
    await expect(page.getByTestId('settings-run-cap-state')).toContainText('$15 for the whole run');
    // It is on disk (here: in the preview's project): closing and reopening Settings shows it.
    await page.getByRole('button', { name: 'Close' }).click();
    await page.getByTestId('activity-settings-btn').click();
    await gotoSection(page, 'spending');
    await expect(page.getByTestId('settings-run-cap')).toHaveValue('15');
    await expect(bar(page)).toHaveCount(0);
  });

  test('the ribbon Save and Discard mirror the bar', async ({ page }) => {
    await openSettings(page);
    await openTab(page, 'settings');
    const ribbonSave = page.locator('[data-cmd="settings-save"]');
    const ribbonDiscard = page.locator('[data-cmd="settings-discard"]');
    await expect(ribbonSave).not.toHaveAttribute('data-primary', 'true');
    await expect(ribbonDiscard).toHaveAttribute('aria-disabled', 'true');

    await changeCap(page);
    await expect(ribbonSave).toHaveAttribute('data-primary', 'true');
    await expect(ribbonDiscard).not.toHaveAttribute('aria-disabled', 'true');
    await ribbonDiscard.click();
    await expect(bar(page)).toHaveCount(0);
    await expect(ribbonSave).not.toHaveAttribute('data-primary', 'true');
    await expect(page.getByTestId('settings-run-cap')).toHaveValue('');

    await changeCap(page, '22');
    await ribbonSave.click();
    await expect(page.getByTestId('settings-saved-badge')).toBeVisible();
    await expect(bar(page)).toHaveCount(0);
    await expect(ribbonDiscard).toHaveAttribute('aria-disabled', 'true');
    await expect(page.getByTestId('settings-run-cap-state')).toContainText('$22');
  });

  test('every section with changes has a dot, and only those', async ({ page }) => {
    await openSettings(page);
    const dots = page.locator('[data-testid^="settings-nav-dot-"]');
    await expect(dots).toHaveCount(0);

    await changeCap(page);
    await gotoSection(page, 'permissions');
    await page.getByTestId('settings-permission-mode-allow_everything').check();
    await gotoSection(page, 'window');
    await page.getByTestId('window-reopen-maximized').check();
    await gotoSection(page, 'advanced');
    await page.getByTestId('settings-models-allowed').fill('claude-sonnet-5.5');
    await gotoSection(page, 'flow');
    await page.getByTestId('settings-planning-spec-path').fill('docs/SPEC.md');
    await gotoSection(page, 'ai');

    for (const id of ['spending', 'permissions', 'window', 'advanced', 'flow']) {
      await expect(page.getByTestId(`settings-nav-dot-${id}`)).toBeVisible();
    }
    await expect(page.getByTestId('settings-nav-dot-ai')).toHaveCount(0);
    await expect(page.getByTestId('settings-nav-dot-prompts')).toHaveCount(0);
    await expect(page.getByTestId('settings-nav-dot-spending')).toHaveAccessibleName(/unsaved changes/);

    await page.getByTestId('settings-save-all-btn').click();
    await expect(dots).toHaveCount(0);
  });

  test('nothing saves by itself: no section has its own save, and a switch waits for Save', async ({ page }) => {
    await openSettings(page);
    await gotoSection(page, 'spending');
    for (const gone of ['settings-run-cap-save', 'settings-pricing-save', 'settings-run-cap-saved']) {
      await expect(page.getByTestId(gone)).toHaveCount(0);
    }
    await gotoSection(page, 'advanced');
    for (const gone of ['settings-standup-save-btn', 'settings-agent-spec-save-btn']) {
      await expect(page.getByTestId(gone)).toHaveCount(0);
    }
    // Stand-up switches, the window's switches and the cost switch used to save at once.
    await page.getByTestId('settings-standup-enabled-toggle').check();
    await expect(bar(page)).toBeVisible();
    await gotoSection(page, 'window');
    await page.getByTestId('settings-attention-alerts').uncheck();
    await gotoSection(page, 'spending');
    await page.getByTestId('settings-cost-tracking').uncheck();
    await page.getByTestId('settings-discard-btn').click();
    await expect(page.getByTestId('settings-cost-tracking')).toBeChecked();
    await gotoSection(page, 'window');
    await expect(page.getByTestId('settings-attention-alerts')).toBeChecked();
    await gotoSection(page, 'advanced');
    await expect(page.getByTestId('settings-standup-enabled-toggle')).not.toBeChecked();
    // Left and reopened, nothing was written.
    await page.getByRole('button', { name: 'Close' }).click();
    await page.getByTestId('activity-settings-btn').click();
    await gotoSection(page, 'advanced');
    await expect(page.getByTestId('settings-standup-enabled-toggle')).not.toBeChecked();
  });

  test('a save error shows next to the field, on the page and in the bar; the changes stay', async ({ page }) => {
    await openSettings(page);
    await page.evaluate(() => {
      (window as unknown as { __PRISM_PREVIEW_SAVE_ERROR?: string }).__PRISM_PREVIEW_SAVE_ERROR =
        'could not write max_run_usd: the disk is full';
    });
    await changeCap(page, '30');
    await page.getByTestId('settings-save-all-btn').click();
    await expect(page.getByTestId('settings-bar-error')).toContainText('the disk is full');
    // The page says it in plain words; what the backend said is under Details.
    await expect(page.getByTestId('settings-section-error')).toContainText('saving these settings');
    await page.getByTestId('settings-section-error-details-toggle').click();
    await expect(page.getByTestId('settings-section-error-details')).toContainText('the disk is full');
    await expect(page.getByTestId('settings-run-cap-field-error')).toContainText('the disk is full');
    await expect(page.getByTestId('settings-run-cap')).toHaveValue('30');
    await expect(bar(page)).toBeVisible();
    await expect(page.getByTestId('settings-saved-badge')).toHaveCount(0);

    // Once the problem is gone, Save works and the errors go.
    await page.evaluate(() => {
      (window as unknown as { __PRISM_PREVIEW_SAVE_ERROR?: string }).__PRISM_PREVIEW_SAVE_ERROR = '';
    });
    await save(page);
    await expect(page.getByTestId('settings-section-error')).toHaveCount(0);
    await expect(page.getByTestId('settings-run-cap-field-error')).toHaveCount(0);
  });

  test('an error that is not about the cap shows on the page and in the bar only', async ({ page }) => {
    await openSettings(page);
    await page.evaluate(() => {
      (window as unknown as { __PRISM_PREVIEW_SAVE_ERROR?: string }).__PRISM_PREVIEW_SAVE_ERROR = 'permission denied';
    });
    await gotoSection(page, 'window');
    await page.getByTestId('window-reopen-maximized').check();
    await gotoSection(page, 'permissions');
    await page.getByTestId('settings-permission-mode-allow_everything').check();
    await page.getByTestId('settings-save-all-btn').click();
    await expect(page.getByTestId('settings-bar-error')).toContainText('permission denied');
    await expect(page.getByTestId('settings-section-error')).toContainText('not allowed to change');
    await page.getByTestId('settings-section-error-details-toggle').click();
    await expect(page.getByTestId('settings-section-error-details')).toContainText('permission denied');
  });
});

test.describe('Settings: leaving with unsaved changes', () => {
  const dialog = (page: Page) => page.getByTestId('unsaved-dialog');

  test('moving to another tab asks; Stay keeps the page and the changes, Discard drops them', async ({ page }) => {
    await openSettings(page);
    await changeCap(page);
    await openTab(page, 'home');
    await expect(dialog(page)).toBeVisible();
    await expect(dialog(page)).toContainText('Save your changes to Settings?');
    await page.getByTestId('unsaved-stay').click();
    await expect(dialog(page)).toHaveCount(0);
    await expect(page.getByTestId('settings-view')).toBeVisible();
    await expect(page.getByTestId('settings-run-cap')).toHaveValue('15');
    await expect(bar(page)).toBeVisible();

    await openTab(page, 'home');
    await page.getByTestId('unsaved-discard').click();
    await expect(page.getByTestId('settings-view')).toHaveCount(0);
    await page.getByTestId('activity-settings-btn').click();
    await gotoSection(page, 'spending');
    await expect(page.getByTestId('settings-run-cap')).toHaveValue('');
  });

  test('Save in the ask writes everything and then leaves', async ({ page }) => {
    await openSettings(page);
    await changeCap(page, '18');
    await gotoSection(page, 'window');
    await page.getByTestId('window-reopen-maximized').check();
    await openTab(page, 'home');
    await page.getByTestId('unsaved-save').click();
    await expect(page.getByTestId('settings-view')).toHaveCount(0);
    await page.getByTestId('activity-settings-btn').click();
    await gotoSection(page, 'spending');
    await expect(page.getByTestId('settings-run-cap')).toHaveValue('18');
    await gotoSection(page, 'window');
    await expect(page.getByTestId('window-reopen-maximized')).toBeChecked();
  });

  test('Close and the Projects page ask too', async ({ page }) => {
    await openSettings(page);
    await changeCap(page);
    await page.getByRole('button', { name: 'Close' }).click();
    await expect(dialog(page)).toBeVisible();
    await page.getByTestId('unsaved-stay').click();
    await expect(page.getByTestId('settings-view')).toBeVisible();

    await openTab(page, 'home');
    await expect(dialog(page)).toBeVisible();
    await page.getByTestId('unsaved-stay').click();
    await page.getByTestId('project-switch-all').count();
    await page.getByTestId('project-switcher').click();
    await page.getByTestId('project-switch-all').click();
    await expect(dialog(page)).toBeVisible();
    await page.getByTestId('unsaved-stay').click();
    await expect(page.getByTestId('settings-view')).toBeVisible();
  });

  test('switching project asks; Stay keeps the project, Discard switches', async ({ page }) => {
    await openSettings(page);
    await expect(page.getByTestId('project-switcher-name')).toHaveText('Folio');
    await changeCap(page);
    await page.getByTestId('project-switcher').click();
    await page.getByTestId('project-switch-prism-telemetry-cli').click();
    await expect(dialog(page)).toBeVisible();
    await page.getByTestId('unsaved-stay').click();
    await expect(page.getByTestId('project-switcher-name')).toHaveText('Folio');
    await expect(page.getByTestId('settings-run-cap')).toHaveValue('15');

    await page.getByTestId('project-switcher').click();
    await page.getByTestId('project-switch-prism-telemetry-cli').click();
    await page.getByTestId('unsaved-discard').click();
    await expect(page.getByTestId('project-switcher-name')).not.toHaveText('Folio');
    await expect(page.getByTestId('settings-view')).toHaveCount(0);
  });

  test('closing the window asks while there are unsaved changes', async ({ page }) => {
    await openSettings(page);
    const seen: string[] = [];
    page.on('dialog', (d) => {
      seen.push(d.type());
      void d.dismiss();
    });
    await changeCap(page);
    await page.close({ runBeforeUnload: true });
    await expect.poll(() => seen.length).toBe(1);
    expect(seen).toEqual(['beforeunload']);
    // Dismissing the ask keeps the window, and the changes.
    expect(page.isClosed()).toBe(false);
    await expect(page.getByTestId('settings-run-cap')).toHaveValue('15');
  });

  test('closing the window with nothing unsaved does not ask', async ({ page }) => {
    await openSettings(page);
    const seen: string[] = [];
    page.on('dialog', (d) => {
      seen.push(d.type());
      void d.dismiss();
    });
    await changeCap(page);
    await page.getByTestId('settings-discard-btn').click();
    await expect(bar(page)).toHaveCount(0);
    // The shell drops its "unsaved" guard one render after the bar goes.
    await page.waitForTimeout(300);
    await page.close({ runBeforeUnload: true });
    await expect.poll(() => page.isClosed()).toBe(true);
    expect(seen).toEqual([]);
  });
});

test.describe('Settings: the sections', () => {
  test('Spending: the cap, the cap for one session and the prices', async ({ page }) => {
    await openSettings(page);
    await gotoSection(page, 'spending');
    for (const id of [
      'settings-run-cap',
      'settings-run-cap-unlimited',
      'settings-run-cap-spent',
      'settings-runner-budget',
      'settings-pricing-source',
      'settings-pricing-table',
    ]) {
      await expect(page.getByTestId(id)).toBeVisible();
    }
    // The table names the kinds of work as "Who does what" does.
    await expect(page.getByTestId('pricing-row-planner')).toContainText('Planning');
    await expect(page.getByTestId('pricing-row-implement')).toContainText('Building');
    await gotoSection(page, 'ai');
    await expect(page.getByTestId('settings-section-roles')).toContainText('Planning');
    await expect(page.getByTestId('settings-section-roles')).toContainText('Building');

    // The session cap is a draft like the rest.
    await gotoSection(page, 'spending');
    await page.getByTestId('settings-runner-budget').fill('1.5');
    await expect(bar(page)).toBeVisible();
    await expect(page.getByTestId('settings-nav-dot-spending')).toBeVisible();
    await page.getByTestId('settings-runner-budget').fill('abc');
    await expect(page.getByTestId('settings-runner-budget-error')).toBeVisible();
  });

  test('What agents may run: three choices and the allowed commands', async ({ page }) => {
    await openSettings(page);
    await gotoSection(page, 'permissions');
    for (const mode of ['project_commands', 'approved_list', 'allow_everything']) {
      await expect(page.getByTestId(`settings-permission-mode-${mode}`)).toBeVisible();
    }
    await expect(page.getByTestId('settings-allowed-commands')).toBeVisible();
    await page.getByTestId('settings-permission-add-input').fill('make lint');
    await page.getByTestId('settings-permission-add-btn').click();
    await expect(page.getByTestId('settings-permission-user-row')).toContainText('make lint');
    await expect(bar(page)).toBeVisible();
    await page.getByTestId('settings-permission-mode-allow_everything').check();
    await expect(page.getByTestId('settings-permission-warning')).toBeVisible();
    await expect(page.getByTestId('settings-allowed-commands')).toHaveCount(0);
  });

  test('How work flows: step chips, the template, how work is checked, session reuse', async ({ page }) => {
    await openSettings(page);
    await page.getByTestId('settings-nav-flow').click();
    const chips = page.getByTestId('workflow-step-chip');
    expect(await chips.count()).toBeGreaterThan(2);
    await expect(chips.first()).toContainText('1.');
    await expect(page.getByTestId('workflow-template-name')).toContainText('PRISM end-to-end');
    // The templates are behind "Choose another template…".
    await expect(page.getByTestId('workflow-list')).toHaveCount(0);
    await page.getByTestId('workflow-choose-another').click();
    await expect(page.getByTestId('workflow-list')).toBeVisible();
    await expect(page.getByTestId('workflow-save')).toBeVisible();
    await expect(page.getByTestId('workflow-save-in-project')).toBeVisible();
    for (const id of ['settings-planning-test-strategy', 'settings-runner-session-reuse', 'settings-harness-lean']) {
      await expect(page.getByTestId(id)).toBeVisible();
    }
    await page.getByTestId('settings-runner-session-reuse').selectOption('fresh');
    await expect(bar(page)).toBeVisible();
    await expect(page.getByTestId('settings-nav-dot-flow')).toBeVisible();
  });

  test('Prompts: a table with Used by, a state and Edit', async ({ page }) => {
    await openSettings(page);
    await gotoSection(page, 'prompts');
    const table = page.getByTestId('prompt-file-list');
    await expect(table.locator('th')).toHaveText(['File', 'Used by', 'State', '']);
    await expect(page.getByTestId('prompt-status-slice/frame.md')).toHaveText('Built-in');
    await expect(page.getByTestId('prompt-edit-slice/frame.md')).toBeVisible();
    // The page has nothing to save for prompts: each file is its own save.
    await expect(bar(page)).toHaveCount(0);
  });

  test('Window: the theme, how it opens, and the alerts', async ({ page }) => {
    await openSettings(page);
    await gotoSection(page, 'window');
    for (const id of [
      'settings-theme-light',
      'settings-theme-dark',
      'settings-theme-system',
      'window-default-width',
      'window-default-height',
      'window-remember-geometry',
      'window-reopen-maximized',
      'settings-attention-alerts',
      'settings-skip-suggestions',
    ]) {
      await expect(page.getByTestId(id)).toBeVisible();
    }
  });

  test('Advanced: every area is a closed disclosure until it is opened', async ({ page }) => {
    await openSettings(page);
    await page.getByTestId('settings-nav-advanced').click();
    const toggles = page.locator('[data-testid^="settings-disclosure-toggle-"]');
    expect(await toggles.count()).toBeGreaterThanOrEqual(5);
    for (const t of await toggles.all()) await expect(t).toHaveAttribute('aria-expanded', 'false');
    await expect(page.getByTestId('settings-models-allowed')).toHaveCount(0);
    await expect(page.getByTestId('sm-machine-planning')).toHaveCount(0);
    await page.getByTestId('settings-disclosure-toggle-models').click();
    await expect(page.getByTestId('settings-models-allowed')).toBeVisible();
    await expect(page.getByTestId('sm-machine-planning')).toHaveCount(0);
    await openAllDisclosures(page);
    await expect(page.getByTestId('sm-machine-planning')).toBeVisible();
    await expect(page.getByTestId('settings-limit-default')).toBeVisible();
    await expect(page.getByTestId('settings-standup-enabled-toggle')).toBeVisible();
    await expect(page.getByTestId('settings-agent-spec-editor')).toBeVisible();
  });

  test('an agent role file is part of the draft and is written by Save', async ({ page }) => {
    await openSettings(page);
    await gotoSection(page, 'advanced');
    await page.getByTestId('settings-agent-spec-implementer.md').click();
    await docEditorFill(page, 'settings-agent-spec-editor', '# Implementer\nChanged on the page.\n');
    await expect(bar(page)).toBeVisible();
    await expect(page.getByTestId('settings-nav-dot-advanced')).toBeVisible();
    await save(page);
    await page.getByRole('button', { name: 'Close' }).click();
    await page.getByTestId('activity-settings-btn').click();
    await gotoSection(page, 'advanced');
    await page.getByTestId('settings-agent-spec-implementer.md').click();
    await expect.poll(() => docEditorValue(page, '.prism/agents/implementer.md')).toMatch(/Changed on the page/);
  });
});

test.describe('Settings: the theme', () => {
  test('the theme is chosen here and on the title bar, and nowhere else', async ({ page }) => {
    await openSettings(page);
    const shell = page.getByTestId('facet-shell');
    await expect(shell).toHaveAttribute('data-theme-mode', 'dark');
    // Not in the Settings header, the View tab or the status bar.
    await expect(page.getByRole('button', { name: /^(Light|Dark) theme$/ })).toHaveCount(0);
    await expect(page.getByTestId('facet-status-bar')).not.toContainText('Theme:');
    await openTab(page, 'view');
    await expect(page.locator('[data-cmd="theme"]')).toHaveCount(0);
    await openTab(page, 'settings');

    await gotoSection(page, 'window');
    await expect(page.getByTestId('settings-theme-dark')).toBeChecked();
    // A choice is a draft: the page keeps its theme until Save.
    await page.getByTestId('settings-theme-light').check();
    await expect(bar(page)).toBeVisible();
    await expect(page.getByTestId('settings-nav-dot-window')).toBeVisible();
    await expect(shell).toHaveAttribute('data-theme-mode', 'dark');
    await page.getByTestId('settings-save-all-btn').click();
    await expect(shell).toHaveAttribute('data-theme-mode', 'light');
    await expect(bar(page)).toHaveCount(0);

    // Follow Windows follows the system setting.
    await page.getByTestId('settings-theme-system').check();
    await page.emulateMedia({ colorScheme: 'dark' });
    await save(page);
    await expect(shell).toHaveAttribute('data-theme-mode', 'dark');
    await page.emulateMedia({ colorScheme: 'light' });
    await expect(shell).toHaveAttribute('data-theme-mode', 'light');

    // The title-bar toggle works while Settings is open, and is not an unsaved change.
    await page.getByTestId('theme-toggle-btn').click();
    await expect(shell).toHaveAttribute('data-theme-mode', 'dark');
    await expect(bar(page)).toHaveCount(0);
    await expect(page.getByTestId('settings-theme-dark')).toBeChecked();
  });
});

test.describe('Settings: skills and tool servers', () => {
  test('hidden when nothing is found', async ({ page }) => {
    await openSettings(page);
    await gotoSection(page, 'advanced');
    await expect(page.getByTestId('settings-disclosure-extras')).toHaveCount(0);
    await expect(page.getByTestId('settings-skills-card')).toHaveCount(0);
    await expect(page.getByTestId('settings-mcp-card')).toHaveCount(0);
  });

  test('shown, with where each was found, when they exist', async ({ page }) => {
    await openSettings(page, '?extras=1');
    await gotoSection(page, 'advanced');
    await expect(page.getByTestId('settings-skills-card')).toContainText('grill-me');
    await expect(page.getByTestId('settings-skills-card')).toContainText('to-spec (from the AI tool)');
    await expect(page.getByTestId('settings-mcp-card')).toContainText('filesystem');
    // Honest: the choices are saved but nothing passes them to the agents yet.
    await expect(page.getByTestId('settings-extras-unused')).toContainText('Not used yet');
    await expect(page.getByTestId('settings-skills-card')).toContainText('not used yet');
    await expect(page.getByTestId('settings-mcp-card')).toContainText('not used yet');
    // Nothing invented: only what was found.
    await expect(page.getByTestId('settings-skill-facet-ui-audit')).toHaveCount(0);
    await page.getByTestId('settings-skill-grill-me').click();
    await expect(bar(page)).toBeVisible();
  });
});

test.describe('Settings: a check that fails', () => {
  test('a model address check that errors says so next to the address', async ({ page }) => {
    await openSettings(page);
    await page.evaluate(() => {
      (window as unknown as { __PRISM_PREVIEW_ENDPOINT_ERROR?: string }).__PRISM_PREVIEW_ENDPOINT_ERROR =
        'connection refused';
    });
    await page.getByTestId('settings-check-endpoint-inkling-2-mini').click();
    await expect(page.getByTestId('settings-endpoint-check-error')).toContainText('could not reach the service');
    await page.getByTestId('settings-endpoint-check-error-details-toggle').click();
    await expect(page.getByTestId('settings-endpoint-check-error-details')).toHaveText('connection refused');
    await expect(page.getByTestId('settings-endpoint-check-result')).toHaveCount(0);
    // And once it works again the error goes.
    await page.evaluate(() => {
      (window as unknown as { __PRISM_PREVIEW_ENDPOINT_ERROR?: string }).__PRISM_PREVIEW_ENDPOINT_ERROR = '';
    });
    await page.getByTestId('settings-check-endpoint-inkling-2-mini').click();
    await expect(page.getByTestId('settings-endpoint-check-error')).toHaveCount(0);
    await expect(page.getByTestId('settings-endpoint-check-result')).toBeVisible();
  });
});

test.describe('Settings: the bar and dots in light and dark', () => {
  const rgb = (hex: string) => {
    const n = parseInt(hex.slice(1), 16);
    return `rgb(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255})`;
  };
  for (const mode of ['light', 'dark'] as ResolvedThemeMode[]) {
    test(`the bar, the dot and a disclosure use the ${mode} tokens`, async ({ page }) => {
      await openSettings(page);
      const shell = page.getByTestId('facet-shell');
      if ((await shell.getAttribute('data-theme-mode')) !== mode) await page.getByTestId('theme-toggle-btn').click();
      await expect(shell).toHaveAttribute('data-theme-mode', mode);
      const t = PRISM_TOKENS[mode];
      await changeCap(page);
      await expect(bar(page)).toHaveCSS('background-color', rgb(t.surface.raised));
      await expect(bar(page)).toHaveCSS('border-top-color', rgb(t.border.strong));
      await expect(page.getByTestId('settings-nav-dot-spending')).toHaveCSS('background-color', rgb(t.status.needsYou.solid));
      await expect(page.getByTestId('settings-save-all-btn')).toBeVisible();
      await gotoSection(page, 'prompts');
      await expect(page.getByTestId('prompt-status-slice/frame.md')).toHaveCSS('color', rgb(t.text.secondary));
      await page.getByTestId('settings-nav-advanced').click();
      await expect(page.getByTestId('settings-disclosure-models')).toHaveCSS('background-color', rgb(t.surface.paper));
    });
  }
});
