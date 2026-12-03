import { expect, test } from '@playwright/test';
import { PRISM_TOKENS, type ResolvedThemeMode } from '../ui/src/theme/tokens';

function rgb(hex: string): string {
  const n = parseInt(hex.slice(1), 16);
  return `rgb(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255})`;
}

for (const mode of ['dark', 'light'] as ResolvedThemeMode[]) {
  test(`shell, dialog and menu use the ${mode} tokens and no text is under 12px`, async ({ page }) => {
    const t = PRISM_TOKENS[mode];
    await page.goto('/?preview=phase4');
    const shell = page.getByTestId('facet-shell');
    await expect(shell).toBeVisible();
    if (mode === 'light') await page.getByTestId('theme-toggle-btn').click();
    await expect(shell).toHaveAttribute('data-theme-mode', mode);

    await expect(shell).toHaveCSS('background-color', rgb(t.surface.app));
    await expect(shell).toHaveCSS('color', rgb(t.text.primary));

    // Token CSS variables are written for code that cannot reach the theme object.
    const okFg = await page.evaluate(() =>
      getComputedStyle(document.documentElement).getPropertyValue('--prism-status-ok-fg').trim(),
    );
    expect(okFg.toLowerCase()).toBe(t.status.ok.fg.toLowerCase());

    // A menu (the card context menu).
    await page.getByTestId('kanban-card-T05').click({ button: 'right' });
    const menu = page.locator('.MuiMenu-paper');
    await expect(menu).toBeVisible();
    await expect(menu).toHaveCSS('background-color', rgb(t.surface.raised));
    await expect(menu).toHaveCSS('border-top-left-radius', `${t.radius.panel}px`);
    await page.keyboard.press('Escape');
    await expect(menu).toHaveCount(0);

    // No visible text under 12px in the main window.
    const small = await page.evaluate(() => {
      const bad: string[] = [];
      const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
      for (let n = walker.nextNode(); n; n = walker.nextNode()) {
        const text = n.textContent?.trim();
        const el = n.parentElement;
        if (!text || !el) continue;
        const r = el.getBoundingClientRect();
        if (r.width === 0 || r.height === 0) continue;
        // The title bar is deleted in batch 1b (still on the style allow-list).
        if (el.closest('[data-testid="facet-title-bar"]')) continue;
        const size = parseFloat(getComputedStyle(el).fontSize);
        if (size < 12) bad.push(`${size}px: ${text.slice(0, 40)}`);
      }
      return bad;
    });
    expect(small).toEqual([]);

    // A dialog.
    await page.keyboard.press('Control+k');
    await page.getByTestId('command-palette-input').fill('Setup Wizard');
    await page.keyboard.press('Enter');
    const wizard = page.getByTestId('setup-wizard-modal');
    await expect(wizard).toBeVisible();
    await expect(wizard).toHaveCSS('background-color', rgb(t.surface.paper));
    await expect(wizard).toHaveCSS('border-top-left-radius', `${t.radius.dialog}px`);
  });
}
