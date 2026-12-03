import { expect, type Page } from '@playwright/test';

export type SettingsSectionId = 'ai' | 'spending' | 'permissions' | 'flow' | 'prompts' | 'window' | 'advanced';

/** Show one section of the Settings page (the page is already open). Advanced opens every disclosure, so tests reach any control in it. */
export async function gotoSection(page: Page, id: SettingsSectionId) {
  await page.getByTestId(`settings-nav-${id}`).click();
  await expect(page.getByTestId(`settings-page-${id}`)).toBeVisible();
  if (id === 'advanced') await openAllDisclosures(page);
  // The template list is behind "Choose another template…": tests that work with it open it.
  if (id === 'flow') await showTemplates(page);
}

/** How work flows › Choose another template… (the list is closed until asked for). */
export async function showTemplates(page: Page) {
  const choose = page.getByTestId('workflow-choose-another');
  if ((await choose.getAttribute('aria-expanded')) !== 'true') await choose.click();
  await expect(page.getByTestId('workflow-list')).toBeVisible();
}

/** Open the closed disclosures of the Advanced section. */
export async function openAllDisclosures(page: Page) {
  const toggles = page.locator('[data-testid^="settings-disclosure-toggle-"][aria-expanded="false"]');
  while ((await toggles.count()) > 0) await toggles.first().click();
}
