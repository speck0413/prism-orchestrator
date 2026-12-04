import { expect, type Page } from '@playwright/test';

/** Select a ribbon tab (Home, Plan, Review, View, Settings) by its id. */
export async function openTab(page: Page, tab: 'home' | 'plan' | 'review' | 'view' | 'settings' | 'ticket' | 'file' | 'format') {
  await page.locator(`[data-tab="${tab}"]`).click();
}

/** Switch the main area to a view through the View tab (Board = kanban, Activity = board…). */
export async function openView(page: Page, view: 'kanban' | 'board' | 'gantt' | 'matrix' | 'prd') {
  await openTab(page, 'view');
  await page.getByTestId(`view-tab-${view}`).click();
}

/** Home › Projects: the "Your projects" page. */
export async function openProjects(page: Page) {
  await openTab(page, 'home');
  await page.getByTestId('activity-home-btn').click();
}

/** Home › Try it › Open the app › Checked version / Latest work in progress. */
export async function launchApp(page: Page, mode: 'stable' | 'experimental') {
  await openTab(page, 'home');
  await page.getByTestId('launch-app-btn').click();
  await page.getByTestId(`launch-mode-${mode}`).click();
}

/** The names of every ribbon command visible on the open tab, in order. */
export async function visibleCommandIds(page: Page): Promise<string[]> {
  return page.locator('[data-testid="ribbon-command-row"] [data-cmd]').evaluateAll((els) =>
    els.map((e) => (e as HTMLElement).dataset.cmd as string),
  );
}

export async function expectNoClip(page: Page) {
  const clipped = await page
    .getByTestId('ribbon-command-row')
    .evaluate((e) => e.scrollWidth > e.clientWidth + 1);
  expect(clipped).toBe(false);
}

/** The ribbon (tab row 40 + command row 60) and the status bar are the whole fixed chrome. */
export async function assertChromeBudget(page: Page) {
  const ribbon = await page.getByTestId('facet-ribbon').boundingBox();
  const statusBar = await page.getByTestId('facet-status-bar').boundingBox();
  expect(ribbon).not.toBeNull();
  expect(statusBar).not.toBeNull();
  expect(ribbon!.height).toBeLessThanOrEqual(100);
  expect(statusBar!.height).toBe(22);
  expect(ribbon!.height + statusBar!.height).toBeLessThanOrEqual(122);
}
