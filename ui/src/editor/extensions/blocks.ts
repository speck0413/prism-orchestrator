// Live preview II (design spec I2, batch M5): the constructs that are blocks. Fenced code with a slim header,
// callouts, tables as a grid, pictures, and diagrams. They are decorations over the one syntax tree, so the
// document text is never changed by looking at it or moving through it.
//
// Block widgets and anything that replaces a line break have to come from a state field, not a view plugin, so
// this module is a field that is rebuilt when the document, the selection, the focus, the parse tree, the theme
// or a fold changes. The pass walks the tree once; a document of 5,000 lines is a few thousand nodes.
import { syntaxTree } from '@codemirror/language';
import { StateField, type EditorState, type Extension, type Range } from '@codemirror/state';
import { Decoration, EditorView, type DecorationSet } from '@codemirror/view';
import type { SyntaxNode } from '@lezer/common';
import { dirOf } from '../../markdown/urlPolicy';
import { CalloutTitleWidget } from '../widgets/CalloutTitleWidget';
import { CodeHeadWidget } from '../widgets/CodeHeadWidget';
import { ImageWidget } from '../widgets/ImageWidget';
import { MermaidPreviewWidget, MermaidWidget } from '../widgets/MermaidWidget';
import { TableToolbarWidget, TableWidget } from '../widgets/TableWidget';
import { calloutFolds, diagramError, focusField } from './blockState';
import { calloutOf, titleCase } from './callout';
import { fenceOf, type Fence } from './codeBlock';
import { docContext } from './docContext';
import { onHeadLine, touches, type RevealContext } from './reveal';
import { tableTab, tableEnter } from './tableActions';

interface Built {
  decos: DecorationSet;
  /** The replaced ranges: the caret skips over them. */
  atomic: DecorationSet;
}

const hideAll = Decoration.replace({});
const lineDeco = (cls: string) => Decoration.line({ class: cls });

/** Rule 3: a block's source shows only while the caret is in it. A bigger selection that passes over it keeps it drawn. */
export function headInside(state: EditorState, focused: boolean, from: number, to: number): boolean {
  if (!focused) return false;
  return state.selection.ranges.some((r) => r.head >= from && r.head <= to && (r.empty || (r.from >= from && r.to <= to)));
}

function buildBlocks(state: EditorState): Built {
  const focused = state.field(focusField, false) ?? false;
  const dark = state.facet(EditorView.darkTheme);
  const ctx = state.facet(docContext);
  const folds = state.field(calloutFolds);
  const failed = state.field(diagramError);
  const doc = state.doc;
  const baseDir = dirOf(ctx.path);
  const head = state.selection.main.head;
  const headLine = doc.lineAt(head);
  const reveal: RevealContext = { focused, ranges: state.selection.ranges, headLine: { from: headLine.from, to: headLine.to } };
  const out: Range<Decoration>[] = [];
  const atomic: Range<Decoration>[] = [];

  const replace = (deco: Decoration, from: number, to: number) => {
    const r = deco.range(from, to);
    out.push(r);
    atomic.push(r);
  };

  const codeLines = (f: Fence, extra: string) => {
    const last = f.closeLine ?? doc.lineAt(f.to).number;
    for (let n = f.openLine; n <= last; n++) {
      const cls = `cm-lp-cl ${extra}${n === f.openLine ? ' cm-lp-cl-first' : ''}${n === last ? ' cm-lp-cl-last' : ''}`;
      out.push(lineDeco(cls).range(doc.line(n).from));
    }
  };

  const fence = (node: SyntaxNode) => {
    const f = fenceOf(state, node);
    const inside = headInside(state, focused, f.from, f.to);
    const open = doc.line(f.openLine);
    const close = f.closeLine ? doc.line(f.closeLine) : null;
    if (f.lang === 'mermaid' && close) {
      const source = f.closeLine! - f.openLine > 1 ? state.sliceDoc(doc.line(f.openLine + 1).from, doc.line(f.closeLine! - 1).to) : '';
      if (!inside) {
        replace(Decoration.replace({ widget: new MermaidWidget(source, dark), block: true }), f.from, f.to);
        return;
      }
      codeLines(f, 'cm-lp-cl-src cm-lp-dia-src');
      out.push(Decoration.mark({ class: 'cm-lp-fence' }).range(open.from, Math.max(open.from, open.to)));
      out.push(Decoration.mark({ class: 'cm-lp-fence' }).range(close.from, Math.max(close.from, close.to)));
      if (failed && failed.pos >= f.from && failed.pos <= f.to) {
        const target = f.openLine + failed.line;
        if (target > f.openLine && target < f.closeLine! && doc.line(target).length > 0) {
          const l = doc.line(target);
          out.push(Decoration.mark({ class: 'cm-lp-wavy' }).range(l.from, l.to));
        }
      }
      out.push(Decoration.widget({ widget: new MermaidPreviewWidget(source, dark), block: true, side: 1 }).range(f.to));
      return;
    }
    if (inside) {
      codeLines(f, 'cm-lp-cl-src');
      if (open.length > 0) out.push(Decoration.mark({ class: 'cm-lp-fence' }).range(open.from, open.to));
      if (close && close.length > 0) out.push(Decoration.mark({ class: 'cm-lp-fence' }).range(close.from, close.to));
      return;
    }
    codeLines(f, '');
    out.push(lineDeco('cm-lp-cl-head').range(open.from));
    replace(Decoration.replace({ widget: new CodeHeadWidget(f.lang) }), open.from, open.to);
    if (close) {
      out.push(lineDeco('cm-lp-cl-end').range(close.from));
      if (close.length > 0) replace(hideAll, close.from, close.to);
    }
  };

  const table = (node: SyntaxNode) => {
    const text = state.sliceDoc(node.from, node.to);
    if (!headInside(state, focused, node.from, node.to)) {
      replace(Decoration.replace({ widget: new TableWidget(text, baseDir), block: true }), node.from, node.to);
      return;
    }
    out.push(Decoration.widget({ widget: new TableToolbarWidget(), block: true, side: -1 }).range(node.from));
    const first = doc.lineAt(node.from).number;
    const last = doc.lineAt(node.to).number;
    for (let n = first; n <= last; n++) {
      const line = doc.line(n);
      out.push(lineDeco('cm-lp-tbl-src').range(line.from));
      for (let i = 0; i < line.text.length; i++) {
        if (line.text[i] === '\\') i++;
        else if (line.text[i] === '|') out.push(Decoration.mark({ class: 'cm-lp-pipe' }).range(line.from + i, line.from + i + 1));
      }
    }
  };

  /** Returns false when the callout is folded, so nothing inside the hidden body is decorated. */
  const callout = (node: SyntaxNode): boolean | undefined => {
    const info = calloutOf(state, node);
    if (!info) return undefined;
    const first = doc.lineAt(node.from);
    const lastLine = doc.lineAt(node.to);
    const foldable = info.fold !== '';
    const folded = foldable && (folds.get(first.from) ?? info.fold === '-') && !headInside(state, focused, first.to + 1, lastLine.to);
    const endLine = folded ? first : lastLine;
    for (let n = first.number; n <= endLine.number; n++) {
      const cls = `cm-lp-co cm-lp-co-${info.status}${n === first.number ? ' cm-lp-co-first' : ''}${n === endLine.number ? ' cm-lp-co-last' : ''}`;
      out.push(lineDeco(cls).range(doc.line(n).from));
    }
    if (onHeadLine(reveal, first.from)) {
      out.push(Decoration.mark({ class: 'cm-lp-mark' }).range(first.from, info.markerEnd));
    } else {
      replace(
        Decoration.replace({ widget: new CalloutTitleWidget(info.kind, info.status, info.title ? null : titleCase(info.kind), foldable, folded) }),
        first.from,
        info.markerEnd,
      );
    }
    if (info.title) out.push(Decoration.mark({ class: 'cm-lp-co-text' }).range(info.markerEnd, first.to));
    if (folded && lastLine.number > first.number) {
      replace(hideAll, first.to, lastLine.to);
      return false;
    }
    return undefined;
  };

  const image = (node: SyntaxNode) => {
    const marks = node.getChildren('LinkMark');
    const url = node.getChild('URL');
    if (!url || marks.length < 2) return;
    const alt = state.sliceDoc(marks[0].to, marks[1].from);
    const src = state.sliceDoc(url.from, url.to).trim();
    if (touches(reveal, node.from, node.to)) {
      out.push(Decoration.widget({ widget: new ImageWidget(alt, src, true), block: true, side: 1 }).range(doc.lineAt(node.to).to));
    } else {
      replace(Decoration.replace({ widget: new ImageWidget(alt, src, false) }), node.from, node.to);
    }
  };

  syntaxTree(state).iterate({
    enter: (ref) => {
      switch (ref.name) {
        case 'FencedCode':
          fence(ref.node);
          return false;
        case 'Table':
          table(ref.node);
          return false;
        case 'Blockquote':
          return callout(ref.node);
        case 'Image':
          image(ref.node);
          return false;
        case 'CodeBlock':
        case 'HTMLBlock':
        case 'CommentBlock':
        case 'ProcessingInstructionBlock':
          return false;
        default:
          return undefined;
      }
    },
  });
  return { decos: Decoration.set(out, true), atomic: Decoration.set(atomic, true) };
}

const blocksField = StateField.define<Built>({
  create: (state) => buildBlocks(state),
  update(value, tr) {
    const treeChanged = syntaxTree(tr.startState) !== syntaxTree(tr.state);
    const themeChanged = tr.startState.facet(EditorView.darkTheme) !== tr.state.facet(EditorView.darkTheme);
    if (tr.docChanged || tr.selection || tr.effects.length > 0 || treeChanged || themeChanged || tr.reconfigured) return buildBlocks(tr.state);
    return value;
  },
  provide: (f) => [
    EditorView.decorations.from(f, (v) => v.decos),
    EditorView.atomicRanges.of((view) => view.state.field(f).atomic),
  ],
});

/** Indent and outdent inside code; Tab and Enter inside a table. Everywhere else Tab leaves the editor alone. */
const blockKeys = EditorView.domEventHandlers({
  keydown(event, view) {
    if (event.ctrlKey || event.metaKey || event.altKey) return false;
    const state = view.state;
    const sel = state.selection.main;
    if (event.key === 'Enter' && !event.shiftKey) {
      if (!tableEnter(view)) return false;
      event.preventDefault();
      return true;
    }
    if (event.key !== 'Tab') return false;
    const step = event.shiftKey ? -1 : 1;
    if (tableTab(view, step)) {
      event.preventDefault();
      return true;
    }
    let inCode = false;
    for (let n: SyntaxNode | null = syntaxTree(state).resolveInner(sel.head, -1); n; n = n.parent) {
      if (n.name === 'FencedCode') inCode = true;
    }
    if (!inCode) return false;
    event.preventDefault();
    if (step === 1 && sel.empty) {
      view.dispatch(state.replaceSelection('  '), { userEvent: 'input' });
    } else {
      const lines = new Set<number>();
      for (const r of state.selection.ranges) {
        for (let n = state.doc.lineAt(r.from).number; n <= state.doc.lineAt(r.to).number; n++) lines.add(n);
      }
      const changes = [...lines].flatMap((n): { from: number; to?: number; insert?: string }[] => {
        const l = state.doc.line(n);
        if (step === 1) return [{ from: l.from, insert: '  ' }];
        const lead = /^ {1,2}|^\t/.exec(l.text)?.[0].length ?? 0;
        return lead ? [{ from: l.from, to: l.from + lead }] : [];
      });
      if (changes.length) view.dispatch({ changes, userEvent: 'input.indent' });
    }
    return true;
  },
});

export function blockWidgets(): Extension {
  return [calloutFolds, diagramError, blocksField, blockKeys];
}
