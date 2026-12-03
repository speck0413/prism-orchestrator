import { expectFieldValue } from './doc-field';
import { expect, test, type Page } from '@playwright/test';
import { openProjects, openTab } from './ribbon-nav';

// "Add features": the three-step dialog that plans new work against a project and adds it. These
// tests run against the browser preview. `?inc=manual` lets a test drive the planning events and
// the end of planning by hand through `window.__PRISM_PREVIEW_INCREMENT`.

interface Hooks {
  requests: { description: string; constraints?: string; planning_model?: string | null; execution_model?: string | null }[];
  applies: { plan: { tickets: { id: string }[] }; decisions: unknown; startRun: boolean; consumed: string[] }[];
  cancelCalls: number;
}

async function open(page: Page, scenario = 'finished', manual = true) {
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto(`/?preview=${scenario}${manual ? '&inc=manual' : ''}`);
  await expect(page.getByTestId('facet-shell')).toBeVisible();
  await expect(page.getByTestId('run-header')).toBeVisible();
}

const hooks = (page: Page) =>
  page.evaluate(() => {
    const h = (window as unknown as { __PRISM_PREVIEW_INCREMENT: Hooks }).__PRISM_PREVIEW_INCREMENT;
    return { requests: h.requests, applies: h.applies, cancelCalls: h.cancelCalls };
  });
const drive = (page: Page, call: string) =>
  page.evaluate((c) => {
    const h = (window as unknown as { __PRISM_PREVIEW_INCREMENT: Record<string, (...a: unknown[]) => void> }).__PRISM_PREVIEW_INCREMENT;
    // eslint-disable-next-line no-new-func
    new Function('h', `return (${c})`)(h);
  }, call);

async function describe(page: Page, text = 'Let people sign a PDF.') {
  await page.getByTestId('add-describe-text').fill(text);
}

async function toPlanning(page: Page) {
  await describe(page);
  await page.getByTestId('add-plan-btn').click();
  await expect(page.getByTestId('plan-progress')).toBeVisible();
}

async function toReview(page: Page, overrides = '') {
  await toPlanning(page);
  await drive(page, `h.finish(${overrides})`);
  await expect(page.getByTestId('add-review-btn')).toBeEnabled();
  await page.getByTestId('add-review-btn').click();
  await expect(page.getByTestId('add-review-stats')).toBeVisible();
}

test.describe('Add features: entry points', () => {
  test('the finished header has Add features as the primary and Open the app beside it', async ({ page }) => {
    await open(page);
    await expect(page.getByTestId('run-primary')).toHaveText('Add features');
    await expect(page.getByTestId('run-secondary')).toHaveText('Open the app');
    await page.getByTestId('run-primary').getByRole('button').click();
    await expect(page.getByTestId('add-wizard')).toBeVisible();
    await expect(page.getByTestId('add-wizard-title')).toContainText('Add to ');
    await expect(page.getByTestId('add-wizard-step')).toHaveText('Step 1 of 3');
  });

  test('the More build actions menu, the ribbon, the palette and a project card open the same dialog', async ({ page }) => {
    await open(page, 'building');
    const dialog = page.getByTestId('add-wizard');
    const close = async () => {
      await page.getByTestId('add-wizard-close').click();
      await expect(dialog).toHaveCount(0);
    };

    await page.getByTestId('run-more').click();
    await page.getByTestId('run-menu-add-features').click();
    await expect(dialog).toBeVisible();
    await close();

    await openTab(page, 'home');
    await page.locator('[data-cmd="add-features"]').click();
    await expect(dialog).toBeVisible();
    await close();

    await page.keyboard.press('Control+k');
    await page.getByTestId('command-palette-input').fill('Add features');
    await page.getByTestId('palette-item-add-features').click();
    await expect(dialog).toBeVisible();
    await close();

    await openProjects(page);
    await page.getByTestId('home-card-menu-acrobat-reader-clone').click();
    await expect(page.getByTestId('home-card-menu-open')).toBeVisible();
    await page.getByTestId('home-card-menu-add-features').click();
    await expect(dialog).toBeVisible();
    await expect(page.getByTestId('add-wizard-title')).toContainText('Add to Acrobat Reader Clone');
  });
});

test.describe('Add features: describe', () => {
  test('the banner says where the project stands', async ({ page }) => {
    await open(page, 'finished');
    await page.getByTestId('run-primary').getByRole('button').click();
    await expect(page.getByTestId('add-state-banner')).toContainText('is finished');
    await expect(page.getByTestId('add-state-banner')).toContainText('7 tickets done');
    await page.getByTestId('add-wizard-close').click();

    for (const [scenario, words, state] of [
      ['building', 'is building right now', 'building'],
      ['paused', 'is paused', 'paused'],
      ['notstarted', 'is not started yet', 'notstarted'],
    ] as const) {
      await open(page, scenario);
      await page.getByTestId('run-more').click();
      await page.getByTestId('run-menu-add-features').click();
      await expect(page.getByTestId('add-state-banner')).toContainText(words);
      await expect(page.getByTestId('add-state-banner')).toHaveAttribute('data-state', state);
    }
  });

  test('an empty description focuses the field with a message; notes are included one by one or all at once', async ({ page }) => {
    await open(page);
    await page.getByTestId('run-primary').getByRole('button').click();
    await page.getByTestId('add-plan-btn').click();
    await expect(page.getByTestId('add-describe-text')).toBeFocused();
    await expect(page.getByTestId('add-describe-error')).toHaveText('Say what you want to add or change first.');
    

    await expect(page.getByTestId('add-notes-count')).toHaveText('2');
    const one = page.getByTestId('add-note-fb-1');
    await expect(one).toHaveAttribute('aria-pressed', 'false');
    await one.click();
    await expect(one).toHaveAttribute('aria-pressed', 'true');
    await expect(one).toContainText('Included');
    await expect(page.getByTestId('add-note-fb-2')).toHaveAttribute('aria-pressed', 'false');
    await page.getByTestId('add-notes-all').click();
    await expect(page.getByTestId('add-note-fb-2')).toHaveAttribute('aria-pressed', 'true');
    await page.getByTestId('add-notes-all').click();
    await expect(one).toHaveAttribute('aria-pressed', 'false');
  });

  test('the request has the description, the constraints, the included notes and the model choices', async ({ page }) => {
    await open(page);
    await page.getByTestId('run-primary').getByRole('button').click();
    await describe(page, 'Let people sign a PDF.');
    await page.getByTestId('add-describe-constraints').fill('It must also show in other readers.');
    await page.getByTestId('add-note-fb-2').click();
    await page.getByTestId('add-models-toggle').click();
    await page.getByTestId('add-execution-model').click();
    await page.getByRole('option').nth(1).click();
    await page.getByTestId('add-plan-btn').click();
    await expect(page.getByTestId('plan-progress')).toBeVisible();
    const { requests } = await hooks(page);
    expect(requests).toHaveLength(1);
    expect(requests[0].description).toContain('Let people sign a PDF.');
    expect(requests[0].description).toContain('Also do these, from earlier notes:');
    expect(requests[0].description).toContain('- Let people pick a page range before exporting.');
    expect(requests[0].description).not.toContain('HiDPI');
    expect(requests[0].constraints).toBe('It must also show in other readers.');
    expect(requests[0].execution_model).toBeTruthy();
    expect(requests[0].planning_model).toBeNull();
  });

  test('a draft is kept per project when the dialog is closed', async ({ page }) => {
    await open(page);
    await page.getByTestId('run-primary').getByRole('button').click();
    await describe(page, 'Remember my place in each file.');
    await page.getByTestId('add-wizard-close').click();
    await page.reload();
    await expect(page.getByTestId('run-header')).toBeVisible();
    await page.getByTestId('run-primary').getByRole('button').click();
    await expectFieldValue(page, 'add-describe-text', 'Remember my place in each file.');
  });
});

test.describe('Add features: planning', () => {
  test('the four stages follow the planner events and the bar becomes determinate', async ({ page }) => {
    await open(page);
    await page.getByTestId('run-primary').getByRole('button').click();
    await toPlanning(page);
    const state = (id: string) => page.getByTestId(`plan-stage-${id}`).getAttribute('data-state');
    await expect(page.getByTestId('plan-stage-reading')).toContainText('Reading the existing plan');
    await expect(page.getByTestId('plan-stage-outlining')).toContainText('Outlining the new work');
    await expect(page.getByTestId('plan-stage-breaking')).toContainText('Breaking it into tickets');
    await expect(page.getByTestId('plan-stage-checking')).toContainText('Checking it fits');
    expect(await state('reading')).toBe('running');
    await expect(page.getByTestId('plan-progress-bar')).not.toHaveAttribute('aria-valuenow', '2');

    await drive(page, `h.emit({ stage: 'outline_started', model: 'm' })`);
    await expect(page.getByTestId('plan-stage-reading')).toHaveAttribute('data-state', 'done');
    await expect(page.getByTestId('plan-stage-outlining')).toHaveAttribute('data-state', 'running');
    await drive(page, `h.emit({ stage: 'outline_ready', epics: 2, milestones: 1 })`);
    await expect(page.getByTestId('plan-stage-outlining')).toHaveAttribute('data-state', 'done');
    await expect(page.getByTestId('plan-stage-breaking')).toHaveAttribute('data-state', 'running');
    // 1 + 1 + one per area + 1 checking.
    await expect(page.getByTestId('plan-progress-bar')).toHaveAttribute('aria-valuemax', '5');
    await drive(page, `h.emit({ stage: 'epic_started', index: 1, total: 2, epic_id: 'N1', title: 'Signing' })`);
    await expect(page.getByTestId('plan-stage-breaking-detail')).toContainText('0 of 2 areas done · working on: Signing');
    await drive(page, `h.emit({ stage: 'retry', subject: 'area', reason: 'x' })`);
    await expect(page.getByTestId('plan-stage-breaking-caption')).toHaveText('Trying that area once more');
    await drive(page, `h.emit({ stage: 'epic_done', completed: 2, total: 2, epic_id: 'N1', slices: 3 })`);
    await expect(page.getByTestId('plan-stage-breaking')).toHaveAttribute('data-state', 'done');
    await expect(page.getByTestId('plan-stage-checking')).toHaveAttribute('data-state', 'running');
    await expect(page.getByTestId('add-review-btn')).toBeDisabled();
    await expect(page.getByTestId('plan-progress-elapsed')).toHaveText(/^\d+:\d\d$/);

    await drive(page, 'h.finish()');
    await expect(page.getByTestId('plan-stage-checking')).toHaveAttribute('data-state', 'done');
    await expect(page.getByTestId('add-review-btn')).toBeEnabled();
    await expect(page.getByTestId('add-review-btn')).toBeFocused();
  });

  test('Cancel goes back to Describe, says so, and nothing was added', async ({ page }) => {
    await open(page);
    await page.getByTestId('run-primary').getByRole('button').click();
    await toPlanning(page);
    await page.getByTestId('add-cancel-planning').click();
    await expectFieldValue(page, 'add-describe-text', 'Let people sign a PDF.');
    await expect(page.getByTestId('add-toast')).toContainText('Planning cancelled. Nothing was added.');
    const h = await hooks(page);
    expect(h.cancelCalls).toBe(1);
    expect(h.applies).toHaveLength(0);
    await expect(page.getByTestId('run-state-word')).toHaveText('Finished');
  });

  test('a failure offers Start over and Continue, and keeps the project as it was', async ({ page }) => {
    await open(page);
    await page.getByTestId('run-primary').getByRole('button').click();
    await toPlanning(page);
    await drive(page, `h.fail('claude: usage limit reached (exit code 1)')`);
    await expect(page.getByTestId('add-plan-failed')).toContainText('Planning stopped part-way');
    await expect(page.getByTestId('add-plan-failed')).toContainText('Nothing in');
    await page.getByTestId('add-plan-failed').getByText('Details').click();
    await expect(page.getByTestId('add-plan-failed-details')).toContainText('usage limit reached');
    await page.getByTestId('add-continue').click();
    await expect(page.getByTestId('plan-progress')).toBeVisible();
    expect((await hooks(page)).requests).toHaveLength(2);
    await drive(page, `h.fail('again')`);
    await page.getByTestId('add-start-over').click();
    await expect(page.getByTestId('add-describe-text')).toBeVisible();
  });
});

test.describe('Add features: review and adding', () => {
  test('the review shows the numbers, the new milestone with its tickets, the specification and the cap', async ({ page }) => {
    await open(page);
    await page.getByTestId('run-primary').getByRole('button').click();
    await page.getByTestId('add-note-fb-1').click();
    await toReview(page);

    await expect(page.getByTestId('add-stat-tickets')).toHaveText('3');
    await expect(page.getByTestId('add-stat-version')).toHaveText(/^v\d+\.\d+\.0$/);
    const version = (await page.getByTestId('add-stat-version').textContent()) ?? '';
    await expect(page.getByTestId('add-stat-cost')).toHaveText('$4 to $6');
    await expect(page.getByTestId('add-warnings')).toContainText('1 thing to look at');
    await expect(page.getByTestId('add-milestone-title')).toContainText(`${version} · Sign documents`);
    // The new ids continue the project's numbering (it has T01 to T07).
    for (const id of ['T08', 'T09', 'T10']) await expect(page.getByTestId(`add-ticket-${id}`)).toBeVisible();
    await expect(page.getByTestId('add-done-when-T08')).toContainText('Done when: A drawn signature is still there');
    await expect(page.getByTestId('add-after-T09')).toHaveText('After T08');

    // "Builds on" names a finished ticket and opens its details without leaving the dialog.
    const chip = page.getByTestId('add-builds-on-T01');
    await expect(chip).toHaveAttribute('data-ticket-status', 'verified');
    await expect(chip).toHaveAttribute('aria-label', /^T01 .* · done, part of v\d/);
    await chip.click();
    await expect(page.getByTestId('add-ticket-popover')).toContainText('T01');
    await page.keyboard.press('Escape');
    await expect(page.getByTestId('add-wizard')).toBeVisible();

    // The specification section is rendered, not shown as marks.
    const spec = page.getByTestId('add-spec');
    await expect(spec.locator('h2')).toContainText(`${version}: Sign documents`);
    await expect(spec.locator('li').first()).toBeVisible();
    await expect(spec.locator('strong')).toContainText('drawn once');
    expect(await spec.textContent()).not.toMatch(/\*\*|^#|\n#/);
    await expect(page.getByTestId('add-wizard')).toContainText('Added as a new section at the end of');

    // Spent $11.37 + $6 x 1.15 passes the $15 cap: the raise to $20 is suggested.
    await expect(page.getByTestId('add-cap-line')).toContainText('Spent so far $11.37 of a $15 cap');
    await expect(page.getByTestId('add-cap-raise')).toBeChecked();
    await expect(page.getByTestId('add-cap')).toContainText('Raise the cap from $15 to $20');
    await expect(page.getByTestId('add-apply-btn')).toHaveText('Add and start building');
    await expect(page.getByTestId('add-later-btn')).toHaveText("Add, I'll start later");
  });

  test('a cap that already covers the work is kept by default; a build that is running gets the safe point note', async ({ page }) => {
    await open(page, 'building');
    await page.getByTestId('run-more').click();
    await page.getByTestId('run-menu-add-features').click();
    await toReview(page);
    await expect(page.getByTestId('add-cap-keep')).toBeChecked();
    await expect(page.getByTestId('add-cap')).toContainText('Keep the cap at $15 (enough)');
    await expect(page.getByTestId('add-cap-raise')).toHaveCount(0);
    await expect(page.getByTestId('add-safe-point')).toContainText('added at the next safe point');
    await expect(page.getByTestId('add-apply-btn')).toHaveText('Add to the build');
    await expect(page.getByTestId('add-later-btn')).toHaveCount(0);
  });

  test('a plan that cannot be added disables the primary and offers Plan it again', async ({ page }) => {
    await open(page);
    await page.getByTestId('run-primary').getByRole('button').click();
    await toReview(page, `{ warnings: [{ code: 'unknown_layer', subject: 'T08', message: 'T08 uses a layer the project does not have.' }] }`);
    await expect(page.getByTestId('add-blocking')).toContainText('T08 uses a layer the project does not have.');
    await expect(page.getByTestId('add-apply-btn')).toBeDisabled();
    await expect(page.getByTestId('add-later-btn')).toBeDisabled();
    await page.getByTestId('add-plan-again').click();
    await expect(page.getByTestId('add-describe-text')).toBeVisible();
  });

  test('adding with "start later": the cap is raised, the board and header update, included notes leave the queue', async ({ page }) => {
    await open(page);
    await page.getByTestId('run-primary').getByRole('button').click();
    await page.getByTestId('add-note-fb-1').click();
    await toReview(page);
    await page.getByTestId('add-tighten-toggle').click();
    await page.getByTestId('add-question-0-option').first().click();
    await page.getByTestId('add-later-btn').click();
    await expect(page.getByTestId('add-wizard')).toHaveCount(0);

    const h = await hooks(page);
    expect(h.applies).toHaveLength(1);
    expect(h.applies[0].startRun).toBe(false);
    expect(h.applies[0].consumed).toEqual(['fb-1']);
    expect(h.applies[0].decisions).toMatchObject({ decisions: [{ choice: 'Say why it cannot be signed', user_decided: true }] });
    expect(h.applies[0].plan.tickets.map((t) => t.id)).toEqual(['T08', 'T09', 'T10']);

    await expect(page.getByTestId('add-toast')).toContainText('3 tickets were added as v');
    await expect(page.getByTestId('add-toast')).toContainText('Press Start building when you are ready.');
    await expect(page.getByTestId('run-state-word')).toHaveText('Not started');
    await expect(page.getByTestId('run-state-sub')).toHaveText('New work is ready');
    await expect(page.getByTestId('run-progress-text')).toContainText('7 of 10 tickets done');
    await expect(page.getByTestId('run-now')).toContainText('3 new tickets in');
    await expect(page.getByTestId('run-now')).toContainText('The 7 earlier tickets stay done.');
    await expect(page.getByTestId('run-cost')).toContainText('cap $20.00');
    await expect(page.getByTestId('run-primary')).toHaveText('Start building');
    // The new tickets are on the board, in To do; the old ones are still Done.
    await expect(page.getByTestId('kanban-card-T08')).toBeVisible();
    await expect(page.getByTestId('kanban-card-T01')).toBeVisible();
    // The note that was included is no longer waiting; the other one still is.
    await page.getByTestId('run-more').click();
    await page.getByTestId('run-menu-add-features').click();
    await expect(page.getByTestId('add-notes-count')).toHaveText('1');
    await expect(page.getByTestId('add-note-fb-2')).toBeVisible();
    await expect(page.getByTestId('add-note-fb-1')).toHaveCount(0);
  });

  test('Add and start building starts the build', async ({ page }) => {
    await open(page);
    await page.getByTestId('run-primary').getByRole('button').click();
    await toReview(page);
    await page.getByTestId('add-apply-btn').click();
    await expect(page.getByTestId('add-wizard')).toHaveCount(0);
    expect((await hooks(page)).applies[0].startRun).toBe(true);
    await expect(page.getByTestId('add-toast')).toContainText('Building has started.');
    await expect(page.getByTestId('run-state-word')).toHaveText('Building');
    await expect(page.getByTestId('run-progress-text')).toContainText('7 of 9 tickets done');
  });

  test('while a build runs the work is queued for the next safe point', async ({ page }) => {
    await open(page, 'building');
    await page.getByTestId('run-more').click();
    await page.getByTestId('run-menu-add-features').click();
    await toReview(page);
    await page.getByTestId('add-apply-btn').click();
    await expect(page.getByTestId('add-wizard')).toHaveCount(0);
    await expect(page.getByTestId('add-toast')).toContainText('They join the build at the next safe point.');
    await expect(page.getByTestId('status-waiting-to-join')).toHaveText('2 tickets waiting to join the build');
    await expect(page.getByTestId('run-state-word')).toHaveText('Building');
    await expect(page.getByTestId('kanban-card-T08')).toHaveCount(0);
  });
});

test.describe('Add features: closing', () => {
  test('closing past step 1 asks first; Keep carries planning on in the background', async ({ page }) => {
    await open(page);
    await page.getByTestId('run-primary').getByRole('button').click();
    await toPlanning(page);
    await page.keyboard.press('Escape');
    await expect(page.getByTestId('add-close-confirm')).toContainText('Close without adding?');
    await expect(page.getByTestId('add-close-confirm')).toContainText('Nothing in');
    await page.getByTestId('add-close-back').click();
    await expect(page.getByTestId('add-close-confirm')).toHaveCount(0);
    await expect(page.getByTestId('add-wizard')).toBeVisible();

    await page.getByTestId('add-wizard-close').click();
    await page.getByTestId('add-close-keep').click();
    await expect(page.getByTestId('add-wizard')).toHaveCount(0);
    await expect(page.getByTestId('status-add-planning')).toContainText('Planning an addition to');
    await drive(page, 'h.finish()');
    await expect(page.getByTestId('status-add-planning')).toHaveCount(0);
    // Reopened, it is where it was, with the finished plan.
    await page.getByTestId('run-primary').getByRole('button').click();
    await expect(page.getByTestId('add-planning-heading')).toHaveText('The plan for the new work is ready');
    await page.getByTestId('add-review-btn').click();
    await expect(page.getByTestId('add-milestone')).toBeVisible();
  });

  test('Discard cancels planning and empties the dialog; backdrop clicks do nothing', async ({ page }) => {
    await open(page);
    await page.getByTestId('run-primary').getByRole('button').click();
    await toPlanning(page);
    await page.mouse.click(5, 5);
    await expect(page.getByTestId('add-wizard')).toBeVisible();
    await page.getByTestId('add-wizard-close').click();
    await page.getByTestId('add-close-discard').click();
    await expect(page.getByTestId('add-wizard')).toHaveCount(0);
    expect((await hooks(page)).cancelCalls).toBe(1);
    await page.getByTestId('run-primary').getByRole('button').click();
    await expectFieldValue(page, 'add-describe-text', '');
    expect((await hooks(page)).applies).toHaveLength(0);
  });
});
