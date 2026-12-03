import { gotoSection } from './settings-nav';
import { expect, test, type Locator, type Page } from '@playwright/test';
import { plainText } from '../ui/src/markdown/plainText';
import { openProjects, openView } from './ribbon-nav';
import { passStart, toReview } from './wizard-nav';

// Formatted text in every read-only place (design spec markdown, M2). `&md=1` in the browser preview puts the
// same sample in each place: bold, a list, a code block, a diagram and hostile HTML. Full-size places must draw
// the diagram; one-line places show a "Diagram" chip and no drawing. No place may show raw markers.

async function noRawMarkers(el: Locator) {
  const text = await el.innerText();
  expect(text).not.toContain('**');
  expect(text).not.toContain('```');
  expect(text).not.toMatch(/^#{1,6} /m);
}

async function safe(page: Page) {
  expect(await page.evaluate(() => (window as unknown as { __pwned?: string }).__pwned)).toBeUndefined();
}

/** A place that shows the whole text: bold, list, code, a drawn diagram, and the hostile HTML as plain words. */
async function expectFullFormatted(page: Page, el: Locator) {
  await expect(el.locator('strong', { hasText: 'bold words' }).first()).toHaveText('bold words');
  await expect(el.locator('li').first()).toContainText('first item');
  await expect(el.locator('pre code').first()).toContainText('const sample = 1;');
  // Diagrams are drawn when they scroll into view.
  await el.locator('.md-diagram').first().scrollIntoViewIfNeeded();
  await expect(el.locator('svg').first()).toBeVisible({ timeout: 15_000 });
  expect(await el.locator('script, img[onerror], iframe').count()).toBe(0);
  await noRawMarkers(el);
  await safe(page);
}

/** A one-line place: bold stays, the diagram is a chip, nothing is drawn. */
async function expectOneLine(page: Page, el: Locator) {
  await expect(el.locator('strong', { hasText: 'bold words' }).first()).toHaveText('bold words');
  await expect(el.locator('.md-chip', { hasText: 'Diagram' })).toBeVisible();
  expect(await el.locator('svg, pre, ul, script').count()).toBe(0);
  await noRawMarkers(el);
  await safe(page);
}

test.describe('plainText', () => {
  test('strips formatting marks and keeps the words', () => {
    expect(plainText('**Bold** and *italic* and `code` and ~~gone~~')).toBe('Bold and italic and code and gone');
    expect(plainText('# Title\n\n## Sub\n\n- one\n- two\n1. three')).toBe('Title Sub one two three');
    expect(plainText('[a link](https://example.com/x) and ![alt text](pic.png)')).toBe('a link and alt text');
    expect(plainText('> [!warning] Careful\n> text')).toBe('Careful text');
    expect(plainText('- [x] done\n- [ ] open')).toBe('done open');
    expect(plainText('| A | B |\n|---|---|\n| 1 | 2 |')).toBe('A B 1 2');
  });

  test('a diagram becomes the word Diagram and code keeps its text', () => {
    expect(plainText('Before\n\n```mermaid\nflowchart TD\n A-->B\n```\n\nAfter')).toBe('Before Diagram After');
    expect(plainText('Run:\n```ts\nlet x = 1;\n```')).toBe('Run: let x = 1;');
  });

  test('leaves snake_case, lone stars and ordinary text alone; shortens on request', () => {
    expect(plainText('use make_it_green or 2 * 3 = 6')).toBe('use make_it_green or 2 * 3 = 6');
    expect(plainText(null)).toBe('');
    expect(plainText('abcdefghij', 5)).toBe('abcd…');
    expect(plainText('<b>raw</b> html')).toBe('raw html');
  });
});

test.describe('formatted text in every read-only place', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 900 });
  });

  async function openCards(page: Page) {
    await page.goto('/?preview=cards&md=1');
    await expect(page.getByTestId('kanban-card-T01')).toBeVisible();
  }

  test('Activity: collapsed is one line with a Diagram chip, expanded is the full text with the drawing', async ({ page }) => {
    await openCards(page);
    await openView(page, 'board');
    const entry = page.getByTestId('board-entry-preview-0');
    const text = page.getByTestId('board-entry-text-preview-0');
    await expect(entry).toBeVisible();
    await expectOneLine(page, text);
    await page.getByTestId('board-entry-toggle-preview-0').click();
    await expectFullFormatted(page, page.getByTestId('board-entry-text-preview-0'));
  });

  test('Details: description, done-when lines and the request reason', async ({ page }) => {
    await openCards(page);
    await page.getByTestId('kanban-card-T04').click();
    await expectFullFormatted(page, page.getByTestId('inspector-description'));
    await page.getByTestId('kanban-card-T07').click();
    await expect(page.getByTestId('inspector-ticket-id')).toHaveText('T07');
    await expectFullFormatted(page, page.getByTestId('request-detail-text').first());
  });

  test('Needs-you panel card shows the reason formatted', async ({ page }) => {
    await openCards(page);
    await page.getByTestId('run-primary').getByRole('button').click();
    const detail = page.getByTestId('needs-panel').getByTestId('request-detail-text').first();
    await expectFullFormatted(page, detail);
    // The one-line question never shows markers.
    await noRawMarkers(page.getByTestId('needs-panel'));
  });

  test('Board banner for the planner’s reply is one line with a chip', async ({ page }) => {
    await page.goto('/?preview=phase4&md=1');
    await expect(page.getByTestId('kanban-card-T05')).toBeVisible();
    await page.getByTestId('kanban-card-menu-T05').click();
    await page.getByTestId('card-menu-send-notes').click();
    const banner = page.getByTestId('kanban-feedback-dispatch-banner');
    await expect(banner).toBeVisible();
    await expectOneLine(page, banner);
    expect(await banner.getAttribute('title')).not.toContain('**');
  });

  test('a project link in rendered text opens that file in the app', async ({ page }) => {
    await openCards(page);
    await page.getByTestId('kanban-card-T04').click();
    await page.getByTestId('inspector-description').getByRole('link', { name: 'the plan' }).click();
    // The specification opens in the Specification view, which is the same editor.
    await expect(page.getByTestId('view-prd')).toBeVisible();
    await expect(page.locator('[data-testid="doc-editor"][data-path="docs/PRD.md"]')).toBeVisible();
  });

  test('Settings: the flow descriptions are formatted', async ({ page }) => {
    await page.goto('/?md=1');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    await page.getByTestId('activity-settings-btn').click();
    await gotoSection(page, 'flow');
    await expect(page.getByTestId('workflow-list')).toBeVisible();
    await expectFullFormatted(page, page.getByTestId('workflow-description-prism-e2e'));
  });

  test('Spending: the planner’s reason in Settings is one line', async ({ page }) => {
    await page.goto('/?preview=spendcap&md=1');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    await page.keyboard.press('Control+k');
    await page.getByTestId('command-palette-input').fill('Open Settings');
    await page.keyboard.press('Enter');
    await gotoSection(page, 'spending');
    const box = page.getByTestId('settings-budget-proposal');
    await expect(box).toBeVisible();
    await expectOneLine(page, box);
  });

  test('New project wizard: reply, specification, slice text and warnings', async ({ page }) => {
    await page.goto('/?md=1');
    await openProjects(page);
    await page.getByTestId('home-new-project-btn').click();
    await passStart(page);
    await page.getByTestId('wizard-project-name').fill('Recipe Box');
    await page.getByTestId('wizard-q2-workflows').fill('Save a recipe, search recipes');
    await page.getByTestId('wizard-next-btn').click();
    await page.getByTestId('wizard-next-btn').click();
    await page.getByTestId('wizard-generate-spec-btn').click();
    await toReview(page);
    await expect(page.getByTestId('wizard-prd-preview')).toBeVisible();
    await expectFullFormatted(page, page.getByTestId('wizard-prd-preview-text'));
    await expectOneLine(page, page.getByTestId('wizard-plan-warning-0'));
    await page.getByTestId('wizard-slice-list').locator('[data-testid^="wizard-slice-toggle-"], button').first().click();
    await expectFullFormatted(page, page.getByTestId('wizard-slice-list').locator('[data-testid^="wizard-slice-description-"]').first());
    await expectOneLine(page, page.getByTestId('wizard-slice-list').locator('[data-testid^="wizard-slice-criteria-"] ol > li').first());
  });

  test('Add features review: the specification addendum is rendered by the same renderer', async ({ page }) => {
    await page.goto('/?preview=finished&inc=manual&md=1');
    await expect(page.getByTestId('run-header')).toBeVisible();
    await page.getByTestId('run-primary').getByRole('button').click();
    await page.getByTestId('add-describe-text').fill('Let people sign a PDF.');
    await page.getByTestId('add-plan-btn').click();
    await page.evaluate(() => (window as unknown as { __PRISM_PREVIEW_INCREMENT: { finish: () => void } }).__PRISM_PREVIEW_INCREMENT.finish());
    await page.getByTestId('add-review-btn').click();
    await expectFullFormatted(page, page.getByTestId('add-spec-text'));
  });
});
