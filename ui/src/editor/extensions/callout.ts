// `> [!note] Title` quotes (design spec I2). Which type a callout has and which status colours it uses; the
// renderer shares the same table so Reading and Live preview agree.
import type { EditorState } from '@codemirror/state';
import type { SyntaxNode } from '@lezer/common';
import { CALLOUT_STATUS, type CalloutStatus } from '../../markdown/render';

export interface CalloutInfo {
  kind: string;
  status: CalloutStatus;
  /** '-' folded by default, '+' open by default, '' not foldable. */
  fold: '' | '-' | '+';
  /** The title text after the marker (may be empty). */
  title: string;
  /** Start of the title line. */
  lineFrom: number;
  /** End of `> [!note]- ` including the spaces after it. */
  markerEnd: number;
}

const HEAD = /^(>[ \t]*\[!([A-Za-z][A-Za-z-]*)\]([+-])?[ \t]*)(.*)$/;

export function calloutOf(state: EditorState, node: SyntaxNode): CalloutInfo | null {
  const line = state.doc.lineAt(node.from);
  const m = HEAD.exec(line.text);
  if (!m) return null;
  const kind = m[2].toLowerCase();
  return {
    kind,
    status: CALLOUT_STATUS[kind] ?? 'waiting',
    fold: (m[3] as '-' | '+' | undefined) ?? '',
    title: m[4].trim(),
    lineFrom: line.from,
    markerEnd: line.from + m[1].length,
  };
}

export const titleCase = (kind: string): string => kind.charAt(0).toUpperCase() + kind.slice(1);
