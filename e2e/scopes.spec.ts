import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { openProjects, openTab } from './ribbon-nav';
import { setTheme } from './surfaces';
import { toReview } from './wizard-nav';

// Scopes: the part of a very large repository PRISM works in. The browser preview stands in for
// the backend (ui/src/api/previewScopes.ts: a kernel-like tree of 92,318 files; the real tree,
// the scope files and "Check this scope" are covered by the Rust tests and UAT-S02).
// `?preview=scopes` opens the sample project already working in two scopes.

const SCOPES = 'preview=scopes';

async function boot(page: Page, query = '', width = 1280) {
  await page.setViewportSize({ width, height: 900 });
  await page.goto(`/${query ? `?${query}` : ''}`);
  await expect(page.getByTestId('facet-shell')).toBeVisible();
  await expect(page.getByTestId('kanban-card-T03')).toBeVisible();
}

/** Home › Scopes › New scope… (the ribbon form of the menu). */
async function newScopeFromRibbon(page: Page) {
  await openTab(page, 'home');
  await page.locator('[data-cmd="scope-menu"]').click();
  await page.locator('[data-cmd="scope-new"]').click();
  await expect(page.getByTestId('scope-picker')).toBeVisible();
}

async function open(page: Page, path: string) {
  // Open each folder on the way: the tree is read one level at a time.
  const parts = path.split('/');
  for (let i = 1; i < parts.length; i += 1) {
    const parent = parts.slice(0, i).join('/');
    const row = page.getByTestId(`scope-row-node-${parent}`);
    if ((await row.getAttribute('aria-expanded')) !== 'true') await page.getByTestId(`scope-expand-${parent}`).click();
    await expect(page.getByTestId(`scope-row-node-${parts.slice(0, i + 1).join('/')}`)).toBeVisible();
  }
}

async function tick(page: Page, tier: 'change' | 'read', path: string) {
  await open(page, path);
  await page.getByTestId(`scope-${tier}-${path}`).check();
}

const cardIds = async (page: Page) =>
  page.locator('[data-testid^="kanban-card-T"]').evaluateAll((els) =>
    els.map((e) => (e as HTMLElement).dataset.ticket as string).sort(),
  );

test.describe('Scope picker', () => {
  test('the tree loads one level at a time, and ticking folders fills the scope and the meter', async ({ page }) => {
    await boot(page);
    await newScopeFromRibbon(page);
    await expect(page.getByTestId('scope-subline')).toContainText('92,318 files');
    // Only the top level is read; nothing below `drivers` yet.
    await expect(page.getByTestId('scope-row-node-drivers')).toBeVisible();
    await expect(page.getByTestId('scope-row-node-drivers/usb')).toHaveCount(0);
    await expect(page.getByTestId('scope-save')).toBeDisabled();

    await tick(page, 'change', 'drivers/usb/serial');
    await tick(page, 'read', 'drivers/tty');
    // The parents show a dash, not a tick.
    await expect(page.getByTestId('scope-change-drivers/usb')).toHaveAttribute('data-indeterminate', 'true');
    await expect(page.getByTestId('scope-chip-change-drivers/usb/serial')).toBeVisible();
    await expect(page.getByTestId('scope-chip-read-drivers/tty')).toBeVisible();
    // 128 to change, 420 to read, and the four top-level files.
    await expect(page.getByTestId('scope-meter-text')).toContainText('552 of 92,318 files');
    await expect(page.getByTestId('scope-meter-split')).toContainText('128 to change · 420 to read');
    await expect(page.getByTestId('scope-save')).toBeEnabled();

    // A folder is in one tier only: ticking it for reading takes it out of "may change".
    await page.getByTestId('scope-read-drivers/usb/serial').check();
    await expect(page.getByTestId('scope-chip-change-drivers/usb/serial')).toHaveCount(0);
    await expect(page.getByTestId('scope-save')).toBeDisabled();
  });

  test('a ticked folder covers what is inside it, shown dimmed and not tickable', async ({ page }) => {
    await boot(page);
    await newScopeFromRibbon(page);
    await page.getByTestId('scope-change-drivers').check();
    await page.getByTestId('scope-expand-drivers').click();
    const inner = page.getByTestId('scope-change-drivers/gpu');
    await expect(inner).toBeChecked();
    await expect(inner).toBeDisabled();
  });

  test('the search opens the folders it finds', async ({ page }) => {
    await boot(page);
    await newScopeFromRibbon(page);
    await page.getByTestId('scope-search').fill('ext4');
    await expect(page.getByTestId('scope-row-node-fs/ext4')).toBeVisible();
    await expect(page.getByTestId('scope-row-node-arch')).toHaveCount(0);
    await page.getByTestId('scope-search').fill('zzzz');
    await expect(page.getByTestId('scope-tree-empty')).toContainText('No folder matches');
  });

  test('the tree answers the keyboard: arrows move, Space ticks may change, R ticks can read', async ({ page }) => {
    await boot(page);
    await newScopeFromRibbon(page);
    const first = page.getByTestId('scope-row-node-arch');
    await first.focus();
    await page.keyboard.press('ArrowRight');
    await expect(first).toHaveAttribute('aria-expanded', 'true');
    await expect(page.getByTestId('scope-row-node-arch/arm64')).toBeVisible();
    await page.keyboard.press('ArrowDown');
    await expect(page.getByTestId('scope-row-node-arch/arm64')).toBeFocused();
    await page.keyboard.press('Space');
    await expect(page.getByTestId('scope-change-arch/arm64')).toBeChecked();
    await page.keyboard.press('ArrowDown');
    await expect(page.getByTestId('scope-row-node-arch/riscv')).toBeFocused();
    await page.keyboard.press('r');
    await expect(page.getByTestId('scope-read-arch/riscv')).toBeChecked();
    await page.keyboard.press('ArrowLeft');
    await expect(first).toBeFocused();
  });

  test('"Describe it" finds folders by name, says no AI was used, and fills the tree', async ({ page }) => {
    await boot(page);
    await newScopeFromRibbon(page);
    await page.getByTestId('scope-view-describe').click();
    await expect(page.getByTestId('scope-describe-find')).toBeDisabled();
    await page.getByTestId('scope-describe-text').fill('The USB serial drivers for adapters and modems');
    await page.getByTestId('scope-describe-find').click();
    await expect(page.getByTestId('scope-found')).toBeVisible();
    await expect(page.getByTestId('scope-found-row-drivers/usb/serial')).toContainText("matches 'serial'");
    await expect(page.getByTestId('scope-found-note')).toHaveText('Found by matching folder names. No AI was used.');
    // The folder the words point at most is suggested as "may change"; one can be left out.
    await expect(page.getByTestId('scope-found-drivers/usb/serial-change')).toHaveAttribute('aria-pressed', 'true');
    await page.getByTestId('scope-found-use').click();
    await expect(page.getByTestId('scope-view-pick')).toHaveAttribute('aria-pressed', 'true');
    await expect(page.getByTestId('scope-chip-change-drivers/usb/serial')).toBeVisible();
    await expect(page.getByTestId('scope-save')).toBeEnabled();
  });

  test('"Describe it" lets a folder be left out', async ({ page }) => {
    await boot(page);
    await newScopeFromRibbon(page);
    await page.getByTestId('scope-view-describe').click();
    await page.getByTestId('scope-describe-text').fill('USB serial');
    await page.getByTestId('scope-describe-find').click();
    await page.getByTestId('scope-found-drivers/usb/serial-none').click();
    await page.getByTestId('scope-found-use').click();
    await expect(page.getByTestId('scope-chip-change-drivers/usb/serial')).toHaveCount(0);
  });

  test('"Describe it" says so when no folder name matches', async ({ page }) => {
    await boot(page);
    await newScopeFromRibbon(page);
    await page.getByTestId('scope-view-describe').click();
    await page.getByTestId('scope-describe-text').fill('zzz qqq');
    await page.getByTestId('scope-describe-find').click();
    await expect(page.getByTestId('scope-found-none')).toBeVisible();
  });

  test('save writes the scope: the switcher, the strip and the status bar appear, with a notice', async ({ page }) => {
    await boot(page);
    await expect(page.getByTestId('scope-switcher')).toHaveCount(0);
    await expect(page.getByTestId('scope-strip')).toHaveCount(0);
    await newScopeFromRibbon(page);
    await tick(page, 'change', 'fs/ext4');
    await page.getByTestId('scope-name').fill('ext4 fast commit');
    await page.getByTestId('scope-checks').fill('make fs/ext4/ W=1');
    await page.getByTestId('scope-save').click();
    await expect(page.getByTestId('scope-picker')).toHaveCount(0);
    await expect(page.getByTestId('add-toast')).toContainText('Scope "ext4 fast commit" is saved.');
    await expect(page.getByTestId('scope-switcher')).toContainText('Scope: All scopes');
    await expect(page.getByTestId('scope-strip')).toBeVisible();
    await expect(page.getByTestId('scope-chip-ext4-fast-commit')).toBeVisible();
    await expect(page.getByTestId('status-scope')).toContainText('All scopes · 1');
  });

  test('validation errors are said in plain words and keep the picker open', async ({ page }) => {
    await boot(page, SCOPES);
    await newScopeFromRibbon(page);
    await tick(page, 'change', 'fs/btrfs');
    // No name yet.
    await page.getByTestId('scope-save').click();
    await expect(page.getByTestId('scope-name')).toHaveAttribute('aria-invalid', 'true');
    await expect(page.getByText('Give the scope a name.')).toBeVisible();
    await expect(page.getByTestId('scope-picker')).toBeVisible();
    // A name that is already taken: the id is never reused.
    await page.getByTestId('scope-name').fill('ext4');
    await page.getByTestId('scope-save').click();
    const problem = page.getByTestId('scope-problem');
    await expect(problem).toContainText('A scope `ext4` already exists. Choose another name.');
    await expect(page.getByTestId('scope-picker')).toBeVisible();
    // A name with no letters or numbers.
    await page.getByTestId('scope-name').fill('!!!');
    await page.getByTestId('scope-save').click();
    await expect(page.getByText('Use letters or numbers in the name.')).toBeVisible();
    // Fixed, it saves.
    await page.getByTestId('scope-name').fill('Btrfs');
    await page.getByTestId('scope-save').click();
    await expect(page.getByTestId('scope-picker')).toHaveCount(0);
    await expect(page.getByTestId('scope-chip-btrfs')).toBeVisible();
  });

  test('Check this scope runs each check and shows it, then a failing check shows its output and what to do', async ({ page }) => {
    await boot(page, SCOPES);
    await page.getByTestId('scope-switcher').click();
    await page.getByTestId('scope-row-usb-serial').click();
    await page.getByTestId('scope-strip-edit').click();
    await expect(page.getByTestId('scope-name')).toHaveValue('USB serial drivers');
    await page.getByTestId('scope-try').click();
    await expect(page.getByTestId('scope-try-ok')).toContainText('the checks pass in a folder that holds only this scope');
    await expect(page.getByTestId('scope-try-step-0')).toContainText('Set up passed');
    await expect(page.getByTestId('scope-try-step-1')).toContainText('Ticket check passed');
    await expect(page.getByTestId('scope-try-step-2')).toContainText('checkpatch.pl');
    // A check that cannot run in a folder with only the scope.
    await page.getByTestId('scope-checks').fill('make M=drivers/usb/serial W=1\nmake fail-here');
    await page.getByTestId('scope-try').click();
    await expect(page.getByTestId('scope-try-step-2')).toHaveAttribute('data-state', 'failed');
    await expect(page.getByTestId('scope-try-output')).toContainText('No rule to make target');
    await expect(page.getByTestId('scope-try-advice')).toContainText('Add the folder it needs');
    await expect(page.getByTestId('scope-try-ok')).toHaveCount(0);
  });

  test('a scope with no checks says there is nothing to try', async ({ page }) => {
    await boot(page, SCOPES);
    await newScopeFromRibbon(page);
    await tick(page, 'change', 'mm');
    await page.getByTestId('scope-name').fill('Memory');
    await page.getByTestId('scope-try').click();
    await expect(page.getByTestId('scope-try-nothing')).toBeVisible();
  });

  test('editing a scope loads it, and removing one with unfinished tickets is refused', async ({ page }) => {
    await boot(page, SCOPES);
    await page.getByTestId('scope-switcher').click();
    await page.getByTestId('scope-row-ext4').click();
    await page.getByTestId('scope-strip-edit').click();
    await expect(page.getByTestId('scope-name')).toHaveValue('ext4 fast commit');
    await expect(page.getByTestId('scope-chip-change-fs/ext4')).toBeVisible();
    await expect(page.getByTestId('scope-checks')).toHaveValue('make fs/ext4/ W=1');
    await page.getByTestId('scope-remove').click();
    await page.getByTestId('scope-remove-confirm').click();
    await expect(page.getByTestId('scope-problem')).toContainText('still has 1 unfinished ticket');
    await expect(page.getByTestId('scope-picker')).toBeVisible();
  });
});

test.describe('Scope switcher, strip and filter', () => {
  test('the switcher names what the board shows, and a scope hides the others', async ({ page }) => {
    await boot(page, SCOPES);
    await expect(page.getByTestId('scope-switcher')).toContainText('Scope: All scopes');
    expect(await cardIds(page)).toEqual(['T01', 'T02', 'T03', 'T04', 'T05', 'T06', 'T07']);
    // With all scopes shown a card carries its scope.
    await expect(page.getByTestId('card-scope-T05')).toContainText('ext4 fast commit');

    await page.getByTestId('scope-switcher').click();
    const menu = page.getByTestId('scope-menu');
    await expect(menu).toContainText('Show on the board');
    await expect(page.getByTestId('scope-row-usb-serial')).toContainText('drivers/usb/serial');
    await expect(page.getByTestId('scope-row-usb-serial')).toContainText('0 of 4 tickets done');
    await expect(page.getByTestId('scope-row-ext4')).toContainText('2 of 3 tickets done');
    await page.getByTestId('scope-row-usb-serial').click();

    await expect(page.getByTestId('scope-switcher')).toContainText('Scope: USB serial drivers');
    expect(await cardIds(page)).toEqual(['T03', 'T04', 'T06', 'T07']);
    await expect(page.getByTestId('card-scope-T03')).toHaveCount(0);
    await expect(page.getByTestId('scope-caption')).toContainText('May change drivers/usb/serial');
    await expect(page.getByTestId('scope-caption')).toContainText('can read 3 more places');
    await expect(page.getByTestId('scope-caption')).toContainText('checked with make M=drivers/usb/serial W=1');
    await expect(page.getByTestId('status-scope')).toContainText('USB serial drivers');

    // The choice is remembered on this computer.
    await page.reload();
    await expect(page.getByTestId('scope-switcher')).toContainText('Scope: USB serial drivers');
    expect(await cardIds(page)).toEqual(['T03', 'T04', 'T06', 'T07']);
  });

  test('the strip chips filter, count and clear', async ({ page }) => {
    await boot(page, SCOPES);
    await expect(page.getByTestId('scope-chip-count-all')).toHaveText('7');
    await expect(page.getByTestId('scope-chip-count-ext4')).toHaveText('3');
    await expect(page.getByTestId('scope-chip-count-usb-serial')).toHaveText('4');
    await expect(page.getByTestId('scope-caption')).toHaveText('Every ticket stays inside its own scope.');
    await page.getByTestId('scope-chip-ext4').click();
    expect(await cardIds(page)).toEqual(['T01', 'T02', 'T05']);
    await expect(page.getByTestId('scope-chip-ext4')).toHaveAttribute('aria-pressed', 'true');
    await page.getByTestId('scope-chip-all').click();
    expect(await cardIds(page)).toHaveLength(7);
  });

  test('the switcher is also the status bar and the ribbon', async ({ page }) => {
    await boot(page, SCOPES);
    await page.getByTestId('status-scope').click();
    await expect(page.getByTestId('scope-menu')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByTestId('scope-menu')).toHaveCount(0);
    await openTab(page, 'home');
    await page.locator('[data-cmd="scope-menu"]').click();
    await page.locator('[data-cmd="scope-show-ext4"]').click();
    expect(await cardIds(page)).toEqual(['T01', 'T02', 'T05']);
    // Edit this scope (the ribbon form) opens the picker on the scope shown.
    await page.locator('[data-cmd="scope-menu"]').click();
    await page.locator('[data-cmd="scope-edit"]').click();
    await expect(page.getByTestId('scope-name')).toHaveValue('ext4 fast commit');
  });

  test('every scope command is in the palette', async ({ page }) => {
    await boot(page, SCOPES);
    await page.keyboard.press('Control+k');
    for (const id of ['scope-new', 'scope-edit', 'scope-show-ext4', 'scope-show-usb-serial', 'scope-toggle-ext4', 'scope-toggle-usb-serial']) {
      await expect(page.getByTestId(`palette-item-${id}`), id).toHaveCount(1);
    }
  });

  test('switching a scope off makes its queued tickets say why they wait, and on again clears it', async ({ page }) => {
    await boot(page, SCOPES);
    await expect(page.getByTestId('card-scope-wait-T05')).toHaveCount(0);
    await page.getByTestId('scope-switcher').click();
    await expect(page.getByTestId('scope-toggle-ext4')).toBeChecked();
    await page.getByTestId('scope-toggle-ext4').click();
    await expect(page.getByTestId('scope-toggle-ext4')).not.toBeChecked();
    await page.keyboard.press('Escape');
    // T05 is queued in ext4; T01 and T02 are done and say nothing.
    await expect(page.getByTestId('card-scope-wait-T05')).toHaveText('Waiting: its scope is switched off');
    await expect(page.getByTestId('card-scope-wait-T01')).toHaveCount(0);
    await expect(page.getByTestId('card-scope-wait-T06')).toHaveCount(0);
    await expect(page.getByTestId('kanban-card-T05')).toHaveAttribute('aria-label', /its scope is switched off/);
    // The chip of a switched-off scope says Off.
    await expect(page.getByTestId('scope-chip-ext4')).toContainText('Off');
    await expect(page.getByTestId('card-scope-T05')).toContainText('ext4 fast commit');
    // Details names the scope.
    await page.getByTestId('kanban-card-T05').click();
    await expect(page.getByTestId('inspector-scope-name')).toContainText('ext4 fast commit (switched off)');
    // On again.
    await page.getByTestId('scope-switcher').click();
    await page.getByTestId('scope-toggle-ext4').click();
    await page.keyboard.press('Escape');
    await expect(page.getByTestId('card-scope-wait-T05')).toHaveCount(0);
    await expect(page.getByTestId('scope-chip-ext4')).not.toContainText('Off');
  });

  test('a switched-off scope that is shown still lists its tickets with the reason', async ({ page }) => {
    await boot(page, SCOPES);
    await page.getByTestId('scope-chip-usb-serial').click();
    await page.getByTestId('scope-switcher').click();
    await page.getByTestId('scope-toggle-usb-serial').click();
    await page.keyboard.press('Escape');
    expect(await cardIds(page)).toEqual(['T03', 'T04', 'T06', 'T07']);
    await expect(page.getByTestId('card-scope-wait-T06')).toBeVisible();
    // The ticket already being built is not queued: it finishes its step.
    await expect(page.getByTestId('card-scope-wait-T04')).toHaveCount(0);
  });
});

test.describe('Bringing in a very large repository', () => {
  async function openImport(page: Page) {
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.goto('/');
    await openProjects(page);
    await page.getByTestId('home-import-project-btn').click();
    await expect(page.getByTestId('wizard-workspace-root')).toBeVisible();
  }

  test('above the threshold the wizard asks for a scope before it goes on', async ({ page }) => {
    await openImport(page);
    await page.getByTestId('wizard-workspace-root').fill('/work/huge-kernel');
    await page.getByTestId('wizard-import-scan-btn').click();
    await expect(page.getByTestId('wizard-import-big')).toContainText('This is a very large repository');
    await expect(page.getByTestId('wizard-import-big')).toContainText('92,318 files');
    await expect(page.getByTestId('wizard-import-scope-gate')).toContainText('Choose the part PRISM should work in.');
    await expect(page.getByTestId('wizard-next-btn')).toBeDisabled();

    await page.getByTestId('wizard-import-scope-choose').click();
    await expect(page.getByTestId('scope-picker')).toBeVisible();
    await expect(page.getByTestId('scope-subline')).toContainText('huge-kernel');
    await tick(page, 'change', 'drivers/usb/serial');
    await page.getByTestId('scope-name').fill('USB serial drivers');
    await page.getByTestId('scope-checks').fill('make M=drivers/usb/serial W=1');
    await page.getByTestId('scope-save').click();

    await expect(page.getByTestId('wizard-import-scope-name')).toHaveText('Scope: USB serial drivers');
    await expect(page.getByTestId('wizard-import-scope-facts')).toContainText('May change drivers/usb/serial · 1 check');
    await expect(page.getByTestId('wizard-import-scope-gate')).toHaveCount(0);
    await expect(page.getByText('What should PRISM do next in USB serial drivers?')).toBeVisible();
    await expect(page.getByTestId('wizard-next-btn')).toBeEnabled();
    // "Change…" reopens the picker on the same scope.
    await page.getByTestId('wizard-import-scope-change').click();
    await expect(page.getByTestId('scope-name')).toHaveValue('USB serial drivers');
    await page.getByTestId('scope-cancel').click();
    await expect(page.getByTestId('scope-picker')).toHaveCount(0);
  });

  test('the scope goes on to the plan: the new project carries it', async ({ page }) => {
    await openImport(page);
    await page.getByTestId('wizard-workspace-root').fill('/work/huge-kernel');
    await page.getByTestId('wizard-import-scan-btn').click();
    await page.getByTestId('wizard-import-scope-choose').click();
    await tick(page, 'change', 'fs/ext4');
    await page.getByTestId('scope-name').fill('ext4');
    await page.getByTestId('scope-save').click();
    await page.getByTestId('wizard-q2-workflows').fill('Make fast commits replay after a crash');
    await page.getByTestId('wizard-next-btn').click();
    await expect(page.getByTestId('wizard-step-2')).toBeVisible();
    await page.getByTestId('wizard-next-btn').click();
    await expect(page.getByTestId('wizard-step-3')).toBeVisible();
    await toReview(page);
    await page.getByTestId('wizard-create-btn').click();
    await expect
      .poll(() =>
        page.evaluate(
          () => (window as unknown as { __prismPreviewLastCreate?: { import_scope?: string } }).__prismPreviewLastCreate?.import_scope,
        ),
      )
      .toBe('ext4');
  });

  test('"Work on all of it anyway" is the other way past the gate, with its warning', async ({ page }) => {
    await openImport(page);
    await page.getByTestId('wizard-workspace-root').fill('/work/huge-kernel');
    await page.getByTestId('wizard-import-scan-btn').click();
    await expect(page.getByTestId('wizard-next-btn')).toBeDisabled();
    await page.getByTestId('wizard-import-scope-anyway').click();
    await expect(page.getByTestId('wizard-import-scope-anyway-note')).toContainText('reads only part of a repository this large');
    await expect(page.getByTestId('wizard-next-btn')).toBeEnabled();
    await page.getByTestId('wizard-import-scope-anyway').click();
    await expect(page.getByTestId('wizard-next-btn')).toBeDisabled();
  });

  test('"Only look at these folders" also goes past the gate (the existing way)', async ({ page }) => {
    await openImport(page);
    await page.getByTestId('wizard-workspace-root').fill('/work/huge-kernel');
    await page.getByTestId('wizard-import-paths').fill('drivers/net');
    await page.getByTestId('wizard-import-scan-btn').click();
    await expect(page.getByTestId('wizard-import-scope-gate')).toBeVisible();
    await expect(page.getByTestId('wizard-next-btn')).toBeEnabled();
  });

  test('below the threshold there is no gate, only a quiet link to work in one part', async ({ page }) => {
    await openImport(page);
    await page.getByTestId('wizard-workspace-root').fill('/work/notes-app');
    await page.getByTestId('wizard-import-scan-btn').click();
    await expect(page.getByTestId('wizard-import-found')).toBeVisible();
    await expect(page.getByTestId('wizard-import-scope-gate')).toHaveCount(0);
    await expect(page.getByTestId('wizard-next-btn')).toBeEnabled();
    await page.getByTestId('wizard-import-scope-optional').click();
    await expect(page.getByTestId('scope-picker')).toBeVisible();
    await expect(page.getByTestId('scope-subline')).toContainText('notes-app');
  });

  test('a repository copied from GitHub lands on the same choice', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.goto('/');
    await page.evaluate(() => {
      (window as unknown as { __PRISM_PREVIEW_GITHUB: unknown }).__PRISM_PREVIEW_GITHUB = {
        gh: { installed: true, signed_in: true },
        repos: [{ name: 'linux', nameWithOwner: 'me/linux', isPrivate: false, url: 'https://github.com/me/linux', diskUsage: 1_600_000 }],
        clone: { path: '/work/huge-kernel' },
      };
    });
    await openTab(page, 'home');
    await page.locator('[data-cmd="start-from-github"]').click();
    await page.getByTestId('github-pick-btn').click();
    await page.getByTestId('github-repo-row').click();
    // Over 500 MB: "copy only what is needed" is ticked for the person.
    await expect(page.getByTestId('github-partial')).toBeChecked();
    await expect(page.getByTestId('github-partial-help')).toContainText('the files themselves only for the part you choose');
    await page.getByTestId('github-clone-btn').click();
    await expect(page.getByTestId('wizard-import-scope-gate')).toBeVisible();
    const clones = await page.evaluate(() => (window as unknown as { __prismPreviewClones: { url: string; partial: boolean }[] }).__prismPreviewClones);
    expect(clones).toEqual([{ url: 'https://github.com/me/linux', partial: true }]);
  });

  test('"copy only what is needed" starts unticked for a small repository and can be ticked', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.goto('/');
    await page.evaluate(() => {
      (window as unknown as { __PRISM_PREVIEW_GITHUB: unknown }).__PRISM_PREVIEW_GITHUB = {
        gh: { installed: true, signed_in: true },
        repos: [{ name: 'notes', nameWithOwner: 'me/notes', isPrivate: false, url: 'https://github.com/me/notes', diskUsage: 900 }],
        clone: { path: '/work/notes-app' },
      };
    });
    await openTab(page, 'home');
    await page.locator('[data-cmd="start-from-github"]').click();
    await page.getByTestId('github-pick-btn').click();
    await page.getByTestId('github-repo-row').click();
    await expect(page.getByTestId('github-partial')).not.toBeChecked();
    await page.getByTestId('github-partial').check();
    await page.getByTestId('github-clone-btn').click();
    await expect(page.getByTestId('wizard-import-found')).toBeVisible();
    const clones = await page.evaluate(() => (window as unknown as { __prismPreviewClones: { partial: boolean }[] }).__prismPreviewClones);
    expect(clones.map((c) => c.partial)).toEqual([true]);
  });
});

test.describe('Add features in a scope', () => {
  interface Hooks {
    requests: { description: string; scope?: string | null }[];
  }
  const requests = (page: Page) =>
    page.evaluate(() => (window as unknown as { __PRISM_PREVIEW_INCREMENT: Hooks }).__PRISM_PREVIEW_INCREMENT.requests);

  async function openAdd(page: Page, query: string) {
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.goto(`/?${query}`);
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    await expect(page.getByTestId('run-header')).toBeVisible();
  }

  test('the Describe step offers the scopes, explains the choice and sends it with the request', async ({ page }) => {
    await openAdd(page, 'preview=scopes&inc=manual');
    await openTab(page, 'home');
    await page.locator('[data-cmd="add-features"]').click();
    await expect(page.getByTestId('add-scope')).toBeVisible();
    await expect(page.getByTestId('add-scope-help')).toContainText('Choose a scope to keep the new work inside one part');
    await page.getByTestId('add-scope-select-button').click();
    await expect(page.getByTestId('add-scope-option-usb-serial')).toContainText('USB serial drivers (drivers/usb/serial)');
    await page.getByTestId('add-scope-option-usb-serial').click();
    await expect(page.getByTestId('add-scope-help')).toContainText(
      'The new tickets may change drivers/usb/serial and read 3 more places. They are checked with this scope',
    );
    await page.getByTestId('add-describe-text').fill('Support the Quectel RM520N modem');
    await page.getByTestId('add-plan-btn').click();
    await expect.poll(async () => (await requests(page)).length).toBe(1);
    expect((await requests(page))[0].scope).toBe('usb-serial');
  });

  test('without a choice the request carries no scope', async ({ page }) => {
    await openAdd(page, 'preview=scopes&inc=manual');
    await openTab(page, 'home');
    await page.locator('[data-cmd="add-features"]').click();
    await page.getByTestId('add-describe-text').fill('Tidy the build');
    await page.getByTestId('add-plan-btn').click();
    await expect.poll(async () => (await requests(page)).length).toBe(1);
    expect((await requests(page))[0].scope ?? null).toBeNull();
  });

  test('"Add features in this scope" opens it with the scope chosen', async ({ page }) => {
    await openAdd(page, 'preview=scopes&inc=manual');
    await page.getByTestId('scope-chip-ext4').click();
    await page.getByTestId('scope-switcher').click();
    await page.getByTestId('scope-menu-add-features').click();
    await expect(page.getByTestId('add-wizard')).toBeVisible();
    await expect(page.getByTestId('add-scope-help')).toContainText('The new tickets may change fs/ext4');
  });

  test('"New scope…" in the list makes one and comes back with it chosen', async ({ page }) => {
    await openAdd(page, 'preview=scopes&inc=manual');
    await openTab(page, 'home');
    await page.locator('[data-cmd="add-features"]').click();
    await page.getByTestId('add-scope-select-button').click();
    await page.getByTestId('add-scope-option-new').click();
    await expect(page.getByTestId('scope-picker')).toBeVisible();
    await tick(page, 'change', 'mm');
    await page.getByTestId('scope-name').fill('Memory');
    await page.getByTestId('scope-save').click();
    await expect(page.getByTestId('scope-picker')).toHaveCount(0);
    await expect(page.getByTestId('add-wizard')).toBeVisible();
    await expect(page.getByTestId('add-scope-help')).toContainText('The new tickets may change mm');
  });

  test('a project with no scopes shows no scope choice', async ({ page }) => {
    await openAdd(page, 'preview=finished&inc=manual');
    await page.getByTestId('run-primary').getByRole('button').click();
    await expect(page.getByTestId('add-wizard')).toBeVisible();
    await expect(page.getByTestId('add-scope')).toHaveCount(0);
  });
});

test.describe('Scopes: look and reach', () => {
  for (const theme of ['light', 'dark'] as const) {
    test(`the picker, the menu and the board strip have no serious findings (${theme})`, async ({ page }) => {
      await boot(page, SCOPES);
      await setTheme(page, theme);
      const check = async (what: string) => {
        await page.waitForTimeout(300);
        const result = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa']).analyze();
        const bad = result.violations.filter((v) => v.impact === 'serious' || v.impact === 'critical');
        const report = bad.map((v) => `${v.impact} ${v.id}: ${v.help}\n${v.nodes.slice(0, 3).map((n) => `    ${n.target.join(' ')}`).join('\n')}`);
        expect(bad.length, `${what}\n${report.join('\n')}`).toBe(0);
      };
      await check('board with the strip');
      await page.getByTestId('scope-switcher').click();
      await check('scope menu');
      await page.keyboard.press('Escape');
      await page.getByTestId('scope-strip-new').click();
      await tick(page, 'change', 'drivers/usb/serial');
      await check('scope picker (pick folders)');
      await page.getByTestId('scope-view-describe').click();
      await page.getByTestId('scope-describe-text').fill('USB serial');
      await page.getByTestId('scope-describe-find').click();
      await expect(page.getByTestId('scope-found')).toBeVisible();
      await check('scope picker (describe it)');
    });

    test(`the picker reads well and keeps its buttons in view at 1100 px (${theme})`, async ({ page }) => {
      await boot(page, SCOPES, 1100);
      await setTheme(page, theme);
      await page.getByTestId('scope-strip-new').click();
      await tick(page, 'change', 'drivers/usb/serial');
      const box = await page.getByTestId('scope-picker').boundingBox();
      expect(box).not.toBeNull();
      expect(box!.x).toBeGreaterThanOrEqual(0);
      expect(box!.x + box!.width).toBeLessThanOrEqual(1100);
      await expect(page.getByTestId('scope-save')).toBeInViewport();
      await expect(page.getByTestId('scope-cancel')).toBeInViewport();
      // Nothing scrolls sideways.
      const overflow = await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth);
      expect(overflow).toBe(false);
    });
  }

  test('the ribbon, the strip and the switcher fit at 1100 px without clipping', async ({ page }) => {
    await boot(page, SCOPES, 1100);
    await openTab(page, 'home');
    const clipped = await page.getByTestId('ribbon-command-row').evaluate((e) => e.scrollWidth > e.clientWidth + 1);
    expect(clipped).toBe(false);
    await expect(page.getByTestId('scope-switcher')).toBeVisible();
    const strip = await page.getByTestId('scope-strip').boundingBox();
    expect(strip!.x + strip!.width).toBeLessThanOrEqual(1100);
  });

  test('Escape closes the picker, then the Add features dialog it was opened from stays', async ({ page }) => {
    await boot(page, 'preview=scopes&inc=manual');
    await openTab(page, 'home');
    await page.locator('[data-cmd="add-features"]').click();
    await page.getByTestId('add-scope-select-button').click();
    await page.getByTestId('add-scope-option-new').click();
    await expect(page.getByTestId('scope-picker')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByTestId('scope-picker')).toHaveCount(0);
    await expect(page.getByTestId('add-wizard')).toBeVisible();
  });
});
