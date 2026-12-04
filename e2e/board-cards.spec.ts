import { expect, test, type Page } from '@playwright/test';
import { PRISM_TOKENS, type ResolvedThemeMode } from '../ui/src/theme/tokens';

// The board and its ticket cards (design spec C3). The browser preview's `cards` scenario shows
// every card state at once: T01 and T02 done, T03 and T04 active, T05 waiting for usage, T06 waiting
// for approval, T07 stuck, T08 ready, T09 after T07, T10 asking to run a command.

const SHOTS = process.env.PRISM_SHOTS_DIR;

async function open(page: Page, scenario = 'cards', width = 1280) {
  await page.setViewportSize({ width, height: 800 });
  await page.goto(`/?preview=${scenario}`);
  await expect(page.getByTestId('view-kanban')).toBeVisible();
  await expect(page.getByTestId('kanban-card-T01')).toBeVisible();
}

async function setMode(page: Page, mode: ResolvedThemeMode) {
  const shell = page.getByTestId('facet-shell');
  if ((await shell.getAttribute('data-theme-mode')) !== mode) {
    await page.getByTestId('theme-toggle-btn').click();
  }
  await expect(shell).toHaveAttribute('data-theme-mode', mode);
}

function rgb(hex: string): string {
  const n = parseInt(hex.slice(1), 16);
  return `rgb(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255})`;
}

const STATES: { id: string; state: string; words: string | RegExp; column: string; edge: keyof PaletteKeys }[] = [
  { id: 'T01', state: 'done', words: 'Done', column: 'verified', edge: 'ok' },
  { id: 'T03', state: 'active', words: 'Running checks', column: 'in_qa', edge: 'running' },
  { id: 'T04', state: 'active', words: 'Writing code', column: 'in_progress', edge: 'running' },
  { id: 'T05', state: 'usage', words: 'Waiting for usage', column: 'queued', edge: 'usage' },
  { id: 'T06', state: 'needs', words: 'Needs you: wants your approval', column: 'awaiting_human', edge: 'needsYou' },
  { id: 'T07', state: 'failed', words: /^Stuck: /, column: 'awaiting_human', edge: 'error' },
  { id: 'T08', state: 'idle', words: '', column: 'queued', edge: 'none' },
  { id: 'T09', state: 'idle', words: '', column: 'queued', edge: 'none' },
  { id: 'T10', state: 'needs', words: 'Needs you: wants to run a command', column: 'awaiting_human', edge: 'needsYou' },
];
type PaletteKeys = { ok: 1; running: 1; usage: 1; needsYou: 1; error: 1; none: 1 };

for (const mode of ['light', 'dark'] as ResolvedThemeMode[]) {
  test.describe(`${mode} theme`, () => {
    test(`every card state shows its words, icon, colour edge and column`, async ({ page }) => {
      await open(page);
      await setMode(page, mode);
      const t = PRISM_TOKENS[mode];
      for (const c of STATES) {
        const card = page.getByTestId(`kanban-card-${c.id}`);
        await expect(card, c.id).toHaveAttribute('data-state', c.state);
        await expect(page.getByTestId(`kanban-column-${c.column}`)).toContainText(c.id);
        if (c.words !== '') await expect(page.getByTestId(`card-step-${c.id}`)).toHaveText(c.words);
        const edge = c.edge === 'none' ? t.border.strong : t.status[c.edge as keyof typeof t.status].solid;
        await expect(card).toHaveCSS('border-left-color', rgb(edge));
        // The card reads as one sentence to a screen reader.
        await expect(card).toHaveAttribute('aria-label', new RegExp(`^${c.id}, `));
        await expect(card).toHaveAttribute('role', 'group');
      }

      // Active: the activity mark, step dots and an elapsed chip (about 3 minutes in).
      await expect(page.getByTestId('kanban-card-T04').getByTestId('activity-mark')).toBeVisible();
      await expect(page.getByTestId('card-dots-T04').locator('[data-dot]')).toHaveCount(2); // one dot per step of the project's flow
      await expect(page.getByTestId('card-dots-T04').locator('[data-dot="current"]')).toHaveCount(1);
      await expect(page.getByTestId('card-elapsed-T04')).toHaveText(/3 min|4 min/);
      // Idle: Ready, or After another ticket; no activity mark.
      await expect(page.getByTestId('card-idle-T08')).toHaveText('Ready');
      await expect(page.getByTestId('card-idle-T09')).toHaveText('After T07');
      await expect(page.getByTestId('kanban-card-T08').getByTestId('activity-mark')).toHaveCount(0);
      // Waiting for usage: the resume time chip.
      await expect(page.getByTestId('kanban-usage-wait-T05')).toContainText('resumes');
      // Needs you and stuck offer "Answer"; done and active do not.
      await expect(page.getByTestId('card-answer-T06')).toBeVisible();
      await expect(page.getByTestId('card-answer-T07')).toBeVisible();
      await expect(page.getByTestId('card-answer-T04')).toHaveCount(0);
      // Done is compact: no chips.
      await expect(page.getByTestId('model-badge-T01')).toHaveCount(0);
      // Model chip: friendly name, exact id and tool in the tooltip.
      await expect(page.getByTestId('model-badge-T08')).toHaveText('Haiku 5.5');
      await page.getByTestId('model-badge-T08').hover();
      await expect(page.getByRole('tooltip').filter({ hasText: 'claude-haiku-5-5 · via Claude Code' })).toBeVisible();
      // "Blocked" is never a word on the board.
      await expect(page.getByTestId('view-kanban')).not.toContainText(/blocked/i);
      await expect(page.getByTestId('kanban-column-blocked')).toHaveCount(0);

      if (SHOTS) await page.screenshot({ path: `${SHOTS}/board-${mode}.png` });
    });
  });
}

test('paused run: in-flight tickets say where they paused', async ({ page }) => {
  await open(page, 'cardspaused');
  const card = page.getByTestId('kanban-card-T04');
  await expect(card).toHaveAttribute('data-state', 'paused');
  await expect(page.getByTestId('card-step-T04')).toHaveText('Paused at: writing code');
  await expect(card.getByTestId('activity-mark')).toHaveCount(0);
});

test('selection draws a 2px accent outline and opens details', async ({ page }) => {
  await open(page);
  const t = PRISM_TOKENS.dark;
  await page.getByTestId('kanban-card-T04').click();
  await expect(page.getByTestId('kanban-card-T04')).toHaveAttribute('aria-current', 'true');
  await expect(page.getByTestId('kanban-card-T04')).toHaveCSS('outline-width', '2px');
  await expect(page.getByTestId('kanban-card-T04')).toHaveCSS('outline-color', rgb(t.accent.fg));
  await expect(page.getByTestId('facet-inspector')).toBeVisible();
});

test('the activity mark stands still when the person asks for less motion', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await open(page);
  const name = await page
    .getByTestId('kanban-card-T04')
    .getByTestId('activity-mark')
    .locator('i')
    .first()
    .evaluate((e) => getComputedStyle(e).animationName);
  expect(name).toBe('none');
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  const moving = await page
    .getByTestId('kanban-card-T04')
    .getByTestId('activity-mark')
    .locator('i')
    .first()
    .evaluate((e) => getComputedStyle(e).animationName);
  expect(moving).not.toBe('none');
});

test('empty columns collapse to a narrow strip and the others share the width', async ({ page }) => {
  await open(page, 'finished');
  // Everything is done: four columns are empty strips, Done holds the cards.
  for (const id of ['queued', 'in_progress', 'awaiting_human', 'in_qa']) {
    const col = page.getByTestId(`kanban-column-${id}`);
    await expect(col).toHaveAttribute('data-empty', 'true');
    const box = await col.boundingBox();
    expect(box!.width).toBeLessThanOrEqual(46);
    await expect(page.getByTestId(`kanban-column-count-${id}`)).toHaveText('0');
  }
  const done = await page.getByTestId('kanban-column-verified').boundingBox();
  expect(done!.width).toBeGreaterThan(400);

  // With one ticket, the "Waiting for you" column opens again.
  await open(page);
  for (const id of ['queued', 'in_progress', 'awaiting_human', 'in_qa', 'verified']) {
    await expect(page.getByTestId(`kanban-column-${id}`)).toHaveAttribute('data-empty', 'false');
  }
});

for (const width of [1100, 1280]) {
  test(`all five columns fit without horizontal clipping at ${width}px with the project panel open`, async ({ page }) => {
    await open(page, 'cards', width);
    const overflow = await page.evaluate(() => ({
      page: document.documentElement.scrollWidth - window.innerWidth,
      columns: (() => {
        const el = document.querySelector('[data-testid="kanban-columns"]') as HTMLElement;
        return el.scrollWidth - el.clientWidth;
      })(),
    }));
    expect(overflow.page).toBeLessThanOrEqual(0);
    expect(overflow.columns).toBeLessThanOrEqual(0);
    for (const id of ['queued', 'in_progress', 'awaiting_human', 'in_qa', 'verified']) {
      const box = await page.getByTestId(`kanban-column-${id}`).boundingBox();
      expect(box!.width, id).toBeGreaterThanOrEqual(160);
      expect(box!.x + box!.width, id).toBeLessThanOrEqual(width + 1);
    }
    // No card text is cut off inside its card.
    const clipped = await page.evaluate(() =>
      [...document.querySelectorAll('[data-testid^="kanban-card-T"]')]
        .filter((c) => c.scrollWidth > c.clientWidth + 1)
        .map((c) => c.getAttribute('data-testid')),
    );
    expect(clipped).toEqual([]);
    if (SHOTS && width === 1100) await page.screenshot({ path: `${SHOTS}/board-1100.png` });
  });
}

test.describe('card menu', () => {
  test('the visible "…" button opens the menu with every action; Escape returns focus to it', async ({ page }) => {
    await open(page);
    const button = page.getByTestId('kanban-card-menu-T04');
    await expect(button).toBeVisible();
    await button.click();
    const menu = page.getByRole('menu');
    await expect(menu).toBeVisible();
    await expect(page.getByTestId('card-menu-details')).toHaveText('Open details');
    await expect(page.getByTestId('kanban-context-queue-feedback')).toHaveText('Add a note for the planner…');
    await expect(page.getByTestId('card-menu-activity')).toHaveText('Show in Activity');
    // "Change who builds it" is a desktop-only command (the preview cannot assign).
    await expect(page.getByTestId('card-menu-model')).toHaveCount(0);
    // Opening the menu does not select the card.
    await expect(page.getByTestId('kanban-card-T04')).not.toHaveAttribute('aria-current', 'true');
    await page.keyboard.press('Escape');
    await expect(menu).toHaveCount(0);
    await expect(button).toBeFocused();
  });

  test('by keyboard: Shift+F10 on a focused card, arrows, Enter', async ({ page }) => {
    await open(page);
    await page.getByTestId('kanban-card-T08').focus();
    await page.keyboard.press('Shift+F10');
    await expect(page.getByRole('menu')).toBeVisible();
    await expect(page.getByTestId('card-menu-details')).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(page.getByTestId('kanban-context-queue-feedback')).toBeFocused();
    await page.keyboard.press('Enter');
    await page.getByTestId('kanban-feedback-input').fill('Remember the zoom level too.');
    await page.getByTestId('kanban-feedback-submit').click();
    await expect(page.getByTestId('facet-inspector')).toBeVisible();
    await expect(page.getByTestId('inspector-planning-chat')).toContainText('Remember the zoom level too.');
  });

  test('right-click still opens it, and Open details selects the ticket', async ({ page }) => {
    await open(page);
    await page.getByTestId('kanban-card-T08').click({ button: 'right' });
    await page.getByTestId('card-menu-details').click();
    await expect(page.getByTestId('kanban-card-T08')).toHaveAttribute('aria-current', 'true');
    await expect(page.getByTestId('facet-inspector')).toBeVisible();
  });

  test('Show in Activity opens Activity filtered to the ticket', async ({ page }) => {
    await open(page);
    await page.getByTestId('kanban-card-menu-T04').click();
    await page.getByTestId('card-menu-activity').click();
    await expect(page.getByTestId('board-filter-subject')).toHaveValue('T04');
  });

  test('queued notes can be sent from the menu, and the board header has no feedback controls', async ({ page }) => {
    await open(page, 'phase4');
    await expect(page.getByTestId('kanban-send-all-feedback-btn')).toHaveCount(0);
    await expect(page.getByTestId('view-kanban')).not.toContainText('Right-click');
    await expect(page.getByTestId('view-kanban')).not.toContainText('Vertical Slice Kanban');
    await page.getByTestId('kanban-card-menu-T05').click();
    await expect(page.getByTestId('card-menu-send-notes')).toContainText('Send notes (1)');
    await page.getByTestId('card-menu-send-notes').click();
    await expect(page.getByTestId('kanban-feedback-dispatch-banner')).toBeVisible();
  });

  test('"Answer" on a card that needs you opens the Needs-you panel at its request', async ({ page }) => {
    await open(page);
    await page.getByTestId('card-answer-T10').click();
    await expect(page.getByTestId('needs-panel')).toBeVisible();
    await expect(page.getByTestId('run-status-needs-T10')).toHaveAttribute('data-highlighted', 'true');
  });
});
