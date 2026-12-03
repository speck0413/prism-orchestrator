import { expect, type Page } from '@playwright/test';

export type SettingsSectionId = 'ai' | 'spending' | 'permissions' | 'flow' | 'prompts' | 'window' | 'advanced';

/** Show one section of the Settings page (the page is already open). */
export async function gotoSection(page: Page, id: SettingsSectionId) {
  await page.getByTestId(`settings-nav-${id}`).click();
  await expect(page.getByTestId(`settings-page-${id}`)).toBeVisible();
}
