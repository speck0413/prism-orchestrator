import { expect, test, type Page } from '@playwright/test';
import { PRISM_TOKENS, type ResolvedThemeMode } from '../ui/src/theme/tokens';
import { chooseModel, openPicker, refreshList } from './model-picker';
import { openTab } from './ribbon-nav';
import { gotoSection, type SettingsSectionId } from './settings-nav';

// Settings is a page with a left list of seven sections (design spec E1). Everything the old
// single page held is still there, under one of them; "AI tools and models" has the AI tools
// card and the "Who does what" table.

async function openSettings(page: Page, query = '') {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(`/${query}`);
  await expect(page.getByTestId('facet-shell')).toBeVisible();
  await page.getByTestId('activity-settings-btn').click();
  await expect(page.getByTestId('settings-view')).toBeVisible();
}

const SECTIONS: { id: SettingsSectionId; label: string }[] = [
  { id: 'ai', label: 'AI tools and models' },
  { id: 'spending', label: 'Spending' },
  { id: 'permissions', label: 'What agents may run' },
  { id: 'flow', label: 'How work flows' },
  { id: 'prompts', label: 'Prompts' },
  { id: 'window', label: 'Window' },
  { id: 'advanced', label: 'Advanced' },
];

/** Every settings test id the single page had, with the section that holds it now. */
const PARITY: Record<SettingsSectionId, string[]> = {
  ai: [
    'settings-section-harness',
    'settings-harness-select',
    'settings-planning-model-select',
    'settings-execution-model-select',
    'settings-role-planner',
    'settings-role-implement',
    'settings-role-qa',
    'settings-role-milestone_e2e',
    'settings-role-high_stakes_review',
    'settings-role-model-qa',
    'settings-role-model-milestone_e2e',
    'settings-role-model-high_stakes_review',
    'settings-role-fallback-planner',
    'settings-role-fallback-implement',
    'settings-role-fallback-qa',
    'settings-role-fallback-milestone_e2e',
    'settings-role-fallback-high_stakes_review',
    'settings-refresh-models-btn',
    'settings-models-verification-badge',
    'settings-endpoint-row-inkling-2-mini',
    'settings-check-endpoint-inkling-2-mini',
    'settings-section-agents',
  ],
  spending: [
    'settings-section-automation',
    'settings-run-cap',
    'settings-run-cap-state',
    'settings-runner-budget',
  ],
  permissions: ['settings-section-permissions', 'settings-permission-mode-project_commands', 'settings-harness-tools'],
  flow: [
    'settings-section-workflow',
    'workflow-steps',
    'workflow-list',
    'settings-runner-session-reuse',
    'settings-runner-resume-idle',
    'settings-runner-resume-context',
    'settings-runner-max-qa-rounds',
    'settings-runner-max-replans',
    'settings-runner-thread-budget',
    'settings-runner-max-steps',
    'settings-harness-lean',
    'settings-planning-test-strategy',
    'settings-planning-spec-path',
  ],
  prompts: ['settings-section-prompts'],
  window: ['settings-section-window', 'settings-attention-alerts'],
  advanced: [
    'settings-section-models',
    'settings-effective-models-pool',
    'settings-models-allowed',
    'settings-models-denied',
    'settings-models-list-cmd',
    'settings-alias-planning',
    'settings-alias-fast',
    'settings-alias-balanced',
    'settings-alias-reasoning',
    'settings-alias-e2e_vision',
    'settings-section-skills',
    'settings-skill-grill-me',
    'settings-mcp-filesystem',
    'settings-section-context-limits',
    'settings-limit-default',
    'settings-section-state-machines',
    'sm-machine-planning',
    'sm-machine-implementation',
    'sm-mode-tabular',
    'sm-mode-diagram',
    'sm-policy-select',
    'sm-tabular-editor',
    'sm-add-state-btn',
    'settings-section-agent-specs',
    'settings-agent-spec-editor',
    'settings-section-standup-review',
    'settings-standup-enabled-toggle',
    'settings-standup-tts-engine',
    'settings-standup-tts-voice',
    'settings-standup-output-dir',
    'settings-standup-require-all',
    'settings-standup-milestone-select',
    'settings-standup-generate-btn',
  ],
};

test.describe('Settings page', () => {
  test('a left list reaches every section, one at a time, with a plain title', async ({ page }) => {
    await openSettings(page);
    await expect(page.getByTestId('settings-nav')).toBeVisible();
    await expect(page.getByTestId('settings-nav')).toHaveCSS('width', '220px');
    // It opens on AI tools and models.
    await expect(page.getByTestId('settings-nav-ai')).toHaveAttribute('aria-current', 'page');
    for (const s of SECTIONS) {
      await page.getByTestId(`settings-nav-${s.id}`).click();
      await expect(page.getByTestId(`settings-page-${s.id}`)).toBeVisible();
      await expect(page.getByTestId('settings-section-title')).toHaveText(s.label);
      await expect(page.getByTestId(`settings-nav-${s.id}`)).toHaveAttribute('aria-current', 'page');
      // Only the chosen section is on the page.
      for (const other of SECTIONS.filter((o) => o.id !== s.id)) {
        await expect(page.getByTestId(`settings-page-${other.id}`)).toHaveCount(0);
      }
    }
  });

  test('config key names are tooltips, not page text', async ({ page }) => {
    await openSettings(page);
    // (Advanced may show them, as grey text.)
    for (const s of SECTIONS.filter((o) => o.id !== 'advanced')) {
      await gotoSection(page, s.id);
      const text = await page.getByTestId(`settings-page-${s.id}`).innerText();
      expect(text, s.id).not.toMatch(/\[\[?[a-z_.*]+\]\]?|prism\.config\.toml/);
      // (The commands list shows the project's own words, such as the names of steps.)
      if (s.id !== 'permissions') expect(text, s.id).not.toMatch(/\b[a-z]+_[a-z_]+\b/);
    }
    await gotoSection(page, 'ai');
    await expect(page.getByTestId('settings-role-planner')).toHaveAttribute('title', /planning\.default_model.*roles\.planner/);
  });

  test('every control the single page had is still in Settings, under its section', async ({ page }) => {
    // `?extras=1`: the preview finds a few skills and tool servers.
    await openSettings(page, '?extras=1');
    await page.getByTestId('settings-refresh-models-btn').click();
    for (const s of SECTIONS) {
      await gotoSection(page, s.id);
      for (const id of PARITY[s.id]) {
        await expect(page.getByTestId(id).first(), `${s.id}: ${id}`).toBeAttached();
      }
    }
    // Under "More fallback rules": the fallback table.
    await gotoSection(page, 'ai');
    await page.getByTestId('settings-more-fallbacks-toggle').click();
    for (const id of ['settings-fallbacks-table', 'settings-fallback-add']) {
      await expect(page.getByTestId(id)).toBeVisible();
    }
    // The page's one Save (on the floating bar, which shows once something changed) and its saved mark.
    await gotoSection(page, 'spending');
    await page.getByTestId('settings-runner-budget').fill('2');
    await page.getByTestId('settings-save-all-btn').click();
    await expect(page.getByTestId('settings-saved-badge')).toBeVisible();
  });

  test('the ribbon Go to commands move between sections', async ({ page }) => {
    await openSettings(page);
    await openTab(page, 'settings');
    for (const [cmd, id] of [
      ['settings-advanced', 'advanced'],
      ['settings-window', 'window'],
      ['settings-flow', 'flow'],
      ['settings-prompts', 'prompts'],
      ['settings-ai', 'ai'],
    ] as const) {
      await page.locator(`[data-cmd="${cmd}"]`).click();
      await expect(page.getByTestId(`settings-page-${id}`)).toBeVisible();
    }
  });

  test('below 1000 px the list shows icons only and keeps its names for assistive tools', async ({ page }) => {
    await openSettings(page);
    await page.setViewportSize({ width: 980, height: 800 });
    await expect(page.getByTestId('settings-nav')).toHaveCSS('width', '52px');
    await expect(page.getByTestId('settings-nav-spending')).toHaveAttribute('aria-label', 'Spending');
    await expect(page.getByTestId('settings-nav-spending').locator('span')).toBeHidden();
    await page.getByTestId('settings-nav-spending').click();
    await expect(page.getByTestId('settings-page-spending')).toBeVisible();
  });
});

test.describe('AI tools card', () => {
  test('one row per tool: found with version and where, not found with a way to set the path', async ({ page }) => {
    await openSettings(page);
    const card = page.getByTestId('settings-section-harness');
    await expect(card).toContainText('AI coding tools on this computer');
    await expect(card).toContainText('Only tools that are found can be chosen. Everything except Claude Code is experimental.');

    const claude = page.getByTestId('ai-tool-row-claude');
    await expect(claude).toContainText('Claude Code');
    await expect(page.getByTestId('ai-tool-status-claude')).toHaveText('Found');
    await expect(page.getByTestId('ai-tool-version-claude')).toHaveText('2.1.4');
    await expect(page.getByTestId('ai-tool-path-claude')).toHaveText('/usr/local/bin/claude');
    await expect(page.getByTestId('ai-tool-default-claude')).toHaveText('Default');
    // Claude Code is not experimental, every other tool is.
    await expect(page.getByTestId('ai-tool-experimental-claude')).toHaveCount(0);
    for (const name of ['opencode', 'codex', 'pi']) {
      await expect(page.getByTestId(`ai-tool-experimental-${name}`)).toHaveText('Experimental');
    }

    await expect(page.getByTestId('ai-tool-status-opencode')).toHaveText('Found');
    await expect(page.getByTestId('ai-tool-make-default-opencode')).toBeVisible();
    await expect(page.getByTestId('ai-tool-default-opencode')).toHaveCount(0);

    await expect(page.getByTestId('ai-tool-status-codex')).toHaveText('Not found');
    await expect(page.getByTestId('ai-tool-path-codex')).toHaveText('Not on this computer');
    await expect(page.getByTestId('ai-tool-version-codex')).toHaveText('');
    await expect(page.getByTestId('ai-tool-set-path-codex')).toHaveText('Set the path…');
    await expect(page.getByTestId('ai-tool-make-default-codex')).toHaveCount(0);
  });

  test('the project\'s tool is chosen here: Make default, or the clear control; only tools that were found', async ({ page }) => {
    await openSettings(page);
    await page.getByTestId('ai-tool-make-default-opencode').click();
    await expect(page.getByTestId('ai-tool-default-opencode')).toHaveText('Default');
    await expect(page.getByTestId('ai-tool-make-default-claude')).toBeVisible();
    await expect(page.getByTestId('settings-harness-select')).toContainText('OpenCode');
    // A tool that was not found cannot be chosen.
    await page.getByTestId('settings-harness-select').click();
    await expect(page.getByRole('option', { name: /Codex/ })).toHaveAttribute('aria-disabled', 'true');
    await page.getByRole('option', { name: 'Claude Code' }).click();
    await expect(page.getByTestId('ai-tool-default-claude')).toHaveText('Default');
    // The ribbon saves it, and the status bar says so.
    await page.getByTestId('ai-tool-make-default-opencode').click();
    await page.getByTestId('settings-save-all-btn').click();
    await expect(page.getByTestId('settings-saved-badge')).toBeVisible();
    await expect(page.getByTestId('facet-status-bar')).toContainText('AI tool: OpenCode');
  });

  test('Set the path… writes the path setting; after Save and Check again the tool is found there', async ({ page }) => {
    await openSettings(page);
    await page.getByTestId('ai-tool-set-path-codex').click();
    const input = page.getByTestId('ai-tool-path-input-codex');
    await expect(input).toBeFocused();
    await input.fill('/opt/codex/bin/codex');
    await page.getByTestId('ai-tool-path-use-codex').click();
    await expect(input).toHaveCount(0);
    // Not looked at yet: it says so.
    await expect(page.getByTestId('ai-tool-status-codex')).toHaveText('Not found');
    await expect(page.getByTestId('ai-tool-path-codex')).toContainText('/opt/codex/bin/codex');
    await expect(page.getByTestId('ai-tool-path-codex')).toContainText('not checked yet');
    // The setting is part of the page's changes.
    await openTab(page, 'settings');
    await expect(page.locator('[data-cmd="settings-save"]')).toHaveAttribute('data-primary', 'true');
    await page.locator('[data-cmd="settings-save"]').click();
    await expect(page.getByTestId('settings-saved-badge')).toBeVisible();

    await page.getByTestId('ai-tools-check-again').click();
    await expect(page.getByTestId('ai-tool-status-codex')).toHaveText('Found');
    await expect(page.getByTestId('ai-tool-path-codex')).toHaveText('/opt/codex/bin/codex');
    await expect(page.getByTestId('ai-tool-version-codex')).toHaveText('1.0.0');
    await expect(page.getByTestId('ai-tool-make-default-codex')).toBeVisible();
    await expect(page.getByTestId('ai-tool-set-path-codex')).toHaveCount(0);
    // The pickers offer it now.
    await openPicker(page, 'settings-planning-model-select');
    await expect(page.getByTestId('model-picker-tool-chip-codex')).toHaveText('Found · 1.0.0');
    await page.keyboard.press('Escape');
  });

  test('Cancel closes the path field and leaves the settings alone', async ({ page }) => {
    await openSettings(page);
    await page.getByTestId('ai-tool-set-path-pi').click();
    await page.getByTestId('ai-tool-path-input-pi').fill('/x/pi');
    await page.getByTestId('ai-tool-path-cancel-pi').click();
    await expect(page.getByTestId('ai-tool-path-input-pi')).toHaveCount(0);
    await expect(page.getByTestId('ai-tool-path-pi')).toHaveText('Not on this computer');
    await openTab(page, 'settings');
    await expect(page.locator('[data-cmd="settings-save"]')).not.toHaveAttribute('data-primary', 'true');
  });

  test('Check again looks again and shows it is busy while it does', async ({ page }) => {
    await openSettings(page);
    const again = page.getByTestId('ai-tools-check-again');
    await again.click();
    await expect(again).toBeEnabled();
    await expect(again).toContainText('Check again');
    await expect(page.getByTestId('ai-tool-status-claude')).toHaveText('Found');
  });
});

test.describe('Who does what', () => {
  const rows = ['planning', 'building', 'reviewing', 'milestone', 'highstakes'];

  test('five rows; the ones with no model of their own are greyed "Same as ..." with what they resolve to', async ({ page }) => {
    await openSettings(page);
    await refreshList(page, 'settings-planning-model-select');
    for (const id of rows) await expect(page.getByTestId(`role-row-${id}`)).toBeVisible();
    await expect(page.getByTestId('settings-section-roles')).toContainText('Who does what');
    const labels = await page.locator('[data-testid^="role-row-"] p[data-testid^="settings-role-"]').allInnerTexts();
    expect(labels).toEqual(['Planning', 'Building', 'Reviewing', 'Milestone check', 'High-stakes review']);

    // Planning and Building always have a model.
    await expect(page.getByTestId('settings-planning-model-select')).not.toContainText('Same as');
    await expect(page.getByTestId('settings-execution-model-select')).not.toContainText('Same as');
    // The others follow.
    await expect(page.getByTestId('settings-role-model-qa')).toContainText('Same as Planning');
    // (The sample project's milestone check has a model of its own: the nickname "e2e_vision".)
    await expect(page.getByTestId('settings-role-model-milestone_e2e')).toContainText('Sonnet 5 · via Claude Code');
    await expect(page.getByTestId('settings-role-model-milestone_e2e')).not.toContainText('Same as');
    const highStakes = page.getByTestId('settings-role-model-high_stakes_review');
    await expect(highStakes).toContainText('Same as Milestone check');
    await expect(highStakes).toContainText('Sonnet 5');
    // The greyed model is what Planning has: its name and tool.
    const planning = page.getByTestId('settings-planning-model-select');
    const planningName = (await planning.innerText()).split('·')[0].trim();
    await expect(page.getByTestId('settings-role-model-qa')).toContainText(planningName);
    await expect(page.getByTestId('settings-role-model-qa')).toContainText('via Claude Code');
    // Each row says what happens when usage runs out.
    for (const role of ['planner', 'implement', 'qa', 'milestone_e2e', 'high_stakes_review']) {
      await expect(page.getByTestId(`settings-role-fallback-${role}`)).toHaveValue('table');
    }
  });

  test('choosing a model writes every key the row owns, together, and Save keeps them', async ({ page }) => {
    await openSettings(page);
    await refreshList(page, 'settings-execution-model-select');
    await chooseModel(page, 'settings-execution-model-select', 'claude-opus-5-5');
    await chooseModel(page, 'settings-role-model-milestone_e2e', 'claude-haiku-5-5');
    await page.getByTestId('settings-role-fallback-qa').selectOption('wait');
    // A row that follows another follows its new model.
    await chooseModel(page, 'settings-planning-model-select', 'claude-sonnet-5-5');
    await expect(page.getByTestId('settings-role-model-qa')).toContainText('Sonnet 5.5');
    await page.getByTestId('settings-save-all-btn').click();
    await expect(page.getByTestId('settings-saved-badge')).toBeVisible();

    // Close and reopen: the rows read the same, and so do the other places that keep the decision.
    await page.getByRole('button', { name: 'Close' }).click();
    await page.getByTestId('activity-settings-btn').click();
    await expect(page.getByTestId('settings-execution-model-select')).toHaveAttribute('data-model', 'claude-opus-5-5');
    await expect(page.getByTestId('settings-planning-model-select')).toHaveAttribute('data-model', 'claude-sonnet-5-5');
    await expect(page.getByTestId('settings-role-model-milestone_e2e')).toHaveAttribute('data-model', 'claude-haiku-5-5');
    await expect(page.getByTestId('settings-role-model-qa')).toHaveAttribute('data-model', '');
    await expect(page.getByTestId('settings-role-fallback-qa')).toHaveValue('wait');
    await gotoSection(page, 'advanced');
    await expect(page.getByTestId('settings-alias-fast')).toHaveValue('claude-opus-5-5');
    await expect(page.getByTestId('settings-alias-planning')).toHaveValue('claude-sonnet-5-5');
    await expect(page.getByTestId('settings-alias-e2e_vision')).toHaveValue('claude-haiku-5-5');
    // Giving a row back clears what it owned.
    await gotoSection(page, 'ai');
    await openPicker(page, 'settings-role-model-milestone_e2e');
    await page.getByTestId('settings-role-model-milestone_e2e-inherit').click();
    await expect(page.getByTestId('settings-role-model-milestone_e2e')).toContainText('Same as Planning');
    await gotoSection(page, 'advanced');
    await expect(page.getByTestId('settings-alias-e2e_vision')).toHaveValue('');
  });

  test('"Switch to another model…" asks for the other model; Discard puts everything back', async ({ page }) => {
    await openSettings(page);
    await openTab(page, 'settings');
    const discard = page.locator('[data-cmd="settings-discard"]');
    await expect(discard).toHaveAttribute('aria-disabled', 'true');
    await refreshList(page, 'settings-role-model-qa');
    await page.getByTestId('settings-role-fallback-qa').selectOption('pair');
    await chooseModel(page, 'settings-role-fallback-pair-qa-model', 'claude-haiku-5-5');
    await expect(discard).not.toHaveAttribute('aria-disabled', 'true');
    const before = await page.getByTestId('settings-planning-model-select').getAttribute('data-model');
    await chooseModel(page, 'settings-planning-model-select', 'claude-opus-5-5');
    await discard.click();
    await expect(page.getByTestId('settings-role-fallback-qa')).toHaveValue('table');
    await expect(page.getByTestId('settings-role-fallback-pair-qa-model')).toHaveCount(0);
    await expect(page.getByTestId('settings-planning-model-select')).toHaveAttribute('data-model', before ?? '');
    await expect(discard).toHaveAttribute('aria-disabled', 'true');
  });

  test('a row may name another tool, and its fallback may too', async ({ page }) => {
    await openSettings(page);
    await refreshList(page, 'settings-role-model-qa');
    await chooseModel(page, 'settings-role-model-qa', 'qwen3-coder');
    await expect(page.getByTestId('settings-role-model-qa')).toHaveAttribute('data-harness', 'opencode');
    await expect(page.getByTestId('settings-role-model-qa')).toContainText('via OpenCode');
    // No locking here: the Reviewing row is not a ticket.
    await openPicker(page, 'settings-role-model-qa');
    await expect(page.getByTestId('settings-role-model-qa-locked-opencode')).toHaveCount(0);
    await page.keyboard.press('Escape');
  });
});

test.describe('A ticket runs on the project\'s tool', () => {
  test('in Details, the other tools are greyed with the reason and a link to Settings', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    await page.getByTestId('kanban-card-T03').click();
    await refreshList(page, 'inspector-model-override');
    await openPicker(page, 'inspector-model-override');
    // The project's own tool is not greyed.
    await expect(page.getByTestId('inspector-model-override-locked-claude')).toHaveCount(0);
    await expect(page.getByTestId('model-picker-option-claude-haiku-5-5')).not.toHaveAttribute('aria-disabled', 'true');
    // Another tool that was found is.
    const note = page.getByTestId('inspector-model-override-locked-opencode');
    await expect(note).toContainText('This project uses Claude Code.');
    await expect(note).toContainText('Change it in Settings › AI tools and models');
    const row = page.getByTestId('model-picker-option-qwen3-coder');
    await expect(row).toHaveAttribute('aria-disabled', 'true');
    const model = await page.getByTestId('inspector-model-override').getAttribute('data-model');
    await row.click({ force: true });
    await expect(page.getByTestId('inspector-model-override')).toHaveAttribute('data-model', model ?? '');
    await expect(page.getByTestId('inspector-model-error')).toHaveCount(0);
    // The arrow keys never land on it.
    await page.getByTestId('inspector-model-override-search').fill('qwen');
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('inspector-model-override')).toHaveAttribute('data-model', model ?? '');
    await page.getByTestId('inspector-model-override-search').fill('');
    // The link opens Settings at AI tools and models.
    await page.getByTestId('inspector-model-override-locked-link-opencode').click();
    await expect(page.getByTestId('settings-page-ai')).toBeVisible();
    await expect(page.getByTestId('settings-section-title')).toHaveText('AI tools and models');
    await expect(page.getByTestId('settings-nav-ai')).toHaveAttribute('aria-current', 'page');
  });

  test('a typed id runs on the project\'s tool', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await page.getByTestId('kanban-card-T03').click();
    await openPicker(page, 'inspector-model-override');
    await page.getByTestId('model-picker-typed-input').fill('my-local-model');
    await page.getByTestId('model-picker-typed-input').press('Enter');
    await expect(page.getByTestId('inspector-model-override')).toHaveAttribute('data-harness', 'claude');
  });

  test('in the card menu\'s "Who builds it?" dialog too', async ({ page }) => {
    await page.addInitScript(() => {
      (window as unknown as { __PRISM_PREVIEW_CAN_ASSIGN?: boolean }).__PRISM_PREVIEW_CAN_ASSIGN = true;
    });
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    await page.getByTestId('kanban-card-menu-T04').click();
    await page.getByTestId('card-menu-model').click();
    await refreshList(page, 'kanban-assignee-T04');
    await openPicker(page, 'kanban-assignee-T04');
    await expect(page.getByTestId('kanban-assignee-T04-locked-opencode')).toContainText('This project uses Claude Code.');
    await expect(page.getByTestId('model-picker-option-qwen3-coder')).toHaveAttribute('aria-disabled', 'true');
    // The project's own models still work.
    await page.getByTestId('model-picker-option-claude-opus-5-5').click();
    await expect(page.getByTestId('model-badge-T04')).toContainText('Opus 5.5');
    // The link goes to Settings.
    await page.getByTestId('kanban-card-menu-T04').click();
    await page.getByTestId('card-menu-model').click();
    await openPicker(page, 'kanban-assignee-T04');
    await page.getByTestId('kanban-assignee-T04-locked-link-opencode').click();
    await expect(page.getByTestId('settings-page-ai')).toBeVisible();
  });
});

test.describe('Settings in light and dark', () => {
  const rgb = (hex: string) => {
    const n = parseInt(hex.slice(1), 16);
    return `rgb(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255})`;
  };
  for (const mode of ['light', 'dark'] as ResolvedThemeMode[]) {
    test(`the page, its list, the tools card and the table use the ${mode} tokens`, async ({ page }) => {
      await openSettings(page);
      const shell = page.getByTestId('facet-shell');
      if ((await shell.getAttribute('data-theme-mode')) !== mode) {
        await page.getByTestId('theme-toggle-btn').click();
      }
      await expect(shell).toHaveAttribute('data-theme-mode', mode);
      const t = PRISM_TOKENS[mode];
      const bg = (id: string) => page.getByTestId(id).evaluate((e) => getComputedStyle(e).backgroundColor);
      expect(await bg('settings-nav')).toBe(rgb(t.surface.paper));
      expect(await bg('settings-section-harness')).toBe(rgb(t.surface.paper));
      expect(await bg('settings-section-roles')).toBe(rgb(t.surface.paper));
      await expect(page.getByTestId('settings-nav-ai')).toHaveCSS('color', rgb(t.text.primary));
      await expect(page.getByTestId('settings-nav-spending')).toHaveCSS('color', rgb(t.text.secondary));
      await expect(page.getByTestId('ai-tool-status-claude')).toHaveCSS('color', /rgb/);
      await expect(page.getByTestId('settings-role-planner')).toHaveCSS('color', /rgb/);
      // The not-found note on the card is readable too.
      await expect(page.getByTestId('ai-tool-path-codex')).toHaveCSS('color', rgb(t.text.secondary));
    });
  }
});
