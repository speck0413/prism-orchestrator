import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { setTheme, type Theme } from './surfaces';

// The promotion card ("Promote T05 to claude-sonnet?", Approve / Decline) and the spiral card
// (Retry / Edit the ticket / Stop), each with the ticket's runs and an "Open log" link that opens
// the saved output in the app. `?preview=promotion` holds one of each.

async function openPanel(page: Page, theme: Theme = 'light') {
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto('/?preview=promotion');
  await expect(page.getByTestId('facet-shell')).toBeVisible();
  await setTheme(page, theme);
  await page.getByTestId('run-primary').getByRole('button').click();
  await expect(page.getByTestId('needs-panel')).toBeVisible();
}

const lastResolve = (page: Page) =>
  page.evaluate(() => (window as unknown as { __PRISM_LAST_RESOLVE?: { ticketId: string; note: string } }).__PRISM_LAST_RESOLVE);

test.describe('Promotion and spiral cards', () => {
  test('the promotion card asks first, lists the runs and answers with Approve', async ({ page }) => {
    await openPanel(page);
    const card = page.getByTestId('run-status-needs-T05');
    await expect(card).toHaveAttribute('data-request-kind', 'promotion');
    await expect(card).toContainText('Stronger model');
    await expect(card.getByTestId('needs-question-needs:T05')).toContainText('Promote T05');
    await expect(card.getByTestId('needs-question-needs:T05')).toContainText('to claude-sonnet?');
    await expect(card).toContainText('the agent reports the same failure as last time');
    await expect(card).toContainText('estimated at $0.42');
    await expect(card.getByTestId('needs-runs-T05-row')).toHaveCount(3);
    await expect(card.getByTestId('needs-runs-T05-row').nth(1)).toContainText('failed: npm test (exit 1)');
    // Only runs with a saved log have the link.
    await expect(card.getByRole('button', { name: /^Open log: / })).toHaveCount(2);
    await expect(page.getByTestId('promotion-decline-T05')).toHaveText('Decline');

    await page.getByTestId('promotion-approve-T05').click();
    await expect(card).toBeHidden();
    expect(await lastResolve(page)).toEqual({ ticketId: 'T05', note: 'approve' });
  });

  test('Decline answers the card too', async ({ page }) => {
    await openPanel(page);
    await page.getByTestId('promotion-decline-T05').click();
    await expect(page.getByTestId('run-status-needs-T05')).toBeHidden();
    expect(await lastResolve(page)).toEqual({ ticketId: 'T05', note: 'decline' });
  });

  test('Open log opens the saved agent output in the app', async ({ page }) => {
    await openPanel(page);
    await page.getByTestId('needs-runs-T05-open-0').click();
    await expect(page.getByTestId('file-tab-.prism/state/logs/T05/implement-1-agent.log')).toBeVisible();
    await expect(page.getByTestId('monaco-code-editor-view')).toBeVisible({ timeout: 20_000 });
    await expect(page.getByTestId('monaco-code-editor-view')).toContainText('Implemented the search index.');
  });

  test('the spiral card lists the failures and offers Retry, Edit the ticket and Stop', async ({ page }) => {
    await openPanel(page);
    const card = page.getByTestId('run-status-needs-T06');
    await expect(card).toHaveAttribute('data-request-kind', 'spiral');
    await expect(card).toContainText('Keeps failing');
    await expect(card).toContainText('failed the same step again and again');
    await expect(card).toContainText("'Gate' failed 3 times in a row");
    await expect(card.getByTestId('needs-runs-T06-row')).toHaveCount(6);
    await expect(page.getByTestId('spiral-retry-T06')).toHaveText('Retry');
    await expect(page.getByTestId('spiral-stop-T06')).toHaveText('Stop and take it over');

    // Edit the ticket opens its Details, which lists the runs too.
    await page.getByTestId('spiral-edit-T06').click();
    await expect(page.getByTestId('facet-inspector')).toBeVisible();
    await expect(page.getByTestId('inspector-runs')).toContainText('Runs (6)');
    await expect(page.getByTestId('inspector-runs-list-row')).toHaveCount(6);
    await expect(page.getByTestId('spiral-retry-T06')).toBeVisible();
    await expect(page.getByTestId('spiral-edit-T06')).toHaveCount(0);
  });

  test('Retry sends the note; Stop hands the ticket over', async ({ page }) => {
    await openPanel(page);
    await page.getByTestId('spiral-note-T06').fill('Look at the tokenizer.');
    await page.getByTestId('spiral-retry-T06').click();
    await expect(page.getByTestId('run-status-needs-T06')).toBeHidden();
    expect(await lastResolve(page)).toEqual({ ticketId: 'T06', note: 'Look at the tokenizer.' });

    await openPanel(page);
    await page.getByTestId('spiral-stop-T06').click();
    await expect(page.getByTestId('run-status-needs-T06')).toBeHidden();
    expect(await lastResolve(page)).toEqual({ ticketId: 'T06', note: 'stop' });
  });

  for (const theme of ['light', 'dark'] as Theme[]) {
    test(`axe: the cards (${theme})`, async ({ page }) => {
      await openPanel(page, theme);
      await expect(page.getByTestId('needs-runs-T06-row').first()).toBeVisible();
      await page.waitForTimeout(400);
      const result = await new AxeBuilder({ page })
        .include('[data-testid="needs-panel"]')
        .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
        .analyze();
      const bad = result.violations.filter((v) => v.impact === 'serious' || v.impact === 'critical');
      expect(bad.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(' ')).join(', ')}`)).toEqual([]);
    });
  }
});
