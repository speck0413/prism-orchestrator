// Pipe tables as plain data (design spec I4): parse the source text, find a cell, and compute the edits the
// toolbar makes. Pure functions with no DOM and no editor, so a table-driven test can import them. Every
// offset is relative to the start of the table text unless it says otherwise.

export type Align = 'none' | 'left' | 'center' | 'right';

export interface TableCell {
  /** The cell's text without its padding. */
  text: string;
  /** Where that text starts and ends inside its line. For an empty cell both sit just after the leading space. */
  from: number;
  to: number;
}

export interface TableLine {
  /** Offset of the line inside the table text. */
  from: number;
  text: string;
  cells: TableCell[];
  /** True for the `|---|:-:|` row. */
  delimiter: boolean;
}

export interface ParsedTable {
  lines: TableLine[];
  aligns: Align[];
  cols: number;
}

const DELIM_CELL = /^:?-+:?$/;

function splitCells(line: string): TableCell[] {
  const segs: [number, number][] = [];
  let start = 0;
  let i = 0;
  const firstNonSpace = line.search(/\S/);
  if (firstNonSpace >= 0 && line[firstNonSpace] === '|') {
    start = firstNonSpace + 1;
    i = start;
  }
  for (; i < line.length; i++) {
    if (line[i] === '\\') i++;
    else if (line[i] === '|') {
      segs.push([start, i]);
      start = i + 1;
    }
  }
  if (line.slice(start).trim() !== '') segs.push([start, line.length]);
  return segs.map(([s, e]) => {
    const raw = line.slice(s, e);
    const lead = raw.length - raw.trimStart().length;
    const text = raw.trim();
    if (!text) return { text: '', from: s + Math.min(1, raw.length), to: s + Math.min(1, raw.length) };
    return { text, from: s + lead, to: s + lead + text.length };
  });
}

function alignOf(cell: string): Align {
  const left = cell.startsWith(':');
  const right = cell.endsWith(':');
  return left && right ? 'center' : left ? 'left' : right ? 'right' : 'none';
}

export function parseTable(text: string): ParsedTable {
  const lines: TableLine[] = [];
  let at = 0;
  for (const raw of text.split('\n')) {
    const line = raw.endsWith('\r') ? raw.slice(0, -1) : raw;
    const cells = splitCells(line);
    const delimiter = lines.length === 1 && cells.length > 0 && cells.every((c) => DELIM_CELL.test(c.text));
    lines.push({ from: at, text: line, cells, delimiter });
    at += raw.length + 1;
  }
  const delim = lines[1]?.delimiter ? lines[1] : undefined;
  const cols = Math.max(0, ...lines.map((l) => l.cells.length));
  const aligns: Align[] = Array.from({ length: cols }, (_, c) => (delim?.cells[c] ? alignOf(delim.cells[c].text) : 'none'));
  return { lines, aligns, cols };
}

/** The row (line index) and column the offset sits in. An offset past the last pipe belongs to the last column. */
export function cellAt(table: ParsedTable, offset: number): { row: number; col: number } {
  let row = table.lines.length - 1;
  for (let r = 0; r < table.lines.length; r++) {
    const l = table.lines[r];
    if (offset <= l.from + l.text.length) {
      row = r;
      break;
    }
  }
  const line = table.lines[row];
  const rel = offset - line.from;
  let col = 0;
  // The cell is the one whose text starts at or before the offset; the pipe between two cells belongs to the left one.
  for (let c = 0; c < line.cells.length; c++) {
    if (rel >= line.cells[c].from - 1) col = c;
  }
  return { row, col: Math.min(col, Math.max(0, table.cols - 1)) };
}

/** Offset (in the table text) of the start of a cell's text. A line with fewer cells puts the caret at its end. */
export function cellStart(table: ParsedTable, row: number, col: number): number {
  const line = table.lines[row];
  const cell = line.cells[col];
  return line.from + (cell ? cell.from : line.text.length);
}

/** Row and column of the next (or previous) cell in reading order, skipping the delimiter row. */
export function neighbourCell(table: ParsedTable, row: number, col: number, step: 1 | -1): { row: number; col: number } | null {
  let r = row;
  let c = col + step;
  for (;;) {
    if (c >= table.cols) {
      r += 1;
      c = 0;
    } else if (c < 0) {
      r -= 1;
      c = table.cols - 1;
    }
    if (r < 0 || r >= table.lines.length) return null;
    if (table.lines[r].delimiter) {
      c = step === 1 ? table.cols : -1;
      continue;
    }
    return { row: r, col: c };
  }
}

const emptyRow = (cols: number): string => `| ${Array.from({ length: cols }, () => '').join(' | ')} |`;

/** A new empty body row after line `row` (a header or delimiter row puts it first in the body). */
export function addRowEdit(table: ParsedTable, row: number): { at: number; insert: string } {
  const after = Math.max(row, 1);
  const line = table.lines[after];
  return { at: line.from + line.text.length, insert: `\n${emptyRow(table.cols)}` };
}

/** One edit per line that appends an empty column at the right edge, leaving every other character alone. */
export function addColumnEdits(table: ParsedTable): { at: number; insert: string }[] {
  return table.lines.map((line) => {
    const end = line.from + line.text.trimEnd().length;
    const closed = /(^|[^\\])\|$/.test(line.text.trimEnd());
    const spaced = line.text.includes(' ');
    if (line.delimiter) return { at: end, insert: closed ? (spaced ? ' --- |' : '---|') : (spaced ? ' | ---' : '|---') };
    return { at: end, insert: closed ? '  |' : ' |  ' };
  });
}

const CYCLE: Align[] = ['none', 'left', 'center', 'right'];

/** Change one delimiter cell to the next alignment (none, left, centre, right, none) keeping its width. */
export function cycleAlignEdit(table: ParsedTable, col: number): { from: number; to: number; insert: string } | null {
  const delim = table.lines[1];
  const cell = delim?.delimiter ? delim.cells[col] : undefined;
  if (!delim || !cell) return null;
  const next = CYCLE[(CYCLE.indexOf(alignOf(cell.text)) + 1) % CYCLE.length];
  const w = Math.max(3, cell.text.length);
  const dashes = (n: number) => '-'.repeat(Math.max(1, n));
  const insert =
    next === 'left' ? `:${dashes(w - 1)}` : next === 'center' ? `:${dashes(w - 2)}:` : next === 'right' ? `${dashes(w - 1)}:` : dashes(w);
  return { from: delim.from + cell.from, to: delim.from + cell.to, insert };
}

/** The table with every cell padded so the pipes line up (the one command that rewrites untouched cells). */
export function tidyTable(table: ParsedTable): string {
  const widths = Array.from({ length: table.cols }, (_, c) =>
    Math.max(3, ...table.lines.filter((l) => !l.delimiter).map((l) => l.cells[c]?.text.length ?? 0)),
  );
  return table.lines
    .map((line) => {
      const cells = widths.map((w, c) => {
        if (line.delimiter) {
          const a = table.aligns[c];
          return a === 'left' ? `:${'-'.repeat(w - 1)}` : a === 'center' ? `:${'-'.repeat(w - 2)}:` : a === 'right' ? `${'-'.repeat(w - 1)}:` : '-'.repeat(w);
        }
        const text = line.cells[c]?.text ?? '';
        const a = table.aligns[c];
        if (a === 'right') return text.padStart(w);
        if (a === 'center') {
          const left = Math.floor((w - text.length) / 2);
          return ' '.repeat(left) + text + ' '.repeat(w - text.length - left);
        }
        return text.padEnd(w);
      });
      return `| ${cells.join(' | ')} |`;
    })
    .join('\n');
}
