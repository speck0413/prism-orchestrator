import { EditorView, WidgetType } from '@codemirror/view';
import { setInlineMarkdown } from '../../markdown/inlineDom';
import { cellStart, parseTable, type Align } from '../extensions/tableModel';
import { runTableAction, type TableAction } from '../extensions/tableActions';

/** The grid drawn in the place of a pipe table while the caret is elsewhere. A click puts the caret at that
 *  cell's text in the source, which opens the table (design spec I4). */
export class TableWidget extends WidgetType {
  constructor(readonly text: string, readonly baseDir: string) {
    super();
  }
  eq(other: TableWidget): boolean {
    return other.text === this.text && other.baseDir === this.baseDir;
  }
  get estimatedHeight(): number {
    return 28 * this.text.split('\n').length;
  }
  toDOM(view: EditorView): HTMLElement {
    const model = parseTable(this.text);
    const wrap = document.createElement('div');
    wrap.className = 'cm-lp-grid-wrap';
    wrap.setAttribute('data-testid', 'doc-table-grid');
    const table = document.createElement('table');
    table.className = 'cm-lp-grid';
    const head = table.createTHead();
    const body = table.createTBody();
    model.lines.forEach((line, r) => {
      if (line.delimiter) return;
      const tr = (r === 0 ? head : body).insertRow();
      for (let c = 0; c < model.cols; c++) {
        const cell = document.createElement(r === 0 ? 'th' : 'td');
        const align: Align = model.aligns[c] ?? 'none';
        if (align !== 'none') cell.classList.add(`cm-lp-al-${align}`);
        cell.dataset.row = String(r);
        cell.dataset.col = String(c);
        setInlineMarkdown(cell, line.cells[c]?.text ?? '', this.baseDir);
        tr.appendChild(cell);
      }
    });
    wrap.appendChild(table);
    wrap.addEventListener('click', (e) => e.preventDefault());
    wrap.addEventListener('mousedown', (e) => {
      e.preventDefault();
      const cell = (e.target as HTMLElement).closest<HTMLElement>('[data-row]');
      const start = view.posAtDOM(wrap);
      const offset = cell ? cellStart(model, Number(cell.dataset.row), Number(cell.dataset.col)) : 0;
      view.dispatch({ selection: { anchor: start + offset }, scrollIntoView: true });
      view.focus();
    });
    return wrap;
  }
  ignoreEvent(): boolean {
    return true;
  }
}

const ACTIONS: [TableAction, string, string][] = [
  ['row', 'Row', 'Add a row below'],
  ['column', 'Column', 'Add a column on the right'],
  ['align', 'Align', 'Cycle the column under the caret: left, centre, right, none'],
  ['tidy', 'Tidy', 'Pad the cells so the pipes line up'],
];

/** The small toolbar above a table while the caret is in it. The buttons do not take focus, so the caret stays. */
export class TableToolbarWidget extends WidgetType {
  eq(): boolean {
    return true;
  }
  toDOM(view: EditorView): HTMLElement {
    const bar = document.createElement('div');
    bar.className = 'cm-lp-tbar';
    bar.setAttribute('role', 'toolbar');
    bar.setAttribute('aria-label', 'Table');
    bar.setAttribute('data-testid', 'doc-table-toolbar');
    for (const [action, label, hint] of ACTIONS) {
      const b = document.createElement('button');
      b.type = 'button';
      b.textContent = label;
      b.title = hint;
      b.setAttribute('data-testid', `doc-table-${action}`);
      b.addEventListener('mousedown', (e) => e.preventDefault());
      b.addEventListener('click', () => {
        runTableAction(view, action);
        view.focus();
      });
      bar.appendChild(b);
    }
    return bar;
  }
  ignoreEvent(): boolean {
    return true;
  }
}
