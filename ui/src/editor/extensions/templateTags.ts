// Template-tag mode (design spec I2): prompt and role files hold `{{name}}`, `{{#if x}}`, `{{/if}}`, `{{else}}`
// and `{{#each x}}` tags. They show as subtle chips and are never hidden or changed by any command; a line that
// holds only a block tag is dimmed. Only the look is added, so the text on disk is exactly what was typed.
import { Decoration, EditorView, ViewPlugin, type DecorationSet, type ViewUpdate } from '@codemirror/view';
import type { Extension, Range } from '@codemirror/state';

export const TAG = /\{\{[^{}\n]*\}\}/g;
export const BLOCK_TAG_LINE = /^\s*\{\{\s*(?:#(?:if|each|unless|with)\b[^{}]*|\/(?:if|each|unless|with)|else)\s*\}\}\s*$/;

const chip = Decoration.mark({ class: 'cm-lp-tag' });
const dim = Decoration.line({ class: 'cm-lp-tagline' });

/** Files under these folders are templates. */
export function isTemplatePath(path: string): boolean {
  return /^\.prism\/(prompts|agents)\//.test(path.replace(/\\/g, '/'));
}

function build(view: EditorView): DecorationSet {
  const out: Range<Decoration>[] = [];
  const doc = view.state.doc;
  for (const { from, to } of view.visibleRanges) {
    for (let n = doc.lineAt(from).number; n <= doc.lineAt(to).number; n++) {
      const line = doc.line(n);
      if (!line.text.includes('{{')) continue;
      if (BLOCK_TAG_LINE.test(line.text)) out.push(dim.range(line.from));
      for (const m of line.text.matchAll(TAG)) out.push(chip.range(line.from + m.index, line.from + m.index + m[0].length));
    }
  }
  return Decoration.set(out, true);
}

const plugin = ViewPlugin.fromClass(
  class {
    decos: DecorationSet;
    constructor(view: EditorView) {
      this.decos = build(view);
    }
    update(u: ViewUpdate) {
      if (u.docChanged || u.viewportChanged) this.decos = build(u.view);
    }
  },
  { decorations: (v) => v.decos },
);

export function templateTags(): Extension {
  return plugin;
}
