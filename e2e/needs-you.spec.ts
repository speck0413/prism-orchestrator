import { gotoSection } from './settings-nav';
import { expect, test, type Page } from '@playwright/test';
import { openTab } from './ribbon-nav';

// The Needs-you panel: one card per kind of request, each with the actions the old details strip
// and the inspector had, five ways to open it, and a panel that closes when the list is empty.
// The browser preview's `?preview=needs` scenario holds one request of every kind.

async function open(page: Page, scenario: string) {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(`/?preview=${scenario}`);
  await expect(page.getByTestId('facet-shell')).toBeVisible();
  await expect(page.getByTestId('run-header')).toBeVisible();
}

const panel = (page: Page) => page.getByTestId('needs-panel');

test.describe('Needs-you panel cards', () => {
  test('every kind of request has its own card, with its question and actions', async ({ page }) => {
    await open(page, 'needs');
    await expect(page.getByTestId('run-state-word')).toHaveText('Waiting for you');
    await page.getByTestId('run-primary').getByRole('button').click();
    await expect(panel(page)).toBeVisible();
    await expect(page.getByTestId('needs-title')).toHaveText('Needs you (7)');
    await expect(panel(page)).toContainText('The build keeps going on everything else while these wait');

    const kinds = await panel(page).locator('[data-request-kind]').evaluateAll((els) =>
      els.map((e) => (e as HTMLElement).dataset.requestKind).sort(),
    );
    expect(kinds).toEqual(
      ['approval', 'decision', 'environment', 'milestone', 'permission', 'stuck', 'your-turn'].sort(),
    );

    // Permission: the command, Allow, Allow everything.
    const permission = page.getByTestId('run-status-needs-T09');
    await expect(permission).toContainText('Permission');
    await expect(permission).toContainText('wants to run a command');
    await expect(permission.getByTestId('needs-command-needs:T09')).toHaveText('cargo test --quiet');
    await expect(page.getByTestId('run-status-allow-T09')).toContainText('Allow cargo test --quiet');
    await expect(page.getByTestId('run-status-allow-everything-T09')).toBeVisible();
    await expect(page.getByTestId('run-status-open-T09')).toBeVisible();

    // Approval: Approve and Send back with a note.
    const gate = page.getByTestId('run-status-waiting-T03');
    await expect(gate).toContainText('Your approval');
    await expect(gate).toContainText('is ready for your approval');
    await expect(page.getByTestId('needs-gate-approve-T03')).toBeVisible();
    await expect(page.getByTestId('needs-gate-reject-T03')).toBeVisible();

    // Your turn: no buttons but Open.
    const turn = page.getByTestId('run-status-waiting-T08');
    await expect(turn).toContainText('Your turn to build');
    await expect(page.getByTestId('run-status-open-T08')).toBeVisible();
    await expect(turn.getByRole('button')).toHaveCount(1);

    // Stuck, decision, environment: a note and Unblock and retry.
    for (const [id, label, text] of [
      ['T07', 'Stuck', 'could not pass its checks'],
      ['T05', 'Your decision', 'Which database should the notes use?'],
      ['T06', 'Needs your help', 'Tesseract is not installed'],
    ]) {
      const card = page.getByTestId(`run-status-needs-${id}`);
      await expect(card).toContainText(label);
      await expect(card).toContainText(text);
      await expect(page.getByTestId(`run-status-note-${id}`)).toBeVisible();
      await expect(page.getByTestId(`run-status-resolve-${id}`)).toHaveText('Unblock and retry');
    }

    // Milestone: Check again.
    const milestone = page.getByTestId('run-status-needs-milestone:m2-navigation-search');
    await expect(milestone).toContainText('Milestone check');
    await expect(milestone).toContainText('did not pass its try-out');
    await expect(page.getByTestId('run-status-resolve-milestone:m2-navigation-search')).toHaveText('Check again');
  });

  test('answering shows a busy button and the card leaves', async ({ page }) => {
    await page.addInitScript(() => {
      (window as unknown as { __PRISM_PREVIEW_DELAY_MS: number }).__PRISM_PREVIEW_DELAY_MS = 400;
    });
    await open(page, 'needs');
    await page.getByTestId('ribbon-bell').click();
    await expect(page.getByTestId('needs-title')).toHaveText('Needs you (7)');

    // Allow the command: busy, then gone.
    const allow = page.getByTestId('run-status-allow-T09');
    await allow.click();
    await expect(allow).toHaveAttribute('data-busy', 'true');
    await expect(page.getByTestId('run-status-needs-T09')).toHaveCount(0);
    await expect(page.getByTestId('needs-title')).toHaveText('Needs you (6)');

    // Sending back needs a note, and says so inside the card.
    await page.getByTestId('needs-gate-reject-T03').click();
    await expect(page.getByTestId('needs-error-gate:T03')).toContainText('Say what should change');
    await page.getByTestId('needs-gate-note-T03').fill('Use the shared button.');
    await page.getByTestId('needs-gate-reject-T03').click();
    await expect(page.getByTestId('run-status-waiting-T03')).toHaveCount(0);

    // Stuck, decision, environment and the milestone each go with a note.
    await page.getByTestId('run-status-note-T07').fill('Split on any whitespace.');
    await page.getByTestId('run-status-resolve-T07').click();
    await expect(page.getByTestId('run-status-needs-T07')).toHaveCount(0);
    await page.getByTestId('run-status-resolve-T05').click();
    await expect(page.getByTestId('run-status-needs-T05')).toHaveCount(0);
    await page.getByTestId('run-status-resolve-T06').click();
    await expect(page.getByTestId('run-status-needs-T06')).toHaveCount(0);
    await page.getByTestId('run-status-resolve-milestone:m2-navigation-search').click();
    await expect(page.getByTestId('run-status-needs-milestone:m2-navigation-search')).toHaveCount(0);

    // One is left (your own turn to build); it is answered by opening the ticket.
    await expect(page.getByTestId('needs-title')).toHaveText('Needs you (1)');
    await expect(page.getByTestId('status-needs-you')).toHaveText('1 needs you');
    await expect(page.getByTestId('run-status-waiting-T08')).toBeVisible();
  });

  test('a ticket that is the person\'s turn leaves the list when it is built, and the empty list closes the panel', async ({ page }) => {
    await open(page, 'permission');
    await page.getByTestId('run-primary').getByRole('button').click();
    await expect(panel(page)).toBeVisible();
    await page.getByTestId('run-status-allow-T05').click();
    await expect(panel(page)).toHaveCount(0);
    await expect(page.getByTestId('run-state-word')).not.toHaveText('Waiting for you');
    await expect(page.getByTestId('status-needs-you')).toHaveCount(0);
  });

  test('Approve at a gate moves the ticket on', async ({ page }) => {
    await open(page, 'needs');
    await page.getByTestId('ribbon-bell').click();
    await page.getByTestId('needs-gate-approve-T03').click();
    await expect(page.getByTestId('run-status-waiting-T03')).toHaveCount(0);
    await expect(page.getByTestId('needs-title')).toHaveText('Needs you (6)');
  });

  test('Allow everything releases the refused command too', async ({ page }) => {
    await open(page, 'permission');
    await page.getByTestId('ribbon-bell').click();
    await page.getByTestId('run-status-allow-everything-T05').click();
    await expect(panel(page)).toHaveCount(0);
  });
});

test.describe('Needs-you panel entry points', () => {
  test('the header, the bell, Home > Requests and the status bar all open it', async ({ page }) => {
    await open(page, 'needs');
    await expect(panel(page)).toHaveCount(0);

    await page.getByTestId('run-primary').getByRole('button').click();
    await expect(panel(page)).toBeVisible();
    await page.getByTestId('needs-close').click();
    await expect(panel(page)).toHaveCount(0);

    await page.getByTestId('ribbon-bell').click();
    await expect(panel(page)).toBeVisible();
    await page.getByTestId('needs-close').click();

    await openTab(page, 'home');
    await page.getByTestId('ribbon-needs-you').click();
    await expect(panel(page)).toBeVisible();
    await page.getByTestId('needs-close').click();

    await expect(page.getByTestId('status-needs-you')).toHaveText('7 need you');
    await page.getByTestId('status-needs-you').click();
    await expect(panel(page)).toBeVisible();
  });

  test('the bell works from Settings and the status bar count is gone when nothing waits', async ({ page }) => {
    await open(page, 'permission');
    await expect(page.getByTestId('status-needs-you')).toHaveText('1 needs you');
    await openTab(page, 'settings');
    await expect(page.getByTestId('settings-view')).toBeVisible();
    await page.getByTestId('ribbon-bell').click();
    await expect(page.getByTestId('settings-view')).toHaveCount(0);
    await expect(panel(page)).toBeVisible();

    await open(page, 'building');
    await expect(page.getByTestId('status-needs-you')).toHaveCount(0);
  });

  test('a card\'s Answer opens the panel, scrolls to its request and marks it', async ({ page }) => {
    await open(page, 'needs');
    await page.getByTestId('card-answer-T07').click();
    await expect(panel(page)).toBeVisible();
    const card = page.getByTestId('run-status-needs-T07');
    await expect(card).toHaveAttribute('data-highlighted', 'true');
    await expect(card).toBeInViewport();
    // The mark fades; the panel stays.
    await expect(card).not.toHaveAttribute('data-highlighted', 'true', { timeout: 6000 });
    await expect(panel(page)).toBeVisible();

    // "Open T07" leaves the panel and shows the ticket's own details.
    await page.getByTestId('run-status-open-T07').click();
    await expect(panel(page)).toHaveCount(0);
    await expect(page.getByTestId('facet-inspector')).toBeVisible();
  });
});

test.describe('Spending requests and waits', () => {
  test('a reached spending cap and a budget request are cards with their own actions', async ({ page }) => {
    await open(page, 'spendcap');
    await page.getByTestId('run-primary').getByRole('button').click();
    await expect(page.getByTestId('run-spend-cap')).toContainText('Spending');
    await expect(page.getByTestId('run-spend-cap')).toContainText('reached its spending cap');
    await expect(page.getByTestId('run-spend-cap')).toContainText('10.40');
    await page.getByTestId('run-spend-cap-raise').click();
    await expect(page.getByTestId('run-spend-cap-raised')).toContainText('Cap raised to');

    const request = page.getByTestId('budget-request-BR-1');
    await expect(request).toContainText('implement asks for a cap of $30');
    await expect(request).toContainText('Nothing changes until you approve');
    await page.getByTestId('budget-request-amount-BR-1').fill('80');
    await page.getByTestId('budget-request-approve-BR-1').click();
    await expect(request).toHaveCount(0);
    await page.getByTestId('run-spend-cap-change').click();
    await expect(page.getByTestId('settings-view')).toBeVisible();
  });

  test('a budget request can be declined', async ({ page }) => {
    await open(page, 'spendcap');
    await page.getByTestId('ribbon-bell').click();
    await page.getByTestId('budget-request-decline-BR-1').click();
    await expect(page.getByTestId('budget-request-BR-1')).toHaveCount(0);
  });

  test('usage waits and planner work are disclosures, not requests', async ({ page }) => {
    await open(page, 'phase4');
    await page.getByTestId('ribbon-bell').click();
    await expect(page.locator('[data-request-kind]')).toHaveCount(1);
    await expect(page.getByTestId('run-status-usage-claude')).toHaveCount(0);
    await page.getByTestId('needs-usage-toggle').click();
    await expect(page.getByTestId('run-status-usage-claude')).toContainText('resumes at');
    await page.getByTestId('needs-planner-toggle').click();
    await expect(page.getByTestId('run-status-planner-T07')).toBeVisible();
  });
});

test.describe('Attention while the window is in the background', () => {
  async function arm(page: Page, focused: boolean) {
    await page.addInitScript((f) => {
      const w = window as unknown as Record<string, unknown>;
      w.__PRISM_PREVIEW_POLL_MS = 150;
      w.__PRISM_PREVIEW_FOCUSED = f;
    }, focused);
    await open(page, 'building');
  }
  const addRequest = (page: Page) =>
    page.evaluate(() => {
      (window as unknown as { __PRISM_PREVIEW_ADD_REQUEST?: () => void }).__PRISM_PREVIEW_ADD_REQUEST?.();
    });
  const alerts = (page: Page) =>
    page.evaluate(
      () => (window as unknown as { __PRISM_PREVIEW_ALERTS?: { title: string }[] }).__PRISM_PREVIEW_ALERTS ?? [],
    );

  test('a new request raises one alert when the window is not focused', async ({ page }) => {
    await arm(page, false);
    await addRequest(page);
    await expect(page.getByTestId('run-state-word')).toHaveText('Waiting for you');
    await expect.poll(async () => (await alerts(page)).length).toBe(1);
    expect((await alerts(page))[0].title).toBe('PRISM needs you');
  });

  test('nothing is raised while the window is focused', async ({ page }) => {
    await arm(page, true);
    await addRequest(page);
    await expect(page.getByTestId('run-state-word')).toHaveText('Waiting for you');
    await page.waitForTimeout(600);
    expect(await alerts(page)).toHaveLength(0);
  });

  test('the Settings switch turns the alerts off', async ({ page }) => {
    await arm(page, false);
    await openTab(page, 'settings');
    await gotoSection(page, 'window');
    const toggle = page.getByTestId('settings-attention-alerts');
    await expect(toggle).toBeChecked();
    await toggle.uncheck();
    await expect(toggle).not.toBeChecked();
    await page.getByTestId('settings-save-all-btn').click();
    await expect(page.getByTestId('settings-saved-badge')).toBeVisible();
    await addRequest(page);
    await page.waitForTimeout(600);
    expect(await alerts(page)).toHaveLength(0);
  });
});

test.describe('A ticket that needs files outside its scope', () => {
  test('shows what it asks for, and Widen the scope answers 1', async ({ page }) => {
    await open(page, 'scopenarrow');
    await page.getByTestId('ribbon-bell').click();
    const card = page.getByTestId('run-status-needs-T05');
    await expect(card).toHaveAttribute('data-request-kind', 'scope');
    await expect(card).toContainText('Scope too narrow');
    await expect(card).toContainText('needs files outside its scope');
    await expect(card).toContainText('fs/ext4, include/net/tcp.h');
    await expect(card).toContainText('It asks to change');
    await expect(page.getByTestId('scope-widen-T05')).toHaveText('Widen the scope');
    await expect(page.getByTestId('scope-narrow-T05')).toHaveText('Keep it narrow');
    await page.getByTestId('scope-widen-T05').click();
    await expect(card).toHaveCount(0);
    const answer = await page.evaluate(
      () => (window as unknown as { __PRISM_LAST_RESOLVE?: { ticketId: string; note: string } }).__PRISM_LAST_RESOLVE,
    );
    expect(answer).toEqual({ ticketId: 'T05', note: '1' });
  });

  test('Keep it narrow sends 2 and the note for the agent', async ({ page }) => {
    await open(page, 'scopenarrow');
    await page.getByTestId('ribbon-bell').click();
    await page.getByTestId('scope-note-T05').fill('Use the usb helper.');
    await page.getByTestId('scope-narrow-T05').click();
    await expect(page.getByTestId('run-status-needs-T05')).toHaveCount(0);
    const answer = await page.evaluate(
      () => (window as unknown as { __PRISM_LAST_RESOLVE?: { ticketId: string; note: string } }).__PRISM_LAST_RESOLVE,
    );
    expect(answer).toEqual({ ticketId: 'T05', note: '2 Use the usb helper.' });
  });
});
