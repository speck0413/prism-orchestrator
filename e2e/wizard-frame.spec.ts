import { expect, test, type Page } from '@playwright/test';
import { docFill, expectFieldValue } from './doc-field';
import { openProjects } from './ribbon-nav';
import { next, openSection, passStart, toPlanning, toReview, toSetup } from './wizard-nav';

// The new-project wizard's frame and the steps before planning, in the browser preview: the title,
// "Step n of N", the stepper, the footer's one primary button, the close guard, the "This computer
// is ready" card, Describe, "How it's built", and the draft that "Keep draft and close" saves.
const PANEL = { dark: 'rgb(28, 31, 37)', light: 'rgb(255, 255, 255)' } as const;

const CLAUDE_OK = { found: true, version: '2.1.4 (Claude Code)', path: '/usr/local/bin/claude', signed_in: true };

async function setComputer(page: Page, value: unknown) {
  await page.evaluate((v) => {
    (window as unknown as { __PRISM_PREVIEW_COMPUTER?: unknown }).__PRISM_PREVIEW_COMPUTER = v;
  }, value);
}

async function pickNext(page: Page, path: string | null) {
  await page.evaluate((p) => {
    (window as unknown as { __PRISM_PICK_FOLDER: () => string | null }).__PRISM_PICK_FOLDER = () => p;
  }, path);
}

async function openWizard(page: Page) {
  // Your projects stays open behind the wizard after it closes.
  if (!(await page.getByTestId('home-new-project-btn').isVisible())) await openProjects(page);
  await page.getByTestId('home-new-project-btn').click();
  await expect(page.getByTestId('setup-wizard-modal')).toBeVisible();
}

test.describe('New project wizard: frame, start, describe, how it is built', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
  });

  test('the frame: title, step count, stepper with clickable finished steps, one primary button bottom-right', async ({ page }) => {
    await openWizard(page);
    await expect(page.getByTestId('wizard-title')).toHaveText('New project');
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 1 of 5');
    const stepper = page.getByTestId('setup-wizard-stepper');
    await expect(stepper).toContainText("StartDescribe itHow it's builtPlanningReview the plan");
    await expect(page.getByTestId('wizard-stepper-start')).toHaveAttribute('aria-current', 'step');
    await expect(page.getByTestId('wizard-stepper-describe')).toBeDisabled();
    await expect(page.getByTestId('wizard-next-btn')).toHaveText('Continue');

    await passStart(page);
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 2 of 5');
    await expect(page.getByTestId('wizard-stepper-start')).toBeEnabled();
    await expect(page.getByTestId('wizard-stepper-start')).toHaveAttribute('data-state', 'done');
    await expect(page.getByTestId('wizard-next-btn')).toHaveText('Continue');
    await page.getByTestId('wizard-project-name').fill('Recipe Box');
    await toSetup(page);
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 3 of 5');
    await expect(page.getByTestId('wizard-next-btn')).toHaveText('Write the plan');
    await toPlanning(page);
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 4 of 5');
    await expect(page.getByTestId('wizard-next-btn')).toHaveText('Review the plan');
    await page.getByTestId('wizard-generate-spec-btn').click();
    await toReview(page);
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 5 of 5');
    await expect(page.getByTestId('wizard-create-btn')).toHaveText('Create and start building');

    // The primary button is the right-most control of the footer.
    const create = await page.getByTestId('wizard-create-btn').boundingBox();
    for (const id of ['wizard-back-btn', 'wizard-cancel-btn', 'wizard-just-create-checkbox']) {
      const box = await page.getByTestId(id).boundingBox();
      expect(box!.x + box!.width).toBeLessThanOrEqual(create!.x + 1);
    }
    expect(create!.y).toBeGreaterThan(600);

    // A finished step can be clicked to go back to it; its answers are still there.
    await page.getByTestId('wizard-stepper-describe').click();
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 2 of 5');
    await expect(page.getByTestId('wizard-project-name')).toHaveValue('Recipe Box');
  });

  test('the stepper follows the start choice: bring in a folder (5) and GitHub (6)', async ({ page }) => {
    await pickNext(page, null);
    await openWizard(page);
    await page.getByTestId('wizard-start-import').click();
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 1 of 5');
    await expect(page.getByTestId('setup-wizard-stepper')).toContainText("StartWhat to do nextHow it's builtPlanningReview the plan");
    await next(page);
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 2 of 5');
    await expect(page.getByTestId('wizard-import-scan-btn')).toBeVisible();
    await expect(page.getByTestId('wizard-next-btn')).toBeDisabled();
    await page.getByTestId('wizard-stepper-start').click();
    await page.getByTestId('wizard-start-github').click();
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 1 of 6');
    await expect(page.getByTestId('setup-wizard-stepper')).toContainText("StartGet the repositoryWhat to do nextHow it's builtPlanningReview the plan");
    await next(page);
    await expect(page.getByTestId('github-start-panel')).toBeVisible();
    await expect(page.getByTestId('github-clone-btn')).toHaveText('Copy it and continue');
    await expect(page.getByTestId('github-clone-btn')).toBeDisabled();
    // Back to Start and the arrow keys move the choice; Enter continues.
    await page.getByTestId('wizard-back-btn').click();
    await page.getByTestId('wizard-start-github').focus();
    await page.keyboard.press('ArrowLeft');
    await expect(page.getByTestId('wizard-start-import')).toHaveAttribute('aria-checked', 'true');
    await page.keyboard.press('ArrowLeft');
    await expect(page.getByTestId('wizard-start-new')).toHaveAttribute('aria-checked', 'true');
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 2 of 5');
    await expect(page.getByTestId('wizard-project-name')).toBeVisible();
  });

  test('Describe links to the other ways of starting', async ({ page }) => {
    await openWizard(page);
    await passStart(page);
    await expect(page.getByTestId('wizard-bring-in-line')).toContainText('Already have code? Bring in a folder or start from GitHub');
    await page.getByTestId('wizard-link-github').click();
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 2 of 6');
    await expect(page.getByTestId('github-start-panel')).toBeVisible();
  });

  test('backdrop clicks are ignored; Escape and Cancel ask once anything has been typed', async ({ page }) => {
    await openWizard(page);
    await page.mouse.click(4, 4);
    await expect(page.getByTestId('setup-wizard-modal')).toBeVisible();
    // Nothing typed: Escape closes at once.
    await page.keyboard.press('Escape');
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);

    await openWizard(page);
    await passStart(page);
    await page.getByTestId('wizard-project-name').fill('Recipe Box');
    await page.mouse.click(4, 4);
    await expect(page.getByTestId('setup-wizard-modal')).toBeVisible();
    await expect(page.getByTestId('wizard-close-guard')).toHaveCount(0);

    // Escape asks. Go back keeps everything where it was.
    await page.keyboard.press('Escape');
    const guard = page.getByTestId('wizard-close-guard');
    await expect(guard).toContainText('Close the new-project setup?');
    await expect(page.getByTestId('wizard-guard-keep')).toHaveText('Keep draft and close');
    await expect(page.getByTestId('wizard-guard-discard')).toHaveText('Discard the draft');
    await page.mouse.click(4, 4);
    await expect(guard).toBeVisible();
    await page.getByTestId('wizard-guard-back').click();
    await expect(guard).toHaveCount(0);
    await expect(page.getByTestId('wizard-project-name')).toHaveValue('Recipe Box');

    // Cancel asks too; Discard closes and keeps nothing.
    await page.getByTestId('wizard-cancel-btn').click();
    await expect(guard).toBeVisible();
    await page.getByTestId('wizard-guard-discard').click();
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);
    await openWizard(page);
    await expect(page.getByTestId('wizard-draft-strip')).toHaveCount(0);
    await passStart(page);
    await expect(page.getByTestId('wizard-project-name')).toHaveValue('');

    // The close button asks as well.
    await page.getByTestId('wizard-project-name').fill('Again');
    await page.getByTestId('wizard-close').click();
    await expect(guard).toBeVisible();
    await page.getByTestId('wizard-guard-keep').click();
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);
  });

  test('Keep draft and close saves the answers; New project offers to continue, or to start fresh', async ({ page }) => {
    await openWizard(page);
    await passStart(page);
    await page.getByTestId('wizard-project-name').fill('Recipe Box');
    await docFill(page, 'wizard-q1-user', 'Home cooks');
    await docFill(page, 'wizard-q2-workflows', 'Save a recipe, search recipes');
    await page.keyboard.press('Escape');
    await page.getByTestId('wizard-guard-keep').click();
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);

    await openWizard(page);
    await expect(page.getByTestId('wizard-draft-strip')).toContainText('Continuing where you left off');
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 2 of 5');
    await expect(page.getByTestId('wizard-project-name')).toHaveValue('Recipe Box');
    await expectFieldValue(page, 'wizard-q1-user', 'Home cooks');
    await expectFieldValue(page, 'wizard-q2-workflows', 'Save a recipe, search recipes');

    // Start fresh instead clears it, now and for the next time.
    await page.getByTestId('wizard-start-fresh').click();
    await expect(page.getByTestId('wizard-draft-strip')).toHaveCount(0);
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 1 of 5');
    await passStart(page);
    await expect(page.getByTestId('wizard-project-name')).toHaveValue('');
    await page.getByTestId('wizard-cancel-btn').click();
    await openWizard(page);
    await expect(page.getByTestId('wizard-draft-strip')).toHaveCount(0);
  });

  test('a kept draft resumes on How it is built with the choices made there', async ({ page }) => {
    await openWizard(page);
    await passStart(page);
    await page.getByTestId('wizard-project-name').fill('Recipe Box');
    await toSetup(page);
    await page.getByTestId('wizard-permission-everything').check();
    await page.keyboard.press('Escape');
    await page.getByTestId('wizard-guard-keep').click();
    await openWizard(page);
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 3 of 5');
    await expect(page.getByTestId('wizard-permission-everything')).toBeChecked();
  });

  test('This computer is ready: one collapsed card; opening it lists the checks', async ({ page }) => {
    await openWizard(page);
    const card = page.getByTestId('wizard-computer-check');
    await expect(card).toHaveAttribute('data-state', 'ready');
    await expect(page.getByTestId('wizard-computer-summary-text')).toHaveText(
      'This computer is ready: Claude Code 2.1.4 is signed in, Git 2.47.0 is installed',
    );
    await expect(page.getByTestId('wizard-check-claude-installed')).toBeHidden();
    await page.getByTestId('wizard-computer-summary').click();
    await expect(page.getByTestId('wizard-check-claude-installed')).toContainText('Claude Code is installed');
    await expect(page.getByTestId('wizard-check-claude-signed-in')).toContainText('Claude Code is signed in');
    await expect(page.getByTestId('wizard-check-git')).toContainText('Git is installed');
    await expect(page.getByTestId('wizard-check-gh')).toContainText('GitHub CLI (optional)');
    await expect(page.getByTestId('wizard-check-others')).toContainText('OpenCode');
    await expect(page.getByTestId('wizard-next-btn')).toBeEnabled();
  });

  test('a failing required check opens the card with the problem first and turns Continue off until Check again passes', async ({ page }) => {
    await setComputer(page, { claude: { found: false, version: null, path: null, signed_in: null } });
    await openWizard(page);
    const card = page.getByTestId('wizard-computer-check');
    await expect(card).toHaveAttribute('data-state', 'problem');
    await expect(page.getByTestId('wizard-check-claude-installed')).toBeVisible();
    await expect(page.getByTestId('wizard-check-claude-installed')).toContainText('Claude Code was not found');
    await expect(page.getByTestId('wizard-check-claude-installed')).toHaveAttribute('data-tone', 'bad');
    // The problem is the first row.
    await expect(card.locator('[data-testid^="wizard-check-"]').first()).toHaveAttribute('data-testid', 'wizard-check-claude-installed');
    await expect(page.getByTestId('wizard-next-btn')).toBeDisabled();
    // Still failing after Check again.
    await page.getByTestId('wizard-check-again').click();
    await expect(card).toHaveAttribute('data-state', 'problem');
    await expect(page.getByTestId('wizard-next-btn')).toBeDisabled();
    // Fixed: Check again clears it.
    await setComputer(page, { claude: CLAUDE_OK });
    await page.getByTestId('wizard-check-again').click();
    await expect(card).toHaveAttribute('data-state', 'ready');
    await expect(page.getByTestId('wizard-next-btn')).toBeEnabled();
  });

  test('not signed in blocks; a Claude Code that cannot say is shown as installed only and does not block; Git is required', async ({ page }) => {
    await setComputer(page, { claude: { ...CLAUDE_OK, signed_in: false } });
    await openWizard(page);
    await expect(page.getByTestId('wizard-check-claude-signed-in')).toContainText('Claude Code is not signed in');
    await expect(page.getByTestId('wizard-next-btn')).toBeDisabled();

    await setComputer(page, { claude: { ...CLAUDE_OK, signed_in: null } });
    await page.getByTestId('wizard-check-again').click();
    await expect(page.getByTestId('wizard-next-btn')).toBeEnabled();
    await expect(page.getByTestId('wizard-computer-summary-text')).toHaveText(
      'This computer is ready: Claude Code 2.1.4 is installed, Git 2.47.0 is installed',
    );
    await page.getByTestId('wizard-computer-summary').click();
    await expect(page.getByTestId('wizard-check-claude-signed-in')).toContainText('Sign-in not checked');
    await expect(page.getByTestId('wizard-check-claude-signed-in')).toContainText('without sending a question');

    await setComputer(page, { claude: CLAUDE_OK, git: { found: false, version: null, signed_in: null } });
    await page.getByTestId('wizard-check-again').click();
    await expect(page.getByTestId('wizard-check-git')).toContainText('Git was not found');
    await expect(page.getByTestId('wizard-next-btn')).toBeDisabled();
  });

  test('Describe: an empty name keeps the button on and focuses the name with a message', async ({ page }) => {
    await openWizard(page);
    await passStart(page);
    await expect(page.getByTestId('wizard-next-btn')).toBeEnabled();
    await page.getByTestId('wizard-next-btn').click();
    await expect(page.getByTestId('wizard-project-name-error')).toHaveText('Give it a name.');
    await expect(page.getByTestId('wizard-project-name')).toBeFocused();
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 2 of 5');
    await page.getByTestId('wizard-project-name').fill('Recipe Box');
    await expect(page.getByTestId('wizard-project-name-error')).toHaveCount(0);
    await page.getByTestId('wizard-next-btn').click();
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 3 of 5');
  });

  test('Describe: where it will live, and what each folder turns out to be', async ({ page }) => {
    await pickNext(page, '/home/me/Documents/blank');
    await openWizard(page);
    await passStart(page);
    await expect(page.getByText('Where it will live')).toBeVisible();
    await page.getByTestId('wizard-choose-folder-btn').click();
    await expect(page.getByTestId('wizard-workspace-root')).toHaveValue('/home/me/Documents/blank');
    await expect(page.getByTestId('wizard-folder-note')).toHaveCount(0);

    await pickNext(page, '/home/me/readonly-folder');
    await page.getByTestId('wizard-choose-folder-btn').click();
    await expect(page.getByTestId('wizard-folder-note')).toContainText('cannot write');

    await pickNext(page, '/home/me/Documents/non-empty-stuff');
    await page.getByTestId('wizard-choose-folder-btn').click();
    await expect(page.getByTestId('wizard-folder-note')).toContainText('already has files');
    await page.getByTestId('wizard-folder-import-instead').click();
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 2 of 5');
    await expect(page.getByTestId('setup-wizard-stepper')).toContainText('What to do next');
    await expect(page.getByTestId('wizard-workspace-root')).toHaveValue('/home/me/Documents/non-empty-stuff');

    // The picker was cancelled: nothing changes.
    await pickNext(page, null);
    await page.getByTestId('wizard-choose-folder-btn').click();
    await expect(page.getByTestId('wizard-workspace-root')).toHaveValue('/home/me/Documents/non-empty-stuff');
  });

  test("How it's built: the usual setup, two pickers behind Change who does what, radios, a collapsed Advanced", async ({ page }) => {
    await openWizard(page);
    await passStart(page);
    await page.getByTestId('wizard-project-name').fill('Recipe Box');
    await toSetup(page);
    await expect(page.getByTestId('wizard-setup-sentence')).toContainText('plans and reviews,');
    await expect(page.getByTestId('wizard-setup-sentence')).toContainText(
      'using Claude Code. Each finished feature is tried in the real app, the way a person would use it.',
    );
    await expect(page.getByTestId('wizard-planning-model-select')).toHaveCount(0);
    await openSection(page, 'wizard-who-toggle');
    const planner = page.getByTestId('wizard-planning-model-select');
    const builder = page.getByTestId('wizard-execution-model-select');
    await expect(planner).toHaveAttribute('data-model', /.+/);
    const before = await builder.getAttribute('data-model');
    await builder.click();
    const options = page.locator('[data-testid^="model-picker-option-"]');
    await expect(options.first()).toBeVisible();
    const ids = (await options.evaluateAll((els) => els.map((e) => e.getAttribute('data-testid') ?? ''))).map((t) =>
      t.replace('model-picker-option-', ''),
    );
    const other = ids.find((id) => id && id !== before)!;
    await page.getByTestId(`model-picker-option-${other}`).click();
    await expect(builder).toHaveAttribute('data-model', other);

    // Permission: two radios; the project's own commands is the default.
    await expect(page.getByTestId('wizard-permission-project')).toBeChecked();
    await page.getByTestId('wizard-permission-everything').check();
    await expect(page.getByTestId('wizard-permission-explanation')).toContainText('without stopping to ask');
    await page.getByTestId('wizard-permission-project').check();

    // Advanced is closed; open, it holds how work flows, the AI coding tool and the suggestions switch.
    await expect(page.getByTestId('wizard-workflow-select')).toHaveCount(0);
    await openSection(page, 'wizard-advanced-toggle');
    await expect(page.getByTestId('wizard-workflow-select')).toBeVisible();
    await expect(page.getByTestId('wizard-harness-select')).toContainText('Claude Code');
    await expect(page.getByTestId('wizard-suggest-checkbox')).toBeChecked();
    await expect(page.getByTestId('wizard-advanced')).toContainText('Suggest edge cases and sharper wording after planning');
  });

  test('the default path never shows PRD, slice, harness, MCP or "Technical name"', async ({ page }) => {
    const modal = page.getByTestId('setup-wizard-modal');
    const banned = /\b(PRD|slices?|harness|MCP)\b|Technical name/i;
    await openWizard(page);
    await expect(modal).toBeVisible();
    await page.getByTestId('wizard-computer-summary').click();
    await expect(modal).not.toContainText(banned);
    await passStart(page);
    await expect(modal).not.toContainText(banned);
    await page.getByTestId('wizard-project-name').fill('Recipe Box');
    await toSetup(page);
    await expect(modal).not.toContainText(banned);
    await openSection(page, 'wizard-who-toggle');
    await expect(modal).not.toContainText(banned);
    // The technical names are tooltips.
    await expect(page.getByTestId('wizard-permission-card').locator('[title*="project_commands"]')).toHaveCount(1);
  });

  for (const mode of ['dark', 'light'] as const) {
    test(`light and dark: the frame uses the panel colour and the stepper stays readable (${mode})`, async ({ page }) => {
      if (mode === 'light') await page.getByTestId('theme-toggle-btn').click();
      await expect(page.getByTestId('facet-shell')).toHaveAttribute('data-theme-mode', mode);
      await openWizard(page);
      const modal = page.getByTestId('setup-wizard-modal');
      await expect(modal).toHaveCSS('background-color', PANEL[mode]);
      await expect(modal).toHaveCSS('background-image', 'none');
      const current = page.getByTestId('wizard-stepper-start');
      const color = await current.evaluate((el) => getComputedStyle(el).color);
      expect(color).not.toBe(PANEL[mode]);
      await expect(page.getByTestId('wizard-computer-check')).toHaveCSS('border-top-width', '1px');
      await passStart(page);
      await expect(page.getByTestId('wizard-project-name')).toBeVisible();
    });
  }

  test('1100 px wide: 860 px dialog, no sideways scroll, primary button in view; under 900 px it fills the window', async ({ page }) => {
    await page.setViewportSize({ width: 1100, height: 800 });
    await openWizard(page);
    for (const step of ['start', 'describe', 'setup']) {
      if (step === 'describe') await passStart(page);
      if (step === 'setup') {
        await page.getByTestId('wizard-project-name').fill('Recipe Box');
        await toSetup(page);
      }
      const box = await page.getByTestId('setup-wizard-modal').boundingBox();
      expect(box!.width).toBeLessThanOrEqual(860);
      expect(box!.width).toBeGreaterThanOrEqual(840);
      const overflow = await page.getByTestId('wizard-body').evaluate((el) => el.scrollWidth - el.clientWidth);
      expect(overflow).toBeLessThanOrEqual(1);
      await expect(page.getByTestId('wizard-next-btn')).toBeInViewport();
    }
    await page.setViewportSize({ width: 800, height: 700 });
    const small = await page.getByTestId('setup-wizard-modal').boundingBox();
    expect(small!.width).toBe(800);
    expect(small!.height).toBe(700);
    await expect(page.getByTestId('wizard-next-btn')).toBeInViewport();
  });
});
