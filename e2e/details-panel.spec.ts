import { expect, test, type Page } from '@playwright/test';

// The Details panel (a ticket's right-hand panel) and the Project panel (Plan / Files), design
// spec batch 4. The `cards` preview shows every ticket state at once: T01 and T02 done, T03 and T04
// active, T05 waiting for usage, T06 waiting for approval, T07 stuck, T08 ready, T09 after T07,
// T10 asking to run a command. `&human=T08` hands T08 to the person.

async function open(page: Page, query = '', width = 1280) {
  await page.setViewportSize({ width, height: 800 });
  await page.goto(`/?preview=cards${query}`);
  await expect(page.getByTestId('view-kanban')).toBeVisible();
  await expect(page.getByTestId('kanban-card-T01')).toBeVisible();
}

async function pick(page: Page, id: string) {
  await page.getByTestId(`kanban-card-${id}`).click();
  await expect(page.getByTestId('facet-inspector')).toBeVisible();
  await expect(page.getByTestId('inspector-ticket-id')).toHaveText(id);
}

const STATES: { id: string; state: string; words: string | RegExp }[] = [
  { id: 'T01', state: 'done', words: 'Done' },
  { id: 'T04', state: 'active', words: 'Writing code' },
  { id: 'T05', state: 'usage', words: 'Waiting for usage' },
  { id: 'T06', state: 'needs', words: 'Needs you: wants your approval' },
  { id: 'T07', state: 'failed', words: /^Stuck: / },
  { id: 'T08', state: 'idle', words: 'Ready to start' },
  { id: 'T09', state: 'idle', words: /^Not started, after T07/ },
  { id: 'T10', state: 'needs', words: 'Needs you: wants to run a command' },
];

test.describe('Details panel', () => {
  for (const c of STATES) {
    test(`${c.id} says what is happening in words (${c.state})`, async ({ page }) => {
      await open(page);
      await pick(page, c.id);
      const status = page.getByTestId('inspector-status');
      await expect(status).toHaveAttribute('data-state', c.state);
      if (typeof c.words === 'string') await expect(status).toHaveText(c.words);
      else await expect(status).toHaveText(c.words);
      // No raw state ids in what a person reads by default.
      const visible = await page.getByTestId('facet-inspector').innerText();
      for (const id of ['in_progress', 'make_it_green', 'make_it_red', 'awaiting_human', 'in_qa', 'user_approval']) {
        expect(visible, id).not.toContain(id);
      }
    });
  }

  test('sections come in the order a person needs them, and the first is "What is happening now"', async ({ page }) => {
    await open(page);
    await pick(page, 'T04');
    const headings = page.getByTestId('facet-inspector').locator('h3');
    await expect(headings.first()).toHaveText('What is happening now');
    await expect(headings).toHaveText([
      'What is happening now',
      'Done when',
      'Who builds it',
      'Cost so far',
      /^Note for the planner/,
      /^Conversation/,
    ]);
    await expect(page.getByTestId('inspector-title')).toHaveText('Page thumbnail rail & jump-to-page navigation');
  });

  test('a ticket that needs you leads with its request card, above "What is happening now"', async ({ page }) => {
    await open(page);
    await pick(page, 'T06');
    const gate = page.getByTestId('inspector-gate');
    await expect(gate).toBeVisible();
    await expect(gate).toContainText('Your approval');
    await expect(page.getByTestId('inspector-gate-step')).toContainText('being reviewed');
    const gateBox = await gate.boundingBox();
    const nowBox = await page.getByTestId('inspector-now').boundingBox();
    expect(gateBox!.y).toBeLessThan(nowBox!.y);

    await pick(page, 'T10');
    const perm = page.getByTestId('run-status-needs-T10');
    await expect(perm).toBeVisible();
    await expect(perm).toContainText('cargo test --quiet');
    // The ticket is already open, so the card offers no "Open T10".
    await expect(page.getByTestId('run-status-open-T10')).toHaveCount(0);

    await pick(page, 'T07');
    const stuck = page.getByTestId('inspector-escalation-banner');
    await expect(stuck).toBeVisible();
    await expect(page.getByTestId('inspector-resolve-escalation-btn')).toBeVisible();
    await expect(page.getByTestId('inspector-escalation-note')).toBeVisible();

    // A ticket that asks nothing has no card.
    await pick(page, 'T04');
    await expect(page.getByTestId('inspector-gate')).toHaveCount(0);
    await expect(page.getByTestId('inspector-escalation-banner')).toHaveCount(0);
  });

  test('a ticket waiting for usage says so under "What is happening now"', async ({ page }) => {
    await open(page);
    await pick(page, 'T05');
    const wait = page.getByTestId('inspector-usage-wait');
    await expect(page.getByTestId('inspector-now')).toContainText('Waiting for usage');
    await expect(wait).toContainText('not blocked');
    await expect(wait).toContainText('Haiku 5.5 through Claude Code');
    await expect(page.getByTestId('inspector-gate')).toHaveCount(0);
  });

  test('"Done when" and the description are formatted text', async ({ page }) => {
    await open(page);
    await pick(page, 'T04');
    await expect(page.getByTestId('inspector-criterion-0').locator('strong')).toHaveText('Text selection');
    await expect(page.getByTestId('inspector-criterion-1').locator('code')).toHaveText('200%');
    await expect(page.getByTestId('inspector-description').locator('strong')).toHaveText('thumbnail');
  });

  test('the internals are in the page but closed until "Details" is opened', async ({ page }) => {
    await open(page);
    await pick(page, 'T04');
    const toggle = page.getByTestId('inspector-details-toggle');
    const internals = page.getByTestId('inspector-internals');
    await expect(toggle).toHaveAttribute('aria-expanded', 'false');
    await expect(internals).toBeHidden();
    // Present for anything that reads the page, absent from what is on screen.
    await expect(internals).toContainText('Step id');
    await expect(internals).toContainText('make_it_green');
    await expect(internals).toContainText('Work folder');
    await expect(internals).toContainText('Builds on');
    await expect(page.getByTestId('inspector-owned-paths')).toBeHidden();
    expect(await page.getByTestId('facet-inspector').innerText()).not.toContain('Step id');

    await toggle.click();
    await expect(toggle).toHaveAttribute('aria-expanded', 'true');
    await expect(internals).toBeVisible();
    await expect(page.getByTestId('inspector-owned-paths')).toBeVisible();
    await expect(internals.getByText('Step id')).toBeVisible();
    await toggle.click();
    await expect(internals).toBeHidden();
  });

  test('"Your work" appears only for a ticket the person builds, between cost and the planner note', async ({ page }) => {
    await open(page, '&human=T08');
    await pick(page, 'T08');
    const mine = page.getByTestId('inspector-human-work');
    await expect(mine).toBeVisible();
    await expect(page.getByTestId('inspector-assignee')).toHaveText('You');
    await expect(page.getByTestId('inspector-submit-summary')).toBeVisible();
    await expect(page.getByTestId('inspector-submit-for-qa-btn')).toBeDisabled();
    const cost = await page.getByTestId('inspector-usage').boundingBox();
    const work = await mine.boundingBox();
    const note = await page.getByTestId('inspector-planning-chat').boundingBox();
    expect(cost!.y).toBeLessThan(work!.y);
    expect(work!.y).toBeLessThan(note!.y);

    await pick(page, 'T04');
    await expect(page.getByTestId('inspector-human-work')).toHaveCount(0);
  });

  test('who builds it keeps its model list, refresh and status line', async ({ page }) => {
    await open(page);
    await pick(page, 'T04');
    await expect(page.getByTestId('inspector-assignee')).toHaveText(/^Haiku/);
    await expect(page.getByTestId('inspector-model-rationale')).not.toBeEmpty();
    await expect(page.getByTestId('inspector-models-status')).toContainText(/verified/);
    await expect(page.getByTestId('inspector-refresh-models-btn')).toBeVisible();
    await expect(page.getByTestId('inspector-model-override')).toBeVisible();
  });

  test('a note for the planner is queued, shown formatted, and the panel closes', async ({ page }) => {
    await open(page);
    await pick(page, 'T04');
    await page.getByTestId('inspector-chat-input').fill('Make it **fast**.');
    await page.getByTestId('inspector-chat-submit').click();
    const item = page.getByTestId('inspector-feedback-item').last();
    await expect(item.locator('strong')).toHaveText('fast');
    await expect(item).toContainText('Waiting to be sent');
    await page.getByTestId('inspector-close-btn').click();
    await expect(page.getByTestId('facet-inspector')).toHaveCount(0);
  });
});

test.describe('Project panel', () => {
  test('shows the plan first: tickets under their milestone, each with a status you can read', async ({ page }) => {
    await open(page);
    const panel = page.getByTestId('facet-side-panel');
    await expect(panel).toHaveAccessibleName('Project');
    await expect(page.getByTestId('side-tab-plan')).toHaveAttribute('aria-pressed', 'true');
    await expect(page.getByTestId('side-panel-outline')).toBeVisible();
    await expect(page.getByTestId('side-panel-explorer')).toBeHidden();
    await expect(page.getByTestId('side-panel-outline')).toContainText('v0.1.0');
    const row = page.getByTestId('outline-ticket-T04');
    await expect(row).toHaveAttribute('data-status', 'in_progress');
    await expect(row).toContainText('In progress');
    await expect(page.getByTestId('outline-ticket-T01')).toContainText('Done');
    await expect(page.getByTestId('outline-ticket-T07')).toContainText('Stuck');
    await expect(page.getByTestId('outline-ticket-T06')).toContainText('Waiting for you');
    // Waves belong to Timeline now.
    await expect(page.getByTestId('side-panel-outline')).not.toContainText('Wave');
  });

  test('Plan and Files switch, and each keeps its own content', async ({ page }) => {
    await open(page);
    await page.getByTestId('side-tab-files').click();
    await expect(page.getByTestId('side-tab-files')).toHaveAttribute('aria-pressed', 'true');
    await expect(page.getByTestId('side-panel-explorer')).toBeVisible();
    await expect(page.getByTestId('side-panel-explorer')).toContainText('Acrobat Reader Clone');
    await expect(page.getByTestId('side-panel-outline')).toBeHidden();
    await page.getByTestId('side-tab-plan').click();
    await expect(page.getByTestId('side-panel-outline')).toBeVisible();
    await expect(page.getByTestId('side-panel-explorer')).toBeHidden();
  });

  test('selecting a ticket in the plan selects it on the board, and the other way round', async ({ page }) => {
    await open(page);
    await page.getByTestId('outline-ticket-T05').click();
    await expect(page.getByTestId('kanban-card-T05')).toHaveAttribute('aria-pressed', 'true');
    await expect(page.getByTestId('inspector-ticket-id')).toHaveText('T05');
    await expect(page.getByTestId('outline-ticket-T05')).toHaveAttribute('aria-current', 'true');

    await page.getByTestId('kanban-card-T08').click();
    await expect(page.getByTestId('outline-ticket-T08')).toHaveAttribute('aria-current', 'true');
    await expect(page.getByTestId('outline-ticket-T05')).not.toHaveAttribute('aria-current', 'true');
    await expect(page.getByTestId('inspector-ticket-id')).toHaveText('T08');
  });

  test('Ctrl+B hides and shows it, and dragging its edge resizes it', async ({ page }) => {
    await open(page);
    const panel = page.getByTestId('facet-side-panel');
    const before = (await panel.boundingBox())!.width;
    const handle = page.getByRole('separator', { name: 'Resize side panel' });
    const hb = (await handle.boundingBox())!;
    await page.mouse.move(hb.x + 2, hb.y + 200);
    await page.mouse.down();
    await page.mouse.move(hb.x + 82, hb.y + 200, { steps: 4 });
    await page.mouse.up();
    const after = (await panel.boundingBox())!.width;
    expect(after).toBeGreaterThan(before + 40);
    await page.keyboard.press('Control+b');
    await expect(panel).toHaveCount(0);
    await page.keyboard.press('Control+b');
    await expect(panel).toBeVisible();
  });

  test('at 1100 px with both panels open nothing scrolls sideways', async ({ page }) => {
    await open(page, '', 1100);
    await pick(page, 'T04');
    await expect(page.getByTestId('facet-side-panel')).toBeVisible();
    for (const tab of ['plan', 'files'] as const) {
      await page.getByTestId(`side-tab-${tab}`).click();
      const m = await page.evaluate(() => ({
        doc: document.documentElement.scrollWidth,
        win: window.innerWidth,
        body: document.body.scrollWidth,
      }));
      expect(m.doc, tab).toBeLessThanOrEqual(m.win);
      expect(m.body, tab).toBeLessThanOrEqual(m.win);
    }
    const inspector = (await page.getByTestId('facet-inspector').boundingBox())!;
    expect(inspector.x + inspector.width).toBeLessThanOrEqual(1100 + 1);
    const overflow = await page.getByTestId('facet-inspector').evaluate((el) => {
      const scroller = el.querySelector('[data-testid="inspector-internals"]')?.parentElement as HTMLElement;
      return { aside: el.scrollWidth - el.clientWidth, body: scroller.scrollWidth - scroller.clientWidth };
    });
    expect(overflow.aside).toBeLessThanOrEqual(0);
    expect(overflow.body).toBeLessThanOrEqual(0);
    const side = (await page.getByTestId('facet-side-panel').boundingBox())!;
    expect(side.width).toBeLessThanOrEqual(200);
  });
});
