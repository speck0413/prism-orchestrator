import { expect, test, type Page } from '@playwright/test';
import { PRISM_TOKENS, type ResolvedThemeMode } from '../ui/src/theme/tokens';
import { classifyLink } from '../ui/src/markdown/urlPolicy';
import { openView } from './ribbon-nav';

function rgb(hex: string): string {
  const n = parseInt(hex.slice(1), 16);
  return `rgb(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255})`;
}

function gallery(page: Page, fixture: string, theme: ResolvedThemeMode) {
  return page.goto(`/?preview=documents&fixture=${fixture}&theme=${theme}`);
}

test.describe('link policy', () => {
  test('http, https and mailto open outside; everything else is blocked', () => {
    expect(classifyLink('https://example.com/a?b=1#c')).toEqual({ kind: 'external', url: 'https://example.com/a?b=1#c' });
    expect(classifyLink('http://example.com').kind).toBe('external');
    expect(classifyLink('mailto:someone@example.com').kind).toBe('external');
    for (const bad of [
      'javascript:alert(1)',
      'JaVaScRiPt:alert(1)',
      'java\tscript:alert(1)',
      'java\nscript:alert(1)',
      ' javascript:alert(1)',
      'data:text/html,<script>1</script>',
      'data:image/png;base64,AAAA',
      'vbscript:x',
      'file:///etc/passwd',
      'C:/Windows/system.ini',
      '//evil.example.com/x',
      '\\\\server\\share',
      'http://',
      '',
    ]) {
      expect(classifyLink(bad).kind, bad).toBe('blocked');
    }
  });

  test('relative paths resolve inside the project and never escape it', () => {
    expect(classifyLink('plan.md', 'docs')).toEqual({ kind: 'project', path: 'docs/plan.md', fragment: '' });
    expect(classifyLink('./sub/a.md#goals', 'docs')).toEqual({ kind: 'project', path: 'docs/sub/a.md', fragment: 'goals' });
    expect(classifyLink('../README.md', 'docs')).toEqual({ kind: 'project', path: 'README.md', fragment: '' });
    expect(classifyLink('/src/main.rs', 'docs')).toEqual({ kind: 'project', path: 'src/main.rs', fragment: '' });
    expect(classifyLink('../../secret.md', 'docs').kind).toBe('blocked');
    expect(classifyLink('%2e%2e/%2e%2e/secret.md', 'docs').kind).toBe('blocked');
    expect(classifyLink('..\\..\\secret.md', 'docs').kind).toBe('blocked');
    expect(classifyLink('#heading')).toEqual({ kind: 'anchor', id: 'heading' });
  });
});

for (const mode of ['light', 'dark'] as ResolvedThemeMode[]) {
  test.describe(`${mode} theme`, () => {
    test('every construct renders, code is highlighted, a diagram is drawn from the tokens', async ({ page }) => {
      const t = PRISM_TOKENS[mode];
      await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
      await gallery(page, 'all', mode);
      const md = page.getByTestId('markdown');
      await expect(md.locator('h1')).toHaveText('Heading one');
      await expect(md.locator('h2')).toHaveText('Heading two');
      await expect(md.locator('h3')).toHaveText('Heading three');
      await expect(md.locator('strong').first()).toHaveText('bold');
      await expect(md.locator('em').first()).toHaveText('italic');
      await expect(md.locator('s')).toHaveText('struck');
      await expect(md.locator('p code').first()).toHaveText('inline code');
      await expect(md.locator('a[data-md-kind="external"]')).toHaveCount(2);
      await expect(md.locator('ul > li').first()).toContainText('bullet one');
      await expect(md.locator('ol > li')).toHaveCount(2);
      await expect(md.locator('li.md-task input[type=checkbox]')).toHaveCount(2);
      await expect(md.locator('li.md-task-done input')).toBeChecked();
      await expect(md.locator('li.md-task-open input')).not.toBeChecked();
      await expect(md.locator('li.md-task input').first()).toBeDisabled();
      await expect(md.locator('blockquote').first()).toContainText('a plain quote');
      await expect(md.locator('.md-callout-running .md-callout-title')).toHaveText('A note title');
      await expect(md.locator('.md-callout-needsYou .md-callout-title')).toHaveText('Warning');
      await expect(md.locator('details.md-callout-ok')).not.toHaveAttribute('open', /.*/);
      await expect(md.locator('hr')).toHaveCount(1);
      await expect(md.locator('.md-table th')).toHaveCount(3);
      await expect(md.locator('.md-table td.md-align-right').first()).toHaveText('1');
      await expect(md.locator('hr')).toBeVisible();

      // Code: highlighted by the shared Lezer highlighter, with a Copy button.
      const code = md.locator('.md-code[data-lang="ts"]');
      await expect(code.locator('.tok-keyword').first()).toBeVisible();
      await expect(code.locator('.tok-comment')).toContainText('a comment');
      await expect(md.locator('.md-code').nth(1)).toContainText('plain block without a language');
      await code.getByRole('button', { name: 'Copy the code' }).click();
      await expect(code.getByRole('button', { name: 'Copy the code' })).toHaveText('Copied');
      expect(await page.evaluate(() => navigator.clipboard.readText())).toContain('const answer');

      // Links: relative stays in the project, an escape is blocked.
      await expect(md.locator('a[data-md-kind="project"]')).toHaveAttribute('data-md-path', 'docs/plan.md');
      await expect(md.locator('a[data-md-kind="blocked"]')).toHaveText('outside');

      // Diagram: an SVG appears and its node colours are the token values.
      const diagram = md.getByTestId('md-diagram');
      await diagram.scrollIntoViewIfNeeded();
      await expect(diagram.locator('svg').first()).toBeVisible();
      await expect(diagram.locator('.md-diagram-svg')).toHaveAttribute('aria-label', /^Diagram: flowchart TD/);
      const node = diagram.locator('.node rect').first();
      await expect(node).toHaveCSS('fill', rgb(t.surface.raised));
      await expect(node).toHaveCSS('stroke', rgb(t.border.strong));
      await expect(diagram.locator('.nodeLabel, .node text').first()).toHaveCSS('color', rgb(t.text.primary));
      // Full-size dialog.
      await diagram.locator('.md-diagram-svg').click();
      await expect(page.getByRole('dialog')).toBeVisible();
      await expect(page.getByRole('dialog').locator('svg').first()).toBeVisible();
      await page.getByRole('dialog').getByRole('button', { name: 'Close' }).click();
      await expect(page.getByRole('dialog')).toHaveCount(0);
    });

    test('a broken diagram shows the error box and the page keeps working', async ({ page }) => {
      await gallery(page, 'broken', mode);
      const md = page.getByTestId('markdown');
      const box = md.getByTestId('md-diagram-error');
      await expect(box).toBeVisible();
      await expect(box).toContainText('This diagram has a mistake');
      await expect(box.locator('details')).not.toHaveAttribute('open', /.*/);
      await box.getByText('Details').click();
      await expect(box.locator('pre')).not.toBeEmpty();
      await expect(md).toContainText('Text after the broken diagram still shows.');
      await expect(md.locator('.md-diagram-source')).toContainText('A[Start --> B');
      await expect(md.locator('.md-diagram-svg')).toHaveCount(0);
    });
  });
}

test('switching the theme redraws the diagram with the other theme tokens', async ({ page }) => {
  await gallery(page, 'all', 'dark');
  await page.getByTestId('md-diagram').scrollIntoViewIfNeeded();
  const node = page.getByTestId('md-diagram').locator('.node rect').first();
  await expect(node).toHaveCSS('fill', rgb(PRISM_TOKENS.dark.surface.raised));
  await page.getByTestId('gallery-theme').click();
  await expect(page.getByTestId('gallery')).toHaveAttribute('data-theme-mode', 'light');
  await expect(page.getByTestId('md-diagram').locator('.node rect').first()).toHaveCSS('fill', rgb(PRISM_TOKENS.light.surface.raised));
});

test('untrusted text executes nothing, fetches nothing and leaves no event handler', async ({ page }) => {
  const origin = new URL('http://127.0.0.1:1420').origin;
  const outside: string[] = [];
  page.on('request', (r) => {
    const u = r.url();
    if (!u.startsWith('data:') && !u.startsWith('blob:') && new URL(u).origin !== origin) outside.push(u);
  });
  const dialogs: string[] = [];
  page.on('dialog', (d) => {
    dialogs.push(d.message());
    void d.dismiss();
  });
  await gallery(page, 'hostile', 'dark');
  const md = page.getByTestId('markdown');
  await expect(md).toContainText('Visible text after the attacks.');
  // Raw HTML is shown as text, never rendered.
  await expect(md).toContainText('<script>window.__pwned');
  await expect(md).toContainText('<b onclick=');
  await expect(md.locator('script, iframe, img, object, embed, form, input')).toHaveCount(0);
  await expect(md.locator('b')).toHaveCount(0);
  // Diagram with click directives still draws (or fails) without any handler or link.
  await page.getByTestId('md-diagram').scrollIntoViewIfNeeded();
  await expect(page.getByTestId('md-diagram')).toHaveAttribute('data-phase', 'done');
  await expect(page.getByTestId('md-diagram').locator('.md-diagram-svg svg')).toBeVisible();
  await expect(page.getByTestId('md-diagram').locator('a, script, [onclick], foreignObject')).toHaveCount(0);
  // Links: javascript: and data: are not links at all.
  await expect(md.locator('a[href^="javascript" i], a[href^="data" i]')).toHaveCount(0);
  expect(await md.locator('a[href]').evaluateAll((els) => els.map((e) => e.getAttribute('href')!.slice(0, 5)))).toEqual(['https']);
  // No inline event attributes anywhere in the rendered document, svg included.
  const handlers = await page.evaluate(() => {
    const bad: string[] = [];
    document.querySelectorAll('[data-testid="markdown"] *').forEach((el) => {
      for (const a of Array.from(el.attributes)) if (a.name.toLowerCase().startsWith('on')) bad.push(`${el.tagName}.${a.name}`);
    });
    return bad;
  });
  expect(handlers).toEqual([]);
  // The data: picture and the remote picture are not shown or fetched.
  await expect(md.locator('.md-image')).toHaveCount(2);
  await page.waitForTimeout(300);
  expect(await page.evaluate(() => (window as unknown as { __pwned?: string }).__pwned)).toBeUndefined();
  expect(dialogs).toEqual([]);
  expect(outside).toEqual([]);
});

test.describe('chunk split', () => {
  test('a page without diagrams loads the renderer but never Mermaid', async ({ page }) => {
    const files: string[] = [];
    page.on('request', (r) => files.push(new URL(r.url()).pathname));
    await gallery(page, 'plain', 'dark');
    await expect(page.getByTestId('markdown').locator('.md-code')).toBeVisible();
    await expect(page.getByTestId('markdown').locator('.md-code .tok-keyword')).toBeVisible();
    expect(files.some((f) => /\/Markdown-/.test(f))).toBe(true);
    expect(files.filter((f) => /mermaid|Diagram|katex|cytoscape|elk/i.test(f))).toEqual([]);
  });

  test('a page with a diagram fetches Mermaid, and the ELK engine is not in the bundle', async ({ page }) => {
    const files: string[] = [];
    page.on('request', (r) => files.push(new URL(r.url()).pathname));
    await gallery(page, 'all', 'dark');
    // A diagram is drawn only once it nears the screen; Mermaid is not fetched before that.
    await page.waitForTimeout(500);
    expect(files.some((f) => /\/mermaid\.core-/.test(f))).toBe(false);
    await page.getByTestId('md-diagram').scrollIntoViewIfNeeded();
    await expect(page.getByTestId('md-diagram').locator('svg').first()).toBeVisible();
    expect(files.some((f) => /\/mermaid\.core-/.test(f))).toBe(true);
    expect(files.filter((f) => /elkjs|elk\.bundled/i.test(f))).toEqual([]);
  });

  test('the app shell does not fetch the renderer or Mermaid before formatted text is shown', async ({ page }) => {
    const files: string[] = [];
    page.on('request', (r) => files.push(new URL(r.url()).pathname));
    await page.goto('/');
    await expect(page.locator('[data-tab="home"]')).toBeVisible();
    await page.waitForLoadState('networkidle');
    expect(files.filter((f) => /\/Markdown-|mermaid|Diagram|katex|cytoscape/i.test(f))).toEqual([]);
  });
});

test('a slice picked in the Specification rail shows its description through the renderer', async ({ page }) => {
  await page.goto('/');
  await openView(page, 'prd');
  await page.getByTestId('spec-ticket-T01').click();
  const first = page.getByTestId('inspector-description');
  await expect(first).toBeVisible();
  await expect(first.locator('.md-html')).not.toBeEmpty();
});
