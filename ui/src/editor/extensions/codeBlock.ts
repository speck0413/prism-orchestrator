// Fenced code (design spec I2): where the fence lines are and what the code is.
import type { EditorState } from '@codemirror/state';
import type { SyntaxNode } from '@lezer/common';

export interface Fence {
  from: number;
  to: number;
  /** Line numbers of the opening and closing fence; `closeLine` is null while the fence is not closed. */
  openLine: number;
  closeLine: number | null;
  /** The language word after the opening fence, lower case ("" when there is none). */
  lang: string;
}

export function fenceOf(state: EditorState, node: SyntaxNode): Fence {
  const doc = state.doc;
  const open = doc.lineAt(node.from);
  const marks = node.getChildren('CodeMark');
  const last = marks.length >= 2 ? doc.lineAt(marks[marks.length - 1].from) : null;
  const closeLine = last && last.number !== open.number ? last.number : null;
  const info = node.getChild('CodeInfo');
  const lang = info ? state.sliceDoc(info.from, info.to).trim().split(/\s+/)[0].toLowerCase() : '';
  return { from: node.from, to: node.to, openLine: open.number, closeLine, lang };
}

/** The text between the fences. */
export function fenceBody(state: EditorState, f: Fence): string {
  const doc = state.doc;
  const first = f.openLine + 1;
  const lastLine = f.closeLine ? f.closeLine - 1 : doc.lineAt(f.to).number;
  if (lastLine < first) return '';
  return state.sliceDoc(doc.line(first).from, doc.line(lastLine).to);
}

/** The fenced code node the position is inside, if any. */
export function fenceNodeAt(node: SyntaxNode | null): SyntaxNode | null {
  for (let n = node; n; n = n.parent) if (n.name === 'FencedCode') return n;
  return null;
}
