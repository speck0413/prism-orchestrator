import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { gotoSection } from './settings-nav';
import { setTheme, type Theme } from './surfaces';

// Add-on packs in the app: the approval card in Needs you, the Add-ons list in Settings, a human
// gate's brief above its buttons, and a ticket's required evidence in Details. With no pack
// installed none of it is drawn. The `?preview=packs` scenario is `?preview=needs` plus one new add-on.

async function open(page: Page, scenario: string, theme: Theme = 'light') {
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto(`/?preview=${scenario}`);
  await expect(page.getByTestId('facet-shell')).toBeVisible();
  await setTheme(page, theme);
}

async function noSeriousViolations(page: Page) {
  await page.waitForTimeout(300);
  const result = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa']).analyze();
  const bad = result.violations.filter((v) => v.impact === 'serious' || v.impact === 'critical');
  expect(bad.map((v) => `${v.id}: ${v.help}`)).toEqual([]);
}

for (const theme of ['light', 'dark'] as Theme[]) {
  test(`a new add-on asks for approval in Needs you, and Approve answers it (${theme})`, async ({ page }) => {
    await open(page, 'packs', theme);
    await page.getByTestId('run-primary').getByRole('button').click();
    await expect(page.getByTestId('needs-title')).toHaveText('Needs you (8)');
    const card = page.getByTestId('run-status-needs-sv');
    await expect(card).toHaveAttribute('data-request-kind', 'pack_needs_approval');
    await expect(card).toContainText('The add-on sv 0.1.0 needs your approval');
    await noSeriousViolations(page);
    await page.getByTestId('pack-approve-sv').click();
    await expect(page.getByTestId('pack-approve-sv')).toHaveCount(0);
  });

  test(`the gate shows its brief above the buttons (${theme})`, async ({ page }) => {
    await open(page, 'packs', theme);
    await page.getByTestId('run-primary').getByRole('button').click();
    const brief = page.getByTestId('gate-brief-T03');
    await expect(brief).toContainText('Brief for T03');
    await expect(page.getByTestId('gate-brief-summary-T03')).toHaveText('Brief: 2 points, nothing blocking.');
    const briefBox = await brief.boundingBox();
    const approveBox = await page.getByTestId('needs-gate-approve-T03').boundingBox();
    expect(briefBox && approveBox && briefBox.y < approveBox.y).toBe(true);
    // A gate without a brief is the card it always was.
    await expect(page.getByTestId('gate-brief-T05')).toHaveCount(0);
    await noSeriousViolations(page);
  });

  test(`Details lists the required evidence with the digest's line (${theme})`, async ({ page }) => {
    await open(page, 'packs', theme);
    await page.getByTestId('kanban-card-T03').click();
    const section = page.getByTestId('inspector-evidence-section');
    await expect(section).toBeVisible();
    await expect(page.getByTestId('evidence-status-Coverage')).toHaveText('present');
    await expect(page.getByTestId('evidence-summary-Coverage')).toContainText('Coverage 96%');
    await expect(page.getByTestId('evidence-status-Waveform')).toHaveText('missing');
    await noSeriousViolations(page);
  });

  test(`Settings lists the add-ons and approves one (${theme})`, async ({ page }) => {
    await open(page, 'packs', theme);
    await page.getByTestId('activity-settings-btn').click();
    await gotoSection(page, 'ai');
    const list = page.getByTestId('addons-list');
    await expect(list).toBeVisible();
    await expect(page.getByTestId('addon-state-sv')).toContainText('Off (not approved)');
    await expect(page.getByTestId('addon-lint-kit')).toContainText('1.2.0');
    await expect(page.getByTestId('addon-state-lint-kit')).toHaveText('On');
    await expect(page.getByTestId('addon-approve-lint-kit')).toHaveCount(0);
    await noSeriousViolations(page);
    await page.getByTestId('addon-approve-sv').click();
    await expect(page.getByTestId('addon-state-sv')).toHaveText('On');
    await expect(page.getByTestId('addon-approve-sv')).toHaveCount(0);
  });
}

test('with no add-on installed nothing about add-ons is drawn', async ({ page }) => {
  await open(page, 'needs');
  await page.getByTestId('run-primary').getByRole('button').click();
  await expect(page.getByTestId('needs-title')).toHaveText('Needs you (7)');
  await expect(page.getByTestId('gate-brief-T03')).toHaveCount(0);
  await page.getByTestId('kanban-card-T03').click();
  await expect(page.getByTestId('inspector-evidence-section')).toHaveCount(0);
  await page.getByTestId('activity-settings-btn').click();
  await gotoSection(page, 'ai');
  await expect(page.getByTestId('addons-list')).toHaveCount(0);
});
