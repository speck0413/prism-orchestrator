import { expect, test, type Page } from '@playwright/test';
import { PRISM_TOKENS } from '../ui/src/theme/tokens';

// The document editor in Source mode (design spec I1 and I6, batch M3): .md files open in CodeMirror; Save writes
// exactly the buffer; unsaved edits are asked about; a file that changed on disk is never silently overwritten.

const SEED = {
  'docs/crlf.md': 'one\r\ntwo\r\n\r\nthree',
  'docs/bom.md': '﻿head\n',
  'docs/find.md': 'foo a\nfoo b\nfoo c\n',
  'docs/other.md': 'other\n',
};

test.beforeEach(async ({ page }) => {
  await page.addInitScript((seed) => {
    (window as unknown as Record<string, unknown>).__PRISM_PREVIEW_SEED_FILES = seed;
    (window as unknown as Record<string, unknown>).__PRISM_FILE_POLL_MS = 200;
    // Live preview is the default; this spec is about Source mode.
    window.localStorage.setItem('prism.documentMode.v1', 'source');
  }, SEED);
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto('/?preview=phase4');
  await expect(page.getByTestId('facet-shell')).toBeVisible();
});

const disk = (page: Page, path: string) =>
  page.evaluate((p) => (window as unknown as { __prismPreviewDisk: { read: (x: string) => string | null } }).__prismPreviewDisk.read(p), path);
const setDisk = (page: Page, path: string, content: string) =>
  page.evaluate(
    ([p, c]) => (window as unknown as { __prismPreviewDisk: { write: (a: string, b: string) => void } }).__prismPreviewDisk.write(p, c),
    [path, content],
  );
const docValue = (page: Page, path: string) =>
  page.evaluate((p) => (window as unknown as { __prismDocs: Record<string, { value: () => string }> }).__prismDocs[p].value(), path);

async function openDoc(page: Page, path: string) {
  await page.getByTestId('side-tab-files').click();
  const row = page.getByTestId(path === 'docs/PRD.md' ? 'explorer-file-prd' : `explorer-file-${path}`);
  if (path === 'docs/PRD.md') await row.dblclick();
  else await row.click();
  // The specification is the Specification view's editor, not a file tab.
  if (path === 'docs/PRD.md') await expect(page.getByTestId('view-prd')).toBeVisible();
  else await expect(page.getByTestId(`file-tab-${path}`)).toBeVisible();
  const editor = page.locator(`[data-testid="doc-editor"][data-path="${path}"]`);
  await expect(editor).toBeVisible();
  await expect(editor.locator('.cm-content')).toBeFocused();
  return editor;
}

test('open, type, save: the file is the old text plus what was typed, and nothing else', async ({ page }) => {
  const before = (await disk(page, 'docs/PRD.md'))!;
  const editor = await openDoc(page, 'docs/PRD.md');
  await expect(page.getByTestId('monaco-code-editor-view')).toHaveCount(0);
  await expect(editor.getByTestId('doc-editor-filepath')).toHaveText('docs/PRD.md');
  await expect(editor.getByTestId('doc-state')).toHaveAttribute('data-state', 'saved');
  await expect(editor.locator('.cm-gutters')).toBeVisible();

  await page.keyboard.press('Control+End');
  await page.keyboard.type('A typed line.');
  await expect(editor.getByTestId('doc-state')).toHaveAttribute('data-state', 'edited');
  await expect(editor.getByTestId('doc-edited-dot')).toBeVisible();
  await expect(editor.getByTestId('doc-state')).toContainText('Ctrl+S saves');
  expect(await disk(page, 'docs/PRD.md')).toBe(before); // nothing is written until Save

  await page.keyboard.press('Control+s');
  await expect(editor.getByTestId('doc-state')).toHaveAttribute('data-state', 'saved');
  expect(await disk(page, 'docs/PRD.md')).toBe(`${before}A typed line.`);

  // Undo is one step per burst; redo brings it back; the buffer is the source of truth.
  await page.keyboard.press('Control+z');
  expect(await docValue(page, 'docs/PRD.md')).toBe(before);
  await expect(editor.getByTestId('doc-state')).toHaveAttribute('data-state', 'edited');
  await page.keyboard.press('Control+y');
  expect(await docValue(page, 'docs/PRD.md')).toBe(`${before}A typed line.`);
  await expect(editor.getByTestId('doc-state')).toHaveAttribute('data-state', 'saved');
});

test('File > Save in the ribbon saves too', async ({ page }) => {
  const before = (await disk(page, 'docs/PRD.md'))!;
  await openDoc(page, 'docs/PRD.md');
  await page.keyboard.press('Control+End');
  await page.keyboard.type('Ribbon.');
  await page.locator('[data-tab="file"]').click();
  await page.locator('[data-cmd="file-save"]').click();
  await expect.poll(() => disk(page, 'docs/PRD.md')).toBe(`${before}Ribbon.`);
});

test('line endings and the byte-order mark survive a save; a new line uses the file\'s own ending', async ({ page }) => {
  await openDoc(page, 'docs/crlf.md');
  await page.keyboard.press('Control+End');
  await page.keyboard.type('x');
  await page.keyboard.press('Enter');
  await page.keyboard.type('y');
  await page.keyboard.press('Control+s');
  await expect.poll(() => disk(page, 'docs/crlf.md')).toBe('one\r\ntwo\r\n\r\nthreex\r\ny');

  await openDoc(page, 'docs/bom.md');
  await page.keyboard.press('Control+End');
  await page.keyboard.type('z');
  await page.keyboard.press('Control+s');
  await expect.poll(() => disk(page, 'docs/bom.md')).toBe('﻿head\nz');
});

test('closing a tab with unsaved changes asks: Stay, Discard and Save', async ({ page }) => {
  const original = (await disk(page, 'docs/other.md'))!;
  const editor = await openDoc(page, 'docs/other.md');
  await page.keyboard.type('draft ');
  await expect(editor.getByTestId('doc-state')).toHaveAttribute('data-state', 'edited');

  const close = page.getByRole('button', { name: 'Close other.md' });
  await close.click();
  const dialog = page.getByTestId('unsaved-dialog');
  await expect(dialog).toContainText('Save your changes to other.md?');
  await page.getByTestId('unsaved-stay').click();
  await expect(dialog).toHaveCount(0);
  await expect(editor).toBeVisible();
  expect(await docValue(page, 'docs/other.md')).toBe(`draft ${original}`);

  // Switching to another tab keeps the edits.
  await page.getByTestId('file-strip-view').click();
  await expect(editor).toBeHidden();
  await page.getByTestId('file-tab-docs/other.md').click();
  expect(await docValue(page, 'docs/other.md')).toBe(`draft ${original}`);

  await close.click();
  await page.getByTestId('unsaved-discard').click();
  await expect(page.getByTestId('file-tab-docs/other.md')).toHaveCount(0);
  expect(await disk(page, 'docs/other.md')).toBe(original);

  // Reopening shows the file as it is on disk.
  await openDoc(page, 'docs/other.md');
  expect(await docValue(page, 'docs/other.md')).toBe(original);
  await page.keyboard.type('kept ');
  await page.getByRole('button', { name: 'Close other.md' }).click();
  await page.getByTestId('unsaved-save').click();
  await expect(page.getByTestId('file-tab-docs/other.md')).toHaveCount(0);
  expect(await disk(page, 'docs/other.md')).toBe(`kept ${original}`);

  // A clean tab closes without a question.
  await openDoc(page, 'docs/other.md');
  await page.getByRole('button', { name: 'Close other.md' }).click();
  await expect(page.getByTestId('unsaved-dialog')).toHaveCount(0);
  await expect(page.getByTestId('file-tab-docs/other.md')).toHaveCount(0);
});

test('a file that changes on disk: no edits reload silently', async ({ page }) => {
  const editor = await openDoc(page, 'docs/other.md');
  await setDisk(page, 'docs/other.md', 'from an agent\n');
  await expect.poll(() => docValue(page, 'docs/other.md')).toBe('from an agent\n');
  await expect(page.getByTestId('doc-disk-notice')).toHaveCount(0);
  await expect(editor.getByTestId('doc-state')).toHaveAttribute('data-state', 'saved');
});

test('a file that changes on disk under unsaved edits: ask, never overwrite; Keep mine and Reload both work', async ({ page }) => {
  const editor = await openDoc(page, 'docs/other.md');
  await page.keyboard.type('mine ');
  await setDisk(page, 'docs/other.md', 'theirs\n');
  const notice = page.getByTestId('doc-disk-notice');
  await expect(notice).toBeVisible();
  expect(await docValue(page, 'docs/other.md')).toBe('mine other\n'); // not replaced

  // Saving while the notice is up does not overwrite the new version.
  await page.keyboard.press('Control+s');
  await expect(notice).toBeVisible();
  expect(await disk(page, 'docs/other.md')).toBe('theirs\n');

  await page.getByTestId('doc-disk-keep').click();
  await expect(notice).toHaveCount(0);
  expect(await docValue(page, 'docs/other.md')).toBe('mine other\n');
  await expect(editor.getByTestId('doc-state')).toHaveAttribute('data-state', 'edited');
  await page.keyboard.press('Control+s');
  await expect.poll(() => disk(page, 'docs/other.md')).toBe('mine other\n');

  // Reload: take theirs.
  await page.keyboard.type('more ');
  await setDisk(page, 'docs/other.md', 'third\n');
  await expect(notice).toBeVisible();
  await page.getByTestId('doc-disk-reload').click();
  await expect(notice).toHaveCount(0);
  expect(await docValue(page, 'docs/other.md')).toBe('third\n');
  await expect(editor.getByTestId('doc-state')).toHaveAttribute('data-state', 'saved');
});

test('find and replace: Ctrl+F counts, Ctrl+H replaces all, Esc closes the bar and keeps the caret', async ({ page }) => {
  const editor = await openDoc(page, 'docs/find.md');
  await page.keyboard.press('Control+f');
  const bar = page.getByTestId('doc-find-bar');
  await expect(bar).toBeVisible();
  await expect(page.getByTestId('doc-find-input')).toBeFocused();
  await page.keyboard.type('foo');
  await expect(page.getByTestId('doc-find-count')).toHaveText(/of 3$/);
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('doc-find-count')).toHaveText('1 of 3');
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('doc-find-count')).toHaveText('2 of 3');
  await page.keyboard.press('Shift+Enter');
  await expect(page.getByTestId('doc-find-count')).toHaveText('1 of 3');
  await expect(page.getByTestId('doc-replace-input')).toBeHidden();

  await page.keyboard.press('Control+h');
  await expect(page.getByTestId('doc-replace-input')).toBeVisible();
  await page.getByTestId('doc-replace-input').fill('bar');
  await page.getByTestId('doc-replace-all').click();
  expect(await docValue(page, 'docs/find.md')).toBe('bar a\nbar b\nbar c\n');
  await expect(page.getByTestId('doc-find-count')).toHaveText('No results');

  await page.keyboard.press('Escape');
  await expect(bar).toHaveCount(0);
  await expect(editor.locator('.cm-content')).toBeFocused();
  // Undo puts all three back in one step.
  await page.keyboard.press('Control+z');
  expect(await docValue(page, 'docs/find.md')).toBe('foo a\nfoo b\nfoo c\n');
});

test('in the editor Ctrl+B does not hide the Project panel and Esc does not close the details panel; outside it still does', async ({ page }) => {
  await page.getByTestId('kanban-card-T01').click();
  await expect(page.getByTestId('inspector-close-btn')).toBeVisible();
  const editor = await openDoc(page, 'docs/other.md');
  const panel = page.getByTestId('facet-side-panel');
  await expect(panel).toBeVisible();
  await expect(page.getByTestId('inspector-close-btn')).toBeVisible();

  await page.keyboard.press('Control+b');
  await expect(panel).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByTestId('inspector-close-btn')).toBeVisible();
  await expect(editor.locator('.cm-content')).toBeFocused();

  // Outside the editor the shell keeps its shortcuts.
  await page.getByTestId('file-strip-view').focus();
  await page.keyboard.press('Control+b');
  await expect(panel).toBeHidden();
  await page.keyboard.press('Control+b');
  await expect(panel).toBeVisible();
});

test('header, switch and status bar', async ({ page }) => {
  const editor = await openDoc(page, 'docs/find.md');
  await expect(editor.getByTestId('doc-mode-source')).toHaveAttribute('aria-pressed', 'true');
  await expect(editor.getByTestId('doc-mode-live')).toBeEnabled();
  await expect(editor.getByTestId('doc-mode-read')).toBeEnabled();
  await expect(page.getByTestId('status-doc-mode')).toHaveText('Source');
  await expect(page.getByTestId('status-doc-words')).toHaveText('6 words');
  await expect(page.getByTestId('status-doc-line')).toHaveText('Line 1');
  await page.keyboard.press('Control+End');
  await expect(page.getByTestId('status-doc-line')).toHaveText('Line 4');
  await page.keyboard.type('and more');
  await expect(page.getByTestId('status-doc-words')).toHaveText('8 words');
  // The item goes with the editor.
  await page.getByTestId('file-strip-view').click();
  await expect(page.getByTestId('status-doc')).toHaveCount(0);
});

function rgb(hex: string): string {
  const n = parseInt(hex.slice(1), 16);
  return `rgb(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255})`;
}

for (const mode of ['dark', 'light'] as const) {
  test(`looks right in ${mode}: surface, line numbers, headings and marks use the tokens`, async ({ page }) => {
    const t = PRISM_TOKENS[mode];
    if (mode === 'light') await page.getByTestId('theme-toggle-btn').click();
    await expect(page.getByTestId('facet-shell')).toHaveAttribute('data-theme-mode', mode);
    const editor = await openDoc(page, 'docs/PRD.md');
    await expect(editor.locator('.cm-editor')).toHaveCSS('background-color', rgb(t.surface.paper));
    await expect(editor.locator('.cm-gutters')).toHaveCSS('color', rgb(t.text.secondary));
    const heading = editor.locator('.cm-line .tok-heading:not(.tok-mark)').first();
    await expect(heading).toHaveCSS('color', rgb(t.text.primary));
    await expect(heading).toHaveCSS('font-weight', '600');
    await expect(editor.locator('.cm-line .tok-mark').first()).toHaveCSS('color', rgb(t.text.secondary));
    await expect(editor.locator('.cm-scroller')).toHaveCSS('font-size', '12px');
    await expect(editor.locator('.cm-scroller')).toHaveCSS('line-height', '20px');
    await page.keyboard.press('Control+f');
    await expect(page.getByTestId('doc-find-bar')).toHaveCSS('background-color', rgb(t.surface.raised));
  });
}

test('the editor chunk is fetched only when a .md file opens, and Monaco only for other files', async ({ page }) => {
  const requested: string[] = [];
  page.on('request', (r) => requested.push(r.url()));
  await page.goto('/?preview=phase4');
  await expect(page.getByTestId('kanban-card-T01')).toBeVisible();
  const has = (name: string) => requested.some((u) => u.includes(name));
  expect(has('MarkdownFileEditor')).toBe(false);
  expect(has('monaco')).toBe(false);
  expect(has('CodeEditorView')).toBe(false);

  await openDoc(page, 'docs/other.md');
  expect(has('MarkdownFileEditor')).toBe(true);
  expect(has('monaco')).toBe(false);

  await page.getByTestId('explorer-file-src/lib.rs').dblclick();
  await expect(page.getByTestId('monaco-code-editor-view')).toBeVisible();
  expect(has('monaco')).toBe(true);
});

test('the code editor no longer replaces unsaved edits when the file changes underneath it', async ({ page }) => {
  await page.getByTestId('side-tab-files').click();
  const row = page.getByTestId('explorer-file-src/lib.rs');
  await row.click();
  const view = page.getByTestId('monaco-code-editor-view');
  await expect(view).toBeVisible();
  const path = page.getByTestId('monaco-editor-filepath');
  await view.locator('.monaco-editor').click();
  await page.keyboard.press('Control+End');
  await page.keyboard.type('// mine');
  await expect(path).toContainText('●');

  // The file is read again (here by opening it once more) and differs from what was loaded.
  await setDisk(page, 'src/lib.rs', '// theirs\n');
  await row.click();
  const notice = page.getByTestId('monaco-disk-notice');
  await expect(notice).toBeVisible();
  await expect(view).toContainText('// mine');
  await page.getByTestId('monaco-disk-reload').click();
  await expect(notice).toHaveCount(0);
  await expect(view).toContainText('// theirs');
  await expect(path).not.toContainText('●');

  // With no edits the new text is simply loaded.
  await setDisk(page, 'src/lib.rs', '// agent\n');
  await row.click();
  await expect(view).toContainText('// agent');
  await expect(notice).toHaveCount(0);
});
