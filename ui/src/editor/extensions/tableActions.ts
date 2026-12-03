// The table toolbar's commands and the Tab and Enter keys inside a table. Each command is one transaction, so it
// is one undo step. Only Tidy rewrites cells the person did not touch, and only when it is pressed.
import { syntaxTree } from '@codemirror/language';
import { EditorSelection, Transaction, type EditorState } from '@codemirror/state';
import type { EditorView } from '@codemirror/view';
import {
  addColumnEdits,
  addRowEdit,
  cellAt,
  cellStart,
  cycleAlignEdit,
  neighbourCell,
  parseTable,
  tidyTable,
} from './tableModel';

export type TableAction = 'row' | 'column' | 'align' | 'tidy';

/** The pipe table the position is in (the table's own start and end), if any. */
export function tableAt(state: EditorState, pos: number): { from: number; to: number } | null {
  const tree = syntaxTree(state);
  for (const side of [-1, 1] as const) {
    for (let n: ReturnType<typeof tree.resolveInner> | null = tree.resolveInner(pos, side); n; n = n.parent) {
      if (n.name === 'Table') return { from: n.from, to: n.to };
    }
  }
  return null;
}

function context(state: EditorState) {
  const head = state.selection.main.head;
  const at = tableAt(state, head);
  if (!at) return null;
  const table = parseTable(state.sliceDoc(at.from, at.to));
  const cell = cellAt(table, head - at.from);
  return { at, table, cell };
}

/** Run a toolbar command on the table the caret is in. Returns false when the caret is not in a table. */
export function runTableAction(view: EditorView, action: TableAction): boolean {
  const c = context(view.state);
  if (!c) return false;
  const { at, table, cell } = c;
  const base = { userEvent: 'input.table', annotations: Transaction.addToHistory.of(true), scrollIntoView: true };
  if (action === 'row') {
    const edit = addRowEdit(table, cell.row);
    const newRowStart = at.from + edit.at + 1;
    view.dispatch({ ...base, changes: { from: at.from + edit.at, insert: edit.insert }, selection: { anchor: newRowStart + 2 } });
  } else if (action === 'column') {
    const edits = addColumnEdits(table).map((e) => ({ from: at.from + e.at, insert: e.insert }));
    view.dispatch({ ...base, changes: edits });
  } else if (action === 'align') {
    const edit = cycleAlignEdit(table, cell.col);
    if (!edit) return true;
    view.dispatch({ ...base, changes: { from: at.from + edit.from, to: at.from + edit.to, insert: edit.insert } });
  } else {
    const tidy = tidyTable(table);
    const keep = at.from + cellStart(parseTable(tidy), Math.min(cell.row, table.lines.length - 1), cell.col);
    if (tidy !== view.state.sliceDoc(at.from, at.to)) {
      view.dispatch({ ...base, changes: { from: at.from, to: at.to, insert: tidy }, selection: EditorSelection.cursor(keep) });
    }
  }
  return true;
}

/** Tab and Shift+Tab move to the next and previous cell; Tab in the last cell adds a row. */
export function tableTab(view: EditorView, step: 1 | -1): boolean {
  const c = context(view.state);
  if (!c) return false;
  const { at, table, cell } = c;
  const next = neighbourCell(table, cell.row, cell.col, step);
  if (next) {
    view.dispatch({ selection: { anchor: at.from + cellStart(table, next.row, next.col) }, scrollIntoView: true, userEvent: 'select' });
    return true;
  }
  if (step === 1) return runTableAction(view, 'row');
  return true;
}

/** Enter at the end of the last row adds a row. Anywhere else Enter does what it always does. */
export function tableEnter(view: EditorView): boolean {
  const state = view.state;
  const sel = state.selection.main;
  if (!sel.empty) return false;
  const at = tableAt(state, sel.head);
  if (!at || sel.head !== at.to) return false;
  return runTableAction(view, 'row');
}
