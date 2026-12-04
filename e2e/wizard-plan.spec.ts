import { expect, test, type Page } from '@playwright/test';
import { openProjects } from './ribbon-nav';
import { next, passStart, toReview, toSetup } from './wizard-nav';

// The new-project wizard's Planning and Review steps, in the browser preview. `?plan=manual` leaves
// planning running until the test drives its events through `window.__PRISM_PREVIEW_PLAN`; `?plan=fail`
// fails at once. The real planner, its cancel and its stage files are covered by the Rust tests.
const PANEL = { dark: 'rgb(28, 31, 37)', light: 'rgb(255, 255, 255)' } as const;

interface Hooks {
  requests: { request: { harness?: string; planning_model: string }; resume: boolean }[];
  cancelCalls: number;
  later: { kind: string; harness: string | null; planningModel?: string | null }[];
}

const hooks = (page: Page) =>
  page.evaluate(() => {
    const h = (window as unknown as { __PRISM_PREVIEW_PLAN: Hooks }).__PRISM_PREVIEW_PLAN;
    return JSON.parse(JSON.stringify({ requests: h.requests, cancelCalls: h.cancelCalls, later: h.later })) as Hooks;
  });
const emit = (page: Page, progress: Record<string, unknown>) =>
  page.evaluate((p) => {
    (window as unknown as { __PRISM_PREVIEW_PLAN: { emit: (x: unknown) => void } }).__PRISM_PREVIEW_PLAN.emit(p);
  }, progress);
const finish = (page: Page) =>
  page.evaluate(() => {
    (window as unknown as { __PRISM_PREVIEW_PLAN: { finish: () => void } }).__PRISM_PREVIEW_PLAN.finish();
  });
const fail = (page: Page, message: string) =>
  page.evaluate((m) => {
    (window as unknown as { __PRISM_PREVIEW_PLAN: { fail: (x: string) => void } }).__PRISM_PREVIEW_PLAN.fail(m);
  }, message);
const lastCreate = (page: Page) =>
  page.evaluate(
    () => (window as unknown as { __prismPreviewLastCreate?: Record<string, unknown> }).__prismPreviewLastCreate,
  );

async function openWizard(page: Page, query: string) {
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto(`/?${query}`);
  await expect(page.getByTestId('facet-shell')).toBeVisible();
  await openProjects(page);
  await page.getByTestId('home-new-project-btn').click();
  await expect(page.getByTestId('setup-wizard-modal')).toBeVisible();
}

/** Start -> Describe (filled in) -> How it's built -> Planning. */
async function toPlanning(page: Page) {
  await passStart(page);
  await page.getByTestId('wizard-project-name').fill('Recipe Box');
  await page.getByTestId('wizard-q1-user').fill('Home cooks');
  await page.getByTestId('wizard-q2-workflows').fill('Save a recipe, search recipes');
  await toSetup(page);
  await next(page);
  await expect(page.getByTestId('wizard-planning-heading').or(page.getByTestId('wizard-plan-failed'))).toBeVisible();
}

const outlineReady = { stage: 'outline_ready', epics: 6, milestones: 3 };
const epicStarted = (index: number, title: string) => ({ stage: 'epic_started', index, total: 6, epic_id: `E${index}`, title });
const epicDone = (completed: number) => ({ stage: 'epic_done', completed, total: 6, epic_id: `E${completed}`, slices: 2 });

test.describe('New project wizard: Planning', () => {
  test('planning starts on arrival; the stages, the bar and the clock follow the planner', async ({ page }) => {
    await openWizard(page, 'preview=none&plan=manual');
    await toPlanning(page);
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 4 of 5');
    await expect(page.getByTestId('wizard-planning-heading')).toHaveText('Writing the plan…');
    await expect(page.getByTestId('wizard-planning-note')).toContainText('This usually takes 3 to 6 minutes. You can leave this open');
    await expect(page.getByTestId('wizard-next-btn')).toBeDisabled();
    expect((await hooks(page)).requests).toHaveLength(1);
    expect((await hooks(page)).requests[0].request.harness).toBe('claude');

    // Before the outline says how many areas there are, the bar only moves.
    await expect(page.getByTestId('plan-stage-outline')).toHaveAttribute('data-state', 'running');
    await expect(page.getByTestId('plan-stage-areas')).toHaveAttribute('data-state', 'pending');
    await expect(page.getByTestId('plan-stage-checking')).toHaveAttribute('data-state', 'pending');
    await expect(page.getByTestId('plan-stage-outline')).toContainText('Writing the outline');
    await expect(page.getByTestId('plan-stage-areas')).toContainText('Breaking each area into tickets');
    await expect(page.getByTestId('plan-stage-checking')).toContainText('Checking the plan fits together');
    await expect(page.getByTestId('plan-progress-bar')).toHaveClass(/MuiLinearProgress-indeterminate/);

    // The clock ticks.
    const t0 = await page.getByTestId('plan-progress-elapsed').innerText();
    expect(t0).toMatch(/^\d+:\d\d$/);
    await expect(page.getByTestId('plan-progress-elapsed')).not.toHaveText(t0);

    // The outline is in: a determinate bar (1 outline + 6 areas + 1 check = 8 units).
    await emit(page, { stage: 'outline_started', model: 'claude-sonnet-5-5' });
    await emit(page, outlineReady);
    await expect(page.getByTestId('plan-stage-outline')).toHaveAttribute('data-state', 'done');
    await expect(page.getByTestId('plan-stage-outline-detail')).toHaveText('6 areas, 3 milestones');
    await expect(page.getByTestId('plan-stage-areas')).toHaveAttribute('data-state', 'running');
    await expect(page.getByTestId('plan-progress-bar')).toHaveClass(/MuiLinearProgress-determinate/);
    await expect(page.getByTestId('plan-progress-bar')).toHaveAttribute('aria-valuemax', '8');
    await expect(page.getByTestId('plan-progress-bar')).toHaveAttribute('aria-valuenow', '1');

    await emit(page, epicStarted(1, 'Viewing'));
    await emit(page, epicStarted(2, 'Navigation'));
    await expect(page.getByTestId('plan-stage-areas-detail')).toHaveText('0 of 6 areas done · working on: Viewing, Navigation');
    await emit(page, epicDone(1));
    await emit(page, epicDone(2));
    await expect(page.getByTestId('plan-stage-areas-detail')).toContainText('2 of 6 areas done');
    await expect(page.getByTestId('plan-progress-bar')).toHaveAttribute('aria-valuenow', '3');

    for (let i = 3; i <= 6; i += 1) await emit(page, epicDone(i));
    await expect(page.getByTestId('plan-stage-areas')).toHaveAttribute('data-state', 'done');
    await expect(page.getByTestId('plan-stage-areas-detail')).toHaveText('12 tickets');
    await expect(page.getByTestId('plan-stage-checking')).toHaveAttribute('data-state', 'running');
    await expect(page.getByTestId('plan-progress-bar')).toHaveAttribute('aria-valuenow', '7');
    await emit(page, { stage: 'merged', slices: 12, milestones: 3, warnings: 0 });
    await expect(page.getByTestId('plan-stage-checking-detail')).toHaveText('12 tickets, nothing missing');

    // Done: the heading changes, Cancel goes, the primary turns on and has the focus.
    await finish(page);
    await expect(page.getByTestId('wizard-planning-heading')).toHaveText('The plan is ready');
    await expect(page.getByTestId('wizard-cancel-planning')).toHaveCount(0);
    await expect(page.getByTestId('wizard-next-btn')).toBeEnabled();
    await expect(page.getByTestId('wizard-next-btn')).toBeFocused();
    await expect(page.getByTestId('plan-progress-bar')).toHaveAttribute('aria-valuenow', '8');
  });

  test('Cancel planning stops the planner, writes nothing and returns to How it is built', async ({ page }) => {
    await openWizard(page, 'preview=none&plan=manual');
    await toPlanning(page);
    await emit(page, outlineReady);
    await page.getByTestId('wizard-cancel-planning').click();
    await expect(page.getByTestId('wizard-step-2')).toBeVisible();
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 3 of 5');
    await expect(page.getByTestId('add-toast')).toHaveText('Planning cancelled. Nothing was created.');
    expect((await hooks(page)).cancelCalls).toBe(1);
    expect(await lastCreate(page)).toBeUndefined();

    // Write the plan again: it starts afresh, and a late event of the first run changes nothing.
    await next(page);
    await expect(page.getByTestId('wizard-planning-heading')).toBeVisible();
    await expect(page.getByTestId('plan-stage-outline')).toHaveAttribute('data-state', 'running');
    expect((await hooks(page)).requests).toHaveLength(2);
    expect((await hooks(page)).requests[1].resume).toBe(false);
  });

  test('going Back while it plans stops it too', async ({ page }) => {
    await openWizard(page, 'preview=none&plan=manual');
    await toPlanning(page);
    await page.getByTestId('wizard-back-btn').click();
    await expect(page.getByTestId('wizard-step-2')).toBeVisible();
    expect((await hooks(page)).cancelCalls).toBe(1);
  });

  const kinds = [
    {
      kind: 'usage',
      message: 'Claude Code: usage limit reached, resets 4:33 PM (exit code 1)',
      sentence: 'Claude Code ran out of usage while breaking down the areas (4 of 6 were done). The outline and the 4 finished areas are saved.',
    },
    {
      kind: 'network',
      message: 'could not reach the server: connection timed out',
      sentence: 'PRISM lost the connection to Claude Code while breaking down the areas (4 of 6 were done).',
    },
    {
      kind: 'output',
      message: 'the reply holds no JSON object with an `epics` list',
      sentence: 'Claude Code gave an answer PRISM could not use while breaking down the areas (4 of 6 were done).',
    },
    {
      kind: 'other',
      message: 'something odd happened',
      sentence: 'Planning hit a problem while breaking down the areas (4 of 6 were done).',
    },
  ];
  for (const f of kinds) {
    test(`a failure (${f.kind}) says what failed and what was saved; Continue resumes, Start over starts again`, async ({ page }) => {
      await openWizard(page, 'preview=none&plan=manual');
      await toPlanning(page);
      await emit(page, outlineReady);
      for (let i = 1; i <= 4; i += 1) await emit(page, epicDone(i));
      await fail(page, f.message);

      const panel = page.getByTestId('wizard-plan-failed');
      await expect(panel).toBeVisible();
      await expect(panel).toHaveAttribute('data-kind', f.kind);
      await expect(panel).toContainText('Planning stopped part-way');
      await expect(page.getByTestId('wizard-plan-failed-sentence')).toContainText(f.sentence);
      await expect(page.getByTestId('wizard-plan-continue')).toHaveText('Continue from where it stopped');
      await expect(page.getByTestId('wizard-plan-start-over')).toBeVisible();
      await expect(page.getByTestId('wizard-next-btn')).toBeDisabled();
      // The raw error is behind Details.
      await expect(page.getByTestId('wizard-plan-failed-details')).toBeHidden();
      await panel.getByText('Details').click();
      await expect(page.getByTestId('wizard-plan-failed-details')).toHaveText(f.message);

      await page.getByTestId('wizard-plan-continue').click();
      await expect(page.getByTestId('wizard-planning-heading')).toBeVisible();
      let seen = await hooks(page);
      expect(seen.requests).toHaveLength(2);
      expect(seen.requests[1].resume).toBe(true);
      // The panel starts over for the new attempt; the kept areas count as the planner reports them.
      await emit(page, { stage: 'resumed', what: 'outline' });
      await emit(page, outlineReady);
      for (let i = 1; i <= 4; i += 1) await emit(page, { stage: 'resumed', what: `area E${i}` });
      await expect(page.getByTestId('plan-stage-areas-detail')).toContainText('4 of 6 areas done');
      await fail(page, f.message);

      await page.getByTestId('wizard-plan-start-over').click();
      seen = await hooks(page);
      expect(seen.requests).toHaveLength(3);
      expect(seen.requests[2].resume).toBe(false);
      await expect(page.getByTestId('plan-stage-outline')).toHaveAttribute('data-state', 'running');
    });
  }

  test('a failure before the outline says nothing is saved yet', async ({ page }) => {
    await openWizard(page, 'preview=none&plan=manual');
    await toPlanning(page);
    await fail(page, 'something odd happened');
    await expect(page.getByTestId('wizard-plan-failed-sentence')).toContainText('Nothing is saved yet');
    await expect(page.getByTestId('wizard-plan-continue')).toHaveText('Try again');
  });

  test('Back from a failure and forward again plans afresh', async ({ page }) => {
    await openWizard(page, 'preview=none&plan=fail');
    await toPlanning(page);
    await expect(page.getByTestId('wizard-plan-failed')).toBeVisible();
    await page.getByTestId('wizard-back-btn').click();
    await next(page);
    expect((await hooks(page)).requests).toHaveLength(2);
    expect((await hooks(page)).requests[1].resume).toBe(false);
  });
});

test.describe('New project wizard: Review', () => {
  test('the review shows the numbers, the milestones with their tickets, the specification, the limit and what comes next', async ({ page }) => {
    await openWizard(page, 'preview=none&md=1');
    await toPlanning(page);
    await toReview(page);
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 5 of 5');
    await expect(page.getByTestId('wizard-stat-tickets')).toHaveText('2');
    await expect(page.getByTestId('wizard-stat-milestones')).toHaveText('1');
    await expect(page.getByTestId('wizard-stat-cost')).toHaveText('$28 to $64');

    // The first milestone is open and holds its tickets; a ticket opens to what "done" means.
    await expect(page.getByTestId('wizard-milestone-m1-core')).toHaveAttribute('aria-expanded', 'true');
    await expect(page.getByTestId('wizard-milestone-m1-core')).toContainText('v0.1.0');
    await expect(page.getByTestId('wizard-slice-row-T01')).toContainText('Save a recipe');
    await page.getByTestId('wizard-milestone-m1-core').click();
    await expect(page.getByTestId('wizard-slice-row-T01')).toHaveCount(0);
    await page.getByTestId('wizard-milestone-m1-core').click();
    await page.getByTestId('wizard-slice-toggle-T01').click();
    await expect(page.getByTestId('wizard-slice-criteria-T01')).toContainText('Done when');

    // The specification is drawn as a document, not as raw marks.
    const spec = page.getByTestId('wizard-prd-preview-text');
    await expect(spec.locator('strong', { hasText: 'bold words' }).first()).toBeVisible();
    await expect(spec.locator('li').first()).toBeVisible();
    await expect(spec).not.toContainText('**');

    // A warning and a missing tool, in words.
    await expect(page.getByTestId('wizard-plan-warnings')).toContainText('The planner could not fix 1 thing');
    await expect(page.getByTestId('wizard-prerequisite-ok')).toContainText('Rust toolchain is installed');
    await expect(page.getByTestId('wizard-prerequisite-missing')).toContainText('WebView libraries is missing');

    // The limit: the suggestion is chosen; the other two are one click away.
    await expect(page.getByTestId('plan-cap-suggested')).toBeChecked();
    await expect(page.getByTestId('plan-budget-proposal')).toContainText('Stop and ask me at $40');
    await expect(page.getByTestId('plan-cap-other')).not.toBeChecked();
    await expect(page.getByTestId('plan-cap-none')).not.toBeChecked();

    await expect(page.getByTestId('wizard-next-note')).toContainText('What happens next');
    await expect(page.getByTestId('wizard-next-note')).toContainText('creates the folder and starts building');
    await expect(page.getByTestId('wizard-create-btn')).toHaveText('Create and start building');
  });

  test('the wizard\'s own tool and planning model write the answers in and the sharper wording', async ({ page }) => {
    await openWizard(page, 'preview=suggestions');
    await passStart(page);
    await page.getByTestId('wizard-project-name').fill('Paper Tool');
    await page.getByTestId('wizard-q2-workflows').fill('A fast editor');
    await page.getByTestId('wizard-next-btn').click();
    await expect(page.getByTestId('wizard-rewrite-card')).toBeVisible();
    await page.getByTestId('wizard-rewrite-option-0').click();
    await expect(page.getByTestId('wizard-step-2')).toBeVisible();
    await next(page);
    await toReview(page);
    await page.getByTestId('wizard-tighten-toggle').click();
    for (let i = 0; i < 3; i += 1) await page.getByTestId('wizard-edge-option-0').click();
    await page.getByTestId('wizard-checks-confirm').click();
    await page.getByTestId('wizard-checks-confirm').click();
    await expect(page.getByTestId('wizard-tighten-done')).toBeVisible();
    const seen = await hooks(page);
    expect(seen.requests[0].request.harness).toBe('claude');
    expect(seen.later.map((l) => l.kind)).toEqual(['rewrites', 'decisions']);
    for (const call of seen.later) expect(call.harness).toBe('claude');
    expect(seen.later[0].planningModel).toBe(seen.requests[0].request.planning_model);
  });

  test('create and start building sends the plan with the chosen limit; "Just create it" leaves it not started', async ({ page }) => {
    await openWizard(page, 'preview=none');
    await toPlanning(page);
    await toReview(page);
    await page.getByTestId('plan-cap-other').check();
    await page.getByTestId('plan-budget-amount').fill('25');
    await page.getByTestId('wizard-create-btn').click();
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);
    const created = (await lastCreate(page)) as { run_cap_usd: number; project_name: string; dag: { tickets: unknown[] } };
    expect(created.run_cap_usd).toBe(25);
    expect(created.project_name).toBe('Recipe Box');
    expect(created.dag.tickets).toHaveLength(2);
    await expect(page.getByTestId('run-state-word')).not.toHaveAttribute('data-state', 'notstarted');

    await openProjects(page);
    await page.getByTestId('home-new-project-btn').click();
    await expect(page.getByTestId('wizard-start-cards')).toBeVisible();
    await passStart(page);
    await page.getByTestId('wizard-project-name').fill('Second Box');
    await page.getByTestId('wizard-q1-user').fill('Home cooks');
    await page.getByTestId('wizard-q2-workflows').fill('Save a recipe');
    await toSetup(page);
    await next(page);
    await toReview(page);
    await page.getByTestId('wizard-just-create-checkbox').check();
    await expect(page.getByTestId('wizard-create-btn')).toHaveText('Create project');
    await page.getByTestId('plan-cap-none').check();
    await page.getByTestId('wizard-create-btn').click();
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);
    expect(((await lastCreate(page)) as { run_cap_usd: number }).run_cap_usd).toBe(-1);
    await expect(page.getByTestId('run-state-word')).toHaveAttribute('data-state', 'notstarted');
  });

  test('a finished plan survives Keep draft and close: reopening resumes on Review with the plan intact', async ({ page }) => {
    await openWizard(page, 'preview=none');
    await toPlanning(page);
    await toReview(page);
    await page.getByTestId('plan-cap-other').check();
    await page.getByTestId('plan-budget-amount').fill('55');
    expect((await hooks(page)).requests).toHaveLength(1);

    await page.keyboard.press('Escape');
    await page.getByTestId('wizard-guard-keep').click();
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);

    await page.getByTestId('home-new-project-btn').click();
    await expect(page.getByTestId('wizard-draft-strip')).toContainText('Continuing where you left off');
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 5 of 5');
    await expect(page.getByTestId('wizard-stat-tickets')).toHaveText('2');
    await expect(page.getByTestId('plan-cap-other')).toBeChecked();
    await expect(page.getByTestId('plan-budget-amount')).toHaveValue('55');
    await expect(page.getByTestId('wizard-prerequisites')).toBeVisible();
    // The plan was not written again.
    expect((await hooks(page)).requests).toHaveLength(1);

    // Back to How it's built and forward: the answers did not change, so the plan stands.
    await page.getByTestId('wizard-back-btn').click();
    await expect(page.getByTestId('wizard-step-2')).toBeVisible();
    await next(page);
    await expect(page.getByTestId('wizard-planning-heading')).toHaveText('The plan is ready');
    expect((await hooks(page)).requests).toHaveLength(1);

    // Another answer plans again.
    await page.getByTestId('wizard-back-btn').click();
    await page.getByTestId('wizard-stepper-describe').click();
    await page.getByTestId('wizard-project-name').fill('Recipe Box Two');
    await next(page);
    await next(page);
    await expect.poll(async () => (await hooks(page)).requests.length).toBe(2);
  });

  test('Start fresh instead drops the kept plan too', async ({ page }) => {
    await openWizard(page, 'preview=none');
    await toPlanning(page);
    await toReview(page);
    await page.keyboard.press('Escape');
    await page.getByTestId('wizard-guard-keep').click();
    await page.getByTestId('home-new-project-btn').click();
    await page.getByTestId('wizard-start-fresh').click();
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 1 of 5');
    await passStart(page);
    await expect(page.getByTestId('wizard-project-name')).toHaveValue('');
    const kept = await page.evaluate(() => (window as unknown as { __PRISM_PREVIEW_PLAN: { kept: unknown } }).__PRISM_PREVIEW_PLAN.kept);
    expect(kept).toBeNull();
  });

  for (const mode of ['dark', 'light'] as const) {
    test(`light and dark: the progress panel and the review keep the panel colour (${mode})`, async ({ page }) => {
      await page.setViewportSize({ width: 1280, height: 900 });
      await page.goto('/?preview=none&plan=manual');
      await expect(page.getByTestId('facet-shell')).toBeVisible();
      if (mode === 'light') await page.getByTestId('theme-toggle-btn').click();
      await expect(page.getByTestId('facet-shell')).toHaveAttribute('data-theme-mode', mode);
      await openProjects(page);
      await page.getByTestId('home-new-project-btn').click();
      await toPlanning(page);
      await emit(page, outlineReady);
      const modal = page.getByTestId('setup-wizard-modal');
      await expect(modal).toHaveCSS('background-color', PANEL[mode]);
      await expect(page.getByTestId('plan-progress')).toHaveCSS('border-top-width', '1px');
      await expect(page.getByTestId('plan-stage-areas')).toHaveAttribute('data-state', 'running');
      await fail(page, 'usage limit reached');
      await expect(page.getByTestId('wizard-plan-failed')).toBeVisible();
      const color = await page.getByTestId('wizard-plan-failed-sentence').evaluate((el) => getComputedStyle(el).color);
      expect(color).not.toBe(PANEL[mode]);
      await page.getByTestId('wizard-plan-continue').click();
      await finish(page);
      await toReview(page);
      await expect(modal).toHaveCSS('background-color', PANEL[mode]);
      await expect(page.getByTestId('wizard-plan-stats')).toHaveCSS('border-top-width', '1px');
      await expect(page.getByTestId('plan-budget-proposal')).toBeVisible();
    });
  }
});
