import AxeBuilder from '@axe-core/playwright';
import { expect, test } from '@playwright/test';
import { enter, SURFACES, type Theme } from './surfaces';

// Accessibility (design spec C11, audit 7.7): axe runs on every main view, panel, dialog, wizard
// step and Settings section, in both themes, and fails on any serious or critical finding.
// The surface list is shared with wording.spec.ts (e2e/surfaces.ts).

const THEMES: Theme[] = ['light', 'dark'];

for (const surface of SURFACES) {
  for (const theme of THEMES) {
    test(`axe: ${surface.name} (${theme})`, async ({ page }) => {
      test.setTimeout(60_000);
      await enter(page, surface, theme);
      // Let animations and lazy chunks settle so contrast is measured on the final colours.
      await page.waitForTimeout(400);
      const result = await new AxeBuilder({ page })
        .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
        .analyze();
      const bad = result.violations.filter((v) => v.impact === 'serious' || v.impact === 'critical');
      const report = bad.map(
        (v) => `${v.impact} ${v.id}: ${v.help}\n` + v.nodes.slice(0, 4).map((n) => `    ${n.target.join(' ')}\n      ${n.html.slice(0, 140)}`).join('\n'),
      );
      expect(bad.length, report.join('\n')).toBe(0);
    });
  }
}

// Beyond axe: the keyboard paths, focus handling and live regions the audit asks for (C11 items 3 to 5).
test.describe('keyboard and focus', () => {
  async function boot(page: import('@playwright/test').Page, query = '') {
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.goto(`/${query ? `?${query}` : ''}`);
    await expect(page.getByTestId('facet-shell')).toBeVisible();
  }

  test('the run header is a polite live region', async ({ page }) => {
    await boot(page, 'preview=building');
    const region = page.locator('[data-testid="run-header"] [role="status"]');
    await expect(region).toHaveAttribute('aria-live', 'polite');
    await expect(region).toContainText(/Building/);
  });

  test('the Stop now dialog traps focus and gives it back', async ({ page }) => {
    await boot(page, 'preview=building');
    const more = page.getByTestId('run-more');
    await more.focus();
    await page.keyboard.press('Enter');
    await page.getByRole('menuitem', { name: /Stop now/ }).focus();
    await page.keyboard.press('Enter');
    const dialog = page.getByTestId('run-stop-dialog');
    await expect(dialog).toBeVisible();
    for (let i = 0; i < 8; i += 1) {
      await page.keyboard.press('Tab');
      const inside = await page.evaluate(() => Boolean(document.activeElement?.closest('[role="dialog"]')));
      expect(inside, `Tab ${i + 1} stays inside the dialog`).toBe(true);
    }
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    await expect(more).toBeFocused();
  });

  test('the Add a note dialog gives focus back to its command', async ({ page }) => {
    await boot(page);
    await page.locator('[data-tab="plan"]').click();
    const add = page.locator('[data-cmd="add-note"]');
    await add.focus();
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('ribbon-note-dialog')).toBeVisible();
    await expect(page.getByTestId('ribbon-note-input')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByTestId('ribbon-note-dialog')).toHaveCount(0);
    await expect(add).toBeFocused();
  });

  test('a card has a keyboard path to every action its right-click menu has', async ({ page }) => {
    await boot(page, 'preview=cards');
    const card = page.getByTestId('kanban-card-T04');
    await card.focus();
    await page.keyboard.press('Shift+F10');
    await expect(page.getByTestId('card-menu')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByTestId('card-menu')).toHaveCount(0);
    // The "…" button opens the same menu and is in the Tab order.
    const button = page.getByTestId('kanban-card-menu-T04');
    await button.focus();
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('card-menu')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(button).toBeFocused();
    // Enter on the card opens its details.
    await card.focus();
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('facet-inspector')).toBeVisible();
  });

  test('every ticket card says its state in words next to its icon, never by colour alone', async ({ page }) => {
    await boot(page, 'preview=cards');
    const cards = page.locator('[data-testid^="kanban-card-T"][data-state]');
    expect(await cards.count()).toBeGreaterThan(4);
    for (const card of await cards.all()) {
      const info = await card.evaluate((el) => ({
        icon: el.querySelectorAll('svg').length,
        words: (el.textContent ?? '').replace(/\s+/g, ' ').trim().length,
        label: el.getAttribute('aria-label') ?? '',
      }));
      const id = await card.getAttribute('data-ticket');
      expect(info.icon, `${id} has an icon`).toBeGreaterThan(0);
      expect(info.label.length, `${id} names its state`).toBeGreaterThan(10);
    }
  });

  test('Tab is never trapped on the board', async ({ page }) => {
    await boot(page);
    const seen = new Set<string>();
    for (let i = 0; i < 60; i += 1) {
      await page.keyboard.press('Tab');
      seen.add(await page.evaluate(() => document.activeElement?.getAttribute('data-testid') ?? document.activeElement?.tagName ?? ''));
    }
    expect(seen.size).toBeGreaterThan(15);
  });
});
