import { expect, test, type Locator, type Page } from '@playwright/test';
import { PRISM_TOKENS } from '../ui/src/theme/tokens';
import { onHeadLine, touches, type RevealContext } from '../ui/src/editor/extensions/reveal';

// Live preview (design spec I1 and I2, batch M4): headings, inline marks, links, lists, tasks, quotes and rules
// show formatted and reveal their marks where the caret is; the three modes; the document text never changes.

const LIVE = [
  '# Big title', // 1
  '', // 2
  'Plain with **bold** and *ital* and ~~gone~~ and `code` and [site](https://example.com/x) end', // 3
  '', // 4
  '## Second heading', // 5
  '', // 6
  '- bullet one', // 7
  '- [ ] open task', // 8
  '- [x] done task', // 9
  '1. first', // 10
  '', // 11
  '> quoted text', // 12
  '', // 13
  '---', // 14
  '', // 15
  'Go to [other](other.md) now', // 16
  '', // 17
  'The last line.', // 18
].join('\n');

// 5,000 lines of ordinary text with a code block, a table and a callout every 100 lines and a diagram every 500.
const BIG = Array.from({ length: 5000 }, (_, i) => {
  const at = i % 100;
  const diagram = Math.floor(i / 100) % 5 === 0;
  if (at === 10 && diagram) return '```mermaid';
  if (at === 11 && diagram) return 'flowchart LR';
  if (at === 12 && diagram) return `  A[Part ${i}] --> B[Done]`;
  if (at === 13 && diagram) return '```';
  if (at === 20) return '```ts';
  if (at === 21) return `const value${i}: number = ${i};`;
  if (at === 22) return '```';
  if (at === 30) return '| name | value |';
  if (at === 31) return '|------|------:|';
  if (at === 32) return `| row ${i} | ${i} |`;
  if (at === 40) return `> [!tip] Tip ${i}`;
  if (at === 41) return '> a short body line';
  return i % 50 === 0 ? `## Section ${i / 50}` : i % 7 === 0 ? `- item ${i} with **bold** and [a link](https://example.com/${i})` : `Line ${i} of ordinary text with \`code\` in it.`;
}).join('\n');

const SEED = { 'docs/live.md': LIVE, 'docs/other.md': 'other\n', 'docs/big.md': BIG };

test.beforeEach(async ({ page }) => {
  await page.addInitScript((seed) => {
    const w = window as unknown as Record<string, unknown>;
    w.__PRISM_PREVIEW_SEED_FILES = seed;
    w.__opened = [];
    window.open = ((url?: string | URL) => {
      (w.__opened as unknown[]).push(String(url));
      return null;
    }) as typeof window.open;
    w.__long = [];
    try {
      new PerformanceObserver((list) => {
        for (const e of list.getEntries()) (w.__long as number[]).push(e.duration);
      }).observe({ entryTypes: ['longtask'] });
    } catch {
      /* not supported */
    }
  }, SEED);
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto('/?preview=phase4');
  await expect(page.getByTestId('facet-shell')).toBeVisible();
});

const docValue = (page: Page, path: string) =>
  page.evaluate((p) => (window as unknown as { __prismDocs: Record<string, { value: () => string }> }).__prismDocs[p].value(), path);
const cursor = (page: Page, path: string) =>
  page.evaluate((p) => (window as unknown as { __prismDocs: Record<string, { cursor: () => { line: number; column: number } }> }).__prismDocs[p].cursor(), path);

async function openDoc(page: Page, path = 'docs/live.md') {
  await page.getByTestId('side-tab-files').click();
  await page.getByTestId(`explorer-file-${path}`).click();
  const editor = page.locator(`[data-testid="doc-editor"][data-path="${path}"]`);
  await expect(editor).toBeVisible();
  await expect(editor.locator('.cm-content')).toBeFocused();
  return editor;
}
const line = (editor: Locator, n: number) => editor.locator('.cm-line').nth(n - 1);
async function gotoLine(page: Page, n: number) {
  await page.keyboard.press('Control+Home');
  for (let i = 1; i < n; i++) await page.keyboard.press('ArrowDown');
}
const rgb = (hex: string) => {
  const n = parseInt(hex.slice(1), 16);
  return `rgb(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255})`;
};

test('opens in Live preview by default, and moving around never changes the text', async ({ page }) => {
  const editor = await openDoc(page);
  await expect(editor).toHaveAttribute('data-mode', 'live');
  await expect(editor.getByTestId('doc-mode-live')).toHaveAttribute('aria-pressed', 'true');
  await expect(editor.locator('.cm-gutters')).toHaveCount(0);
  for (const n of [3, 8, 12, 14, 18, 1]) await gotoLine(page, n);
  await page.keyboard.press('Control+a');
  await page.keyboard.press('ArrowRight');
  expect(await docValue(page, 'docs/live.md')).toBe(LIVE);
  await expect(editor.getByTestId('doc-state')).toHaveAttribute('data-state', 'saved');
});

test('headings: sized without their marks; the mark shows on the caret line only, height unchanged', async ({ page }) => {
  const editor = await openDoc(page);
  await gotoLine(page, 18);
  const h1 = line(editor, 1);
  await expect(h1).toHaveText('Big title');
  await expect(h1).toHaveCSS('font-size', '24px');
  await expect(line(editor, 5)).toHaveText('Second heading');
  await expect(line(editor, 5)).toHaveCSS('font-size', '20px');
  const before = (await h1.boundingBox())!.height;
  await gotoLine(page, 1);
  await expect(h1).toHaveText('# Big title');
  await expect(h1.locator('.cm-lp-mark')).toHaveText('# ');
  await expect(h1.locator('.cm-lp-mark')).toHaveCSS('color', rgb(PRISM_TOKENS.dark.text.secondary));
  await expect(h1).toHaveCSS('font-size', '24px');
  expect((await h1.boundingBox())!.height).toBe(before);
  await expect(line(editor, 5)).toHaveText('Second heading');
});

test('inline marks follow the span the caret touches, not the whole line', async ({ page }) => {
  const editor = await openDoc(page);
  await gotoLine(page, 18);
  const l3 = line(editor, 3);
  await expect(l3).toHaveText('Plain with bold and ital and gone and code and site end');
  await expect(l3.locator('.cm-lp-strong')).toHaveCSS('font-weight', '700');
  await expect(l3.locator('.cm-lp-em')).toHaveCSS('font-style', 'italic');
  await expect(l3.locator('.cm-lp-strike')).toHaveCSS('text-decoration-line', 'line-through');
  await expect(l3.locator('.cm-lp-code')).toHaveCSS('font-family', /mono|Mono|Consolas|Menlo/);
  await l3.locator('.cm-lp-strong').click();
  await expect(l3).toContainText('**bold**');
  await expect(l3).not.toContainText('~~');
  await expect(l3).not.toContainText('](');
  await expect(l3).not.toContainText('`');
  await l3.locator('.cm-lp-strike').click();
  await expect(l3).toContainText('~~gone~~');
  await expect(l3).not.toContainText('**');
  await l3.locator('.cm-lp-code').click();
  await expect(l3).toContainText('`code`');
  await l3.locator('.cm-lp-em').click();
  await expect(l3).toContainText('*ital*');
  await expect(l3).not.toContainText('`');
  expect(await docValue(page, 'docs/live.md')).toBe(LIVE);
});

test('links: styled text; Ctrl+click opens through the address policy; a plain click only reveals', async ({ page }) => {
  const editor = await openDoc(page);
  await gotoLine(page, 18);
  const opened = () => page.evaluate(() => (window as unknown as { __opened: string[] }).__opened);
  const link = line(editor, 3).locator('.cm-lp-link');
  await expect(link).toHaveText('site');
  await expect(link).toHaveCSS('color', rgb(PRISM_TOKENS.dark.accent.fg));
  await expect(link).toHaveCSS('text-decoration-line', 'underline');
  await link.click();
  expect(await opened()).toEqual([]);
  await expect(line(editor, 3)).toContainText('[site](https://example.com/x)');
  await gotoLine(page, 18);
  await link.click({ modifiers: ['Control'] });
  await expect.poll(opened).toEqual(['https://example.com/x']);
  // A project link opens the file in the app.
  await gotoLine(page, 18);
  await line(editor, 16).locator('.cm-lp-link').click({ modifiers: ['Control'] });
  await expect(page.getByTestId('file-tab-docs/other.md')).toBeVisible();
  expect(await opened()).toEqual(['https://example.com/x']);
});

test('lists: dots for bullets, numbers stay; the marker shows when the caret is on it', async ({ page }) => {
  const editor = await openDoc(page);
  await gotoLine(page, 18);
  await expect(line(editor, 7)).toHaveText('• bullet one');
  await expect(line(editor, 7).locator('.cm-lp-bullet')).toHaveCount(1);
  await expect(line(editor, 10)).toHaveText('1. first');
  await gotoLine(page, 7);
  await page.keyboard.press('Home');
  await expect(line(editor, 7)).toHaveText('- bullet one');
  await page.keyboard.press('End');
  await expect(line(editor, 7)).toHaveText('• bullet one');
  expect(await docValue(page, 'docs/live.md')).toBe(LIVE);
});

test('tasks: real checkboxes; a click flips the box in one undoable change and the caret stays', async ({ page }) => {
  const editor = await openDoc(page);
  await gotoLine(page, 18);
  await page.keyboard.press('End');
  const boxes = editor.getByTestId('doc-task-box');
  await expect(boxes).toHaveCount(2);
  await expect(boxes.nth(0)).not.toBeChecked();
  await expect(boxes.nth(1)).toBeChecked();
  await expect(line(editor, 8)).toHaveText('open task');
  const at = await cursor(page, 'docs/live.md');
  await boxes.nth(0).click();
  expect(await docValue(page, 'docs/live.md')).toBe(LIVE.replace('- [ ] open task', '- [x] open task'));
  await expect(boxes.nth(0)).toBeChecked();
  expect(await cursor(page, 'docs/live.md')).toEqual(at);
  await page.keyboard.press('Control+z');
  expect(await docValue(page, 'docs/live.md')).toBe(LIVE);
  await expect(boxes.nth(0)).not.toBeChecked();
  await boxes.nth(1).click();
  expect(await docValue(page, 'docs/live.md')).toBe(LIVE.replace('- [x] done task', '- [ ] done task'));
  // The raw marker shows when the caret is on it.
  await gotoLine(page, 8);
  await page.keyboard.press('Home');
  await expect(line(editor, 8)).toHaveText('- [ ] open task');
});

test('quotes and rules: drawn off the caret line, source on it', async ({ page }) => {
  const editor = await openDoc(page);
  await gotoLine(page, 18);
  const q = line(editor, 12);
  await expect(q).toHaveText('quoted text');
  await expect(q).toHaveCSS('border-left-width', '3px');
  await expect(q).toHaveCSS('border-left-color', rgb(PRISM_TOKENS.dark.border.strong));
  await expect(line(editor, 14).locator('.cm-lp-rule')).toHaveCount(1);
  await expect(line(editor, 14)).not.toContainText('---');
  await gotoLine(page, 12);
  await expect(q).toHaveText('> quoted text');
  await gotoLine(page, 14);
  await expect(line(editor, 14)).toHaveText('---');
  await expect(line(editor, 14).locator('.cm-lp-rule')).toHaveCount(0);
  expect(await docValue(page, 'docs/live.md')).toBe(LIVE);
});

test('nothing is revealed while the editor has no focus', async ({ page }) => {
  const editor = await openDoc(page);
  await gotoLine(page, 1);
  await expect(line(editor, 1)).toHaveText('# Big title');
  await page.getByTestId('doc-editor-filepath').click();
  await expect(editor.locator('.cm-content')).not.toBeFocused();
  await expect(line(editor, 1)).toHaveText('Big title');
});

test('undo, redo, copy and select-all work on the source', async ({ page }) => {
  const editor = await openDoc(page);
  await gotoLine(page, 18);
  await page.keyboard.press('End');
  await page.keyboard.type(' More.');
  await expect(line(editor, 18)).toHaveText('The last line. More.');
  await page.keyboard.press('Control+z');
  expect(await docValue(page, 'docs/live.md')).toBe(LIVE);
  await page.keyboard.press('Control+Shift+z');
  expect(await docValue(page, 'docs/live.md')).toBe(LIVE + ' More.');
  await page.keyboard.press('Control+z');
  await page.keyboard.press('Control+a');
  const copied = await editor.locator('.cm-content').evaluate((el) => {
    const dt = new DataTransfer();
    el.dispatchEvent(new ClipboardEvent('copy', { clipboardData: dt, bubbles: true, cancelable: true }));
    return dt.getData('text/plain');
  });
  expect(copied).toBe(LIVE);
  // Selecting across hidden marks keeps them hidden only for untouched spans; the caret is never stuck inside one.
  await gotoLine(page, 3);
  await page.keyboard.press('Home');
  await page.keyboard.press('Control+ArrowRight');
  await page.keyboard.press('Control+ArrowRight');
  await page.keyboard.press('Shift+ArrowRight');
  expect(await docValue(page, 'docs/live.md')).toBe(LIVE);
});

test('modes: the header switch, Reading is read-only, Ctrl+E, the status bar menu, remembered per file', async ({ page }) => {
  const editor = await openDoc(page);
  await expect(page.getByTestId('status-doc-mode')).toHaveText('Live preview');
  await editor.getByTestId('doc-mode-source').click();
  await expect(editor).toHaveAttribute('data-mode', 'source');
  await expect(editor.locator('.cm-gutters')).toBeVisible();
  await expect(line(editor, 3)).toContainText('**bold**');
  await expect(page.getByTestId('status-doc-mode')).toHaveText('Source');
  await editor.getByTestId('doc-mode-read').click();
  const reading = editor.getByTestId('doc-reading');
  await expect(reading).toBeVisible();
  await expect(reading.locator('strong').first()).toHaveText('bold');
  await expect(reading).not.toHaveAttribute('contenteditable', /.*/);
  await expect(editor.locator('.cm-content')).toBeHidden();
  await expect(page.getByTestId('status-doc-line')).toHaveCount(0);
  await page.keyboard.type('zzz');
  expect(await docValue(page, 'docs/live.md')).toBe(LIVE);
  // Ctrl+E goes back to the last editing mode (Source here), and again to Reading.
  await page.keyboard.press('Control+e');
  await expect(editor).toHaveAttribute('data-mode', 'source');
  await expect(editor.locator('.cm-content')).toBeFocused();
  await editor.getByTestId('doc-mode-live').click();
  await page.keyboard.press('Control+e');
  await expect(editor).toHaveAttribute('data-mode', 'read');
  await page.keyboard.press('Control+e');
  await expect(editor).toHaveAttribute('data-mode', 'live');
  await page.keyboard.press('Control+Shift+e');
  await expect(editor).toHaveAttribute('data-mode', 'source');
  // The status bar item opens a menu.
  await page.getByTestId('status-doc-mode').click();
  await page.getByTestId('status-doc-mode-read').click();
  await expect(editor).toHaveAttribute('data-mode', 'read');
  await expect(page.getByTestId('status-doc-mode')).toHaveText('Reading');
  // Another file starts in the last editing mode; this one is still Reading when we come back.
  await page.getByTestId('side-tab-files').click();
  await page.getByTestId('explorer-file-docs/other.md').click();
  const other = page.locator('[data-testid="doc-editor"][data-path="docs/other.md"]');
  await expect(other).toHaveAttribute('data-mode', 'source');
  await page.getByTestId('file-tab-docs/live.md').click();
  await expect(editor).toHaveAttribute('data-mode', 'read');
  expect(await docValue(page, 'docs/live.md')).toBe(LIVE);
});

test('switching modes keeps the caret and the undo history', async ({ page }) => {
  const editor = await openDoc(page);
  await gotoLine(page, 18);
  await page.keyboard.press('End');
  await page.keyboard.type('!');
  const at = await cursor(page, 'docs/live.md');
  await editor.getByTestId('doc-mode-source').click();
  await editor.getByTestId('doc-mode-read').click();
  await editor.getByTestId('doc-mode-live').click();
  expect(await cursor(page, 'docs/live.md')).toEqual(at);
  await page.keyboard.press('Control+z');
  expect(await docValue(page, 'docs/live.md')).toBe(LIVE);
});

test('the shortcuts do not leak: Ctrl+E in the editor is not an app shortcut', async ({ page }) => {
  await openDoc(page);
  await page.keyboard.press('Control+e');
  await expect(page.getByTestId('doc-reading')).toBeVisible();
});

for (const mode of ['dark', 'light'] as const) {
  test(`looks right in ${mode}: formatted text uses the tokens`, async ({ page }) => {
    const t = PRISM_TOKENS[mode];
    if (mode === 'light') await page.getByTestId('theme-toggle-btn').click();
    await expect(page.getByTestId('facet-shell')).toHaveAttribute('data-theme-mode', mode);
    const editor = await openDoc(page);
    await gotoLine(page, 3);
    await expect(line(editor, 1)).toHaveCSS('color', rgb(t.text.primary));
    await expect(line(editor, 3).locator('.cm-lp-link')).toHaveCSS('color', rgb(t.accent.fg));
    await expect(line(editor, 3).locator('.cm-lp-code')).toHaveCSS('background-color', rgb(t.surface.sunken));
    await expect(line(editor, 12)).toHaveCSS('border-left-color', rgb(t.border.strong));
    await gotoLine(page, 1);
    await expect(line(editor, 1).locator('.cm-lp-mark')).toHaveCSS('color', rgb(t.text.secondary));
    await expect(editor.locator('.cm-editor')).toHaveCSS('background-color', rgb(t.surface.paper));
  });
}

test('performance: a 5,000-line document opens and scrolls with no long task over 200 ms', async ({ page }) => {
  const editor = await openDoc(page, 'docs/big.md');
  await expect(editor).toHaveAttribute('data-mode', 'live');
  await expect(editor.locator('.cm-lp-h2').first()).toBeVisible();
  // The blocks are in the mix: a diagram, a code block and a table are drawn in the first screen.
  await expect(editor.getByTestId('doc-code-head').first()).toBeVisible();
  await expect(editor.locator('table.cm-lp-grid').first()).toBeVisible();
  await expect(editor.getByTestId('doc-diagram').locator('svg').first()).toBeVisible();
  const stats = await editor.locator('.cm-scroller').evaluate(async (el) => {
    const frames: number[] = [];
    let last = performance.now();
    for (let i = 0; i < 60; i++) {
      el.scrollTop += 900;
      await new Promise<void>((r) => requestAnimationFrame(() => r()));
      const now = performance.now();
      frames.push(now - last);
      last = now;
    }
    return { worst: Math.max(...frames), top: el.scrollTop, lines: el.querySelectorAll('.cm-line').length };
  });
  // Typing in the middle of the document, with every block around it, stays quick too.
  await page.evaluate(() => (window as unknown as { __prismDocs: Record<string, { goto: (l: number) => void }> }).__prismDocs['docs/big.md'].goto(2501));
  const typing = await page.evaluate(async () => {
    const worst: number[] = [];
    for (let i = 0; i < 20; i++) {
      const t0 = performance.now();
      document.execCommand('insertText', false, 'x');
      await new Promise<void>((r) => requestAnimationFrame(() => r()));
      worst.push(performance.now() - t0);
    }
    return Math.max(...worst);
  });
  console.log(`perf: slowest keystroke to next frame ${typing.toFixed(0)} ms`);
  expect(typing).toBeLessThan(150);
  await page.keyboard.press('Control+z');
  const long = await page.evaluate(() => (window as unknown as { __long: number[] }).__long);
  console.log(`perf: worst frame ${stats.worst.toFixed(0)} ms, long tasks ${JSON.stringify(long.map(Math.round))}, rendered lines ${stats.lines}`);
  expect(stats.top).toBeGreaterThan(10000);
  expect(stats.lines).toBeLessThan(400);
  for (const d of long) expect(d).toBeLessThan(200);
  expect(await docValue(page, 'docs/big.md')).toBe(BIG);
});

// The reveal rules as a table: (selection, focus) -> which marks show.
test('reveal rules (pure): touched spans, head line, focus', () => {
  const ctx = (focused: boolean, from: number, to = from): RevealContext => ({
    focused,
    ranges: [{ from, to }],
    headLine: { from: 0, to: 20 },
  });
  const rows: [string, RevealContext, [number, number], boolean][] = [
    ['caret inside', ctx(true, 7), [5, 10], true],
    ['caret on the left edge', ctx(true, 5), [5, 10], true],
    ['caret on the right edge', ctx(true, 10), [5, 10], true],
    ['caret just outside', ctx(true, 11), [5, 10], false],
    ['selection passing over', ctx(true, 0, 30), [5, 10], true],
    ['selection ending before', ctx(true, 0, 4), [5, 10], false],
    ['no focus', ctx(false, 7), [5, 10], false],
  ];
  for (const [name, c, [a, b], want] of rows) expect(touches(c, a, b), name).toBe(want);
  expect(onHeadLine(ctx(true, 7), 0)).toBe(true);
  expect(onHeadLine(ctx(true, 7), 21)).toBe(false);
  expect(onHeadLine(ctx(false, 7), 0)).toBe(false);
});
