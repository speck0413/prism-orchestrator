// Template-tag mode (design spec I2): prompt and role files hold `{{name}}`, `{{#if x}}`, `{{/if}}`, `{{else}}`
// and `{{#each x}}` tags. They show as subtle chips and are never hidden or changed by any command; a line that
// holds only a block tag is dimmed. Only the look is added, so the text on disk is exactly what was typed.
import { Decoration, EditorView, ViewPlugin, type DecorationSet, type ViewUpdate } from '@codemirror/view';
import { StateEffect, type Extension, type Range } from '@codemirror/state';

export const TAG = /\{\{[^{}\n]*\}\}/g;
export const BLOCK_TAG_LINE = /^\s*\{\{\s*(?:#(?:if|each|unless|with)\b[^{}]*|\/(?:if|each|unless|with)|else)\s*\}\}\s*$/;

const chip = Decoration.mark({ class: 'cm-lp-tag' });
const unknownChip = Decoration.mark({ class: 'cm-lp-tag cm-lp-tag-unknown', attributes: { title: 'PRISM does not know this placeholder' } });
const dim = Decoration.line({ class: 'cm-lp-tagline' });

/** Files under these folders are templates. */
export function isTemplatePath(path: string): boolean {
  return /^\.prism\/(prompts|agents)\//.test(path.replace(/\\/g, '/'));
}

/** The value a tag reads (`{{#if x}}` and `{{x}}` read `x`); null for tags that read nothing (`else`, closers, includes). */
export function tagVariable(tag: string): string | null {
  const inner = tag.replace(/^\{\{/, '').replace(/\}\}$/, '').trim();
  if (!inner || inner === 'else' || inner.startsWith('/') || inner.startsWith('>') || inner.startsWith('!')) return null;
  const block = /^#(?:if|each|unless|with)\s+(.+)$/.exec(inner);
  const name = (block ? block[1] : inner).trim().replace(/^!\s*/, '');
  return /^[A-Za-z_][\w.]*$/.test(name) ? name : null;
}

/** Whether `name` is one of the placeholders in `known` (`conv.*` in the list allows every `conv.` name). */
export function isKnownTag(name: string, known: ReadonlySet<string>): boolean {
  if (known.has(name) || name === 'item' || name === 'index') return true;
  for (const k of known) if (k.endsWith('.*') && name.startsWith(k.slice(0, -1))) return true;
  return false;
}

/** The editor is told the placeholders a file may use (or null for "do not check"): every other tag is underlined. */
export const knownTagsChanged = StateEffect.define<null>();

function build(view: EditorView, known: () => ReadonlySet<string> | null): DecorationSet {
  const out: Range<Decoration>[] = [];
  const doc = view.state.doc;
  for (const { from, to } of view.visibleRanges) {
    for (let n = doc.lineAt(from).number; n <= doc.lineAt(to).number; n++) {
      const line = doc.line(n);
      if (!line.text.includes('{{')) continue;
      if (BLOCK_TAG_LINE.test(line.text)) out.push(dim.range(line.from));
      const set = known();
      for (const m of line.text.matchAll(TAG)) {
        const name = set ? tagVariable(m[0]) : null;
        const unknown = set !== null && name !== null && !isKnownTag(name, set);
        out.push((unknown ? unknownChip : chip).range(line.from + m.index, line.from + m.index + m[0].length));
      }
    }
  }
  return Decoration.set(out, true);
}

export function templateTags(known: () => ReadonlySet<string> | null = () => null): Extension {
  return ViewPlugin.fromClass(
    class {
      decos: DecorationSet;
      constructor(view: EditorView) {
        this.decos = build(view, known);
      }
      update(u: ViewUpdate) {
        if (u.docChanged || u.viewportChanged || u.transactions.some((t) => t.effects.some((e) => e.is(knownTagsChanged)))) {
          this.decos = build(u.view, known);
        }
      }
    },
    { decorations: (v) => v.decos },
  );
}
