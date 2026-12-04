import { expect, test } from '@playwright/test';

// What each ticket cost, summed by PRISM from its dispatches: on a Done card and in Details.
// The `cards` preview with `&cost=1` gives T01 (done) $0.41 and T04 (active) $0.13.

async function open(page: import('@playwright/test').Page, query: string) {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(`/?preview=cards${query}`);
  await expect(page.getByTestId('view-kanban')).toBeVisible();
  await expect(page.getByTestId('kanban-card-T01')).toBeVisible();
}

test.describe('Cost per ticket', () => {
  test('a Done card shows what the ticket cost', async ({ page }) => {
    await open(page, '&cost=1');
    await expect(page.getByTestId('card-step-T01')).toHaveText('Done · $0.41');
    // A ticket that is not done does not carry the cost on its card.
    await expect(page.getByTestId('card-step-T04')).toHaveText('Writing code');
  });

  test('a Done card without a reported cost still just says Done', async ({ page }) => {
    await open(page, '');
    await expect(page.getByTestId('card-step-T01')).toHaveText('Done');
  });

  test('Details, under "Cost so far", gives the ticket total', async ({ page }) => {
    await open(page, '&cost=1');
    await page.getByTestId('kanban-card-T04').click();
    await expect(page.getByTestId('inspector-ticket-id')).toHaveText('T04');
    await expect(page.getByTestId('inspector-cost')).toContainText('$0.13');
    await page.getByTestId('kanban-card-T01').click();
    await expect(page.getByTestId('inspector-ticket-id')).toHaveText('T01');
    await expect(page.getByTestId('inspector-cost')).toContainText('$0.41');
  });
});
