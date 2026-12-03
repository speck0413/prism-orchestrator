import { EditorView, WidgetType } from '@codemirror/view';

/**
 * A real checkbox in the place of `- [ ]` or `- [x]`. Clicking it flips the one character between the brackets in
 * a single transaction (one undo step); the caret and the focus do not move.
 */
export class CheckboxWidget extends WidgetType {
  constructor(readonly checked: boolean, readonly label: string) {
    super();
  }
  eq(other: CheckboxWidget): boolean {
    return other.checked === this.checked && other.label === this.label;
  }
  toDOM(view: EditorView): HTMLElement {
    const wrap = document.createElement('span');
    wrap.className = 'cm-lp-task';
    const box = document.createElement('input');
    box.type = 'checkbox';
    box.checked = this.checked;
    box.tabIndex = -1;
    box.className = 'cm-lp-checkbox';
    box.setAttribute('aria-label', `${this.checked ? 'Done' : 'To do'}: ${this.label}`);
    box.setAttribute('data-testid', 'doc-task-box');
    // Keep the editor's focus and caret where they are; the click does the work.
    box.addEventListener('mousedown', (e) => e.preventDefault());
    box.addEventListener('click', (e) => {
      e.preventDefault();
      toggleTask(view, wrap);
    });
    wrap.appendChild(box);
    return wrap;
  }
  ignoreEvent(): boolean {
    return true;
  }
}

function toggleTask(view: EditorView, dom: HTMLElement): void {
  const pos = view.posAtDOM(dom);
  const line = view.state.doc.lineAt(pos);
  const rel = line.text.slice(pos - line.from).search(/\[[ xX]\]/);
  if (rel < 0) return;
  const at = pos + rel + 1;
  const now = view.state.sliceDoc(at, at + 1);
  view.dispatch({
    changes: { from: at, to: at + 1, insert: now === ' ' ? 'x' : ' ' },
    userEvent: 'input.toggle',
  });
}
