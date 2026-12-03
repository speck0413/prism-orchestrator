import { expect, test, type Page } from '@playwright/test';
import { openTab, openView } from './ribbon-nav';

// The Specification view (design spec H1 row 1, batch M7): the real specification file in the editor, with the plan rail.

const SPEC_PATH = 'docs/PRD.md';
const filler = (n: number) => Array.from({ length: n }, (_, i) => `Line ${i + 1} of filler text that makes this section tall enough to scroll.`).join('\n\n');
const SPEC = [
  '# Folio specification',
  '',
  'Opening paragraph.',
  '',
  '## Alpha section',
  '',
  filler(30),
  '',
  '### Alpha detail',
  '',
  filler(30),
  '',
  '## Beta section',
  '',
  filler(30),
  '',
  '## Gamma section',
  '',
  filler(40),
  '',
].join('\n');

type Docs = Record<string, { value: () => string; cursor: () => { line: number; column: number }; goto: (l: number, c?: number) => void }>;
const disk = (page: Page, path: string) =>
  page.evaluate((p) => (window as unknown as { __prismPreviewDisk: { read: (x: string) => string | null } }).__prismPreviewDisk.read(p), path);

async function setup(page: Page, opts: { spec?: string | null; width?: number } = {}) {
  await page.addInitScript(() => {
    (window as unknown as Record<string, unknown>).__PRISM_FILE_POLL_MS = 200;
    window.localStorage.setItem('prism.documentMode.v1', 'live');
  });
  await page.setViewportSize({ width: opts.width ?? 1280, height: 800 });
  await page.goto('/');
  await expect(page.getByTestId('facet-shell')).toBeVisible();
  await page.evaluate(
    ([path, spec]) => {
      const d = (window as unknown as { __prismPreviewDisk: { write: (p: string, c: string) => void; remove: (p: string) => void } }).__prismPreviewDisk;
      if (spec === null) d.remove(path as string);
      else d.write(path as string, spec as string);
    },
    [SPEC_PATH, opts.spec === undefined ? SPEC : opts.spec] as const,
  );
}

const editor = (page: Page) => page.locator(`[data-testid="doc-editor"][data-path="${SPEC_PATH}"]`);

test.describe('The Specification view shows the real file', () => {
  test('Plan › Read opens it in Reading, which cannot be typed in', async ({ page }) => {
    await setup(page);
    await openTab(page, 'plan');
    await page.locator('[data-cmd="spec-read"]').first().click();
    await expect(page.getByTestId('view-prd')).toBeVisible();
    await expect(editor(page)).toHaveAttribute('data-mode', 'read');
    await expect(page.getByTestId('doc-reading')).toContainText('Folio specification');
    await expect(page.getByTestId('view-prd')).not.toContainText('PRD —');
    await expect(page.locator('[data-tab="format"]')).toHaveCount(0);
  });

  test('Plan › Edit… opens it in Live preview with Format selected and the caret in the text', async ({ page }) => {
    await setup(page);
    await openTab(page, 'plan');
    await page.locator('[data-cmd="spec-edit"]').first().click();
    await expect(editor(page)).toHaveAttribute('data-mode', 'live');
    await expect(page.locator('[data-tab="format"]')).toHaveAttribute('aria-selected', 'true');
    await expect(editor(page).locator('.cm-content')).toBeFocused();
    await expect(editor(page)).toContainText('Folio specification');
  });

  test('Ctrl+3 and a file from the Files list open the same editor', async ({ page }) => {
    await setup(page);
    await page.keyboard.press('Control+3');
    await expect(editor(page)).toBeVisible();
    await expect(page.locator('[data-tab="format"]')).toHaveAttribute('aria-selected', 'true');
    await page.keyboard.press('Control+1');
    await page.getByTestId('side-tab-files').click();
    await page.getByTestId('explorer-file-prd').dblclick();
    await expect(editor(page)).toBeVisible();
    await expect(page.locator('[data-testid="doc-editor"]')).toHaveCount(1);
    await expect(page.getByTestId('file-tab-docs/PRD.md')).toHaveCount(0);
  });

  test('typing and saving write the file, and the text on disk is exactly the text', async ({ page }) => {
    await setup(page);
    await openTab(page, 'plan');
    await page.locator('[data-cmd="spec-edit"]').first().click();
    await expect(editor(page).locator('.cm-content')).toBeFocused();
    await page.evaluate(() => (window as unknown as { __prismDocs: Docs }).__prismDocs['docs/PRD.md'].goto(3, 20));
    await page.keyboard.type(' Added sentence.');
    await expect(page.getByTestId('doc-state')).toHaveAttribute('data-state', 'edited');
    expect(await disk(page, SPEC_PATH)).toBe(SPEC);
    await page.keyboard.press('Control+s');
    await expect(page.getByTestId('doc-state')).toHaveAttribute('data-state', 'saved');
    expect(await disk(page, SPEC_PATH)).toBe(SPEC.replace('Opening paragraph.', 'Opening paragraph. Added sentence.'));
  });

  test('while a build runs the header says when agents see a change', async ({ page }) => {
    await page.goto('/?preview=building');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    await page.keyboard.press('Control+3');
    await expect(page.getByTestId('spec-running-hint')).toHaveText('Agents pick up a change at the start of their next step');
  });
});

test.describe('The rail', () => {
  test('On this page lists the headings; a click scrolls to one and puts the caret there', async ({ page }) => {
    await setup(page);
    await openTab(page, 'plan');
    await page.locator('[data-cmd="spec-edit"]').first().click();
    const items = page.locator('[data-testid^="spec-outline-item-"]');
    await expect(items).toHaveText(['Folio specification', 'Alpha section', 'Alpha detail', 'Beta section', 'Gamma section']);
    await expect(items.nth(0)).toHaveAttribute('data-current', 'true');
    await items.nth(3).click();
    await expect(items.nth(3)).toHaveAttribute('data-current', 'true');
    await expect(page.locator('.cm-line', { hasText: 'Beta section' }).first()).toBeInViewport();
    const cursor = await page.evaluate(() => (window as unknown as { __prismDocs: Docs }).__prismDocs['docs/PRD.md'].cursor());
    const text = SPEC.split('\n');
    expect(text[cursor.line - 1]).toBe('## Beta section');
    await expect(editor(page).locator('.cm-content')).toBeFocused();
  });

  test('the current heading follows the scroll', async ({ page }) => {
    await setup(page);
    await page.keyboard.press('Control+3');
    const items = page.locator('[data-testid^="spec-outline-item-"]');
    await expect(items.nth(0)).toHaveAttribute('data-current', 'true');
    await page.locator('.cm-scroller').first().evaluate((el) => (el.scrollTop = el.scrollHeight));
    await expect(items.nth(4)).toHaveAttribute('data-current', 'true');
    await expect(items.nth(0)).toHaveAttribute('data-current', 'false');
    await page.locator('.cm-scroller').first().evaluate((el) => (el.scrollTop = 0));
    await expect(items.nth(0)).toHaveAttribute('data-current', 'true');
  });

  test('the outline works in Reading too', async ({ page }) => {
    await setup(page);
    await openTab(page, 'plan');
    await page.locator('[data-cmd="spec-read"]').first().click();
    const items = page.locator('[data-testid^="spec-outline-item-"]');
    await expect(items).toHaveCount(5);
    await items.nth(4).click();
    await expect(items.nth(4)).toHaveAttribute('data-current', 'true');
    await expect(page.getByTestId('doc-reading').getByRole('heading', { name: 'Gamma section' })).toBeInViewport();
  });

  test('a ticket in the plan selects it and opens Details', async ({ page }) => {
    await setup(page);
    await page.keyboard.press('Control+3');
    const ticket = page.getByTestId('spec-ticket-T03');
    await expect(ticket).toBeVisible();
    await expect(ticket).toHaveAttribute('data-status', /.+/);
    await ticket.click();
    await expect(page.getByTestId('facet-inspector')).toBeVisible();
    await expect(page.getByTestId('inspector-ticket-id')).toHaveText('T03');
    await expect(page.getByTestId('inspector-description').locator('.md-html')).not.toBeEmpty();
  });

  test('every milestone and ticket the plan has is listed, with the real-app check', async ({ page }) => {
    await setup(page);
    await page.keyboard.press('Control+3');
    const rail = page.getByTestId('spec-rail');
    await expect(rail.locator('[data-testid^="spec-milestone-check-"]').first()).toContainText(/Real-app check: (Passed|Pending)/);
    const milestones = await rail.locator('[data-testid^="spec-milestone-"][data-check]').count();
    expect(milestones).toBeGreaterThan(0);
    const ids = (await rail.locator('[data-testid^="spec-ticket-"]').evaluateAll((els) => els.map((e) => (e.getAttribute('data-testid') ?? '').replace('spec-ticket-', '')))).filter(Boolean);
    expect(ids.length).toBeGreaterThan(2);
    // The board lists the same tickets.
    await page.keyboard.press('Control+1');
    for (const id of ids) await expect(page.getByTestId(`kanban-card-${id}`)).toBeVisible();
  });

  test('project facts: id, domain profile and layers sit in About this plan', async ({ page }) => {
    await setup(page);
    await page.keyboard.press('Control+3');
    const about = page.getByTestId('spec-about');
    await expect(about).not.toHaveAttribute('open', '');
    await page.getByTestId('spec-about-toggle').click();
    await expect(page.getByTestId('spec-fact-id')).toContainText(/Project ID: \S+/);
    await expect(page.getByTestId('spec-fact-domain')).toContainText(/Domain profile: \S+/);
    await expect(page.getByTestId('spec-fact-outputs')).toContainText('Output layer(s):');
    await expect(page.getByTestId('spec-fact-layers')).toContainText('→');
  });

  test('the rail is there at 1000 px and gone under it', async ({ page }) => {
    await setup(page, { width: 1000 });
    await page.keyboard.press('Control+3');
    await expect(page.getByTestId('spec-rail')).toBeVisible();
    await page.setViewportSize({ width: 999, height: 800 });
    await expect(page.getByTestId('spec-rail')).toBeHidden();
    await expect(editor(page)).toBeVisible();
    await page.setViewportSize({ width: 1280, height: 800 });
    await expect(page.getByTestId('spec-rail')).toBeVisible();
  });
});

test.describe('A project without a specification file', () => {
  test('shows an empty state, and Create the specification writes a starter from the plan', async ({ page }) => {
    await setup(page, { spec: null });
    await page.keyboard.press('Control+3');
    await expect(page.getByTestId('spec-missing')).toContainText('This project has no specification file yet');
    await expect(page.getByTestId('spec-rail')).toBeVisible();
    await page.getByTestId('spec-create').click();
    await expect(page.getByTestId('spec-missing')).toHaveCount(0);
    await expect(editor(page)).toBeVisible();
    const text = await disk(page, SPEC_PATH);
    expect(text).toMatch(/^# \S/);
    expect(text).toContain('### T01: ');
    await expect(page.locator('[data-testid^="spec-outline-item-"]').first()).toHaveText(text!.split('\n')[0].slice(2));
  });
});

test('the view is reachable from the View tab', async ({ page }) => {
  await setup(page);
  await openView(page, 'prd');
  await expect(page.getByTestId('view-prd')).toBeVisible();
});
