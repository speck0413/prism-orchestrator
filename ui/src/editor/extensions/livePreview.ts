// Live preview (design spec I2, batch M4): the text looks formatted and the marks reappear in place where the
// caret or selection is. Everything here is a decoration over the one syntax tree: the document text is never
// changed, so copy, paste, undo and saving all work on the source.
//
// Only the visible ranges are walked, and the plugin rebuilds when the document, the selection, the focus, the
// viewport or the parse tree changes. Code blocks, callouts, tables, pictures and diagrams are the block layer's
// (blocks.ts); indented code and raw HTML stay as styled source here.
import { syntaxTree } from '@codemirror/language';
import type { EditorState, Extension, Range } from '@codemirror/state';
import { Decoration, EditorView, ViewPlugin, type DecorationSet, type ViewUpdate } from '@codemirror/view';
import type { SyntaxNode } from '@lezer/common';
import { BulletWidget } from '../widgets/BulletWidget';
import { CheckboxWidget } from '../widgets/CheckboxWidget';
import { RuleWidget } from '../widgets/RuleWidget';
import { blockWidgets } from './blocks';
import { calloutOf } from './callout';
import { onHeadLine, touches, type RevealContext } from './reveal';

const hide = Decoration.replace({});
const markShown = Decoration.mark({ class: 'cm-lp-mark' });
const bullet = Decoration.replace({ widget: new BulletWidget() });
const rule = Decoration.replace({ widget: new RuleWidget() });
const lineDeco = (cls: string) => Decoration.line({ class: cls });

/** Blocks that stay as styled source in M4: their lines are mono and nothing inside them is decorated. */
const SOURCE_BLOCKS = new Set(['CodeBlock', 'HTMLBlock', 'CommentBlock', 'ProcessingInstructionBlock']);
/** Blocks the block layer (blocks.ts) draws: this plugin leaves them, and everything inside them, alone. */
const BLOCK_LAYER = new Set(['FencedCode', 'Table', 'Image']);

const INLINE: Record<string, { cls: string; mark: string }> = {
  StrongEmphasis: { cls: 'cm-lp-strong', mark: 'EmphasisMark' },
  Emphasis: { cls: 'cm-lp-em', mark: 'EmphasisMark' },
  Strikethrough: { cls: 'cm-lp-strike', mark: 'StrikethroughMark' },
  InlineCode: { cls: 'cm-lp-code', mark: 'CodeMark' },
};

export interface Built {
  decos: DecorationSet;
  /** The hidden ranges: the caret skips over them (it can never rest inside one). */
  atomic: DecorationSet;
}

export function revealContext(state: EditorState, focused: boolean): RevealContext {
  const head = state.selection.main.head;
  const line = state.doc.lineAt(head);
  return { focused, ranges: state.selection.ranges, headLine: { from: line.from, to: line.to } };
}

export function buildDecorations(state: EditorState, ranges: readonly { from: number; to: number }[], focused: boolean): Built {
  const ctx = revealContext(state, focused);
  const out: Range<Decoration>[] = [];
  const hidden: Range<Decoration>[] = [];
  const doc = state.doc;
  const tree = syntaxTree(state);

  const hideRange = (from: number, to: number) => {
    if (to > from) {
      const r = hide.range(from, to);
      out.push(r);
      hidden.push(r);
    }
  };
  const lines = (from: number, to: number, cls: string, vis: { from: number; to: number }) => {
    const a = Math.max(from, vis.from);
    const b = Math.min(to, vis.to);
    if (b < a) return;
    const last = doc.lineAt(b).number;
    for (let n = doc.lineAt(a).number; n <= last; n++) out.push(lineDeco(cls).range(doc.line(n).from));
  };
  const inlineSpan = (node: SyntaxNode, cls: string, markName: string) => {
    const marks = node.getChildren(markName);
    if (marks.length < 2) return;
    out.push(Decoration.mark({ class: cls }).range(node.from, node.to));
    const open = marks[0];
    const close = marks[marks.length - 1];
    if (touches(ctx, node.from, node.to)) {
      out.push(markShown.range(open.from, open.to), markShown.range(close.from, close.to));
    } else {
      hideRange(open.from, open.to);
      hideRange(close.from, close.to);
    }
  };

  for (const vis of ranges) {
    tree.iterate({
      from: vis.from,
      to: vis.to,
      enter: (ref) => {
        const name = ref.name;
        if (BLOCK_LAYER.has(name)) return false;
        if (SOURCE_BLOCKS.has(name)) {
          lines(ref.from, ref.to, name === 'HTMLBlock' ? 'cm-lp-src cm-lp-html' : 'cm-lp-src', vis);
          return false;
        }
        const heading = /^ATXHeading([1-6])$/.exec(name) ?? /^SetextHeading([12])$/.exec(name);
        if (heading) {
          out.push(lineDeco(`cm-lp-h cm-lp-h${heading[1]}`).range(doc.lineAt(ref.from).from));
          if (name.startsWith('ATX')) {
            const mark = ref.node.getChild('HeaderMark');
            if (mark) {
              const line = doc.lineAt(mark.from);
              if (onHeadLine(ctx, line.from)) out.push(markShown.range(mark.from, mark.to));
              else hideRange(mark.from, Math.min(mark.to + 1, line.to));
            }
          }
          return undefined;
        }
        const inline = INLINE[name];
        if (inline) {
          inlineSpan(ref.node, inline.cls, inline.mark);
          return undefined;
        }
        if (name === 'Link') {
          const node = ref.node;
          const marks = node.getChildren('LinkMark');
          const url = node.getChild('URL');
          if (!url || marks.length < 2) return undefined;
          const href = state.sliceDoc(url.from, url.to);
          out.push(Decoration.mark({ class: 'cm-lp-link', attributes: { title: `${href} · Ctrl+click to open` } }).range(node.from, node.to));
          if (touches(ctx, node.from, node.to)) {
            out.push(markShown.range(node.from, marks[0].to), markShown.range(marks[1].from, node.to));
          } else {
            hideRange(node.from, marks[0].to);
            hideRange(marks[1].from, node.to);
          }
          return undefined;
        }
        if (name === 'URL' && ref.node.parent?.name !== 'Link' && ref.node.parent?.name !== 'Image') {
          out.push(Decoration.mark({ class: 'cm-lp-link', attributes: { title: 'Ctrl+click to open' } }).range(ref.from, ref.to));
          return undefined;
        }
        if (name === 'Blockquote') {
          // A callout is drawn by the block layer; its lines get a box, not the quote bar.
          if (!calloutOf(state, ref.node)) lines(ref.from, ref.to, 'cm-lp-quote', vis);
          return undefined;
        }
        if (name === 'QuoteMark') {
          const line = doc.lineAt(ref.from);
          // The first mark of a callout sits in the title line, which the block layer owns.
          const quote = ref.node.parent;
          if (quote && quote.from === ref.from && calloutOf(state, quote)) return undefined;
          if (onHeadLine(ctx, line.from)) out.push(markShown.range(ref.from, ref.to));
          else hideRange(ref.from, Math.min(ref.to + 1, line.to));
          return undefined;
        }
        if (name === 'HorizontalRule') {
          const line = doc.lineAt(ref.from);
          if (onHeadLine(ctx, line.from)) out.push(markShown.range(ref.from, ref.to));
          else {
            const r = rule.range(ref.from, ref.to);
            out.push(r);
            hidden.push(r);
          }
          return undefined;
        }
        if (name === 'ListMark') {
          const item = ref.node.parent;
          const list = item?.parent;
          if (!item || list?.name !== 'BulletList') return undefined;
          const task = item.getChild('Task');
          const marker = task?.getChild('TaskMarker');
          const line = doc.lineAt(ref.from);
          if (task && marker) {
            const checked = /[xX]/.test(state.sliceDoc(marker.from, marker.to));
            const reveal = touches(ctx, ref.from, marker.to + 1);
            const label = state.sliceDoc(marker.to, line.to).trim().replace(/[*_`~[\]]/g, '');
            if (checked) out.push(Decoration.mark({ class: 'cm-lp-done' }).range(Math.min(marker.to + 1, line.to), line.to));
            if (reveal) out.push(markShown.range(ref.from, marker.to));
            else {
              const r = Decoration.replace({ widget: new CheckboxWidget(checked, label) }).range(ref.from, marker.to);
              out.push(r);
              hidden.push(r);
            }
          } else if (!touches(ctx, ref.from, ref.to + 1)) {
            const r = bullet.range(ref.from, ref.to);
            out.push(r);
            hidden.push(r);
          } else {
            out.push(markShown.range(ref.from, ref.to));
          }
        }
        return undefined;
      },
    });
  }
  return { decos: Decoration.set(out, true), atomic: Decoration.set(hidden, true) };
}

class LivePreviewPlugin {
  decos: DecorationSet;
  atomic: DecorationSet;
  constructor(view: EditorView) {
    ({ decos: this.decos, atomic: this.atomic } = buildDecorations(view.state, view.visibleRanges, view.hasFocus));
  }
  update(u: ViewUpdate): void {
    if (u.docChanged || u.selectionSet || u.viewportChanged || u.focusChanged || syntaxTree(u.startState) !== syntaxTree(u.state)) {
      ({ decos: this.decos, atomic: this.atomic } = buildDecorations(u.state, u.view.visibleRanges, u.view.hasFocus));
    }
  }
}

const plugin = ViewPlugin.fromClass(LivePreviewPlugin, {
  decorations: (v) => v.decos,
  provide: (p) => EditorView.atomicRanges.of((view) => view.plugin(p)?.atomic ?? Decoration.none),
});

/** The Live preview extension: decorations, the caret skipping hidden marks, and the class the theme keys on. */
export function livePreview(): Extension {
  return [plugin, blockWidgets(), EditorView.editorAttributes.of({ class: 'cm-live' })];
}
