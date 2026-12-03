// The Format commands (design spec M, batch M6): pure edits on an EditorView. Each one is a single transaction, so
// each one is a single undo step. Template tags `{{…}}` are never altered: inline marks go around them, block
// commands skip lines that hold only a block tag, and Remove formatting leaves anything inside a tag alone.
import { syntaxTree } from '@codemirror/language';
import { EditorSelection, type EditorState, type Line } from '@codemirror/state';
import type { EditorView } from '@codemirror/view';
import type { SyntaxNode } from '@lezer/common';
import { BLOCK_TAG_LINE, TAG } from './extensions/templateTags';
import { tableAt } from './extensions/tableActions';

export type InlineKind = 'bold' | 'italic' | 'strike' | 'code';
export type ListKind = 'bullets' | 'numbers' | 'tasks';
export type DiagramKind = 'flowchart' | 'sequence' | 'timeline' | 'empty';
export type CalloutKind = 'note' | 'tip' | 'warning';

export { NO_MARKS, type DocMarks } from './docMarks';
import type { DocMarks } from './docMarks';

const INLINE: Record<InlineKind, { marker: string; node: string; mark: string }> = {
  bold: { marker: '**', node: 'StrongEmphasis', mark: 'EmphasisMark' },
  italic: { marker: '*', node: 'Emphasis', mark: 'EmphasisMark' },
  strike: { marker: '~~', node: 'Strikethrough', mark: 'StrikethroughMark' },
  code: { marker: '`', node: 'InlineCode', mark: 'CodeMark' },
};

const USER_EVENT = 'input.format';

// ---- template tags ----

function tagSpans(line: Line): [number, number][] {
  if (!line.text.includes('{{')) return [];
  return [...line.text.matchAll(TAG)].map((m) => [line.from + (m.index ?? 0), line.from + (m.index ?? 0) + m[0].length]);
}

/** The tag the position is strictly inside of (not at its edges). */
function tagAround(state: EditorState, pos: number): [number, number] | null {
  for (const s of tagSpans(state.doc.lineAt(pos))) if (pos > s[0] && pos < s[1]) return s;
  return null;
}

// ---- syntax tree helpers ----

/** The nearest ancestor (or the node itself) with this name around [from, to]. */
function enclosing(state: EditorState, from: number, to: number, name: string): SyntaxNode | null {
  const tree = syntaxTree(state);
  for (const pos of new Set([from, to])) {
    for (const side of [1, -1] as const) {
      for (let n: SyntaxNode | null = tree.resolveInner(pos, side); n; n = n.parent) {
        if (n.name === name && n.from <= from && n.to >= to) return n;
      }
    }
  }
  return null;
}

function insideBlock(state: EditorState, line: Line, names: string[]): boolean {
  const tree = syntaxTree(state);
  for (const [pos, side] of [[line.from, 1], [line.to, -1]] as const) {
    for (let n: SyntaxNode | null = tree.resolveInner(pos, side); n; n = n.parent) {
      if (names.includes(n.name)) return true;
    }
  }
  return false;
}

const SKIP_BLOCKS = ['FencedCode', 'CodeBlock', 'Table'];

// ---- lines ----

interface BlockLine {
  line: Line;
  /** Where the marker (heading marks, list marker, checkbox) starts: after the indent and any quote marks. */
  at: number;
  markerLen: number;
  kind: 'heading' | 'task' | 'bullet' | 'number' | 'none';
  level: number;
  checked: boolean;
  quoted: boolean;
}

const LEAD = /^\s*(?:>\s?)*\s*/;

function parseBlock(line: Line): BlockLine {
  const text = line.text;
  const lead = LEAD.exec(text)?.[0] ?? '';
  const rest = text.slice(lead.length);
  const base = { line, at: line.from + lead.length, quoted: lead.includes('>'), level: 0, checked: false };
  let m = /^(#{1,6})(\s+|$)/.exec(rest);
  if (m) return { ...base, kind: 'heading', level: m[1].length, markerLen: m[0].length };
  m = /^[-*+]\s+\[([ xX])\](\s+|$)/.exec(rest);
  if (m) return { ...base, kind: 'task', checked: m[1] !== ' ', markerLen: m[0].length };
  m = /^[-*+](\s+|$)/.exec(rest);
  if (m) return { ...base, kind: 'bullet', markerLen: m[0].length };
  m = /^\d+[.)](\s+|$)/.exec(rest);
  if (m) return { ...base, kind: 'number', markerLen: m[0].length };
  return { ...base, kind: 'none', markerLen: 0 };
}

/** The lines the selection covers (a selection ending at the start of a line does not include that line). */
function selectedLines(state: EditorState): Line[] {
  const seen = new Set<number>();
  const out: Line[] = [];
  for (const r of state.selection.ranges) {
    const first = state.doc.lineAt(r.from);
    let last = state.doc.lineAt(r.to);
    if (!r.empty && r.to === last.from && last.number > first.number) last = state.doc.line(last.number - 1);
    for (let n = first.number; n <= last.number; n++) {
      if (!seen.has(n)) {
        seen.add(n);
        out.push(state.doc.line(n));
      }
    }
  }
  return out;
}

/** The lines a block command may change: not blank (when several are selected), not in code or a table, not a block tag. */
function targetLines(state: EditorState): BlockLine[] {
  const lines = selectedLines(state);
  const several = lines.length > 1;
  return lines
    .filter((l) => !(several && l.text.trim() === ''))
    .filter((l) => !BLOCK_TAG_LINE.test(l.text) && !insideBlock(state, l, SKIP_BLOCKS))
    .map(parseBlock);
}

// ---- what the selection has ----

export function computeMarks(state: EditorState): DocMarks {
  const sel = state.selection.main;
  const line = state.doc.lineAt(sel.from);
  const a = sel.from;
  const b = Math.max(a, Math.min(sel.to, line.to));
  const has = (k: InlineKind) => enclosing(state, a, b, INLINE[k].node) !== null;
  // Italic is not "pressed" inside bold: `**x**` is an EmphasisMark pair of a StrongEmphasis, not an Emphasis.
  const blocks = targetLines(state);
  const all = (f: (b: BlockLine) => boolean) => blocks.length > 0 && blocks.every(f);
  const first = blocks[0];
  return {
    bold: has('bold'),
    italic: has('italic'),
    strike: has('strike'),
    code: has('code'),
    link: enclosing(state, a, b, 'Link') !== null,
    heading: first && all((x) => x.kind === 'heading' && x.level === first.level) ? first.level : 0,
    bullets: all((x) => x.kind === 'bullet'),
    numbers: all((x) => x.kind === 'number'),
    tasks: all((x) => x.kind === 'task'),
    quote: all((x) => x.quoted),
    taskLine: parseBlock(line).kind === 'task',
    inTable: tableAt(state, sel.head) !== null,
  };
}

// ---- inline: Bold, Italic, Strikethrough, Code ----

interface Seg {
  from: number;
  to: number;
}

/** The pieces of a range that one mark may wrap: one per line, without indentation, list or heading marks and trailing blanks. */
function segments(state: EditorState, from: number, to: number): Seg[] {
  const out: Seg[] = [];
  const first = state.doc.lineAt(from);
  const last = state.doc.lineAt(to);
  for (let n = first.number; n <= last.number; n++) {
    const line = state.doc.line(n);
    let a = Math.max(from, line.from);
    const b0 = Math.min(to, line.to);
    if (a === line.from) a = Math.max(a, parseBlock(line).at + parseBlock(line).markerLen);
    a = Math.max(a, line.from);
    let b = b0;
    while (a < b && /\s/.test(state.sliceDoc(a, a + 1))) a++;
    while (b > a && /\s/.test(state.sliceDoc(b - 1, b))) b--;
    if (a < b) out.push({ from: a, to: b });
  }
  return out;
}

/** Bold, Italic, Strikethrough and Code: wrap the selection, unwrap it when it already has the mark, or put the marks around the caret. */
export function toggleInline(view: EditorView, kind: InlineKind): boolean {
  const { state } = view;
  const { marker, node, mark } = INLINE[kind];
  const changes: { from: number; to?: number; insert?: string }[] = [];
  const wrapped: Seg[] = [];
  let caret: number | null = null;

  for (const r of state.selection.ranges) {
    let { from, to } = r;
    // Marks never go inside a template tag: a range that starts or ends inside one grows to take the whole tag.
    if (r.empty) {
      if (tagAround(state, from)) continue;
    } else {
      const s = tagAround(state, from);
      if (s) from = s[0];
      const e = tagAround(state, to);
      if (e) to = e[1];
    }

    if (r.empty) {
      const inside = enclosing(state, from, to, node);
      if (inside) {
        for (const c of inside.getChildren(mark)) changes.push({ from: c.from, to: c.to });
        continue;
      }
      const before = state.sliceDoc(Math.max(0, from - marker.length), from);
      const after = state.sliceDoc(from, from + marker.length);
      const stray = (c: string) => marker === '*' && c === '*';
      const prev = from - marker.length - 1 >= 0 ? state.sliceDoc(from - marker.length - 1, from - marker.length) : '';
      const next = state.sliceDoc(from + marker.length, from + marker.length + 1);
      if (before === marker && after === marker && !stray(prev) && !stray(next)) {
        changes.push({ from: from - marker.length, to: from }, { from, to: from + marker.length });
        continue;
      }
      changes.push({ from, insert: marker + marker });
      caret = from + marker.length;
      continue;
    }

    for (const seg of segments(state, from, to)) {
      const inside = enclosing(state, seg.from, seg.to, node);
      if (inside) {
        for (const c of inside.getChildren(mark)) changes.push({ from: c.from, to: c.to });
      } else {
        changes.push({ from: seg.from, insert: marker }, { from: seg.to, insert: marker });
        wrapped.push(seg);
      }
    }
  }
  if (changes.length === 0) return true;
  const set = state.changes(changes);
  let selection: EditorSelection = state.selection.map(set, 1);
  if (wrapped.length > 0) {
    // Keep the wrapped text selected (between the new marks), so the same key again takes the marks away.
    const lo = set.mapPos(Math.min(...wrapped.map((w) => w.from)), 1);
    const hi = set.mapPos(Math.max(...wrapped.map((w) => w.to)), -1);
    selection = EditorSelection.single(lo, hi);
  } else if (caret !== null && state.selection.ranges.length === 1) {
    selection = EditorSelection.single(caret);
  }
  view.dispatch({ changes: set, selection, userEvent: USER_EVENT, scrollIntoView: true });
  return true;
}

// ---- paragraph: Heading, lists, Quote ----

const marker = (kind: ListKind, n: number, keep: string, checked: boolean) =>
  kind === 'numbers' ? `${n}. ` : kind === 'tasks' ? `${keep} [${checked ? 'x' : ' '}] ` : `${keep} `;

/** Replace each target line's marker (heading, list, checkbox) with another, or take it away. */
function setMarkers(view: EditorView, pick: (b: BlockLine, i: number) => string | null): boolean {
  const { state } = view;
  const changes: { from: number; to: number; insert: string }[] = [];
  targetLines(state).forEach((b, i) => {
    const insert = pick(b, i);
    if (insert === null) return;
    if (insert === state.sliceDoc(b.at, b.at + b.markerLen)) return;
    changes.push({ from: b.at, to: b.at + b.markerLen, insert });
  });
  if (changes.length === 0) return true;
  const set = state.changes(changes);
  view.dispatch({ changes: set, selection: state.selection.map(set, 1), userEvent: USER_EVENT, scrollIntoView: true });
  return true;
}

/** Heading 1 to 3 (or any 1 to 6); level 0 is Normal text. The same level again goes back to normal text. */
export function setHeading(view: EditorView, level: number): boolean {
  const lines = targetLines(view.state);
  const toggleOff = level > 0 && lines.length > 0 && lines.every((b) => b.kind === 'heading' && b.level === level);
  const want = toggleOff ? 0 : level;
  return setMarkers(view, (b) => {
    if (want === 0) return b.kind === 'heading' ? '' : b.kind === 'none' ? null : null;
    return `${'#'.repeat(want)} `;
  });
}

/** Bullets, Numbers, Tasks on every selected line; pressed again on lines that already have it, it takes the marker off. */
export function setList(view: EditorView, kind: ListKind): boolean {
  const lines = targetLines(view.state);
  const same = (b: BlockLine) => (kind === 'bullets' ? b.kind === 'bullet' : kind === 'numbers' ? b.kind === 'number' : b.kind === 'task');
  const off = lines.length > 0 && lines.every(same);
  let n = 0;
  return setMarkers(view, (b) => {
    if (off) return '';
    n += 1;
    const keep = /[-*+]/.exec(view.state.sliceDoc(b.at, b.at + 1))?.[0] ?? '-';
    return marker(kind, n, b.kind === 'bullet' || b.kind === 'task' ? keep : '-', b.kind === 'task' && b.checked);
  });
}

/** Quote: add `> ` to every selected line, or take one level off when they all have it. */
export function toggleQuote(view: EditorView): boolean {
  const { state } = view;
  const lines = targetLines(state);
  if (lines.length === 0) return true;
  const off = lines.every((b) => b.quoted);
  const changes: { from: number; to?: number; insert?: string }[] = [];
  for (const b of lines) {
    const indent = /^\s*/.exec(b.line.text)?.[0].length ?? 0;
    if (off) {
      const q = /^(\s*)>\s?/.exec(b.line.text);
      if (q) changes.push({ from: b.line.from + q[1].length, to: b.line.from + q[0].length });
    } else if (!b.quoted) {
      changes.push({ from: b.line.from + indent, insert: '> ' });
    }
  }
  if (changes.length === 0) return true;
  const set = state.changes(changes);
  view.dispatch({ changes: set, selection: state.selection.map(set, 1), userEvent: USER_EVENT, scrollIntoView: true });
  return true;
}

/** Ctrl+L: tick or untick the task on every selected line. Returns false when no selected line is a task. */
export function toggleTask(view: EditorView): boolean {
  const { state } = view;
  const tasks = targetLines(state).filter((b) => b.kind === 'task');
  if (tasks.length === 0) return false;
  const untick = tasks.every((b) => b.checked);
  const changes = tasks
    .filter((b) => untick || !b.checked)
    .map((b) => {
      const pos = b.at + b.line.text.slice(b.at - b.line.from).search(/\[[ xX]\]/) + 1;
      return { from: pos, to: pos + 1, insert: untick ? ' ' : 'x' };
    });
  view.dispatch({ changes, userEvent: USER_EVENT });
  return true;
}

// ---- Remove formatting ----

const MARK_NODES = new Set(['EmphasisMark', 'StrikethroughMark', 'CodeMark', 'HeaderMark', 'ListMark', 'QuoteMark', 'TaskMarker']);
const BLOCK_MARKS = new Set(['HeaderMark', 'ListMark', 'QuoteMark', 'TaskMarker']);

/** Take the formatting marks off the selected lines (or the selection, for the inline marks). Links, pictures, code blocks, tables and template tags stay as they are. */
export function clearFormatting(view: EditorView): boolean {
  const { state } = view;
  const lines = selectedLines(state);
  if (lines.length === 0) return true;
  const spans: [number, number][] = [];
  const tags = lines.flatMap(tagSpans);
  const lineSet = new Set(lines.map((l) => l.number));
  const from = lines[0].from;
  const to = lines[lines.length - 1].to;
  const selRange = state.selection.main;
  syntaxTree(state).iterate({
    from,
    to,
    enter: (n) => {
      if (n.name === 'FencedCode' || n.name === 'CodeBlock' || n.name === 'Table') return false;
      if (!MARK_NODES.has(n.name)) return undefined;
      const line = state.doc.lineAt(n.from);
      if (!lineSet.has(line.number)) return undefined;
      if (BLOCK_TAG_LINE.test(line.text)) return undefined;
      if (tags.some(([a, b]) => n.from < b && n.to > a)) return undefined;
      // With a selection, inline marks go only where the selection touches them; block marks go from every selected line.
      if (!selRange.empty && !BLOCK_MARKS.has(n.name) && (n.to < selRange.from || n.from > selRange.to)) return undefined;
      let end = n.to;
      if (BLOCK_MARKS.has(n.name)) while (end < line.to && state.sliceDoc(end, end + 1) === ' ') end++;
      spans.push([n.from, end]);
      return undefined;
    },
  });
  if (spans.length === 0) return true;
  spans.sort((x, y) => x[0] - y[0]);
  const merged: [number, number][] = [];
  for (const s of spans) {
    const last = merged[merged.length - 1];
    if (last && s[0] <= last[1]) last[1] = Math.max(last[1], s[1]);
    else merged.push([s[0], s[1]]);
  }
  const set = state.changes(merged.map(([a, b]) => ({ from: a, to: b })));
  view.dispatch({ changes: set, selection: state.selection.map(set, 1), userEvent: USER_EVENT });
  return true;
}

// ---- inserts: Table, Diagram, Callout, Code block, Line ----

interface Template {
  text: string;
  /** Where the caret goes, counted from the start of the text. */
  caret: number;
}

const whole = (text: string): Template => ({ text, caret: text.length });

const TABLE_TEXT = '| Column 1 | Column 2 | Column 3 |\n| --- | --- | --- |\n|  |  |  |';
const TABLE: Template = { text: TABLE_TEXT, caret: TABLE_TEXT.lastIndexOf('\n') + 3 };

export const DIAGRAMS: Record<DiagramKind, Template> = {
  flowchart: whole('```mermaid\nflowchart LR\n  A[Start] --> B[Next step] --> C[Done]\n```'),
  sequence: whole('```mermaid\nsequenceDiagram\n  Alice->>Bob: Hello\n  Bob-->>Alice: Hi\n```'),
  timeline: whole('```mermaid\ntimeline\n  title History\n  2024 : First step\n  2025 : Second step\n```'),
  empty: { text: '```mermaid\n\n```', caret: '```mermaid\n'.length },
};

export const CALLOUT_TITLE: Record<CalloutKind, string> = { note: 'Note', tip: 'Tip', warning: 'Warning' };

function calloutTemplate(kind: CalloutKind): Template {
  const head = `> [!${kind}] ${CALLOUT_TITLE[kind]}\n> `;
  return { text: head, caret: head.length };
}

export const BLOCKS = {
  table: TABLE,
  code: { text: '```\n\n```', caret: 4 } as Template,
  rule: { text: '---', caret: 3 } as Template,
};

/** Put a template on its own lines at the caret (after the selection), with a blank line around it. */
export function insertBlock(view: EditorView, tpl: Template): boolean {
  const { state } = view;
  let pos = state.selection.main.to;
  const inTag = tagAround(state, pos);
  if (inTag) pos = inTag[1];
  const line = state.doc.lineAt(pos);
  const before = state.sliceDoc(line.from, pos).trim() !== '';
  const after = state.sliceDoc(pos, line.to).trim() !== '';
  const prevBlank = line.number === 1 || state.doc.line(line.number - 1).text.trim() === '';
  const nextBlank = line.number === state.doc.lines || state.doc.line(line.number + 1).text.trim() === '';

  let from = pos;
  let to = pos;
  let lead = '';
  let tail = '';
  if (!before && !after) {
    // A blank line: the template takes its place.
    from = line.from;
    to = line.to;
    lead = prevBlank ? '' : '\n';
    tail = nextBlank ? '' : '\n';
  } else if (!before) {
    // The caret is at the start of a line that has text: the template goes above it.
    lead = prevBlank ? '' : '\n';
    tail = '\n\n';
  } else if (!after) {
    // The caret is at the end of a line: the template goes below it.
    lead = '\n\n';
    tail = nextBlank ? '' : '\n';
  } else {
    lead = '\n\n';
    tail = '\n\n';
    while (to < line.to && state.sliceDoc(to, to + 1) === ' ') to++;
  }
  const insert = lead + tpl.text + tail;
  view.dispatch({
    changes: { from, to, insert },
    selection: EditorSelection.cursor(from + lead.length + tpl.caret),
    userEvent: USER_EVENT,
    scrollIntoView: true,
  });
  return true;
}

export function insertDiagram(view: EditorView, kind: DiagramKind): boolean {
  return insertBlock(view, DIAGRAMS[kind]);
}
export function insertCallout(view: EditorView, kind: CalloutKind): boolean {
  return insertBlock(view, calloutTemplate(kind));
}
export function insertTable(view: EditorView): boolean {
  return insertBlock(view, BLOCKS.table);
}
export function insertCodeBlock(view: EditorView): boolean {
  return insertBlock(view, BLOCKS.code);
}
export function insertRule(view: EditorView): boolean {
  return insertBlock(view, BLOCKS.rule);
}

// ---- Link and Picture ----

export interface LinkInfo {
  /** The whole `[text](address)` construct, or the selection when the caret is not in a link. */
  from: number;
  to: number;
  text: string;
  address: string;
  /** True when the range is an existing link. */
  existing: boolean;
}

/** What Link… should show: the link the caret is in, or the selected text. */
export function linkInfo(state: EditorState): LinkInfo {
  const { from, to } = state.selection.main;
  const node = enclosing(state, from, to, 'Link');
  if (node) {
    const marks = node.getChildren('LinkMark');
    const url = node.getChild('URL');
    if (marks.length >= 4 && url) {
      return {
        from: node.from,
        to: node.to,
        text: state.sliceDoc(marks[0].to, marks[1].from),
        address: state.sliceDoc(url.from, url.to).replace(/^<|>$/g, ''),
        existing: true,
      };
    }
  }
  return { from, to, text: state.sliceDoc(from, to), address: '', existing: false };
}

const address = (a: string) => (/[\s()]/.test(a) ? `<${a}>` : a);

/** Write `[text](address)` over the range. With no text the address is its own text. */
export function applyLink(view: EditorView, range: { from: number; to: number }, text: string, url: string): void {
  const label = text.trim() === '' ? url : text;
  const insert = `[${label}](${address(url.trim())})`;
  view.dispatch({
    changes: { from: range.from, to: range.to, insert },
    selection: EditorSelection.cursor(range.from + insert.length),
    userEvent: USER_EVENT,
    scrollIntoView: true,
  });
}

/** Replace a link with its text. */
export function removeLink(view: EditorView, info: LinkInfo): void {
  view.dispatch({
    changes: { from: info.from, to: info.to, insert: info.text },
    selection: EditorSelection.cursor(info.from + info.text.length),
    userEvent: USER_EVENT,
  });
}

/** Insert `![alt](path)` at the caret (over the selection). */
export function insertPicture(view: EditorView, range: { from: number; to: number }, alt: string, path: string): void {
  const insert = `![${alt}](${address(path)})`;
  view.dispatch({
    changes: { from: range.from, to: range.to, insert },
    selection: EditorSelection.cursor(range.from + insert.length),
    userEvent: USER_EVENT,
    scrollIntoView: true,
  });
}

/** The path of `target` as seen from the folder `fromDir` ("docs" and "docs/img/a.png" give "img/a.png"; "other/b.png" gives "../other/b.png"). */
export function relativePath(fromDir: string, target: string): string {
  const a = fromDir.split('/').filter(Boolean);
  const b = target.split('/').filter(Boolean);
  let i = 0;
  while (i < a.length && i < b.length - 1 && a[i] === b[i]) i++;
  return [...Array(a.length - i).fill('..'), ...b.slice(i)].join('/');
}
