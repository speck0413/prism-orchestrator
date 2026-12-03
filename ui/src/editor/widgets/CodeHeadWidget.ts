import { syntaxTree } from '@codemirror/language';
import { EditorView, WidgetType } from '@codemirror/view';
import { copyText } from '../../markdown/copy';
import { fenceBody, fenceNodeAt, fenceOf } from '../extensions/codeBlock';

/** The slim header that stands in for the opening fence while the caret is outside the block: the language name
 *  and a Copy button (design spec I2). */
export class CodeHeadWidget extends WidgetType {
  constructor(readonly lang: string) {
    super();
  }
  eq(other: CodeHeadWidget): boolean {
    return other.lang === this.lang;
  }
  toDOM(view: EditorView): HTMLElement {
    const head = document.createElement('span');
    head.className = 'cm-lp-codehead';
    head.setAttribute('data-testid', 'doc-code-head');
    const label = document.createElement('span');
    label.className = 'cm-lp-codelang';
    label.textContent = this.lang;
    const copy = document.createElement('button');
    copy.type = 'button';
    copy.className = 'cm-lp-copy';
    copy.textContent = 'Copy';
    copy.setAttribute('data-testid', 'doc-code-copy');
    copy.setAttribute('aria-label', this.lang ? `Copy the ${this.lang} code` : 'Copy the code');
    copy.addEventListener('mousedown', (e) => e.preventDefault());
    copy.addEventListener('click', () => {
      const node = fenceNodeAt(syntaxTree(view.state).resolveInner(view.posAtDOM(head), 1));
      if (!node) return;
      const body = fenceBody(view.state, fenceOf(view.state, node));
      void copyText(body).then((ok) => {
        copy.textContent = ok ? 'Copied' : 'Copy failed';
        window.setTimeout(() => {
          copy.textContent = 'Copy';
        }, 1500);
      });
    });
    head.append(label, copy);
    return head;
  }
  ignoreEvent(event: Event): boolean {
    return (event.target as HTMLElement | null)?.closest?.('button') != null;
  }
}
