import { expect, test, type Locator, type Page } from '@playwright/test';
import { PRISM_TOKENS } from '../ui/src/theme/tokens';
import {
  addColumnEdits,
  addRowEdit,
  cellAt,
  cellStart,
  cycleAlignEdit,
  neighbourCell,
  parseTable,
  tidyTable,
} from '../ui/src/editor/extensions/tableModel';
import { isLargeFile } from '../ui/src/editor/extensions/modes';

// Live preview II (design spec I2, I4, J2, J3, K4, batch M5): code blocks, callouts, tables, pictures, diagrams
// and template tags. Each is drawn off the caret and shows its source on it; the document text never changes by
// looking at it.

const DOC = [
  '# Blocks', // 1
  '', // 2
  '```js', // 3
  'let a = 1;', // 4
  '```', // 5
  '', // 6
  '> [!note] Heads up', // 7
  '> body text here', // 8
  '', // 9
  '> [!warning]- Folded', // 10
  '> hidden body', // 11
  '', // 12
  '| name | qty | note |', // 13
  '|:-----|----:|------|', // 14
  '| ant  | 1   | x    |', // 15
  '| bee  | 22  | y    |', // 16
  '', // 17
  '```mermaid', // 18
  'flowchart LR', // 19
  '  A[Start] --> B[End]', // 20
  '```', // 21
  '', // 22
  '![logo](images/logo.png)', // 23
  '', // 24
  '![remote](https://example.com/p.png)', // 25
  '', // 26
  '![escape](../../secret.png)', // 27
  '', // 28
  'The last line.', // 29
].join('\n');

const BAD = ['# Bad', '', '```mermaid', 'flowchart LR', '  A[Start --> B', '```', '', 'After.'].join('\n');
const PROMPT = ['You are the {{role}}.', '{{#if has_spec}}', 'Read {{spec_path}} first.', '{{else}}', 'Ask for it.', '{{/if}}', 'Done.'].join('\n');
const LARGE_LINES = Array.from({ length: 21000 }, (_, i) => `line ${i}`).join('\n');
const LARGE_BYTES = `${'x'.repeat(1_100_000)}\nend`;
// A 2x2 PNG.
const PNG = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAABytg0kAAAAFElEQVR4nGP8z8Dwn4EIwESMolGFAIhmAhFSYvExAAAAAElFTkSuQmCC';

const SEED = {
  'docs/blocks.md': DOC,
  'docs/bad.md': BAD,
  '.prism/prompts/planner.md': PROMPT,
  'docs/links.md': 'Open the [prompt](../.prism/prompts/planner.md) now\n\nend',
  'docs/large-lines.md': LARGE_LINES,
  'docs/large-bytes.md': LARGE_BYTES,
};

test.beforeEach(async ({ page }) => {
  await page.addInitScript(
    ({ seed, png }) => {
      const w = window as unknown as Record<string, unknown>;
      w.__PRISM_PREVIEW_SEED_FILES = seed;
      w.__PRISM_PREVIEW_SEED_IMAGES = { 'docs/images/logo.png': png };
      w.__opened = [];
      window.open = ((url?: string | URL) => {
        (w.__opened as unknown[]).push(String(url));
        return null;
      }) as typeof window.open;
    },
    { seed: SEED, png: PNG },
  );
  await page.setViewportSize({ width: 1280, height: 1000 });
  await page.goto('/?preview=phase4');
  await expect(page.getByTestId('facet-shell')).toBeVisible();
});

type Docs = Record<string, { value: () => string; cursor: () => { line: number; column: number }; goto: (l: number, c?: number) => void }>;
const docValue = (page: Page, path: string) => page.evaluate((p) => (window as unknown as { __prismDocs: Docs }).__prismDocs[p].value(), path);
const cursor = (page: Page, path: string) => page.evaluate((p) => (window as unknown as { __prismDocs: Docs }).__prismDocs[p].cursor(), path);
const goto = (page: Page, path: string, line: number, column = 1) =>
  page.evaluate(([p, l, c]) => (window as unknown as { __prismDocs: Docs }).__prismDocs[p].goto(l as number, c as number), [path, line, column] as const);

async function openDoc(page: Page, path = 'docs/blocks.md') {
  await page.getByTestId('side-tab-files').click();
  await page.getByTestId(`explorer-file-${path}`).click();
  const editor = page.locator(`[data-testid="doc-editor"][data-path="${path}"]`);
  await expect(editor).toBeVisible();
  await expect(editor.locator('.cm-content')).toBeFocused();
  return editor;
}
const rgb = (hex: string) => {
  const n = parseInt(hex.slice(1), 16);
  return `rgb(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255})`;
};
const text = (editor: Locator) => editor.locator('.cm-content').innerText();

// Park the caret on the last line, away from every block.
const away = (page: Page, path = 'docs/blocks.md', line = 29) => goto(page, path, line);

test('code blocks: a slim header off the block, the fences on it, highlighted, Copy works, text unchanged', async ({ page, context }) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  const editor = await openDoc(page);
  await away(page);
  const head = editor.getByTestId('doc-code-head');
  await expect(head).toHaveCount(1);
  await expect(head.locator('.cm-lp-codelang')).toHaveText('js');
  expect(await text(editor)).not.toContain('```js');
  const code = editor.locator('.cm-lp-cl').filter({ hasText: 'let a = 1;' });
  await expect(code).toHaveCSS('background-color', rgb(PRISM_TOKENS.dark.surface.sunken));
  await expect(code).toHaveCSS('font-size', '12px');
  await expect(code.locator('.tok-keyword')).toHaveText('let');
  await head.getByTestId('doc-code-copy').click();
  await expect(head.getByTestId('doc-code-copy')).toHaveText('Copied');
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe('let a = 1;');
  // The caret in the block shows both fences.
  await goto(page, 'docs/blocks.md', 4);
  await expect(editor.getByTestId('doc-code-head')).toHaveCount(0);
  expect(await text(editor)).toContain('```js');
  expect(await text(editor)).toMatch(/```\s*\n/);
  // Tab indents inside code.
  await goto(page, 'docs/blocks.md', 4, 1);
  await page.keyboard.press('Tab');
  expect(await docValue(page, 'docs/blocks.md')).toBe(DOC.replace('let a = 1;', '  let a = 1;'));
  await page.keyboard.press('Control+z');
  expect(await docValue(page, 'docs/blocks.md')).toBe(DOC);
  await away(page);
  await expect(editor.getByTestId('doc-code-head')).toHaveCount(1);
});

test('callouts: a box with icon and title in the status tokens; the marker shows on the caret line; fold works', async ({ page }) => {
  const editor = await openDoc(page);
  await away(page);
  const t = PRISM_TOKENS.dark.status;
  const note = editor.locator('.cm-lp-co-running');
  await expect(note).toHaveCount(2);
  await expect(note.first()).toHaveCSS('background-color', rgb(t.running.bg));
  await expect(note.first()).toHaveCSS('border-left-color', rgb(t.running.solid));
  await expect(note.first().locator('svg')).toHaveCount(1);
  await expect(note.first()).toHaveText('Heads up');
  await expect(note.last()).toHaveText('body text here');
  await expect(editor.locator('.cm-lp-co-needsYou').first()).toHaveCSS('background-color', rgb(t.needsYou.bg));
  // On the title line the marker is source; on a body line its `> ` shows.
  await goto(page, 'docs/blocks.md', 7, 3);
  await expect(editor.locator('.cm-line').filter({ hasText: 'Heads up' })).toHaveText('> [!note] Heads up');
  await expect(note.last()).toHaveText('body text here');
  await goto(page, 'docs/blocks.md', 8, 4);
  await expect(editor.locator('.cm-line').filter({ hasText: 'body text here' })).toHaveText('> body text here');
  // `-` folds by default: the body is not shown; the chevron opens it.
  await away(page);
  expect(await text(editor)).not.toContain('hidden body');
  const fold = editor.getByTestId('doc-callout-fold');
  await expect(fold).toHaveAttribute('aria-expanded', 'false');
  await fold.click();
  expect(await text(editor)).toContain('hidden body');
  await expect(fold).toHaveAttribute('aria-expanded', 'true');
  await fold.click();
  expect(await text(editor)).not.toContain('hidden body');
  expect(await docValue(page, 'docs/blocks.md')).toBe(DOC);
});

test('tables: a grid off the caret; a click opens the source with the toolbar; Tab moves between cells', async ({ page }) => {
  const editor = await openDoc(page);
  await away(page);
  const grid = editor.locator('table.cm-lp-grid');
  await expect(grid).toHaveCount(1);
  await expect(grid.locator('th')).toHaveCount(3);
  await expect(grid.locator('th').first()).toHaveCSS('background-color', rgb(PRISM_TOKENS.dark.surface.sunken));
  await expect(grid.locator('td[data-col="1"]').first()).toHaveCSS('text-align', 'right');
  expect(await text(editor)).not.toContain('|');
  await grid.locator('td', { hasText: 'bee' }).click();
  await expect(grid).toHaveCount(0);
  await expect(editor.getByTestId('doc-table-toolbar')).toBeVisible();
  expect(await text(editor)).toContain('| bee  | 22  | y    |');
  expect(await cursor(page, 'docs/blocks.md')).toEqual({ line: 16, column: 3 });
  await page.keyboard.press('Tab');
  expect(await cursor(page, 'docs/blocks.md')).toEqual({ line: 16, column: 10 });
  await page.keyboard.press('Shift+Tab');
  expect(await cursor(page, 'docs/blocks.md')).toEqual({ line: 16, column: 3 });
  expect(await docValue(page, 'docs/blocks.md')).toBe(DOC);
  await away(page);
  await expect(grid).toHaveCount(1);
});

test('table toolbar: Row, Column, Align and Tidy are one undoable change each', async ({ page }) => {
  const editor = await openDoc(page);
  await goto(page, 'docs/blocks.md', 15, 3);
  const bar = editor.getByTestId('doc-table-toolbar');
  await expect(bar).toBeVisible();
  await expect(bar.getByRole('button')).toHaveText(['Row', 'Column', 'Align', 'Tidy']);
  // Row: a new line below the caret's row with the right number of pipes.
  await bar.getByTestId('doc-table-row').click();
  const withRow = DOC.replace('| ant  | 1   | x    |', '| ant  | 1   | x    |\n|  |  |  |');
  expect(await docValue(page, 'docs/blocks.md')).toBe(withRow);
  await expect(editor.locator('.cm-content')).toBeFocused();
  await page.keyboard.press('Control+z');
  expect(await docValue(page, 'docs/blocks.md')).toBe(DOC);
  // Column: one more cell on every line, nothing else touched.
  await bar.getByTestId('doc-table-column').click();
  const lines = DOC.split('\n');
  const withCol = [...lines.slice(0, 12), '| name | qty | note |  |', '|:-----|----:|------|---|', '| ant  | 1   | x    |  |', '| bee  | 22  | y    |  |', ...lines.slice(16)].join('\n');
  expect(await docValue(page, 'docs/blocks.md')).toBe(withCol);
  await page.keyboard.press('Control+z');
  expect(await docValue(page, 'docs/blocks.md')).toBe(DOC);
  // Align: the first column goes left -> centre; then back with undo.
  await goto(page, 'docs/blocks.md', 15, 3);
  await bar.getByTestId('doc-table-align').click();
  expect(await docValue(page, 'docs/blocks.md')).toBe(DOC.replace('|:-----|', '|:----:|'));
  await page.keyboard.press('Control+z');
  expect(await docValue(page, 'docs/blocks.md')).toBe(DOC);
  // Tidy pads the cells so the pipes line up.
  await bar.getByTestId('doc-table-tidy').click();
  const tidy = await docValue(page, 'docs/blocks.md');
  expect(tidy).toContain('| name | qty | note |\n| :--- | --: | ---- |\n| ant  |   1 | x    |\n| bee  |  22 | y    |');
  expect(await cursor(page, 'docs/blocks.md')).toEqual({ line: 15, column: 3 });
  await page.keyboard.press('Control+z');
  expect(await docValue(page, 'docs/blocks.md')).toBe(DOC);
  // Tab in the last cell adds a row.
  await goto(page, 'docs/blocks.md', 16, 20);
  await page.keyboard.press('Tab');
  expect(await docValue(page, 'docs/blocks.md')).toBe(DOC.replace('| bee  | 22  | y    |', '| bee  | 22  | y    |\n|  |  |  |'));
});

test('diagrams: drawn off the fence (no fence text); source and a live preview inside', async ({ page }) => {
  const editor = await openDoc(page);
  await away(page);
  const dia = editor.getByTestId('doc-diagram');
  await expect(dia.locator('svg')).toHaveCount(1);
  expect(await text(editor)).not.toContain('flowchart');
  expect(await text(editor)).not.toContain('```mermaid');
  await expect(dia.locator('svg .node rect').first()).toHaveCSS('fill', rgb(PRISM_TOKENS.dark.surface.raised));
  // Clicking the drawing puts the caret on the first line of the source.
  await dia.click();
  expect(await cursor(page, 'docs/blocks.md')).toEqual({ line: 19, column: 1 });
  await expect(editor.getByTestId('doc-diagram')).toHaveCount(0);
  expect(await text(editor)).toContain('flowchart LR');
  expect(await text(editor)).toContain('```mermaid');
  await expect(editor.getByTestId('doc-diagram-preview').locator('svg')).toHaveCount(1);
  expect(await docValue(page, 'docs/blocks.md')).toBe(DOC);
  await away(page);
  await expect(editor.getByTestId('doc-diagram').locator('svg')).toHaveCount(1);
});

test('diagrams: a mistake typed inside keeps the last drawing dimmed with the error box; fixing it clears it', async ({ page }) => {
  const editor = await openDoc(page);
  await goto(page, 'docs/blocks.md', 20, 100);
  const preview = editor.getByTestId('doc-diagram-preview');
  await expect(preview.locator('svg')).toHaveCount(1);
  await page.keyboard.type(' --> C[');
  await expect(preview.getByTestId('doc-diagram-error')).toContainText('mistake on line', { timeout: 1000 + 400 });
  await expect(preview.locator('.cm-lp-stale svg')).toHaveCount(1);
  await expect(preview.locator('.cm-lp-stale')).toHaveCSS('opacity', '0.45');
  await expect(editor.locator('.cm-lp-wavy')).toHaveCount(1);
  for (let i = 0; i < 7; i++) await page.keyboard.press('Backspace');
  await expect(preview.getByTestId('doc-diagram-error')).toBeHidden();
  await expect(preview.locator('.cm-lp-stale')).toHaveCount(0);
  await expect(editor.locator('.cm-lp-wavy')).toHaveCount(0);
  expect(await docValue(page, 'docs/blocks.md')).toBe(DOC);
});

test('diagrams: a broken one off the fence shows the error box and the source; a click opens it for fixing', async ({ page }) => {
  const editor = await openDoc(page, 'docs/bad.md');
  await away(page, 'docs/bad.md', 8);
  const dia = editor.getByTestId('doc-diagram');
  await expect(dia.getByTestId('doc-diagram-error')).toContainText('mistake on line');
  await expect(dia.locator('.cm-lp-dia-source')).toContainText('A[Start --> B');
  await expect(dia.locator('.cm-lp-pane-svg svg')).toHaveCount(0);
  await dia.click();
  expect(await cursor(page, 'docs/bad.md')).toEqual({ line: 4, column: 1 });
  await expect(editor.getByTestId('doc-diagram-preview').getByTestId('doc-diagram-error')).toBeVisible();
  await expect(editor.locator('.cm-lp-wavy')).toHaveCount(1);
  expect(await docValue(page, 'docs/bad.md')).toBe(BAD);
});

test('pictures: from the project through the backend; a remote one is not fetched; an escape is refused', async ({ page }) => {
  const outside: string[] = [];
  page.on('request', (r) => {
    const u = new URL(r.url());
    if (u.hostname !== '127.0.0.1' && u.hostname !== 'localhost' && u.protocol.startsWith('http')) outside.push(r.url());
  });
  const editor = await openDoc(page);
  await away(page);
  const pics = editor.getByTestId('doc-image');
  await expect(pics).toHaveCount(3);
  const logo = pics.nth(0);
  await expect(logo).toHaveAttribute('data-state', 'shown');
  const img = logo.locator('img');
  await expect(img).toHaveAttribute('alt', 'logo');
  expect(await img.getAttribute('src')).toBe(PNG);
  expect(await img.evaluate((el: HTMLImageElement) => el.naturalWidth)).toBe(2);
  await expect(pics.nth(1)).toHaveAttribute('data-state', 'remote');
  await expect(pics.nth(1)).toContainText('Picture from example.com');
  await expect(pics.nth(1)).toContainText('https://example.com/p.png');
  await expect(pics.nth(1).locator('img')).toHaveCount(0);
  await expect(pics.nth(2)).toHaveAttribute('data-state', 'refused');
  await expect(pics.nth(2)).toContainText('outside the project');
  const reads = await page.evaluate(() => (window as unknown as { __prismImageReads: string[] }).__prismImageReads);
  expect(reads).toEqual(['docs/images/logo.png']);
  expect(outside).toEqual([]);
  // The caret in a picture's line shows its source, with the picture drawn under it.
  await goto(page, 'docs/blocks.md', 23, 3);
  await expect(editor.locator('.cm-line').filter({ hasText: '![logo](images/logo.png)' })).toHaveCount(1);
  await expect(editor.locator('.cm-lp-img-block img')).toHaveCount(1);
  expect(await docValue(page, 'docs/blocks.md')).toBe(DOC);
  expect(outside).toEqual([]);
});

test('template tags: chips in prompt files, never hidden, never changed', async ({ page }) => {
  const path = '.prism/prompts/planner.md';
  // Files under .prism are not in the explorer; a project link opens them.
  const links = await openDoc(page, 'docs/links.md');
  await goto(page, 'docs/links.md', 3);
  await links.locator('.cm-lp-link').click({ modifiers: ['Control'] });
  const editor = page.locator(`[data-testid="doc-editor"][data-path="${path}"]`);
  await expect(editor).toBeVisible();
  await expect(editor.locator('.cm-lp-tag')).toHaveCount(5);
  await expect(editor.locator('.cm-lp-tag').first()).toHaveText('{{role}}');
  await expect(editor.locator('.cm-lp-tag').first()).toHaveCSS('background-color', rgb(PRISM_TOKENS.dark.status.usage.bg));
  await expect(editor.locator('.cm-lp-tag').first()).toHaveCSS('color', rgb(PRISM_TOKENS.dark.status.usage.fg));
  await expect(editor.locator('.cm-lp-tagline')).toHaveCount(3);
  for (const l of [1, 2, 4, 7]) await goto(page, path, l);
  expect(await text(editor)).toContain('{{#if has_spec}}');
  expect(await docValue(page, path)).toBe(PROMPT);
  // An ordinary document has no chips.
  const other = await openDoc(page);
  await expect(other.locator('.cm-lp-tag')).toHaveCount(0);
});

test('large files open as plain text with a notice; Live preview can still be chosen', async ({ page }) => {
  expect(isLargeFile(LARGE_LINES)).toBe(true);
  expect(isLargeFile(LARGE_BYTES)).toBe(true);
  expect(isLargeFile(DOC)).toBe(false);
  for (const path of ['docs/large-lines.md', 'docs/large-bytes.md']) {
    const editor = await openDoc(page, path);
    await expect(editor).toHaveAttribute('data-mode', 'source');
    await expect(editor.getByTestId('doc-large-notice')).toContainText('This file is large, so it opens as plain text');
  }
  const editor = page.locator('[data-testid="doc-editor"][data-path="docs/large-lines.md"]');
  await page.getByTestId('file-tab-docs/large-lines.md').click();
  await editor.getByTestId('doc-mode-live').click();
  await expect(editor).toHaveAttribute('data-mode', 'live');
  await expect(editor.getByTestId('doc-large-notice')).toHaveCount(0);
  expect(await docValue(page, 'docs/large-lines.md')).toBe(LARGE_LINES);
  // A normal file does not show the notice.
  await openDoc(page);
  await expect(page.locator('[data-testid="doc-editor"][data-path="docs/blocks.md"]').getByTestId('doc-large-notice')).toHaveCount(0);
});

for (const mode of ['dark', 'light'] as const) {
  test(`looks right in ${mode}: blocks use the tokens`, async ({ page }) => {
    const t = PRISM_TOKENS[mode];
    if (mode === 'light') await page.getByTestId('theme-toggle-btn').click();
    await expect(page.getByTestId('facet-shell')).toHaveAttribute('data-theme-mode', mode);
    const editor = await openDoc(page);
    await away(page);
    await expect(editor.locator('.cm-lp-cl', { hasText: 'let a = 1;' })).toHaveCSS('background-color', rgb(t.surface.sunken));
    await expect(editor.locator('.cm-lp-co-running').first()).toHaveCSS('background-color', rgb(t.status.running.bg));
    await expect(editor.locator('.cm-lp-co-needsYou').first()).toHaveCSS('border-left-color', rgb(t.status.needsYou.solid));
    await expect(editor.locator('.cm-lp-grid th').first()).toHaveCSS('background-color', rgb(t.surface.sunken));
    await expect(editor.getByTestId('doc-diagram').locator('svg .node rect').first()).toHaveCSS('fill', rgb(t.surface.raised));
    await goto(page, 'docs/blocks.md', 15, 3);
    await expect(editor.getByTestId('doc-table-toolbar').getByRole('button').first()).toHaveCSS('background-color', rgb(t.surface.raised));
  });
}

// The table edits as a table of (table text, action) -> result.
test('table model (pure): parse, cells, add row and column, align, tidy', () => {
  const src = '| a | b |\n|---|:-:|\n| 1 | 2 |';
  const t = parseTable(src);
  expect(t.cols).toBe(2);
  expect(t.aligns).toEqual(['none', 'center']);
  expect(t.lines.map((l) => l.delimiter)).toEqual([false, true, false]);
  expect(cellAt(t, 2)).toEqual({ row: 0, col: 0 });
  expect(cellAt(t, 4)).toEqual({ row: 0, col: 0 }); // on the pipe between a and b: the left cell
  expect(cellAt(t, 6)).toEqual({ row: 0, col: 1 });
  expect(src.slice(cellStart(t, 2, 1))).toBe('2 |');
  expect(neighbourCell(t, 0, 1, 1)).toEqual({ row: 2, col: 0 });
  expect(neighbourCell(t, 2, 0, -1)).toEqual({ row: 0, col: 1 });
  expect(neighbourCell(t, 2, 1, 1)).toBeNull();
  expect(addRowEdit(t, 0)).toEqual({ at: src.indexOf('\n| 1'), insert: '\n|  |  |' });
  expect(addRowEdit(t, 2).at).toBe(src.length);
  expect(addColumnEdits(t).map((e) => e.insert)).toEqual(['  |', '---|', '  |']);
  expect(cycleAlignEdit(t, 0)).toEqual({ from: 11, to: 14, insert: ':--' });
  expect(cycleAlignEdit(t, 1)).toEqual({ from: 15, to: 18, insert: '--:' });
  expect(cycleAlignEdit(t, 5)).toBeNull();
  expect(tidyTable(t)).toBe('| a   |  b  |\n| --- | :-: |\n| 1   |  2  |');
  // An escaped pipe stays inside its cell.
  expect(parseTable('| a\\|b | c |\n|---|---|').lines[0].cells.map((c) => c.text)).toEqual(['a\\|b', 'c']);
});
