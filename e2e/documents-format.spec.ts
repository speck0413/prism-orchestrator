import { expect, test, type Locator, type Page } from '@playwright/test';
import { parseTable, tidyTable } from '../ui/src/editor/extensions/tableModel';

// The Format and File tabs, the editor shortcuts and the rule that settles who gets a key (design spec I7 and M,
// batch M6). Every Format command is one undoable change; template tags are never altered.

const TEXT = 'alpha beta gamma\nsecond line here\nthird {{name}} line\n{{#if flag}}\nbody\n{{/if}}';
const SEED: Record<string, string> = {
  'docs/fmt.md': TEXT,
  'docs/ins.md': 'Intro\n\nOutro',
  'docs/mid.md': 'Hello world',
  'docs/link.md': 'see [site](https://a.example) now',
  'docs/pic.md': 'Look: \n',
  'docs/img/a.png': 'not really a picture',
  'docs/clear.md': '# **bold** and `code` {{a*b*c}}\n- [ ] ~~gone~~ item\n> *quote*\n\n```js\n**keep**\n```',
  'docs/tasks.md': '- [ ] one\n- [x] two\nplain',
  'docs/table.md': '| name | qty |\n|---|---:|\n| ant | 1 |\n',
  'docs/keys.md': 'one two\nthree',
  'docs/tpl.md': 'Hello {{name}}\n{{#if flag}}\nbody text\n{{/if}}\n',
};

async function setup(page: Page, mode: 'source' | 'live') {
  await page.addInitScript(
    ([seed, m]) => {
      const w = window as unknown as Record<string, unknown>;
      w.__PRISM_PREVIEW_SEED_FILES = seed;
      w.__PRISM_FILE_POLL_MS = 200;
      window.localStorage.setItem('prism.documentMode.v1', m as string);
    },
    [SEED, mode] as const,
  );
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto('/?preview=phase4');
  await expect(page.getByTestId('facet-shell')).toBeVisible();
}

type Docs = Record<
  string,
  {
    value: () => string;
    cursor: () => { line: number; column: number };
    goto: (l: number, c?: number) => void;
    select: (a: number, b: number, c: number, d: number) => void;
  }
>;
const docValue = (page: Page, path: string) => page.evaluate((p) => (window as unknown as { __prismDocs: Docs }).__prismDocs[p].value(), path);
const cursor = (page: Page, path: string) => page.evaluate((p) => (window as unknown as { __prismDocs: Docs }).__prismDocs[p].cursor(), path);
const goto = (page: Page, path: string, line: number, col = 1) =>
  page.evaluate(([p, l, c]) => (window as unknown as { __prismDocs: Docs }).__prismDocs[p as string].goto(l as number, c as number), [path, line, col]);
const select = (page: Page, path: string, a: [number, number], b: [number, number]) =>
  page.evaluate(
    ([p, x]) => (window as unknown as { __prismDocs: Docs }).__prismDocs[p as string].select(...(x as [number, number, number, number])),
    [path, [a[0], a[1], b[0], b[1]]] as const,
  );
const disk = (page: Page, path: string) =>
  page.evaluate((p) => (window as unknown as { __prismPreviewDisk: { read: (x: string) => string | null } }).__prismPreviewDisk.read(p), path);

async function openDoc(page: Page, path: string): Promise<Locator> {
  const editor = page.locator(`[data-testid="doc-editor"][data-path="${path}"]`);
  await page.getByTestId('side-tab-files').click();
  await page.getByTestId(`explorer-file-${path}`).click();
  await expect(editor).toBeVisible();
  await expect(editor.locator('.cm-content')).toBeFocused();
  return editor;
}

const cmd = (page: Page, id: string) => page.locator(`[data-cmd="${id}"]`).first();
async function formatTab(page: Page) {
  await page.locator('[data-tab="format"]').click();
  await expect(page.locator('[data-tab="format"]')).toHaveAttribute('aria-selected', 'true');
}
async function fileTab(page: Page) {
  await page.locator('[data-tab="file"]').click();
  await expect(page.locator('[data-tab="file"]')).toHaveAttribute('aria-selected', 'true');
}
async function overflow(page: Page, id: string) {
  await page.getByTestId('ribbon-overflow').click();
  await page.getByRole('menu').locator(`[data-cmd="${id}"]`).click();
}

for (const mode of ['source', 'live'] as const) {
  test.describe(`Format tab in ${mode === 'source' ? 'Source' : 'Live preview'}`, () => {
    test.beforeEach(async ({ page }) => {
      await setup(page, mode);
    });

    test('Bold, Italic, Strikethrough and Code wrap, show pressed, unwrap and undo as one step', async ({ page }) => {
      const p = 'docs/fmt.md';
      await openDoc(page, p);
      await formatTab(page);
      const marks: [string, string, string][] = [
        ['fmt-bold', '**', '**'],
        ['fmt-italic', '*', '*'],
        ['fmt-strike', '~~', '~~'],
        ['fmt-code', '`', '`'],
      ];
      for (const [id, open, close] of marks) {
        await select(page, p, [1, 7], [1, 11]);
        await expect(cmd(page, id)).toHaveAttribute('aria-pressed', 'false');
        await cmd(page, id).click();
        expect(await docValue(page, p)).toBe(TEXT.replace('beta', `${open}beta${close}`));
        await expect(cmd(page, id)).toHaveAttribute('aria-pressed', 'true');
        // The wrapped word stays selected, so the same command takes the marks off again.
        await cmd(page, id).click();
        expect(await docValue(page, p)).toBe(TEXT);
        await expect(cmd(page, id)).toHaveAttribute('aria-pressed', 'false');
        // One undo undoes the unwrap, a second the wrap.
        await page.keyboard.press('Control+z');
        expect(await docValue(page, p)).toBe(TEXT.replace('beta', `${open}beta${close}`));
        await page.keyboard.press('Control+z');
        expect(await docValue(page, p)).toBe(TEXT);
      }
    });

    test('with no selection the marks go around the caret, and again takes the empty pair away', async ({ page }) => {
      const p = 'docs/fmt.md';
      await openDoc(page, p);
      await formatTab(page);
      await goto(page, p, 1, 7);
      await cmd(page, 'fmt-bold').click();
      expect(await docValue(page, p)).toBe(TEXT.replace('beta', '****beta'));
      expect(await cursor(page, p)).toEqual({ line: 1, column: 9 });
      await page.keyboard.type('x');
      expect(await docValue(page, p)).toBe(TEXT.replace('beta', '**x**beta'));
      await page.keyboard.press('Backspace');
      await cmd(page, 'fmt-bold').click();
      expect(await docValue(page, p)).toBe(TEXT);
    });

    test('inline commands wrap each selected line on its own', async ({ page }) => {
      const p = 'docs/fmt.md';
      await openDoc(page, p);
      await formatTab(page);
      await select(page, p, [1, 1], [2, 17]);
      await cmd(page, 'fmt-bold').click();
      expect(await docValue(page, p)).toBe(TEXT.replace('alpha beta gamma\nsecond line here', '**alpha beta gamma**\n**second line here**'));
      await cmd(page, 'fmt-bold').click();
      expect(await docValue(page, p)).toBe(TEXT);
    });

    test('Heading menu sets one heading level on every selected line and the same level again goes back', async ({ page }) => {
      const p = 'docs/fmt.md';
      await openDoc(page, p);
      await formatTab(page);
      await select(page, p, [1, 3], [3, 3]);
      await cmd(page, 'fmt-heading').click();
      await page.locator('[data-cmd="fmt-heading-2"]').click();
      const h2 = TEXT.replace('alpha', '## alpha').replace('second', '## second').replace('third', '## third');
      expect(await docValue(page, p)).toBe(h2);
      // The menu ticks the level the lines have.
      await cmd(page, 'fmt-heading').click();
      await expect(page.locator('[data-cmd="fmt-heading-2"]')).toHaveClass(/Mui-selected/);
      await page.locator('[data-cmd="fmt-heading-2"]').click();
      expect(await docValue(page, p)).toBe(TEXT);
      await page.keyboard.press('Control+z');
      expect(await docValue(page, p)).toBe(h2);
      // Another level replaces the old one; Normal text takes it away.
      await cmd(page, 'fmt-heading').click();
      await page.locator('[data-cmd="fmt-heading-1"]').click();
      expect(await docValue(page, p)).toBe(h2.replace(/## /g, '# '));
      await cmd(page, 'fmt-heading').click();
      await page.locator('[data-cmd="fmt-heading-0"]').click();
      expect(await docValue(page, p)).toBe(TEXT);
    });

    test('Bullets, Numbers, Tasks and Quote apply to every selected line, skip block tags, and toggle off', async ({ page }) => {
      const p = 'docs/fmt.md';
      await openDoc(page, p);
      await formatTab(page);
      const lines = TEXT.split('\n');
      // Lines 2 to 5; line 4 is a block tag and stays as it is.
      const run = async (id: string, want: (l: string, i: number) => string) => {
        await select(page, p, [2, 1], [5, 3]);
        await cmd(page, id).click();
        const expected = lines
          .map((l, i) => (i >= 1 && i <= 4 && i !== 3 ? want(l, i) : l))
          .join('\n');
        expect(await docValue(page, p), id).toBe(expected);
        await expect(cmd(page, id)).toHaveAttribute('aria-pressed', 'true');
        await cmd(page, id).click();
        expect(await docValue(page, p), `${id} again`).toBe(TEXT);
        await page.keyboard.press('Control+z');
        await page.keyboard.press('Control+z');
        expect(await docValue(page, p)).toBe(TEXT);
      };
      await run('fmt-bullets', (l) => `- ${l}`);
      await run('fmt-tasks', (l) => `- [ ] ${l}`);
      await run('fmt-quote', (l) => `> ${l}`);
      // Numbers count only the lines that took a number: 1, then 2 (the tag line between is skipped).
      await select(page, p, [2, 1], [5, 3]);
      await cmd(page, 'fmt-numbers').click();
      expect(await docValue(page, p)).toBe(['alpha beta gamma', '1. second line here', '2. third {{name}} line', '{{#if flag}}', '3. body', '{{/if}}'].join('\n'));
      // Switching kind replaces the marker instead of stacking.
      await cmd(page, 'fmt-bullets').click();
      expect(await docValue(page, p)).toBe(['alpha beta gamma', '- second line here', '- third {{name}} line', '{{#if flag}}', '- body', '{{/if}}'].join('\n'));
    });

    test('inserts put a template on its own lines at the caret and are one undo each', async ({ page }) => {
      const p = 'docs/ins.md';
      await openDoc(page, p);
      await formatTab(page);
      const around = (tpl: string) => `Intro\n\n${tpl}\n\nOutro`;
      const table = '| Column 1 | Column 2 | Column 3 |\n| --- | --- | --- |\n|  |  |  |';
      const cases: [() => Promise<void>, string, { line: number; column: number }][] = [
        [() => cmd(page, 'ins-table').click(), around(table), { line: 5, column: 3 }],
        [() => cmd(page, 'ins-code').click(), around('```\n\n```'), { line: 4, column: 1 }],
        [() => cmd(page, 'ins-rule').click(), around('---'), { line: 3, column: 4 }],
      ];
      for (const [run, expected, caret] of cases) {
        await goto(page, p, 2, 1);
        await run();
        expect(await docValue(page, p)).toBe(expected);
        expect(await cursor(page, p)).toEqual(caret);
        await page.keyboard.press('Control+z');
        expect(await docValue(page, p)).toBe('Intro\n\nOutro');
      }
      // Callout menu.
      for (const kind of ['note', 'tip', 'warning']) {
        await goto(page, p, 2, 1);
        await cmd(page, 'ins-callout').click();
        await page.locator(`[data-cmd="ins-callout-${kind}"]`).click();
        const title = kind[0].toUpperCase() + kind.slice(1);
        expect(await docValue(page, p)).toBe(around(`> [!${kind}] ${title}\n> `));
        await page.keyboard.press('Control+z');
      }
      // Diagram menu.
      const diagrams: Record<string, string> = {
        flowchart: '```mermaid\nflowchart LR\n  A[Start] --> B[Next step] --> C[Done]\n```',
        sequence: '```mermaid\nsequenceDiagram\n  Alice->>Bob: Hello\n  Bob-->>Alice: Hi\n```',
        timeline: '```mermaid\ntimeline\n  title History\n  2024 : First step\n  2025 : Second step\n```',
        empty: '```mermaid\n\n```',
      };
      for (const [kind, text] of Object.entries(diagrams)) {
        await goto(page, p, 2, 1);
        await cmd(page, 'ins-diagram').click();
        await page.locator(`[data-cmd="ins-diagram-${kind}"]`).click();
        expect(await docValue(page, p), kind).toBe(around(text));
        await page.keyboard.press('Control+z');
        expect(await docValue(page, p)).toBe('Intro\n\nOutro');
      }
      // At the end of a line the template goes below it; at the start of a text line, above it.
      await goto(page, p, 1, 6);
      await cmd(page, 'ins-rule').click();
      expect(await docValue(page, p)).toBe(around('---'));
      await page.keyboard.press('Control+z');
      await goto(page, p, 3, 1);
      await cmd(page, 'ins-rule').click();
      expect(await docValue(page, p)).toBe(around('---'));
      await page.keyboard.press('Control+z');
    });

    test('an insert in the middle of a line splits it', async ({ page }) => {
      const p = 'docs/mid.md';
      await openDoc(page, p);
      await formatTab(page);
      await goto(page, p, 1, 6);
      await cmd(page, 'ins-rule').click();
      expect(await docValue(page, p)).toBe('Hello\n\n---\n\nworld');
      await page.keyboard.press('Control+z');
      expect(await docValue(page, p)).toBe('Hello world');
    });

    test('Insert > Diagram > Flowchart makes a block that draws', async ({ page }) => {
      const p = 'docs/ins.md';
      const editor = await openDoc(page, p);
      await formatTab(page);
      await goto(page, p, 2, 1);
      await cmd(page, 'ins-diagram').click();
      await page.locator('[data-cmd="ins-diagram-flowchart"]').click();
      if (mode === 'live') {
        await expect(editor.getByTestId('doc-diagram-preview').locator('svg')).toHaveCount(1, { timeout: 15_000 });
        // The caret leaves the block: it is a drawing and the fence is hidden.
        await goto(page, p, 1, 1);
        await expect(editor.getByTestId('doc-diagram').locator('svg')).toHaveCount(1, { timeout: 15_000 });
      }
    });

    test('Link… asks for an address in a small card and adds, edits and removes a link', async ({ page }) => {
      const p = 'docs/fmt.md';
      await openDoc(page, p);
      await formatTab(page);
      await select(page, p, [1, 7], [1, 11]);
      await cmd(page, 'fmt-link').click();
      const card = page.getByTestId('link-popover');
      await expect(card).toBeVisible();
      await expect(page.getByTestId('link-text')).toHaveValue('beta');
      await expect(page.getByTestId('link-address')).toBeFocused();
      await expect(page.getByTestId('link-apply')).toBeDisabled();
      await page.getByTestId('link-address').fill('https://example.com');
      await page.getByTestId('link-address').press('Enter');
      await expect(card).toHaveCount(0);
      expect(await docValue(page, p)).toBe(TEXT.replace('beta', '[beta](https://example.com)'));
      await expect(page.locator('.cm-content')).toBeFocused();
      await page.keyboard.press('Control+z');
      expect(await docValue(page, p)).toBe(TEXT);
      // Escape closes the card and changes nothing.
      await select(page, p, [1, 7], [1, 11]);
      await cmd(page, 'fmt-link').click();
      await page.keyboard.press('Escape');
      await expect(card).toHaveCount(0);
      expect(await docValue(page, p)).toBe(TEXT);
      await expect(page.getByTestId('command-palette-dialog')).toHaveCount(0);
    });

    test('Link… on an existing link shows it pressed, edits it, and Remove link keeps the text', async ({ page }) => {
      const p = 'docs/link.md';
      await openDoc(page, p);
      await formatTab(page);
      await goto(page, p, 1, 8);
      await expect(cmd(page, 'fmt-link')).toHaveAttribute('aria-pressed', 'true');
      await cmd(page, 'fmt-link').click();
      await expect(page.getByTestId('link-text')).toHaveValue('site');
      await expect(page.getByTestId('link-address')).toHaveValue('https://a.example');
      await page.getByTestId('link-address').fill('https://b.example/x y');
      await page.getByTestId('link-apply').click();
      expect(await docValue(page, p)).toBe('see [site](<https://b.example/x y>) now');
      await expect(page.locator('.cm-content')).toBeFocused();
      await page.keyboard.press('Control+z');
      expect(await docValue(page, p)).toBe('see [site](https://a.example) now');
      await goto(page, p, 1, 8);
      await cmd(page, 'fmt-link').click();
      await page.getByTestId('link-remove').click();
      expect(await docValue(page, p)).toBe('see site now');
      await expect(page.locator('.cm-content')).toBeFocused();
      await page.keyboard.press('Control+z');
      expect(await docValue(page, p)).toBe('see [site](https://a.example) now');
    });

    test('Picture… chooses a picture from the project and inserts a relative link', async ({ page }) => {
      const p = 'docs/pic.md';
      await openDoc(page, p);
      await formatTab(page);
      await goto(page, p, 1, 7);
      await cmd(page, 'ins-image').click();
      const card = page.getByTestId('picture-popover');
      await expect(card).toBeVisible();
      await expect(page.getByTestId('picture-insert')).toBeDisabled();
      await page.getByTestId('picture-path').fill('zzz');
      await expect(card).toContainText('No picture matches');
      await page.getByTestId('picture-path').fill('a.png');
      await page.getByTestId('picture-option-docs/img/a.png').click();
      await expect(page.getByTestId('picture-path')).toHaveValue('img/a.png');
      await expect(page.getByTestId('picture-alt')).toHaveValue('a');
      await page.getByTestId('picture-alt').fill('A diagram');
      await page.getByTestId('picture-insert').click();
      await expect(card).toHaveCount(0);
      expect(await docValue(page, p)).toBe('Look: ![A diagram](img/a.png)\n');
      await page.keyboard.press('Control+z');
      expect(await docValue(page, p)).toBe('Look: \n');
    });

    test('Remove formatting takes the marks off the selected lines and leaves code, tags and links', async ({ page }) => {
      const p = 'docs/clear.md';
      await openDoc(page, p);
      await formatTab(page);
      await select(page, p, [1, 1], [7, 4]);
      await overflow(page, 'fmt-clear');
      expect(await docValue(page, p)).toBe('bold and code {{a*b*c}}\ngone item\nquote\n\n```js\n**keep**\n```');
      await page.keyboard.press('Control+z');
      expect(await docValue(page, p)).toBe(SEED[p]);
    });

    test('Ctrl+L and the ribbon tick and untick tasks; the command is disabled off a task', async ({ page }) => {
      const p = 'docs/tasks.md';
      await openDoc(page, p);
      await formatTab(page);
      await goto(page, p, 1, 8);
      await page.keyboard.press('Control+l');
      expect(await docValue(page, p)).toBe('- [x] one\n- [x] two\nplain');
      await page.keyboard.press('Control+l');
      expect(await docValue(page, p)).toBe('- [ ] one\n- [x] two\nplain');
      await select(page, p, [1, 3], [2, 3]);
      await page.keyboard.press('Control+l');
      expect(await docValue(page, p)).toBe('- [x] one\n- [x] two\nplain');
      await overflow(page, 'fmt-task-toggle');
      expect(await docValue(page, p)).toBe('- [ ] one\n- [ ] two\nplain');
      await page.keyboard.press('Control+z');
      expect(await docValue(page, p)).toBe('- [x] one\n- [x] two\nplain');
      await goto(page, p, 3, 2);
      await page.keyboard.press('Control+l');
      expect(await docValue(page, p)).toBe('- [x] one\n- [x] two\nplain');
      await page.getByTestId('ribbon-overflow').click();
      await expect(page.getByRole('menu').locator('[data-cmd="fmt-task-toggle"]')).toHaveAttribute('aria-disabled', 'true');
    });

    test('Tidy the table lines up the columns, as one undo, only inside a table', async ({ page }) => {
      const p = 'docs/table.md';
      await openDoc(page, p);
      await formatTab(page);
      await goto(page, p, 4, 1);
      await page.getByTestId('ribbon-overflow').click();
      await expect(page.getByRole('menu').locator('[data-cmd="fmt-table-tidy"]')).toHaveAttribute('aria-disabled', 'true');
      await page.keyboard.press('Escape');
      await goto(page, p, 3, 3);
      await overflow(page, 'fmt-table-tidy');
      const text = SEED[p];
      const tidy = tidyTable(parseTable(text.trimEnd())) + '\n';
      expect(tidy).not.toBe(text);
      expect(await docValue(page, p)).toBe(tidy);
      await page.keyboard.press('Control+z');
      expect(await docValue(page, p)).toBe(text);
    });

    test('template tags are never changed by a Format command', async ({ page }) => {
      const p = 'docs/tpl.md';
      await openDoc(page, p);
      await formatTab(page);
      const text = SEED[p];
      // A selection that starts inside a tag grows to take the whole tag; the tag text is intact.
      await select(page, p, [1, 9], [1, 15]);
      await cmd(page, 'fmt-bold').click();
      expect(await docValue(page, p)).toBe(text.replace('{{name}}', '**{{name}}**'));
      await page.keyboard.press('Control+z');
      // A caret inside a tag does nothing.
      await goto(page, p, 1, 9);
      await cmd(page, 'fmt-italic').click();
      expect(await docValue(page, p)).toBe(text);
      // Block commands skip a line that holds only a block tag, and put a heading before a line with an inline tag.
      await select(page, p, [1, 1], [4, 6]);
      await cmd(page, 'fmt-heading').click();
      await page.locator('[data-cmd="fmt-heading-1"]').click();
      expect(await docValue(page, p)).toBe('# Hello {{name}}\n{{#if flag}}\n# body text\n{{/if}}\n');
      await overflow(page, 'fmt-clear');
      expect(await docValue(page, p)).toBe(text);
      await select(page, p, [1, 1], [4, 6]);
      await cmd(page, 'fmt-bullets').click();
      expect(await docValue(page, p)).toBe('- Hello {{name}}\n{{#if flag}}\n- body text\n{{/if}}\n');
      await select(page, p, [1, 1], [4, 6]);
      await cmd(page, 'fmt-quote').click();
      expect(await docValue(page, p)).toContain('{{#if flag}}\n');
      expect(await docValue(page, p)).toContain('{{/if}}\n');
      expect(await docValue(page, p)).toContain('{{name}}');
    });

    test('Format › Bold from the ribbon then Save writes the marks to the file', async ({ page }) => {
      const p = 'docs/fmt.md';
      await openDoc(page, p);
      await formatTab(page);
      await select(page, p, [1, 7], [1, 11]);
      await cmd(page, 'fmt-bold').click();
      await page.keyboard.press('Control+s');
      await expect.poll(() => disk(page, p)).toBe(TEXT.replace('beta', '**beta**'));
    });
  });
}

test.describe('Shortcuts', () => {
  test.beforeEach(async ({ page }) => {
    await setup(page, 'source');
  });

  test('matrix with the editor focused: each key does its Format command and none reaches the shell', async ({ page }) => {
    const p = 'docs/keys.md';
    await openDoc(page, p);
    const original = 'one two\nthree';
    await expect(page.getByTestId('facet-side-panel')).toBeVisible();
    const inline: [string, string][] = [
      ['Control+b', 'one **two**\nthree'],
      ['Control+i', 'one *two*\nthree'],
      ['Control+Shift+x', 'one ~~two~~\nthree'],
      ['Control+`', 'one `two`\nthree'],
    ];
    for (const [keys, expected] of inline) {
      await select(page, p, [1, 5], [1, 8]);
      await page.keyboard.press(keys);
      expect(await docValue(page, p), keys).toBe(expected);
      await page.keyboard.press('Control+z');
      expect(await docValue(page, p), `${keys} undone`).toBe(original);
    }
    const block: [string, string][] = [
      ['Control+Alt+1', '# one two\nthree'],
      ['Control+Alt+2', '## one two\nthree'],
      ['Control+Alt+3', '### one two\nthree'],
      ['Control+Shift+8', '- one two\nthree'],
      ['Control+Shift+7', '1. one two\nthree'],
      ['Control+Shift+9', '- [ ] one two\nthree'],
      ['Control+Shift+.', '> one two\nthree'],
    ];
    for (const [keys, expected] of block) {
      await goto(page, p, 1, 3);
      await page.keyboard.press(keys);
      expect(await docValue(page, p), keys).toBe(expected);
      await page.keyboard.press('Control+z');
      expect(await docValue(page, p), `${keys} undone`).toBe(original);
    }
    await goto(page, p, 1, 3);
    await page.keyboard.press('Control+Alt+2');
    await page.keyboard.press('Control+Alt+0');
    expect(await docValue(page, p)).toBe(original);
    // Ctrl+K is Link here, not the palette; Ctrl+B did not hide the project panel.
    await select(page, p, [1, 5], [1, 8]);
    await page.keyboard.press('Control+k');
    await expect(page.getByTestId('link-popover')).toBeVisible();
    await expect(page.getByTestId('command-palette-dialog')).toHaveCount(0);
    await page.keyboard.press('Escape');
    await expect(page.getByTestId('link-popover')).toHaveCount(0);
    await expect(page.getByTestId('facet-side-panel')).toBeVisible();
    // The palette and the Project panel keep a key that is always theirs.
    await page.keyboard.press('Control+p');
    await expect(page.getByTestId('command-palette-dialog')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByTestId('command-palette-dialog')).toHaveCount(0);
    await goto(page, p, 1, 1);
    await page.keyboard.press('Control+Alt+b');
    await expect(page.getByTestId('facet-side-panel')).toHaveCount(0);
    await page.keyboard.press('Control+Alt+b');
    await expect(page.getByTestId('facet-side-panel')).toBeVisible();
    // Ctrl+S saves, Ctrl+F and Ctrl+H open the find bar (replace row showing for Ctrl+H).
    await page.keyboard.type('x');
    await page.keyboard.press('Control+s');
    await expect.poll(() => disk(page, p)).toBe('xone two\nthree');
    await page.keyboard.press('Control+f');
    await expect(page.getByTestId('doc-find-bar')).toBeVisible();
    await expect(page.getByTestId('doc-replace-input')).toBeHidden();
    await page.keyboard.press('Control+h');
    await expect(page.getByTestId('doc-replace-input')).toBeVisible();
    // Esc closes only the bar: the document stays open.
    await page.keyboard.press('Escape');
    await expect(page.getByTestId('doc-find-bar')).toHaveCount(0);
    await expect(page.getByTestId('doc-editor')).toBeVisible();
  });

  test('matrix without an editor: the shell keeps Ctrl+B, Ctrl+K, Ctrl+P and Ctrl+1 to 5', async ({ page }) => {
    const p = 'docs/keys.md';
    await openDoc(page, p);
    await select(page, p, [1, 5], [1, 8]);
    // Focus on the ribbon, not on the editor.
    await page.locator('[data-tab="home"]').focus();
    await page.keyboard.press('Control+b');
    await expect(page.getByTestId('facet-side-panel')).toHaveCount(0);
    await page.keyboard.press('Control+b');
    await expect(page.getByTestId('facet-side-panel')).toBeVisible();
    await page.keyboard.press('Control+k');
    await expect(page.getByTestId('command-palette-dialog')).toBeVisible();
    await page.keyboard.press('Escape');
    await page.keyboard.press('Control+p');
    await expect(page.getByTestId('command-palette-dialog')).toBeVisible();
    await page.keyboard.press('Escape');
    // Ctrl+I and the like are the editor's, so nothing happens to the text here.
    await page.keyboard.press('Control+i');
    expect(await docValue(page, p)).toBe('one two\nthree');
    // Ctrl+1 to 5 switch the view, whoever has focus.
    await page.keyboard.press('Control+2');
    await expect(page.getByTestId('view-board')).toBeVisible();
    await page.keyboard.press('Control+1');
    await expect(page.getByTestId('kanban-card-T03')).toBeVisible();
    await page.keyboard.press('Control+3');
    await expect(page.getByTestId('view-prd')).toBeVisible();
    // The Specification view is an editor, so it has the keys: Ctrl P.
    await expect(page.getByTestId('command-palette-trigger')).toContainText('Ctrl P');
    await page.keyboard.press('Control+4');
    await expect(page.getByTestId('view-gantt')).toBeVisible();
    // The search box hint follows the focus: Ctrl P while an editor has the keys, else Ctrl K.
    await expect(page.getByTestId('command-palette-trigger')).toContainText('Ctrl K');
    await openDoc(page, p);
    await expect(page.getByTestId('command-palette-trigger')).toContainText('Ctrl P');
  });
});

test.describe('The Format tab appears with the editor', () => {
  test.beforeEach(async ({ page }) => {
    await setup(page, 'live');
  });

  test('it shows for a document in Source or Live preview, not in Reading, and goes with the document', async ({ page }) => {
    const tab = page.locator('[data-tab="format"]');
    await expect(tab).toHaveCount(0);
    const editor = await openDoc(page, 'docs/fmt.md');
    await expect(tab).toHaveCount(1);
    await expect(tab).toHaveAttribute('aria-label', 'Format tab, contextual');
    await tab.click();
    await expect(page.getByTestId('ribbon-command-row')).toHaveAttribute('aria-label', 'Format commands');
    const groups = await page.getByTestId('ribbon-command-row').locator('[role="group"]').evaluateAll((els) => els.map((e) => e.getAttribute('aria-label')));
    expect(groups).toEqual(['Text', 'Paragraph', 'Insert']);
    // Reading takes it away and the ribbon falls back to the File tab.
    await editor.getByTestId('doc-mode-read').click();
    await expect(tab).toHaveCount(0);
    await expect(page.locator('[data-tab="file"]')).toHaveAttribute('aria-selected', 'true');
    await editor.getByTestId('doc-mode-source').click();
    await expect(tab).toHaveCount(1);
    await editor.getByTestId('doc-mode-live').click();
    await expect(tab).toHaveCount(1);
    // Ctrl+E reads, and again edits.
    await page.keyboard.press('Control+e');
    await expect(tab).toHaveCount(0);
    await page.keyboard.press('Control+e');
    await expect(tab).toHaveCount(1);
    // Leaving the document (another view, Settings) takes it away; coming back brings it back.
    await tab.click();
    await page.keyboard.press('Control+1');
    await expect(page.getByTestId('kanban-card-T03')).toBeVisible();
    await expect(tab).toHaveCount(0);
    await expect(page.locator('[data-tab="file"]')).toHaveCount(0);
    await page.getByTestId('side-tab-files').click();
    await page.getByTestId('explorer-file-docs/fmt.md').click();
    await expect(tab).toHaveCount(1);
    await page.getByTestId('activity-settings-btn').click();
    await expect(tab).toHaveCount(0);
  });

  test('it does not show for a file in the code editor', async ({ page }) => {
    await page.getByTestId('side-tab-files').click();
    await page.getByTestId('explorer-file-docs/img/a.png').click();
    await expect(page.getByTestId('monaco-code-editor-view')).toBeVisible();
    await expect(page.locator('[data-tab="format"]')).toHaveCount(0);
    await expect(page.locator('[data-cmd="doc-find"]')).toHaveCount(0);
  });

  test('the palette lists the Format commands only while they apply', async ({ page }) => {
    const editor = await openDoc(page, 'docs/fmt.md');
    const listed = async (id: string) => {
      await page.keyboard.press('Control+p');
      await expect(page.getByTestId('command-palette-dialog')).toBeVisible();
      await page.getByTestId('command-palette-input').fill('');
      const n = await page.getByTestId(`palette-item-${id}`).count();
      await page.keyboard.press('Escape');
      await expect(page.getByTestId('command-palette-dialog')).toHaveCount(0);
      return n;
    };
    for (const id of ['fmt-bold', 'fmt-link', 'fmt-heading-2', 'ins-table', 'ins-diagram-flowchart', 'ins-callout-tip', 'ins-image', 'fmt-clear', 'doc-find']) {
      expect(await listed(id), `${id} is listed with an editor`).toBe(1);
    }
    // The palette runs a command on the editor.
    await select(page, 'docs/fmt.md', [1, 7], [1, 11]);
    await page.keyboard.press('Control+p');
    await page.getByTestId('command-palette-input').fill('Bold');
    await page.getByTestId('palette-item-fmt-bold').click();
    expect(await docValue(page, 'docs/fmt.md')).toBe(TEXT.replace('beta', '**beta**'));
    await expect(editor.locator('.cm-content')).toBeFocused();
    await page.keyboard.press('Control+z');
    // In Reading the Format commands are gone but the File ones stay.
    await editor.getByTestId('doc-mode-read').click();
    expect(await listed('fmt-bold')).toBe(0);
    expect(await listed('ins-table')).toBe(0);
    expect(await listed('doc-mode-live')).toBe(1);
    // With no document showing, none of them is listed.
    await page.keyboard.press('Control+1');
    await expect(page.getByTestId('kanban-card-T03')).toBeVisible();
    expect(await listed('fmt-bold')).toBe(0);
    expect(await listed('doc-find')).toBe(0);
  });

  test('every Format and File command is reachable from the ribbon, its menus or its overflow', async ({ page }) => {
    await openDoc(page, 'docs/fmt.md');
    const reached = new Set<string>();
    for (const tab of ['file', 'format']) {
      await page.locator(`[data-tab="${tab}"]`).click();
      const row = await page.locator('[data-testid="ribbon-command-row"] [data-cmd]').evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.cmd as string));
      row.forEach((id) => reached.add(id));
      const kids = await page
        .locator('[data-testid="ribbon-command-row"] [data-cmd-children]')
        .evaluateAll((els) => els.flatMap((e) => (e.getAttribute('data-cmd-children') ?? '').split(' ').filter(Boolean)));
      kids.forEach((id) => reached.add(id));
      await page.getByTestId('ribbon-overflow').click();
      const inMenu = await page.getByRole('menu').locator('[data-cmd]').evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.cmd as string));
      inMenu.forEach((id) => reached.add(id));
      await page.keyboard.press('Escape');
      // At 1100 and 900 nothing is clipped.
      for (const width of [1100, 900]) {
        await page.setViewportSize({ width, height: 900 });
        const clipped = await page.getByTestId('ribbon-command-row').evaluate((e) => e.scrollWidth > e.clientWidth + 1);
        expect(clipped, `${tab} at ${width}`).toBe(false);
      }
      await page.setViewportSize({ width: 1280, height: 900 });
    }
    for (const id of [
      'file-save', 'file-close', 'doc-mode-source', 'doc-mode-live', 'doc-mode-read', 'doc-find', 'doc-replace',
      'doc-copy-path', 'doc-reload', 'doc-open-as-code',
      'fmt-bold', 'fmt-italic', 'fmt-strike', 'fmt-code', 'fmt-link', 'fmt-heading', 'fmt-heading-0', 'fmt-heading-1',
      'fmt-heading-2', 'fmt-heading-3', 'fmt-bullets', 'fmt-numbers', 'fmt-tasks', 'fmt-quote', 'ins-table', 'ins-diagram',
      'ins-diagram-flowchart', 'ins-diagram-sequence', 'ins-diagram-timeline', 'ins-diagram-empty', 'ins-callout',
      'ins-callout-note', 'ins-callout-tip', 'ins-callout-warning', 'ins-code', 'ins-image', 'ins-rule',
      'fmt-task-toggle', 'fmt-clear', 'fmt-table-tidy',
    ]) {
      expect(reached, `${id} is on the File or Format tab`).toContain(id);
    }
  });

  test('keyboard: the Format tab opens with Enter, arrows move between commands, Enter runs one and the caret returns', async ({ page }) => {
    const p = 'docs/fmt.md';
    await openDoc(page, p);
    await select(page, p, [1, 7], [1, 11]);
    await page.locator('[data-tab="format"]').focus();
    await page.keyboard.press('Enter');
    await expect(page.locator('[data-tab="format"]')).toHaveAttribute('aria-selected', 'true');
    const first = page.locator('[data-roving][tabindex="0"]');
    await expect(first).toHaveCount(1);
    await first.focus();
    await expect(cmd(page, 'fmt-bold')).toBeFocused();
    await page.keyboard.press('ArrowRight');
    await expect(cmd(page, 'fmt-italic')).toBeFocused();
    await page.keyboard.press('ArrowLeft');
    await page.keyboard.press('Enter');
    expect(await docValue(page, p)).toBe(TEXT.replace('beta', '**beta**'));
    await expect(page.locator('.cm-content')).toBeFocused();
    // A menu opens and runs from the keyboard too.
    await page.locator('[data-tab="format"]').focus();
    await page.keyboard.press('Enter');
    await cmd(page, 'fmt-heading').focus();
    await page.keyboard.press('Enter');
    await expect(page.locator('[data-cmd="fmt-heading-0"]')).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(page.locator('[data-cmd="fmt-heading-1"]')).toBeFocused();
    await page.keyboard.press('Enter');
    expect(await docValue(page, p)).toBe(`# ${TEXT.replace('beta', '**beta**')}`);
    await expect(page.locator('.cm-content')).toBeFocused();
  });

  test('a ribbon click leaves the caret where it was', async ({ page }) => {
    const p = 'docs/fmt.md';
    await openDoc(page, p);
    await formatTab(page);
    await goto(page, p, 2, 4);
    await cmd(page, 'fmt-heading').click();
    await page.keyboard.press('Escape');
    await cmd(page, 'fmt-quote').click();
    expect(await cursor(page, p)).toEqual({ line: 2, column: 6 });
  });
});

test.describe('The File tab', () => {
  test.beforeEach(async ({ page, context }) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await setup(page, 'live');
  });

  test('Show as switches the mode and shows which one is on', async ({ page }) => {
    const editor = await openDoc(page, 'docs/fmt.md');
    await fileTab(page);
    const on = (m: string) => page.getByTestId(`ribbon-doc-mode-${m}`);
    await expect(on('live')).toHaveAttribute('aria-pressed', 'true');
    await on('source').click();
    await expect(editor).toHaveAttribute('data-mode', 'source');
    await expect(on('source')).toHaveAttribute('aria-pressed', 'true');
    await expect(on('live')).toHaveAttribute('aria-pressed', 'false');
    await on('read').click();
    await expect(editor).toHaveAttribute('data-mode', 'read');
    await expect(on('read')).toHaveAttribute('aria-pressed', 'true');
    await expect(cmd(page, 'doc-find')).toHaveAttribute('aria-disabled', 'true');
    await expect(cmd(page, 'doc-replace')).toHaveAttribute('aria-disabled', 'true');
    await on('live').click();
    await expect(editor).toHaveAttribute('data-mode', 'live');
    await expect(editor.locator('.cm-content')).toBeFocused();
    // The mode keys keep the ribbon in step.
    await page.keyboard.press('Control+Shift+e');
    await expect(on('source')).toHaveAttribute('aria-pressed', 'true');
  });

  test('Find and Replace open the find bar', async ({ page }) => {
    await openDoc(page, 'docs/fmt.md');
    await fileTab(page);
    await cmd(page, 'doc-find').click();
    await expect(page.getByTestId('doc-find-bar')).toBeVisible();
    await expect(page.getByTestId('doc-find-input')).toBeFocused();
    await expect(page.getByTestId('doc-replace-input')).toBeHidden();
    await page.keyboard.press('Escape');
    await expect(page.getByTestId('doc-find-bar')).toHaveCount(0);
    await cmd(page, 'doc-replace').click();
    await expect(page.getByTestId('doc-replace-input')).toBeVisible();
  });

  test('Copy the file path puts the path on the clipboard', async ({ page }) => {
    await openDoc(page, 'docs/fmt.md');
    await fileTab(page);
    await overflow(page, 'doc-copy-path');
    await expect(page.getByTestId('doc-note')).toHaveText('Path copied');
    const text = await page.evaluate(() => navigator.clipboard.readText());
    expect(text.endsWith('docs/fmt.md')).toBe(true);
    expect(text.length).toBeGreaterThan('docs/fmt.md'.length);
  });

  test('Load the file from disk again asks first when there are unsaved changes', async ({ page }) => {
    const p = 'docs/fmt.md';
    await openDoc(page, p);
    await fileTab(page);
    // Nothing to lose: it just loads.
    await overflow(page, 'doc-reload');
    await expect(page.getByTestId('doc-note')).toHaveText('Loaded again from disk');
    await expect(page.getByTestId('doc-reload-ask')).toHaveCount(0);
    // With a change in the buffer it asks; Cancel keeps the text, the other button drops it.
    await page.keyboard.press('Control+End');
    await page.keyboard.type(' more');
    await overflow(page, 'doc-reload');
    await expect(page.getByTestId('doc-reload-ask')).toBeVisible();
    await page.getByTestId('doc-reload-ask-cancel').click();
    await expect(page.getByTestId('doc-reload-ask')).toHaveCount(0);
    expect(await docValue(page, p)).toBe(`${TEXT} more`);
    await overflow(page, 'doc-reload');
    await page.getByTestId('doc-reload-ask-confirm').click();
    await expect(page.getByTestId('doc-reload-ask')).toHaveCount(0);
    expect(await docValue(page, p)).toBe(TEXT);
    await expect(page.getByTestId('doc-state')).toHaveAttribute('data-state', 'saved');
  });

  test('Open in the code editor instead hands the file over, saving first when it has changes', async ({ page }) => {
    const p = 'docs/mid.md';
    await openDoc(page, p);
    await fileTab(page);
    await goto(page, p, 1, 12);
    await page.keyboard.type('!');
    await overflow(page, 'doc-open-as-code');
    await expect(page.getByTestId('doc-code-ask')).toBeVisible();
    await page.getByTestId('doc-code-ask-confirm').click();
    await expect(page.getByTestId('monaco-code-editor-view')).toBeVisible();
    await expect(page.locator(`[data-testid="doc-editor"][data-path="${p}"]`)).toHaveCount(0);
    expect(await disk(page, p)).toBe('Hello world!');
    await expect(page.locator('[data-tab="format"]')).toHaveCount(0);
  });

  test('Save and Close file still work from the File tab', async ({ page }) => {
    const p = 'docs/mid.md';
    await openDoc(page, p);
    await fileTab(page);
    await goto(page, p, 1, 12);
    await page.keyboard.type('?');
    await cmd(page, 'file-save').click();
    await expect.poll(() => disk(page, p)).toBe('Hello world?');
    await cmd(page, 'file-close').click();
    await expect(page.locator(`[data-testid="doc-editor"][data-path="${p}"]`)).toHaveCount(0);
  });
});
