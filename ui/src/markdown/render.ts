// markdown-it with raw HTML switched off, three in-house rules (task boxes, callouts, code and diagram
// placeholders) and the link policy, followed by the sanitiser. `renderMarkdown` is the only export that
// produces HTML for the screen.
import MarkdownIt from 'markdown-it';
import type { Token } from 'markdown-it';
import { classifyLink } from './urlPolicy';
import { sanitizeHtml } from './sanitize';

export type MarkdownVariant = 'document' | 'message' | 'inline';

export interface RenderOptions {
  variant?: MarkdownVariant;
  /** Project-relative folder of the document, to resolve relative links ("" for the root). */
  baseDir?: string;
}

export type CalloutStatus = 'running' | 'ok' | 'needsYou' | 'error' | 'waiting';

export const CALLOUT_STATUS: Record<string, CalloutStatus> = {
  note: 'running', info: 'running', abstract: 'running', summary: 'running', tldr: 'running', example: 'running',
  tip: 'ok', hint: 'ok', success: 'ok', check: 'ok', done: 'ok',
  warning: 'needsYou', caution: 'needsYou', attention: 'needsYou', important: 'needsYou', question: 'needsYou',
  help: 'needsYou', faq: 'needsYou', todo: 'needsYou',
  danger: 'error', error: 'error', bug: 'error', failure: 'error', fail: 'error', missing: 'error',
};

const CALLOUT_RE = /^\[!([A-Za-z][A-Za-z-]*)\]([+-])?[ \t]*([^\n]*)(?:\n([\s\S]*))?$/;
const TASK_RE = /^\[([ xX])\][ \t]+/;

function escapeHtml(s: string): string {
  return s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
}

function setClass(token: Token, ...names: string[]): void {
  const existing = token.attrGet('class');
  token.attrSet('class', [existing, ...names].filter(Boolean).join(' '));
}

/** `- [ ] text` and `- [x] text` become list items that start with a disabled checkbox. */
function taskListRule(state: { tokens: Token[]; Token: new (type: string, tag: string, nesting: 0 | 1 | -1) => Token }): void {
  const tokens = state.tokens;
  for (let i = 2; i < tokens.length; i++) {
    const inline = tokens[i];
    if (inline.type !== 'inline' || tokens[i - 1].type !== 'paragraph_open' || tokens[i - 2].type !== 'list_item_open') continue;
    const m = TASK_RE.exec(inline.content);
    const first = inline.children?.[0];
    if (!m || !first || first.type !== 'text') continue;
    first.content = first.content.replace(TASK_RE, '');
    inline.content = inline.content.replace(TASK_RE, '');
    const box = new state.Token('html_inline', '', 0);
    const done = m[1].toLowerCase() === 'x';
    box.content = `<input type="checkbox" disabled${done ? ' checked' : ''} aria-label="${done ? 'Done' : 'Not done'}"> `;
    inline.children!.unshift(box);
    setClass(tokens[i - 2], 'md-task', done ? 'md-task-done' : 'md-task-open');
  }
}

/** `> [!note] Title` quotes become callouts; `[!note]-` and `[!note]+` fold (closed and open). */
function calloutRule(state: { tokens: Token[]; Token: new (type: string, tag: string, nesting: 0 | 1 | -1) => Token }): void {
  const tokens = state.tokens;
  for (let i = 0; i < tokens.length; i++) {
    const open = tokens[i];
    if (open.type !== 'blockquote_open') continue;
    const p = tokens[i + 1];
    const inline = tokens[i + 2];
    if (!p || p.type !== 'paragraph_open' || !inline || inline.type !== 'inline') continue;
    const m = CALLOUT_RE.exec(inline.content);
    if (!m) continue;
    const kind = m[1].toLowerCase();
    const fold = m[2] ?? '';
    const title = m[3].trim() || kind.charAt(0).toUpperCase() + kind.slice(1);
    const rest = (m[4] ?? '').trim();
    const status = CALLOUT_STATUS[kind] ?? 'waiting';
    let close: Token | undefined;
    for (let k = i + 1; k < tokens.length; k++) {
      if (tokens[k].type === 'blockquote_close' && tokens[k].level === open.level) {
        close = tokens[k];
        break;
      }
    }
    const foldable = fold !== '';

    open.tag = foldable ? 'details' : 'div';
    open.attrSet('class', `md-callout md-callout-${status}`);
    open.attrSet('data-md-kind', kind);
    if (fold === '+') open.attrSet('open', '');
    if (close) close.tag = open.tag;

    p.tag = foldable ? 'summary' : 'div';
    setClass(p, 'md-callout-title');
    inline.content = title;
    const pClose = tokens[i + 3];
    if (pClose) pClose.tag = p.tag;

    if (rest) {
      const np = new state.Token('paragraph_open', 'p', 1);
      const ni = new state.Token('inline', '', 0);
      ni.content = rest;
      ni.children = [];
      const nc = new state.Token('paragraph_close', 'p', -1);
      tokens.splice(i + 4, 0, np, ni, nc);
      // The inline rule parses the remainder later, so emphasis and links in it still work.
      ni.map = inline.map;
      ni.level = inline.level;
      np.level = p.level;
      nc.level = p.level;
    }
  }
}

/** Table alignment arrives as an inline `style`, which the sanitiser forbids; use a class instead. */
function alignRule(state: { tokens: Token[] }): void {
  for (const t of state.tokens) {
    if (t.type !== 'th_open' && t.type !== 'td_open') continue;
    const style = String(t.attrGet('style') ?? '');
    const m = /text-align:\s*(left|right|center)/.exec(style);
    if (m) setClass(t, `md-align-${m[1]}`);
    t.attrs = (t.attrs ?? []).filter(([k]) => k !== 'style');
  }
}

function create(breaks: boolean): InstanceType<typeof MarkdownIt> {
  const md = new MarkdownIt({ html: false, linkify: true, typographer: false, breaks });
  md.core.ruler.after('block', 'md_callout', calloutRule);
  md.core.ruler.after('text_join', 'md_task', taskListRule);
  md.core.ruler.push('md_align', alignRule);

  md.renderer.rules.fence = (tokens, idx) => {
    const token = tokens[idx];
    const lang = token.info.trim().split(/\s+/)[0]?.toLowerCase() ?? '';
    const code = escapeHtml(token.content.replace(/\n$/, ''));
    if (lang === 'mermaid') {
      return `<div class="md-diagram"><pre><code>${code}</code></pre></div>\n`;
    }
    const langAttr = /^[a-z0-9_+#.-]{1,30}$/.test(lang) ? ` data-lang="${lang}"` : '';
    return `<div class="md-code"${langAttr}><div class="md-code-head"></div><pre><code>${code}</code></pre></div>\n`;
  };
  md.renderer.rules.code_block = (tokens, idx) =>
    `<div class="md-code"><div class="md-code-head"></div><pre><code>${escapeHtml(tokens[idx].content.replace(/\n$/, ''))}</code></pre></div>\n`;

  // Pictures are not fetched in this round: the alt text stands in for them.
  md.renderer.rules.image = (tokens, idx) => {
    const alt = tokens[idx].content || 'image';
    return `<span class="md-image" title="Pictures in documents are not shown here">${escapeHtml(alt)}</span>`;
  };

  // Links carry their decision in data attributes; the click handler in Markdown.tsx acts on it.
  md.renderer.rules.link_open = (tokens, idx, opts, env, self) => {
    const token = tokens[idx];
    const action = classifyLink(String(token.attrGet('href') ?? ''), (env as { baseDir?: string }).baseDir ?? '');
    token.attrs = [];
    if (action.kind === 'external') {
      token.attrSet('href', action.url);
      token.attrSet('data-md-kind', 'external');
    } else if (action.kind === 'project') {
      token.attrSet('data-md-kind', 'project');
      token.attrSet('data-md-path', action.path);
      if (action.fragment) token.attrSet('data-md-fragment', action.fragment);
      token.attrSet('role', 'link');
      token.attrSet('tabindex', '0');
    } else if (action.kind === 'anchor') {
      token.attrSet('data-md-kind', 'anchor');
    } else {
      token.attrSet('data-md-kind', 'blocked');
      token.attrSet('title', 'This link is not opened');
    }
    return self.renderToken(tokens, idx, opts);
  };

  md.renderer.rules.table_open = () => '<div class="md-table"><table>\n';
  md.renderer.rules.table_close = () => '</table></div>\n';
  return md;
}

const instances = { document: create(false), message: create(true) };

const chip = (word: string) => `<span class="md-chip">${word}</span>`;

/** One line: bold, italic, code and links stay; a diagram, table or code block becomes a small chip. */
function renderInlineHtml(source: string, baseDir: string): string {
  const md = instances.message;
  const env = { baseDir };
  const tokens = md.parse(source ?? '', env);
  const parts: string[] = [];
  for (let i = 0; i < tokens.length; i++) {
    const t = tokens[i];
    if (t.type === 'inline') parts.push(md.renderer.renderInline(t.children ?? [], md.options, env));
    else if (t.type === 'fence') {
      const lang = t.info.trim().split(/\s+/)[0]?.toLowerCase() ?? '';
      parts.push(chip(lang === 'mermaid' ? 'Diagram' : 'Code'));
    } else if (t.type === 'code_block') parts.push(chip('Code'));
    else if (t.type === 'table_open') {
      parts.push(chip('Table'));
      while (i < tokens.length && tokens[i].type !== 'table_close') i++;
    }
  }
  return parts.filter(Boolean).join(' ');
}

export function renderMarkdown(source: string, options: RenderOptions = {}): string {
  if (options.variant === 'inline') return sanitizeHtml(renderInlineHtml(source, options.baseDir ?? ''));
  const md = instances[options.variant ?? 'document'];
  return sanitizeHtml(md.render(source ?? '', { baseDir: options.baseDir ?? '' }));
}
