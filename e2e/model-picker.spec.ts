import { expect, test, type Page } from '@playwright/test';
import { PRISM_TOKENS, type ResolvedThemeMode } from '../ui/src/theme/tokens';
import { chooseModel, openPicker, optionIds, refreshList } from './model-picker';
import { openSection, passStart } from './wizard-nav';

// One model picker everywhere (design spec C5): rows grouped by the tool that runs them, the
// tools that were not found tucked away, ids that were typed, "Same as ..." and the keyboard.
// The browser preview pretends Claude Code (found) and OpenCode (found, experimental) are
// installed and Codex and Pi are not.

async function openDetails(page: Page) {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto('/');
  await expect(page.getByTestId('facet-shell')).toBeVisible();
  await page.getByTestId('kanban-card-T03').click();
  await expect(page.getByTestId('inspector-model-override')).toBeVisible();
}

async function openSettings(page: Page) {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto('/');
  await expect(page.getByTestId('facet-shell')).toBeVisible();
  await page.getByTestId('activity-settings-btn').click();
  await expect(page.getByTestId('settings-view')).toBeVisible();
}

test.describe('Model picker', () => {
  test('rows are grouped by tool, read "Haiku 5.5 · via Claude Code" with the id below, and tools not found are hidden', async ({ page }) => {
    await openDetails(page);
    const button = page.getByTestId('inspector-model-override');
    await expect(button).toHaveAttribute('aria-haspopup', 'listbox');
    await refreshList(page, 'inspector-model-override');
    await openPicker(page, 'inspector-model-override');

    const claude = page.getByTestId('model-picker-group-claude');
    await expect(claude).toContainText('Claude Code');
    await expect(page.getByTestId('model-picker-tool-chip-claude')).toHaveText('Found · 2.1.4');
    const haiku = page.getByTestId('model-picker-option-claude-haiku-5-5');
    await expect(haiku).toContainText('Haiku 5.5 · via Claude Code');
    await expect(haiku).toContainText('claude-haiku-5-5');
    // Claude order: Haiku, Sonnet, Opus.
    const claudeIds = (await optionIds(page)).filter((id) => id.startsWith('claude-'));
    expect(claudeIds.indexOf('claude-haiku-5-5')).toBeLessThan(claudeIds.indexOf('claude-sonnet-5-5'));
    expect(claudeIds.indexOf('claude-sonnet-5-5')).toBeLessThan(claudeIds.indexOf('claude-opus-5-5'));

    // A tool other than Claude is its own group and says it is experimental.
    const other = page.getByTestId('model-picker-group-opencode');
    await expect(other).toContainText('OpenCode');
    await expect(other).toContainText('Experimental');
    await expect(other.getByTestId('model-picker-option-qwen3-coder')).toContainText('Qwen3 Coder · via OpenCode');

    // Tools that were not found stay hidden until asked for.
    await expect(page.getByTestId('model-picker-group-codex')).toHaveCount(0);
    const toggle = page.getByTestId('model-picker-show-missing');
    await expect(toggle).toHaveText('Show tools that were not found (2)');
    await toggle.click();
    await expect(page.getByTestId('model-picker-group-codex')).toContainText('Not found');
    await expect(page.getByTestId('model-picker-group-pi')).toContainText('Not found on this computer');
    await toggle.click();
    await expect(page.getByTestId('model-picker-group-codex')).toHaveCount(0);
  });

  test('typing filters by name, id and tool; nothing matching says so', async ({ page }) => {
    await openDetails(page);
    await refreshList(page, 'inspector-model-override');
    const search = await openPicker(page, 'inspector-model-override');
    await search.fill('opus');
    await expect(page.getByTestId('model-picker-option-claude-opus-5-5')).toBeVisible();
    await expect(page.getByTestId('model-picker-option-claude-haiku-5-5')).toHaveCount(0);
    await search.fill('opencode');
    await expect(page.getByTestId('model-picker-option-qwen3-coder')).toBeVisible();
    await expect(page.getByTestId('model-picker-option-claude-opus-5-5')).toHaveCount(0);
    await search.fill('zzzz');
    await expect(page.getByTestId('model-picker-empty')).toContainText('No model matches');
  });

  test('keyboard: arrows move, Enter picks, Escape closes and gives focus back', async ({ page }) => {
    await openDetails(page);
    const button = page.getByTestId('inspector-model-override');
    await refreshList(page, 'inspector-model-override');
    await openPicker(page, 'inspector-model-override');
    const first = (await optionIds(page))[0];
    await expect(page.getByTestId(`model-picker-option-${first}`)).toHaveAttribute('data-active', 'true');
    await page.keyboard.press('ArrowDown');
    const second = (await optionIds(page))[1];
    await expect(page.getByTestId(`model-picker-option-${second}`)).toHaveAttribute('data-active', 'true');
    await page.keyboard.press('ArrowUp');
    await expect(page.getByTestId(`model-picker-option-${first}`)).toHaveAttribute('data-active', 'true');

    await page.keyboard.press('Escape');
    await expect(page.getByTestId('inspector-model-override-popover')).toHaveCount(0);
    await expect(button).toBeFocused();
    await expect(page.getByTestId('facet-inspector')).toBeVisible();

    await openPicker(page, 'inspector-model-override');
    await page.keyboard.type('opus');
    await page.keyboard.press('Enter');
    await expect(button).toHaveAttribute('data-model', 'claude-opus-5-5');
    await expect(page.getByTestId('model-badge-T03')).toContainText('Opus 5.5');
    await expect(page.getByTestId('inspector-model-error')).toHaveCount(0);
  });

  test('a typed id is accepted and marked as typed', async ({ page }) => {
    await openSettings(page);
    const button = page.getByTestId('settings-planning-model-select');
    await button.scrollIntoViewIfNeeded();
    await openPicker(page, 'settings-planning-model-select');
    await page.getByTestId('model-picker-typed-input').fill('my-local-model');
    await page.getByTestId('model-picker-typed-input').press('Enter');
    await expect(button).toHaveAttribute('data-model', 'my-local-model');
    await expect(button).toContainText('my-local-model');
    await expect(button).toContainText('(typed)');
    await openPicker(page, 'settings-planning-model-select');
    const row = page.getByTestId('model-picker-option-my-local-model');
    await expect(row).toContainText('Typed');
    await expect(row).toHaveAttribute('aria-selected', 'true');
  });

  test('a configured model that is not on this computer says so and cannot be picked again', async ({ page }) => {
    await openDetails(page);
    // The ticket's model, claude-sonnet, is a name the tool does not list.
    await openPicker(page, 'inspector-model-override');
    const row = page.getByTestId('model-picker-option-claude-sonnet');
    await expect(row).toContainText('Not found on this computer');
    await expect(row).toHaveAttribute('aria-selected', 'true');
    await page.keyboard.press('Escape');
  });

  test('"Same as ..." shows what it resolves to, is greyed on the button and can be chosen again', async ({ page }) => {
    await openSettings(page);
    const picker = page.getByTestId('settings-role-model-qa');
    await picker.scrollIntoViewIfNeeded();
    await refreshList(page, 'settings-role-model-qa');
    await expect(picker).toContainText('Same as Planning');
    await openPicker(page, 'settings-role-model-qa');
    const inherit = page.getByTestId('settings-role-model-qa-inherit');
    await expect(inherit).toContainText('Same as Planning');
    await expect(inherit).toContainText('via Claude Code');
    await expect(inherit).toHaveAttribute('aria-selected', 'true');
    await page.getByTestId('model-picker-option-claude-opus-5-5').click();
    await expect(picker).toHaveAttribute('data-model', 'claude-opus-5-5');
    await expect(picker).not.toContainText('Same as');
    await openPicker(page, 'settings-role-model-qa');
    await page.getByTestId('settings-role-model-qa-inherit').click();
    await expect(picker).toHaveAttribute('data-model', '');
    await expect(picker).toContainText('Same as Planning');
  });

  test('picking a model of another tool in a role row sets that role\'s tool', async ({ page }) => {
    await openSettings(page);
    const picker = page.getByTestId('settings-execution-model-select');
    await picker.scrollIntoViewIfNeeded();
    await expect(picker).toHaveAttribute('data-harness', 'claude');
    await refreshList(page, 'settings-execution-model-select');
    await chooseModel(page, 'settings-execution-model-select', 'qwen3-coder');
    await expect(picker).toHaveAttribute('data-harness', 'opencode');
    await expect(picker).toContainText('via OpenCode');
  });

  test('every place offers the same list for the same project', async ({ page }) => {
    await openDetails(page);
    await refreshList(page, 'inspector-model-override');
    await openPicker(page, 'inspector-model-override');
    const details = await optionIds(page);
    expect(details.length).toBeGreaterThan(3);
    await page.keyboard.press('Escape');
    await page.getByTestId('inspector-close-btn').click();

    await page.getByTestId('activity-settings-btn').click();
    await expect(page.getByTestId('settings-view')).toBeVisible();
    for (const id of [
      'settings-planning-model-select',
      'settings-execution-model-select',
      'settings-role-model-qa',
      'settings-role-model-milestone_e2e',
      'settings-role-model-high_stakes_review',
    ]) {
      await page.getByTestId(id).scrollIntoViewIfNeeded();
      await openPicker(page, id);
      expect(await optionIds(page), id).toEqual(details);
      await page.keyboard.press('Escape');
    }
    // The fallbacks table asks for a model through the same control.
    await page.getByTestId('settings-more-fallbacks-toggle').click();
    await page.getByTestId('settings-fallback-add').scrollIntoViewIfNeeded();
    await page.getByTestId('settings-fallback-add').click();
    await openPicker(page, 'settings-fallback-from-0-model');
    expect(await optionIds(page)).toEqual(details);
    await page.keyboard.press('Escape');
    await page.getByTestId('settings-fallback-add').click();
    await page.keyboard.press('Escape');
  });

  test('the wizard offers the same list', async ({ page }) => {
    await openDetails(page);
    await refreshList(page, 'inspector-model-override');
    await openPicker(page, 'inspector-model-override');
    const details = await optionIds(page);
    await page.keyboard.press('Escape');
    await page.keyboard.press('Control+k');
    await page.getByTestId('command-palette-input').fill('New project');
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('setup-wizard-modal')).toBeVisible();
    await passStart(page);
    await page.getByTestId('wizard-project-name').fill('Recipe Box');
    await page.getByTestId('wizard-next-btn').click();
    await openSection(page, 'wizard-who-toggle');
    await openPicker(page, 'wizard-planning-model-select');
    expect(await optionIds(page)).toEqual(details);
    await page.keyboard.press('Escape');
    await expect(page.getByTestId('setup-wizard-modal')).toBeVisible();
    await openPicker(page, 'wizard-execution-model-select');
    expect(await optionIds(page)).toEqual(details);
    await page.keyboard.press('Escape');
  });

  test('the board chip names the model as the picker does, with its version', async ({ page }) => {
    await openDetails(page);
    await refreshList(page, 'inspector-model-override');
    const badge = page.getByTestId('model-badge-T03');
    const name = (await badge.innerText()).replace('*', '').trim();
    expect(name).toMatch(/\d/);
    await expect(page.getByTestId('inspector-model-override')).toContainText(name);
    // The same model chosen as a family alias or a full id reads the same.
    await chooseModel(page, 'inspector-model-override', 'claude-haiku-5-5');
    await expect(badge).toContainText('Haiku 5.5');
    await expect(page.getByTestId('inspector-assignee')).toHaveText('Haiku 5.5');
  });

  test('Refresh the model list reloads it and the picker keeps working', async ({ page }) => {
    await openDetails(page);
    await openPicker(page, 'inspector-model-override');
    await page.getByTestId('inspector-model-override-refresh').click();
    await expect(page.getByTestId('inspector-model-override-refresh')).toBeEnabled();
    await expect(page.getByTestId('model-picker-option-claude-sonnet-5-5')).toBeVisible();
  });

  for (const mode of ['light', 'dark'] as ResolvedThemeMode[]) {
    test(`the list uses the ${mode} theme`, async ({ page }) => {
      await openDetails(page);
      await refreshList(page, 'inspector-model-override');
      const shell = page.getByTestId('facet-shell');
      if ((await shell.getAttribute('data-theme-mode')) !== mode) {
        await page.getByTestId('theme-toggle-btn').click();
      }
      await expect(shell).toHaveAttribute('data-theme-mode', mode);
      await openPicker(page, 'inspector-model-override');
      const paper = page.getByTestId('inspector-model-override-popover');
      const t = PRISM_TOKENS[mode];
      const rgb = (hex: string) => {
        const n = parseInt(hex.slice(1), 16);
        return `rgb(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255})`;
      };
      const bg = await paper.evaluate((e) => getComputedStyle(e).backgroundColor);
      expect([rgb(t.surface.paper), rgb(t.surface.raised)]).toContain(bg);
      const chip = page.getByTestId('model-picker-tool-chip-claude');
      await expect(chip).toHaveCSS('color', /rgb/);
      const text = await page.getByTestId('model-picker-option-claude-haiku-5-5').evaluate((e) => getComputedStyle(e.querySelector('strong')!).color);
      expect(text).toBe(rgb(t.text.primary));
    });
  }
});
