import { expectFieldValue } from './doc-field';
import { expect, test, type Page } from '@playwright/test';
import { openProjects } from './ribbon-nav';
import { gotoSection } from './settings-nav';
import { openSection, passStart, toReview } from './wizard-nav';

// The wizard's helpers for people who are not specialists, in the browser preview
// (`?preview=suggestions` stands in for the planner): sharper wording for vague answers, "what
// should happen when...?" questions, and "how we'll know it works". Every card is one click on a
// concrete option, with Edit and "None of these"; one card at a time; at most 3 items per card.
// The real planner calls, storage and prompts are covered by the Rust tests.
test.describe('Planning suggestions', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
  });

  async function openWizard(page: Page, scenario = 'suggestions') {
    await page.goto(`/?preview=${scenario}`);
    await openProjects(page);
    await page.getByTestId('home-new-project-btn').click();
    await passStart(page);
    await page.getByTestId('wizard-project-name').fill('Paper Tool');
  }

  /** Describe -> How it's built -> Planning (it starts by itself) -> Review the plan. */
  async function buildPlan(page: Page) {
    await page.getByTestId('wizard-next-btn').click();
    await page.getByTestId('wizard-next-btn').click();
    await toReview(page);
  }

  /** Open "Tighten the plan": the questions and checks start. */
  async function openTighten(page: Page) {
    await page.getByTestId('wizard-tighten-toggle').click();
  }

  async function lastCreate(page: Page) {
    return page.evaluate(
      () =>
        (window as unknown as { __prismPreviewLastCreate?: Record<string, unknown> })
          .__prismPreviewLastCreate,
    );
  }

  test('a vague answer shows two sharper rewrites; one click replaces it and keeps the original', async ({
    page,
  }) => {
    await openWizard(page);
    await page.getByTestId('wizard-q2-workflows').fill('Open, merge and fill in PDFs');
    await page.getByTestId('wizard-q3-constraints').fill('It should be fast');
    await page.getByTestId('wizard-next-btn').click();

    await expect(page.getByTestId('wizard-rewrite-card')).toBeVisible();
    await expect(page.getByTestId('wizard-step-1')).toHaveCount(0);
    await expect(page.getByTestId('wizard-rewrite-original')).toHaveText('It should be fast');
    await expect(page.getByTestId('wizard-rewrite-why')).toContainText('fast');
    await expect(page.getByTestId('wizard-rewrite-option-0')).toContainText('under 2 seconds');
    await expect(page.getByTestId('wizard-rewrite-option-1')).toContainText('under 100 ms');
    await expect(page.getByTestId('wizard-rewrite-option-2')).toHaveCount(0);
    await expect(page.getByTestId('wizard-rewrite-none')).toHaveText("I'll describe it myself");

    await page.getByTestId('wizard-rewrite-option-0').click();
    await expect(page.getByTestId('wizard-rewrite-card')).toHaveCount(0);
    await expect(page.getByTestId('wizard-step-2')).toBeVisible();

    // The chosen words are now the answer; build the plan and create: both texts are kept.
    await page.getByTestId('wizard-back-btn').click();
    await expectFieldValue(page, 'wizard-q3-constraints', /under 2 seconds/);
    await buildPlan(page);
    // The suggestions are optional: open them and skip them for good.
    await openTighten(page);
    await expect(page.getByTestId('wizard-edge-card')).toBeVisible();
    await page.getByTestId('wizard-skip-suggestions').click();
    await expect(page.getByTestId('wizard-edge-card')).toHaveCount(0);
    await expect(page.getByTestId('wizard-create-btn')).toBeEnabled();
    await page.getByTestId('wizard-create-btn').click();
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);
    const created = (await lastCreate(page)) as { spec_record: { clarifications: unknown[] } };
    expect(created.spec_record.clarifications).toEqual([
      {
        field: 'constraints',
        original: 'It should be fast',
        chosen: expect.stringContaining('under 2 seconds'),
      },
    ]);
  });

  test('a rewrite can be edited first, or declined with "I\'ll describe it myself"', async ({ page }) => {
    await openWizard(page);
    await page.getByTestId('wizard-q2-workflows').fill('A modern editor');
    await page.getByTestId('wizard-next-btn').click();
    await page.getByTestId('wizard-rewrite-edit-1').click();
    await expect(page.getByTestId('wizard-rewrite-text')).toHaveValue(/under 100 ms/);
    await page.getByTestId('wizard-rewrite-text').fill('Edit PDFs; every button answers in under 50 ms');
    await page.getByTestId('wizard-rewrite-use').click();
    await expect(page.getByTestId('wizard-step-2')).toBeVisible();
    await page.getByTestId('wizard-back-btn').click();
    await expectFieldValue(page, 'wizard-q2-workflows', 'Edit PDFs; every button answers in under 50 ms');

    // Declined: the person stays on the form with their own words, and is not asked again.
    await page.getByTestId('wizard-q2-workflows').fill('An easy editor');
    await page.getByTestId('wizard-next-btn').click();
    await page.getByTestId('wizard-rewrite-none').click();
    await expect(page.getByTestId('wizard-rewrite-card')).toHaveCount(0);
    await expect(page.getByTestId('wizard-step-1')).toBeVisible();
    await expectFieldValue(page, 'wizard-q2-workflows', 'An easy editor');
    await page.getByTestId('wizard-next-btn').click();
    await expect(page.getByTestId('wizard-step-2')).toBeVisible();
  });

  test('only vague answers get a card, one at a time, at most three in a session', async ({ page }) => {
    await openWizard(page);
    await page.getByTestId('wizard-q1-user').fill('Someone who wants it easy');
    await page.getByTestId('wizard-q2-workflows').fill('Fast, modern, good PDF editing');
    await page.getByTestId('wizard-q3-constraints').fill('An editor like Photoshop');
    await page.getByTestId('wizard-next-btn').click();
    await expect(page.getByTestId('wizard-rewrite-card')).toHaveCount(1);
    await expect(page.getByTestId('wizard-card-progress')).toHaveText('1 of 3');
    await page.getByTestId('wizard-rewrite-option-0').click();
    await expect(page.getByTestId('wizard-rewrite-card')).toHaveCount(1);
    await expect(page.getByTestId('wizard-card-progress')).toHaveText('2 of 3');
    await page.getByTestId('wizard-rewrite-option-1').click();
    await expect(page.getByTestId('wizard-card-progress')).toHaveText('3 of 3');
    await page.getByTestId('wizard-rewrite-option-0').click();
    await expect(page.getByTestId('wizard-step-2')).toBeVisible();

    // A measurable answer is left alone.
    await page.getByTestId('wizard-back-btn').click();
    await page.getByTestId('wizard-q2-workflows').fill('Opens a file in under 2 seconds');
    await page.getByTestId('wizard-next-btn').click();
    await expect(page.getByTestId('wizard-step-2')).toBeVisible();
  });

  test('edge-case questions come one per card with 2 or 3 answers, a free-text way out and Edit', async ({
    page,
  }) => {
    await openWizard(page);
    await page.getByTestId('wizard-q2-workflows').fill('Open, merge and fill in PDFs');
    await buildPlan(page);

    // The plan is there to read; "Tighten the plan" is closed and says how many suggestions it has.
    await expect(page.getByTestId('wizard-tighten-toggle')).toContainText('Tighten the plan (optional, 8 suggestions)');
    await expect(page.getByTestId('wizard-edge-card')).toHaveCount(0);
    await expect(page.getByTestId('wizard-create-btn')).toBeEnabled();
    // One card at a time: the question, not the checks.
    await openTighten(page);
    await expect(page.getByTestId('wizard-edge-card')).toHaveCount(1);
    await expect(page.getByTestId('wizard-checks-card')).toHaveCount(0);
    await expect(page.getByTestId('wizard-card-progress')).toHaveText('Question 1 of 3');
    await expect(page.getByTestId('wizard-edge-card')).toContainText('password-protected');
    await expect(page.getByTestId('wizard-edge-why')).toBeVisible();
    await expect(page.getByTestId('wizard-edge-option-2')).toHaveText('Open it read-only');
    await expect(page.getByTestId('wizard-edge-option-3')).toHaveCount(0);
    await page.getByTestId('wizard-edge-option-0').click();

    // Question 2 has two answers.
    await expect(page.getByTestId('wizard-card-progress')).toHaveText('Question 2 of 3');
    await expect(page.getByTestId('wizard-edge-option-1')).toBeVisible();
    await expect(page.getByTestId('wizard-edge-option-2')).toHaveCount(0);
    await page.getByTestId('wizard-edge-none').click();
    await page.getByTestId('wizard-edge-text').fill('Ask me which size to use');
    await page.getByTestId('wizard-edge-use').click();

    // Question 3: Edit starts from the answer's words.
    await expect(page.getByTestId('wizard-card-progress')).toHaveText('Question 3 of 3');
    await page.getByTestId('wizard-edge-edit-0').click();
    await expect(page.getByTestId('wizard-edge-text')).toHaveValue(/offer to try repairing/);
    await page.getByTestId('wizard-edge-text').fill('Show what went wrong and offer a copy to try');
    await page.getByTestId('wizard-edge-use').click();

    // Then the checks card.
    await expect(page.getByTestId('wizard-edge-card')).toHaveCount(0);
    await expect(page.getByTestId('wizard-checks-card')).toBeVisible();
    await page.getByTestId('wizard-checks-confirm').click();
    await page.getByTestId('wizard-checks-confirm').click();
    await expect(page.getByTestId('wizard-tighten-done')).toBeVisible();
    await expect(page.getByTestId('wizard-prd-preview')).toBeVisible();
    await expect(page.getByTestId('wizard-prd-preview')).toContainText('Decisions and edge cases');
    await expect(page.getByTestId('wizard-prd-preview')).toContainText('Choice: Ask for the password');
    await expect(page.getByTestId('wizard-prd-preview')).toContainText('Choice: Ask me which size to use');

    // The decisions become criteria of a step.
    await page.getByTestId('wizard-slice-toggle-T01').click();
    await expect(page.getByTestId('wizard-slice-criteria-T01')).toContainText(
      'When a PDF is password-protected, then: Ask for the password',
    );

    await page.getByTestId('wizard-create-btn').click();
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);
    const created = (await lastCreate(page)) as {
      spec_record: { decisions: { question: string; choice: string; user_decided: boolean }[] };
    };
    expect(created.spec_record.decisions).toEqual([
      { question: 'What should happen when a PDF is password-protected?', choice: 'Ask for the password', user_decided: true },
      { question: 'What should happen when two PDFs have different page sizes?', choice: 'Ask me which size to use', user_decided: true },
      { question: 'What should happen when a file is too damaged to open?', choice: 'Show what went wrong and offer a copy to try', user_decided: true },
    ]);
  });

  async function reachChecks(page: Page) {
    await openWizard(page);
    await page.getByTestId('wizard-q2-workflows').fill('Open, merge and fill in PDFs');
    await buildPlan(page);
    await openTighten(page);
    for (let i = 0; i < 3; i += 1) {
      await page.getByTestId('wizard-edge-option-0').click();
    }
    await expect(page.getByTestId('wizard-checks-card')).toBeVisible();
  }

  test('"How we\'ll know it works": 3 checks per card, edit, tick "I\'ll check it myself", add your own', async ({
    page,
  }) => {
    await reachChecks(page);
    // Five proposed checks, three on this card and two on the next.
    await expect(page.getByTestId('wizard-card-progress')).toHaveText('1 of 2');
    await expect(page.getByTestId('wizard-check-0')).toBeVisible();
    await expect(page.getByTestId('wizard-check-2')).toBeVisible();
    await expect(page.getByTestId('wizard-check-3')).toHaveCount(0);
    await expect(page.getByTestId('wizard-check-why-0')).toContainText('first thing');
    await expect(page.getByTestId('wizard-check-add-input')).toHaveCount(0);

    await page.getByTestId('wizard-check-edit-1').click();
    await page.getByTestId('wizard-check-input-1').fill('Merge two PDFs and every page is there, in order.');
    await page.getByTestId('wizard-check-edit-1').click();
    await expect(page.getByTestId('wizard-check-text-1')).toHaveText('Merge two PDFs and every page is there, in order.');
    await page.getByTestId('wizard-check-self-2').check();
    await page.getByTestId('wizard-checks-confirm').click();

    // Second card: the last two checks and "Add your own check" (the list is full at five).
    await expect(page.getByTestId('wizard-card-progress')).toHaveText('2 of 2');
    await expect(page.getByTestId('wizard-check-3')).toBeVisible();
    await expect(page.getByTestId('wizard-check-4')).toBeVisible();
    await expect(page.getByTestId('wizard-check-add')).toBeDisabled();
    await page.getByTestId('wizard-check-include-4').uncheck();
    await expect(page.getByTestId('wizard-check-self-4')).toBeDisabled();
    await expect(page.getByTestId('wizard-checks-confirm')).toHaveText('Confirm 4 checks');
    await page.getByTestId('wizard-checks-confirm').click();
    await expect(page.getByTestId('wizard-tighten-done')).toBeVisible();

    await expect(page.getByTestId('wizard-prd-preview')).toContainText("How we'll know it works");
    await expect(page.getByTestId('wizard-prd-preview')).toContainText('every page is there, in order.');
    await expect(page.getByTestId('wizard-prd-preview')).toContainText('the person will check this one in the final walkthrough');
    await expect(page.getByTestId('wizard-prd-preview')).not.toContainText('Search for a word');
    await page.getByTestId('wizard-create-btn').click();
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);
    const created = (await lastCreate(page)) as {
      spec_record: { checks: { text: string; source: string; user_will_verify: boolean }[] };
    };
    expect(created.spec_record.checks.map((c) => [c.source, c.user_will_verify])).toEqual([
      ['user-confirmed', false],
      ['user-confirmed', false],
      ['user-confirmed', true],
      ['user-confirmed', false],
    ]);
    expect(created.spec_record.checks[1].text).toBe('Merge two PDFs and every page is there, in order.');
  });

  test('"None of these" drops the proposed checks; "Add your own check" brings one back, user-confirmed', async ({
    page,
  }) => {
    await reachChecks(page);
    await page.getByTestId('wizard-checks-none').click();
    await expect(page.getByTestId('wizard-check-include-0')).not.toBeChecked();
    await expect(page.getByTestId('wizard-checks-confirm')).toHaveText('Next checks');
    await page.getByTestId('wizard-checks-confirm').click();
    await expect(page.getByTestId('wizard-checks-confirm')).toHaveText('Continue without checks');

    await page.getByTestId('wizard-check-add-input').fill('Dragging a thumbnail moves the page.');
    await page.getByTestId('wizard-check-add').click();
    await expect(page.getByTestId('wizard-check-text-5')).toHaveText('Dragging a thumbnail moves the page.');
    await expect(page.getByTestId('wizard-check-why-5')).toHaveCount(0);
    await expect(page.getByTestId('wizard-checks-confirm')).toHaveText('Confirm 1 check');
    await page.getByTestId('wizard-check-self-5').check();
    await page.getByTestId('wizard-checks-confirm').click();
    await expect(page.getByTestId('wizard-tighten-done')).toBeVisible();

    await expect(page.getByTestId('wizard-prd-preview')).toContainText(
      'Dragging a thumbnail moves the page. (source: user-confirmed; the person will check this one',
    );
    await expect(page.getByTestId('wizard-prd-preview')).not.toContainText('Open a 50-page PDF');
    await page.getByTestId('wizard-create-btn').click();
    const created = (await lastCreate(page)) as {
      spec_record: { checks: { text: string; source: string; user_will_verify: boolean }[] };
    };
    expect(created.spec_record.checks).toEqual([
      { text: 'Dragging a thumbnail moves the page.', source: 'user-confirmed', user_will_verify: true },
    ]);
  });

  test('at most five checks are kept: "Add your own check" waits until one is dropped', async ({ page }) => {
    await reachChecks(page);
    await page.getByTestId('wizard-checks-confirm').click();
    await page.getByTestId('wizard-check-add-input').fill('A sixth check');
    await expect(page.getByTestId('wizard-check-add')).toBeDisabled();
    await page.getByTestId('wizard-check-include-4').uncheck();
    await expect(page.getByTestId('wizard-check-add')).toBeEnabled();
    await page.getByTestId('wizard-check-add').click();
    await expect(page.getByTestId('wizard-checks-confirm')).toHaveText('Confirm 5 checks');
  });

  test('"Skip suggestions" is remembered: no cards, also after a reload and in Settings', async ({ page }) => {
    await openWizard(page);
    await page.getByTestId('wizard-q2-workflows').fill('A fast editor');
    await page.getByTestId('wizard-next-btn').click();
    await expect(page.getByTestId('wizard-rewrite-card')).toBeVisible();
    await expect(page.getByTestId('wizard-skip-suggestions')).not.toBeChecked();
    await page.getByTestId('wizard-skip-suggestions').click();
    await expect(page.getByTestId('wizard-rewrite-card')).toHaveCount(0);
    // No sharper-wording card although "fast" is vague.
    await page.getByTestId('wizard-next-btn').click();
    await expect(page.getByTestId('wizard-step-2')).toBeVisible();
    await openSection(page, 'wizard-advanced-toggle');
    await expect(page.getByTestId('wizard-suggest-checkbox')).not.toBeChecked();
    await page.getByTestId('wizard-next-btn').click();
    // No questions or checks either: the plan is simply there and "Tighten the plan" is not offered.
    await toReview(page);
    await expect(page.getByTestId('wizard-prd-preview')).toBeVisible();
    await expect(page.getByTestId('wizard-tighten')).toHaveCount(0);
    await expect(page.getByTestId('wizard-edge-card')).toHaveCount(0);
    await expect(page.getByTestId('wizard-checks-card')).toHaveCount(0);
    await expect(page.getByTestId('wizard-create-btn')).toBeEnabled();

    // Still on after a reload.
    await page.reload();
    await openProjects(page);
    await page.getByTestId('home-new-project-btn').click();
    await passStart(page);
    await page.getByTestId('wizard-project-name').fill('Paper Tool');
    await page.getByTestId('wizard-next-btn').click();
    await openSection(page, 'wizard-advanced-toggle');
    await expect(page.getByTestId('wizard-suggest-checkbox')).not.toBeChecked();

    // ... and shown in Settings, where it can be switched back on.
    await page.getByRole('button', { name: 'Cancel' }).click();
    await page.getByTestId('wizard-guard-discard').click();
    await page.keyboard.press('Control+k');
    await page.getByTestId('command-palette-input').fill('Open Settings');
    await page.keyboard.press('Enter');
    await gotoSection(page, 'window');
    await expect(page.getByTestId('settings-skip-suggestions')).toBeChecked();
    await page.getByTestId('settings-skip-suggestions').uncheck();
    await page.getByTestId('settings-save-all-btn').click();
    await expect(page.getByTestId('settings-saved-badge')).toBeVisible();
    await page.reload();
    await openProjects(page);
    await page.getByTestId('home-new-project-btn').click();
    await passStart(page);
    await page.getByTestId('wizard-project-name').fill('Paper Tool');
    await page.getByTestId('wizard-next-btn').click();
    await openSection(page, 'wizard-advanced-toggle');
    await expect(page.getByTestId('wizard-suggest-checkbox')).toBeChecked();
  });

  test('turning "Skip suggestions" on in the middle of the questions ends them at once', async ({ page }) => {
    await openWizard(page);
    await page.getByTestId('wizard-q2-workflows').fill('Open PDFs');
    await buildPlan(page);
    await openTighten(page);
    await expect(page.getByTestId('wizard-edge-card')).toBeVisible();
    await page.getByTestId('wizard-skip-suggestions').click();
    await expect(page.getByTestId('wizard-edge-card')).toHaveCount(0);
    await expect(page.getByTestId('wizard-prd-preview')).toBeVisible();
    await expect(page.getByTestId('wizard-prd-preview')).not.toContainText('Decisions and edge cases');
    await page.getByTestId('wizard-create-btn').click();
    const created = (await lastCreate(page)) as { spec_record: { decisions: unknown[]; checks: unknown[] } };
    expect(created.spec_record.decisions).toEqual([]);
    expect(created.spec_record.checks).toEqual([]);
  });

  test('without the suggestion scenario the wizard shows no cards at all', async ({ page }) => {
    await openWizard(page, 'none');
    await page.getByTestId('wizard-q2-workflows').fill('A fast, easy editor');
    await buildPlan(page);
    await expect(page.getByTestId('wizard-prd-preview')).toBeVisible();
    await expect(page.getByTestId('wizard-tighten')).toHaveCount(0);
    await expect(page.getByTestId('wizard-rewrite-card')).toHaveCount(0);
    await expect(page.getByTestId('wizard-edge-card')).toHaveCount(0);
    await expect(page.getByTestId('wizard-create-btn')).toBeEnabled();
  });
});
