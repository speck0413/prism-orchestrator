import { expect, type Page } from '@playwright/test';

// The new-project wizard's steps, as specs walk them: Start, Describe it (or What to do next),
// How it's built, Planning, Review the plan. Every step's primary button is the next action.

/** The wizard's current primary button. */
export function primary(page: Page) {
  return page.getByTestId('wizard-next-btn');
}

/** Press the primary button once it is enabled (the computer check has to finish on Start). */
export async function next(page: Page): Promise<void> {
  const button = primary(page);
  await expect(button).toBeEnabled();
  await button.click();
}

/** Start -> Describe it, on the "Start something new" path. */
export async function passStart(page: Page): Promise<void> {
  await expect(page.getByTestId('wizard-start-cards')).toBeVisible();
  await next(page);
  await expect(page.getByTestId('wizard-step-1')).toBeVisible();
}

/** From the open wizard to Describe it. */
export const toDescribe = passStart;

/** Describe it -> How it's built (the name must be filled in). */
export async function toSetup(page: Page): Promise<void> {
  await next(page);
  await expect(page.getByTestId('wizard-step-2')).toBeVisible();
}

/** How it's built -> Planning. */
export async function toPlanning(page: Page): Promise<void> {
  await next(page);
  await expect(page.getByTestId('wizard-step-3')).toBeVisible();
}

/** Planning -> Review the plan. */
export async function toReview(page: Page): Promise<void> {
  await next(page);
  await expect(page.getByTestId('wizard-create-btn')).toBeVisible();
}

/** Open a collapsed section by its summary's test id (no-op when it is open). */
export async function openSection(page: Page, summaryTestId: string): Promise<void> {
  const summary = page.getByTestId(summaryTestId);
  if ((await summary.getAttribute('aria-expanded')) !== 'true') await summary.click();
}
